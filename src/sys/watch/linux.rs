//! File watches on Linux: inotify, and its per-user limit
//! (`fs.inotify.max_user_instances`).

use super::Usage;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

/// An inotify instance.
#[derive(Debug)]
pub(crate) struct Watch(OwnedFd);

impl AsFd for Watch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// The limit, as the kernel has it now.
pub(crate) const LIMIT_FILE: &str = "/proc/sys/fs/inotify/max_user_instances";
/// The file the raised limit is kept in, across reboots: named to be read
/// after the usual `60-` ones, as the last one read wins.
pub(crate) const SYSCTL_FILE: &str = "/etc/sysctl.d/90-gerdr-inotify.conf";
/// The shell line setting the limit to `limit` now and at every boot.
pub(crate) fn raise_line(limit: usize) -> String {
    let sudo = crate::sys::elevate::PROGRAM;
    format!(
        "echo fs.inotify.max_user_instances={limit} | {sudo} tee {SYSCTL_FILE} \
         && {sudo} sysctl -p {SYSCTL_FILE}"
    )
}

/// How many inotify instances the processes under `proc` hold, as far as
/// it can tell: another user's aren't readable, and don't count anyway.
fn count_held(proc: &Path) -> usize {
    let Ok(processes) = std::fs::read_dir(proc) else {
        return 0;
    };
    processes
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter_map(|entry| std::fs::read_dir(entry.path().join("fd")).ok())
        .flat_map(|fds| fds.flatten())
        .filter(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|to| to.as_os_str() == "anon_inode:inotify")
        })
        .count()
}

/// Whether the kernel refuses this user another instance.
fn refused() -> bool {
    // SAFETY: no pointers go in, and the descriptor it gives is closed
    // straight away.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd >= 0 {
            libc::close(fd);
            return false;
        }
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EMFILE)
}

/// How many instances there are now. `None` if the kernel doesn't say what
/// the limit is.
pub(crate) fn usage() -> Option<Usage> {
    let limit = std::fs::read_to_string(LIMIT_FILE)
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Usage {
        used: count_held(Path::new("/proc")),
        limit,
        full: refused(),
    })
}

/// An inotify instance watching folder `dir` for files written, moved,
/// made or removed in it (editors save by moving a new file over the old);
/// `None` when the kernel gives none.
pub(crate) fn watch_dir(dir: &Path) -> Option<Watch> {
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let dir = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mask = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_CREATE
        | libc::IN_DELETE;
    // SAFETY: `dir` is a C string that outlives the call, and the
    // descriptor is owned from here on or closed on failure.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
        if fd < 0 {
            return None;
        }
        let fd = std::os::fd::OwnedFd::from_raw_fd(fd);
        (libc::inotify_add_watch(std::os::fd::AsRawFd::as_raw_fd(&fd), dir.as_ptr(), mask) >= 0)
            .then_some(Watch(fd))
    }
}

/// Read all that came on inotify `fd`; whether its watch went (its folder
/// removed or moved away).
pub(crate) fn drain(fd: &Watch) -> bool {
    let mut buf = [0u8; 4096];
    let mut gone = false;
    loop {
        // SAFETY: `buf` is writable for its whole length.
        let n = unsafe {
            libc::read(
                std::os::fd::AsRawFd::as_raw_fd(&fd.0),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        let Ok(n) = usize::try_from(n) else {
            return gone;
        };
        if n == 0 {
            return gone;
        }
        gone |= watch_gone(&buf[..n]);
    }
}

/// Whether events `bytes` (`struct inotify_event`s back to back) say the
/// watch is gone.
fn watch_gone(bytes: &[u8]) -> bool {
    let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let mut at = 0;
    let mut gone = false;
    while at + 16 <= bytes.len() {
        gone |= word(at + 4) & libc::IN_IGNORED != 0;
        at += 16 + word(at + 12) as usize;
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_config_file_is_told_and_a_removed_folder_ends_the_watch() {
        let dir = std::env::temp_dir().join(format!("gerdr-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fd = watch_dir(&dir).expect("an inotify instance");
        assert!(!drain(&fd), "nothing yet");
        // An editor's save: a new file moved over the old.
        std::fs::write(dir.join(".config.toml.tmp"), "x").unwrap();
        std::fs::rename(dir.join(".config.toml.tmp"), dir.join("config.toml")).unwrap();
        let mut buf = [0u8; 4096];
        // SAFETY: `buf` is writable for its whole length.
        let n = unsafe {
            libc::read(
                std::os::fd::AsRawFd::as_raw_fd(&fd.0),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        assert!(n > 0, "the save is told");
        assert!(!watch_gone(&buf[..n as usize]));
        std::fs::remove_dir_all(&dir).unwrap();
        // The kernel tells the watch went when it frees the folder, which
        // under load can be after the removal returns: wait for it.
        let mut pollfd = libc::pollfd {
            fd: std::os::fd::AsRawFd::as_raw_fd(&fd.0),
            events: libc::POLLIN,
            revents: 0,
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut gone = false;
        while !gone && std::time::Instant::now() < deadline {
            // SAFETY: `pollfd` is one valid entry for the call.
            unsafe { libc::poll(&mut pollfd, 1, 100) };
            gone = drain(&fd);
        }
        assert!(gone, "the folder went");
    }

    #[test]
    fn the_command_sets_it_now_and_for_every_boot() {
        assert_eq!(
            raise_line(1024),
            "echo fs.inotify.max_user_instances=1024 \
             | sudo tee /etc/sysctl.d/90-gerdr-inotify.conf \
             && sudo sysctl -p /etc/sysctl.d/90-gerdr-inotify.conf"
        );
    }

    #[test]
    fn it_counts_the_inotify_files_of_processes_only() {
        let root = std::env::temp_dir().join(format!("gerdr-inotify-{}", std::process::id()));
        let add = |process: &str, fd: &str, to: &str| {
            let dir = root.join(process).join("fd");
            std::fs::create_dir_all(&dir).unwrap();
            std::os::unix::fs::symlink(to, dir.join(fd)).unwrap();
        };
        add("100", "3", "anon_inode:inotify");
        add("100", "4", "anon_inode:inotify");
        add("100", "5", "/some/file");
        add("200", "9", "anon_inode:inotify");
        add("self", "3", "anon_inode:inotify");
        assert_eq!(count_held(&root), 3);
        assert_eq!(count_held(&root.join("none")), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
