//! Local sockets between processes of this machine, named by a path:
//! streams (`Stream`, `Listener`) and datagrams (`Datagram`).
//!
//! The OS seam for local sockets (ADR 0017). On unix they are Unix domain
//! sockets; another system can use its own (Windows' named pipes, as
//! herdr does there). A socket is a source the desktop's event loop polls,
//! so on unix each gives its descriptor (`AsFd`): the one exception to "no
//! OS type in a seam", with `watch`.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::time::Duration;

#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// A connection on a local socket.
#[derive(Debug)]
pub struct Stream(imp::Stream);

impl Stream {
    /// Connect to the socket at `path`.
    pub fn connect(path: &Path) -> io::Result<Self> {
        imp::Stream::connect(path).map(Self)
    }

    /// Two ends of one connection, unnamed (for tests and threads).
    pub fn pair() -> io::Result<(Self, Self)> {
        imp::Stream::pair().map(|(a, b)| (Self(a), Self(b)))
    }

    /// Another handle on the same connection.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }

    /// How long a read waits; `None` for as long as it takes.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    /// How long a write waits; `None` for as long as it takes.
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    /// Whether a read or write that would wait fails with `WouldBlock`.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.0.set_nonblocking(nonblocking)
    }

    /// End the reading half, the writing half or both.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.0.shutdown(how)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&self.0).read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&self.0).flush()
    }
}

/// A local socket taking connections.
#[derive(Debug)]
pub struct Listener(imp::Listener);

impl Listener {
    /// Listen on a socket made at `path`, which must not be there.
    pub fn bind(path: &Path) -> io::Result<Self> {
        imp::Listener::bind(path).map(Self)
    }

    /// The next connection, waiting for one unless nonblocking.
    pub fn accept(&self) -> io::Result<Stream> {
        self.0.accept().map(|(stream, _)| Stream(stream))
    }

    /// The connections as they come.
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<Stream>> + '_ {
        std::iter::repeat_with(|| self.accept())
    }

    /// Whether `accept` with no connection waiting fails with `WouldBlock`.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.0.set_nonblocking(nonblocking)
    }

    /// Another handle on the same socket.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }
}

/// A local socket for datagrams: each message whole, or not at all.
#[derive(Debug)]
pub struct Datagram(imp::Datagram);

impl Datagram {
    /// A socket made at `path`, which must not be there, to receive on.
    pub fn bind(path: &Path) -> io::Result<Self> {
        imp::Datagram::bind(path).map(Self)
    }

    /// A socket with no name, to send from.
    pub fn unbound() -> io::Result<Self> {
        imp::Datagram::unbound().map(Self)
    }

    /// Two sockets, each sending to the other (for tests).
    pub fn pair() -> io::Result<(Self, Self)> {
        imp::Datagram::pair().map(|(a, b)| (Self(a), Self(b)))
    }

    /// Send `buf` to the socket at `path`. No socket listening there fails
    /// with `ConnectionRefused`.
    pub fn send_to(&self, buf: &[u8], path: &Path) -> io::Result<usize> {
        self.0.send_to(buf, path)
    }

    /// Send `buf` to the socket this one is paired with.
    pub fn send(&self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(buf)
    }

    /// The next message, cut to `buf`'s length.
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.recv(buf)
    }

    /// Whether a send or receive that would wait fails with `WouldBlock`.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.0.set_nonblocking(nonblocking)
    }

    /// How long a receive waits; `None` for as long as it takes.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }
}

#[cfg(unix)]
mod fds {
    use std::os::fd::{AsFd, BorrowedFd};

    impl AsFd for super::Stream {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.0.as_fd()
        }
    }

    impl AsFd for super::Listener {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.0.as_fd()
        }
    }

    impl AsFd for super::Datagram {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.0.as_fd()
        }
    }
}

#[cfg(windows)]
impl crate::sys::tty::Waitable for Stream {
    fn has_input(&self) -> bool {
        self.0.has_input()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_connects_and_both_ends_talk() {
        let dir = std::env::temp_dir().join(format!("gerdr-ipc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let _ = std::fs::remove_file(&path);
        let listener = Listener::bind(&path).unwrap();
        let mut client = Stream::connect(&path).unwrap();
        let mut served = listener.incoming().next().unwrap().unwrap();
        client.write_all(b"hi").unwrap();
        let mut got = [0; 2];
        served.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hi");
        let (a, b) = Datagram::pair().unwrap();
        a.send(b"one").unwrap();
        let mut buf = [0; 8];
        assert_eq!(b.recv(&mut buf).unwrap(), 3);
        let lone = Datagram::unbound().unwrap();
        let err = lone.send_to(b"x", &dir.join("nobody.sock")).unwrap_err();
        assert!(matches!(
            err.kind(),
            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
