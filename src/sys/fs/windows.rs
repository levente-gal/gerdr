//! Files on Windows: no modes or owners to keep, so those calls do nothing;
//! symlinks as Windows makes them; `cp` from Git for Windows.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

/// shortcut: the creation time stands in for the inode (std's file index is
/// unstable), so a file saved over by rename within seconds may read as the
/// same file; use the volume serial and file index once std has them.
pub(crate) fn id(meta: &Metadata) -> (u64, u64) {
    (0, meta.creation_time())
}

/// A symlink, which Windows makes only in Developer Mode or as admin.
pub(crate) fn link(target: &Path, link: &Path) -> io::Result<()> {
    let dir = link.parent().map_or(target.to_owned(), |at| at.join(target));
    if dir.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Windows has no mode bit for running: any file can be run through `sh`.
pub(crate) fn is_executable(_meta: &Metadata) -> bool {
    true
}

pub(crate) fn owner_can_run(_meta: &Metadata) -> bool {
    true
}

pub(crate) fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The user's own folders are private to them already.
pub(crate) fn make_private(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    // Access denied while another rename holds `to` open: it lets go soon.
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && tries < 200 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            done => return done,
        }
    }
}

pub(crate) fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

pub(crate) fn path_from_bytes(bytes: &[u8]) -> std::path::PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// shortcut: hard links aren't counted (std's count is unstable), so a
/// linked file reads as not linked; count them once std can.
pub(crate) fn links(_meta: &Metadata) -> u64 {
    1
}

pub(crate) fn keep_owner(_file: &File, _like: &Metadata) -> io::Result<()> {
    Ok(())
}

pub(crate) fn copy_attrs(_from: &Path, _to: &File) {}

/// Git for Windows' `cp` is GNU's: it takes the same flags as on Linux.
pub(crate) const CLONE_COPY: [&str; 2] = ["-a", "--reflink=auto"];

pub(crate) fn copy_ways(keep_all: bool) -> &'static [&'static str] {
    if keep_all {
        &[
            "-a --reflink=always",
            "-a --reflink=auto",
            "-dR --reflink=auto",
        ]
    } else {
        &["-a --reflink=auto", "-dR --reflink=auto"]
    }
}
