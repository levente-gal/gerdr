//! Terminals on Linux: another process's, through `/proc`.

pub(crate) use super::unix::*;

use crate::sys::process::Pid;
use std::path::Path;

pub(crate) fn is_raw(pid: Pid) -> Option<bool> {
    (0..3).find_map(|fd| path_raw(Path::new(&format!("/proc/{}/fd/{fd}", pid.0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_tells_if_it_is_in_raw_mode() {
        let (mut leader, mut follower) = (0, 0);
        let null = std::ptr::null_mut();
        // SAFETY: both out pointers are valid; the others may be null. The
        // descriptors are closed below.
        let opened = unsafe {
            libc::openpty(
                &mut leader,
                &mut follower,
                null,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        assert_eq!(opened, 0);
        let path = format!("/proc/self/fd/{follower}");
        let path = Path::new(&path);
        assert_eq!(path_raw(path), Some(false));
        // SAFETY: `termios` is filled in by `tcgetattr` before it is used.
        unsafe {
            let mut termios: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(follower, &mut termios), 0);
            libc::cfmakeraw(&mut termios);
            assert_eq!(libc::tcsetattr(follower, libc::TCSANOW, &termios), 0);
        }
        assert_eq!(path_raw(path), Some(true));
        // SAFETY: opened above and not used after.
        unsafe {
            libc::close(follower);
            libc::close(leader);
        }
        // A character device that is no terminal, a file, nothing at all.
        assert_eq!(path_raw(Path::new("/dev/null")), None);
        assert_eq!(path_raw(Path::new("/proc/self/exe")), None);
        assert_eq!(path_raw(Path::new("/no/such/path")), None);
    }
}
