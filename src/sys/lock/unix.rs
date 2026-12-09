//! Locks on Linux and macOS alike: `flock`.

use std::{fs::File, io, os::fd::AsRawFd};

fn flock(file: &File, op: libc::c_int) -> io::Result<()> {
    // Safety: the fd is open for as long as `file` lives.
    match unsafe { libc::flock(file.as_raw_fd(), op) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

pub(crate) fn exclusive_now(file: &File) -> io::Result<()> {
    flock(file, libc::LOCK_EX | libc::LOCK_NB)
}

pub(crate) fn shared_now(file: &File) -> io::Result<()> {
    flock(file, libc::LOCK_SH | libc::LOCK_NB)
}
