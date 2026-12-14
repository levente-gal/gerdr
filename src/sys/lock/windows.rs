//! Locks on Windows: the standard library's `LockFileEx`, which a second
//! handle in the same process respects too, as `flock` does. Wine takes a
//! shared lock only on a file open to read, and a lock for one process only
//! on a file open to write: open lock files to both.

use std::{
    fs::{File, TryLockError},
    io,
};

fn now(taken: Result<(), TryLockError>) -> io::Result<()> {
    taken.map_err(|error| match error {
        TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
        TryLockError::Error(error) => error,
    })
}

pub(crate) fn exclusive_now(file: &File) -> io::Result<()> {
    now(file.try_lock())
}

pub(crate) fn shared_now(file: &File) -> io::Result<()> {
    now(file.try_lock_shared())
}
