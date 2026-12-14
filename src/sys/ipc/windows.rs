//! Local sockets on Windows: none yet. Every connect and bind fails, so the
//! flow daemon can't listen and agent hooks can't reach gerdr.
//!
//! shortcut: no local sockets on Windows, so nothing here can exist; port to
//! AF_UNIX sockets (Windows 10 1803+) or named pipes before the daemon runs.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::time::Duration;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows has no local sockets in gerdr yet",
    )
}

/// No value of these types can be made, so their methods never run.
#[derive(Debug)]
enum Never {}

#[derive(Debug)]
pub(crate) struct Stream(Never);

impl Stream {
    pub(crate) fn connect(_path: &Path) -> io::Result<Self> {
        Err(unsupported())
    }

    pub(crate) fn pair() -> io::Result<(Self, Self)> {
        Err(unsupported())
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        match self.0 {}
    }

    pub(crate) fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        match self.0 {}
    }

    pub(crate) fn set_write_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        match self.0 {}
    }

    pub(crate) fn set_nonblocking(&self, _nonblocking: bool) -> io::Result<()> {
        match self.0 {}
    }

    pub(crate) fn shutdown(&self, _how: Shutdown) -> io::Result<()> {
        match self.0 {}
    }
}

impl Read for &Stream {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        match self.0 {}
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buf)
    }
}

impl Write for &Stream {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self).flush()
    }
}

#[derive(Debug)]
pub(crate) struct Listener(Never);

impl Listener {
    pub(crate) fn bind(_path: &Path) -> io::Result<Self> {
        Err(unsupported())
    }

    pub(crate) fn accept(&self) -> io::Result<(Stream, ())> {
        match self.0 {}
    }

    pub(crate) fn set_nonblocking(&self, _nonblocking: bool) -> io::Result<()> {
        match self.0 {}
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        match self.0 {}
    }
}

#[derive(Debug)]
pub(crate) struct Datagram(Never);

impl Datagram {
    pub(crate) fn bind(_path: &Path) -> io::Result<Self> {
        Err(unsupported())
    }

    pub(crate) fn unbound() -> io::Result<Self> {
        Err(unsupported())
    }

    pub(crate) fn pair() -> io::Result<(Self, Self)> {
        Err(unsupported())
    }

    pub(crate) fn send_to(&self, _buf: &[u8], _path: &Path) -> io::Result<usize> {
        match self.0 {}
    }

    pub(crate) fn send(&self, _buf: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    pub(crate) fn recv(&self, _buf: &mut [u8]) -> io::Result<usize> {
        match self.0 {}
    }

    pub(crate) fn set_nonblocking(&self, _nonblocking: bool) -> io::Result<()> {
        match self.0 {}
    }

    pub(crate) fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        match self.0 {}
    }
}
