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
    /// The file `file` is.
    pub fn of(file: &File) -> io::Result<Self> {
        let (device, inode) = imp::id(file)?;
        Ok(Self { device, inode })
    }

    /// Its number on its file system, which another file there may get
    /// once it is gone.
    pub fn inode(&self) -> u64 {
        self.inode
    }
}

/// Write `bytes` to `path` as a program, executable, whole or not at all:
/// to a file beside it, then renamed over it. On Unix a child `sh` writes
/// it, so no thread of gerdr holds it open for writing: a fork elsewhere
/// copying that descriptor would make running it fail with "Text file busy".
pub fn write_program(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}-{n}.tmp", std::process::id()));
    let written = imp::write_program(&tmp, bytes).and_then(|()| replace(&tmp, path));
    if written.is_err() {
        // What is left of it is of no use; the error said is the write's.
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `write_program` for a test's script, its folders made.
#[cfg(test)]
pub fn test_script(path: impl AsRef<Path>, text: impl AsRef<str>) {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("script folder made");
    }
    write_program(path, text.as_ref().as_bytes()).expect("script written");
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

/// `path` with no `.`, `..` or symbolic link on the way, absolute. On
/// Windows in the plain `C:\x` form where that holds the same path, not
/// `\\?\C:\x`, which git and many programs can't take.
pub fn canonical(path: impl AsRef<Path>) -> io::Result<std::path::PathBuf> {
    #[allow(clippy::disallowed_methods, reason = "the one call")]
    let path = std::fs::canonicalize(path)?;
    Ok(imp::plain(path))
}

/// Open log `path` to add to its end, made if missing, for child processes
/// to write to as well. Git Bash's programs can't write to a Windows file
/// opened only to append, so there it is opened to write at its end.
pub fn open_log(path: &Path) -> io::Result<File> {
    imp::open_log(path)
}

/// Remove symbolic link `path`, not what it leads to. On Windows a link
/// to a folder is a folder of its own kind, which only `remove_dir` takes.
pub fn remove_link(path: &Path) -> io::Result<()> {
    imp::remove_link(path)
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
        // Windows has no executable bit: every file counts as one.
        #[cfg(unix)]
        assert!(!is_executable(&file.metadata().unwrap()));
        make_executable(&file).unwrap();
        let meta = file.metadata().unwrap();
        assert!(is_executable(&meta) && owner_can_run(&meta));
        make_private(&file).unwrap();
        #[cfg(unix)]
        assert!(!is_executable(&file.metadata().unwrap()));
        link(&file, &dir.join("l")).unwrap();
        let id = |path: &Path| FileId::of(&File::open(path).unwrap()).unwrap();
        let before = id(&file);
        assert_eq!(id(&dir.join("l")), before);
        // A file put in place of another is another file.
        std::fs::rename(&file, dir.join("a/old")).unwrap();
        std::fs::write(&file, "").unwrap();
        assert_ne!(id(&file), before);
        // A log is added to at its end.
        std::fs::write(dir.join("log"), "a").unwrap();
        std::io::Write::write_all(&mut open_log(&dir.join("log")).unwrap(), b"b").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("log")).unwrap(), "ab");
        // A link to a folder goes, and the folder stays.
        link(&dir.join("a/b"), &dir.join("lb")).unwrap();
        remove_link(&dir.join("lb")).unwrap();
        assert!(dir.join("lb").symlink_metadata().is_err() && dir.join("a/b").is_dir());
        assert_eq!(links(&meta), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
