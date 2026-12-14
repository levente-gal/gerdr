//! Files as the system keeps them beyond their bytes: links, who may read
//! or run them, which file a name is, their owner and extended attributes,
//! and copies that share their blocks.
//!
//! The OS seam for files (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;
#[cfg(unix)]
mod unix;

/// Which file a name is: the same file by any name, while it lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId {
    device: u64,
    inode: u64,
}

impl FileId {
    /// The file `meta` is of.
    pub fn of(meta: &Metadata) -> Self {
        let (device, inode) = imp::id(meta);
        Self { device, inode }
    }

    /// Its number on its file system, which another file there may get
    /// once it is gone.
    pub fn inode(&self) -> u64 {
        self.inode
    }
}

/// Make `link` a symbolic link to `target`.
pub fn link(target: &Path, link: &Path) -> io::Result<()> {
    imp::link(target, link)
}

/// Whether the file `meta` is of may be run by someone: an executable.
pub fn is_executable(meta: &Metadata) -> bool {
    imp::is_executable(meta)
}

/// Whether the file `meta` is of may be run by its owner.
pub fn owner_can_run(meta: &Metadata) -> bool {
    imp::owner_can_run(meta)
}

/// Make the file at `path` a program anyone may run, only its owner write.
pub fn make_executable(path: &Path) -> io::Result<()> {
    imp::make_executable(path)
}

/// Make the file or folder at `path` the user's alone to read and write
/// (and, a folder, to enter).
pub fn make_private(path: &Path) -> io::Result<()> {
    imp::make_private(path)
}

/// Make folder `path` and those above it that are missing, each the user's
/// alone (see `make_private`).
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    imp::create_private_dir(path)
}

/// `options`, making a file the user's alone to read and write when it
/// makes one.
pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    imp::private(options)
}

/// How many names (hard links) the file `meta` is of has.
pub fn links(meta: &Metadata) -> u64 {
    imp::links(meta)
}

/// Give `file` the owner of the file `like` is of. Without the right to
/// (not root, another's file), it stays the user's: no error.
pub fn keep_owner(file: &File, like: &Metadata) -> io::Result<()> {
    imp::keep_owner(file, like)
}

/// Copy the extended attributes of the file at `from` onto `to`. What
/// fails is logged: unsupported, or refused by policy (an SELinux label
/// not ours to set) says nothing.
pub fn copy_attrs(from: &Path, to: &File) {
    imp::copy_attrs(from, to)
}

/// Rename `from` over `to`, replacing it whole. Windows refuses a moment
/// while another rename replaces the same file; this waits that out.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    imp::replace(from, to)
}

/// Relative `path` written with `/` between its parts, as git, scripts and
/// other machines read it, whatever this system writes between them.
pub fn slashed(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

/// The path whose name is `bytes`, as the system gave them (a line of a
/// program's output, say). Bytes that are no name here are read lossily.
pub fn path_from_bytes(bytes: &[u8]) -> std::path::PathBuf {
    imp::path_from_bytes(bytes)
}

/// The program copying files whose blocks the copy shares where the file
/// system can (see `CLONE_COPY`).
pub const COPY_PROGRAM: &str = "cp";

/// The arguments of `COPY_PROGRAM` for a copy of a tree that keeps links,
/// modes and times, and shares blocks where it can: `-a`, a clone if
/// possible.
pub const CLONE_COPY: [&str; 2] = imp::CLONE_COPY;

/// The ways to copy a tree, as `COPY_PROGRAM` arguments, each asking less
/// than the one before: past a failure (no clone here, an attribute the
/// file system refuses), the next is tried. `keep_all` starts from a copy
/// that must share blocks and keep everything (a virtual environment); the
/// last keeps links and modes, and no times or owners.
pub fn copy_ways(keep_all: bool) -> &'static [&'static str] {
    imp::copy_ways(keep_all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_links_and_ids() {
        let dir = std::env::temp_dir().join(format!("gerdr-fs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        create_private_dir(&dir.join("a/b")).unwrap();
        let file = dir.join("a/f");
        private(OpenOptions::new().write(true).create(true))
            .open(&file)
            .unwrap();
        assert!(!is_executable(&file.metadata().unwrap()));
        make_executable(&file).unwrap();
        let meta = file.metadata().unwrap();
        assert!(is_executable(&meta) && owner_can_run(&meta));
        make_private(&file).unwrap();
        assert!(!is_executable(&file.metadata().unwrap()));
        link(&file, &dir.join("l")).unwrap();
        let through = std::fs::metadata(dir.join("l")).unwrap();
        assert_eq!(FileId::of(&through), FileId::of(&meta));
        assert_eq!(links(&meta), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
