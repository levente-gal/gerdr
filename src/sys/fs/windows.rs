//! Files on Windows: no modes or owners to keep, so those calls do nothing;
//! symlinks as Windows makes them; `cp` from Git for Windows.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

/// shortcut: the creation time stands in for the inode (std's file index is
/// unstable), so a file saved over by rename within seconds may read as the
/// same file; use the volume serial and file index once std has them.
/// The volume's serial number and the file's index on it, which stay
/// with the file while it lives, unlike its creation time.
pub(crate) fn id(file: &File) -> io::Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    // SAFETY: the handle is `file`'s, open while it is borrowed, and the
    // call writes only to `info`, of the type it takes.
    let info = unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        info
    };
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

/// A symlink, which Windows makes only in Developer Mode or as admin.
pub(crate) fn link(target: &Path, link: &Path) -> io::Result<()> {
    let dir = link
        .parent()
        .map_or(target.to_owned(), |at| at.join(target));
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

/// shortcut: written at its end when opened, not at each write, so two
/// processes opening it apart can write over each other; take a lock
/// should two ever share one log.
pub(crate) fn open_log(path: &Path) -> io::Result<File> {
    use std::io::Seek;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    file.seek(io::SeekFrom::End(0))?;
    Ok(file)
}

pub(crate) fn remove_link(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    match std::fs::symlink_metadata(path)?
        .file_type()
        .is_symlink_dir()
    {
        true => std::fs::remove_dir(path),
        false => std::fs::remove_file(path),
    }
}

/// `path` without its `\\?\` mark when the path it marks is a plain one
/// already: a drive or a share, short enough, no name Windows reserves.
pub(crate) fn plain(path: std::path::PathBuf) -> std::path::PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let plain = match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.starts_with(r"UNC\") => format!(r"\\{}", &rest[4..]),
        Some(rest) if rest.as_bytes().get(1..3) == Some(b":\\") => rest.to_owned(),
        _ => return path,
    };
    let reserved = |part: &str| {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
            || part.ends_with(['.', ' '])
    };
    // Past 260 characters only the marked form reaches it.
    if plain.len() >= 260 || plain.split('\\').skip(1).any(reserved) {
        return path;
    }
    plain.into()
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

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_marked_path_is_plain_where_it_can_be() {
        let p = |s: &str| plain(s.into()).to_string_lossy().into_owned();
        assert_eq!(p(r"\\?\C:\Users\a\x"), r"C:\Users\a\x");
        assert_eq!(p(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(p(r"C:\plain"), r"C:\plain");
        assert_eq!(p(r"\\?\C:\a\con.txt"), r"\\?\C:\a\con.txt");
        assert_eq!(p(r"\\?\C:\a\dot."), r"\\?\C:\a\dot.");
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(p(&long), long);
    }
}
