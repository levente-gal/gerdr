//! Local sockets on Linux and macOS alike: Unix domain sockets.

pub(crate) use std::os::unix::net::{
    UnixDatagram as Datagram, UnixListener as Listener, UnixStream as Stream,
};
