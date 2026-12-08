//! Terminals on Linux and macOS alike: termios, `poll`.

use std::fs::OpenOptions;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::Path;
use std::time::Duration;

/// Anything with a descriptor (see `super::Waitable`).
pub trait Waitable {
    fn fd(&self) -> BorrowedFd<'_>;
}

impl<T: AsFd> Waitable for T {
    fn fd(&self) -> BorrowedFd<'_> {
        self.as_fd()
    }
}

/// The settings of the terminal on descriptor 0 before `raw_stdin`.
pub(crate) struct Saved(libc::termios);

pub(crate) fn raw_stdin() -> Option<Saved> {
    // SAFETY: tcgetattr fills the struct; it is read only when that worked.
    let mut term: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(0, &mut term) } != 0 {
        return None;
    }
    let saved = term;
    term.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
    term.c_iflag &= !(libc::IXON | libc::ICRNL);
    term.c_cc[libc::VMIN] = 1;
    term.c_cc[libc::VTIME] = 0;
    // SAFETY: sets settings read from the same terminal, changed above.
    unsafe { libc::tcsetattr(0, libc::TCSANOW, &term) };
    Some(Saved(saved))
}

pub(crate) fn restore(saved: &Saved) {
    // SAFETY: restores the terminal settings read at `raw_stdin`.
    unsafe { libc::tcsetattr(0, libc::TCSANOW, &saved.0) };
}

pub(crate) fn size() -> (u16, u16) {
    // SAFETY: TIOCGWINSZ fills a winsize; it is read only when that worked.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) } == 0;
    match ok && ws.ws_row > 0 {
        true => (ws.ws_row, ws.ws_col),
        false => (24, 80),
    }
}

pub(crate) fn wait_readable(sources: &[&dyn Waitable], timeout: Duration) -> Vec<bool> {
    let mut fds: Vec<libc::pollfd> = sources
        .iter()
        .map(|source| libc::pollfd {
            fd: source.fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let ms = libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX);
    // Safety: `fds` is a live array of `fds.len()` pollfds.
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
    if ready <= 0 {
        return vec![false; sources.len()];
    }
    fds.iter().map(|fd| fd.revents != 0).collect()
}

pub(crate) fn stdout_file() -> Option<std::fs::File> {
    let fd = std::io::stdout().as_fd().try_clone_to_owned().ok()?;
    Some(std::fs::File::from(fd))
}

/// Whether the terminal at `path` is in raw mode (no line editing), `None`
/// if it is no terminal. Anything but a character device stays unopened: a
/// pipe opened again would gain a reader. `O_NOCTTY`, or the terminal could
/// become gerdr's own.
pub(crate) fn path_raw(path: &Path) -> Option<bool> {
    if !std::fs::metadata(path).ok()?.file_type().is_char_device() {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    // SAFETY: an all-zero `termios` is valid plain data, filled in by
    // `tcgetattr` on a descriptor `file` holds open.
    let mut termios: libc::termios = unsafe { std::mem::zeroed() };
    let read = unsafe { libc::tcgetattr(file.as_raw_fd(), &mut termios) };
    (read == 0).then_some(termios.c_lflag & libc::ICANON == 0)
}
