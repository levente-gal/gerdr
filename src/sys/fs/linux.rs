//! Files on Linux: extended attributes, and `cp`'s clones.

pub(crate) use super::unix::*;

use std::path::Path;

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

pub(crate) fn copy_attrs(from: &Path, to: &std::fs::File) {
    use std::{ffi::CString, os::fd::AsRawFd as _, os::unix::ffi::OsStrExt as _};
    let warn = |what: &str| {
        let err = std::io::Error::last_os_error();
        // Unsupported, or refused by policy (an SELinux label not ours to
        // set): the new file keeps the label it was given, nothing to say.
        if !matches!(
            err.raw_os_error(),
            Some(libc::ENOTSUP | libc::EPERM | libc::EACCES)
        ) {
            tracing::warn!("copying {what} of {}: {err}", from.display());
        }
    };
    let Ok(path) = CString::new(from.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: a NUL-ended path and buffers of the lengths given, here and below.
    let len = unsafe { libc::llistxattr(path.as_ptr(), std::ptr::null_mut(), 0) };
    let mut names = vec![0u8; len.max(0) as usize];
    let len = unsafe { libc::llistxattr(path.as_ptr(), names.as_mut_ptr().cast(), names.len()) };
    if len < 0 {
        return warn("the extended attributes");
    }
    for name in names[..len as usize]
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
    {
        let name = CString::new(name).unwrap_or_default();
        let at = |buf: &mut [u8]| unsafe {
            libc::lgetxattr(
                path.as_ptr(),
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        let mut value = vec![0u8; at(&mut []).max(0) as usize];
        let size = at(&mut value);
        let fd = to.as_raw_fd();
        if size < 0
            || unsafe {
                libc::fsetxattr(fd, name.as_ptr(), value.as_ptr().cast(), size as usize, 0)
            } < 0
        {
            warn(&name.to_string_lossy());
        }
    }
}
