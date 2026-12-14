//! Terminals: the one gerdr runs in (as an ACP host in a pane), set to give
//! keys as they come; another process's, whether it is in raw mode; and
//! waiting for any of several sockets or pipes to have something to read.
//!
//! The OS seam for terminals (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use crate::sys::process::Pid;
use std::time::Duration;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;
#[cfg(unix)]
mod unix;

/// What `wait_readable` can wait on: a socket, a pipe, a terminal. On unix
/// anything with a descriptor is one.
pub(crate) use imp::Waitable;

/// This process's terminal (its input) set to give each key as it comes,
/// unechoed, Ctrl+C as a key; put back as it was when dropped. `None` when
/// the input is no terminal.
pub struct Raw(imp::Saved);

impl Raw {
    pub fn stdin() -> Option<Self> {
        imp::raw_stdin().map(Self)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        imp::restore(&self.0);
    }
}

/// The rows and columns of this process's terminal (its output); 24 by 80
/// when it is no terminal or doesn't say.
pub fn size() -> (u16, u16) {
    imp::size()
}

/// Whether the terminal of process `pid` is in raw mode, by the first of
/// its standard streams that is one; `None` if none is (or can't be read:
/// another user's).
pub fn is_raw(pid: Pid) -> Option<bool> {
    imp::is_raw(pid)
}

/// Wait up to `timeout` for any of `sources` to have something to read (or
/// a connection to take): which do. Nothing when none did in time, or the
/// wait failed.
pub fn wait_readable(sources: &[&dyn Waitable], timeout: Duration) -> Vec<bool> {
    imp::wait_readable(sources, timeout)
}

/// This process's output as a file of its own, unbuffered: what is written
/// goes out whole at once.
pub fn stdout_file() -> Option<std::fs::File> {
    imp::stdout_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_tells_which_has_something() {
        let (one, mut two) = crate::sys::ipc::Stream::pair().unwrap();
        let (three, _four) = crate::sys::ipc::Stream::pair().unwrap();
        let none = wait_readable(&[&one, &three], Duration::from_millis(10));
        assert!(none.iter().all(|ready| !ready));
        std::io::Write::write_all(&mut two, b"x").unwrap();
        let some = wait_readable(&[&one, &three], Duration::from_secs(1));
        assert_eq!(some, [true, false]);
    }

    #[test]
    fn a_wait_tells_the_other_end_went() {
        let (one, two) = crate::sys::ipc::Stream::pair().unwrap();
        drop(two);
        assert_eq!(wait_readable(&[&one], Duration::from_secs(1)), [true]);
    }

    #[test]
    fn a_wait_tells_a_connection_came() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let none = wait_readable(&[&listener], Duration::from_millis(10));
        assert_eq!(none, [false]);
        let _client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let some = wait_readable(&[&listener], Duration::from_secs(1));
        assert_eq!(some, [true]);
    }
}
