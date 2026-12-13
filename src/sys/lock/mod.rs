//! Advisory locks on files, held while the file is open: by this process,
//! or (shared) alongside others. Another process tells a lock is held by
//! failing to take it.
//!
//! The OS seam for locks (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::{fs::File, io, path::Path};

#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// Take `file`'s lock for this process alone, without waiting. Held until
/// `file` is closed. A lock held elsewhere fails with `WouldBlock`.
pub fn exclusive_now(file: &File) -> io::Result<()> {
    imp::exclusive_now(file)
}

/// Take `file`'s lock alongside others that take it shared, without
/// waiting. Held until `file` is closed. A lock held for one process alone
/// fails with `WouldBlock`.
pub fn shared_now(file: &File) -> io::Result<()> {
    imp::shared_now(file)
}

/// Whether a process holds the lock of the file at `path`, one way or the
/// other. No file, or one that can't be opened, holds none.
pub fn is_held(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    // Closing the file lets go of the lock just taken.
    exclusive_now(&file).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_held_is_seen_and_kept_until_closed() {
        let dir = std::env::temp_dir().join(format!("gerdr-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.lock");
        let file = File::create(&path).unwrap();
        assert!(!is_held(&path));
        shared_now(&file).unwrap();
        assert!(is_held(&path));
        let other = File::open(&path).unwrap();
        shared_now(&other).unwrap();
        assert_eq!(
            exclusive_now(&File::open(&path).unwrap())
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        drop((file, other));
        assert!(!is_held(&path));
        let _ = std::fs::remove_dir_all(dir);
    }
}
