//! Watching a folder for files written, moved, made or removed in it, told
//! by the kernel; and the kernel's limit on such watches (see `limit`).
//!
//! The OS seam for file watches (ADR 0017). A `FolderWatch` is a source
//! the desktop's event loop polls, so on unix it gives its descriptor
//! (`AsFd`): the one exception to "no OS type in a seam", with `ipc`. The
//! event loop is the frontend's, which needs a pollable source on every
//! system.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::path::Path;

#[cfg(feature = "desktop")]
pub(crate) mod limit;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// A watch on a folder: readable when something in it changed.
#[derive(Debug)]
pub struct FolderWatch(imp::Watch);

impl FolderWatch {
    /// Watch folder `dir` for files written, moved, made or removed in it
    /// (editors save by moving a new file over the old); `None` when the
    /// kernel gives no watch (none left, see `limit`).
    pub fn new(dir: &Path) -> Option<Self> {
        imp::watch_dir(dir).map(Self)
    }

    /// Read all that came; whether the watch went (its folder removed or
    /// moved away).
    pub fn drain(&self) -> bool {
        imp::drain(&self.0)
    }
}

#[cfg(unix)]
impl std::os::fd::AsFd for FolderWatch {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// How many watch instances there are, at one look (see `limit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    /// The ones found in the user's processes.
    pub used: usize,
    pub limit: usize,
    /// The kernel refused another. `used` can fall short of what it counts
    /// (an open file shared by processes shows in each, one in a process
    /// that can't be read in none), so this is what says it's over.
    pub full: bool,
}

/// How many watch instances the user's processes hold now, of how many.
/// `None` if the kernel doesn't say what the limit is.
pub fn usage() -> Option<Usage> {
    imp::usage()
}

/// Where the limit is read from, for a message saying it can't be.
pub const LIMIT_SOURCE: &str = imp::LIMIT_FILE;

/// Where a raised limit is kept across reboots.
pub const RAISED_FILE: &str = imp::SYSCTL_FILE;

/// The shell line setting the limit to `limit` now and at every boot; it
/// asks for the right to (see `sys::elevate`).
pub fn raise_line(limit: usize) -> String {
    imp::raise_line(limit)
}
