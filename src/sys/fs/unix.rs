//! Files on Linux and macOS alike: modes, symlinks, inodes, owners.

use std::fs::{DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(crate) fn id(file: &File) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

pub(crate) fn link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub(crate) fn is_executable(meta: &Metadata) -> bool {
    meta.permissions().mode() & 0o111 != 0
}

pub(crate) fn owner_can_run(meta: &Metadata) -> bool {
    meta.permissions().mode() & 0o100 != 0
}

pub(crate) fn make_executable(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(0o755))
}

pub(crate) fn write_program(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "umask 022 && cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let fed = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(bytes));
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(io::Error::other(format!("sh: {}", why.trim())));
    }
    fed
}

pub(crate) fn make_private(path: &Path) -> io::Result<()> {
    let mode = if path.is_dir() { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, Permissions::from_mode(mode))
}

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub(crate) fn open_log(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

pub(crate) fn remove_link(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

pub(crate) fn plain(path: std::path::PathBuf) -> std::path::PathBuf {
    path
}

pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

pub(crate) fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

pub(crate) fn path_from_bytes(bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

pub(crate) fn links(meta: &Metadata) -> u64 {
    meta.nlink()
}

pub(crate) fn keep_owner(file: &File, like: &Metadata) -> io::Result<()> {
    match std::os::unix::fs::fchown(file, Some(like.uid()), Some(like.gid())) {
        Err(err) if err.raw_os_error() == Some(libc::EPERM) => Ok(()),
        other => other,
    }
}
