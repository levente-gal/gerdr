//! The user's folders: home, config, data, state, cache, the runtime folder
//! for sockets, and the system's folders to look in after the user's.
//!
//! The OS seam for folders (ADR 0017). On Linux these are the XDG base
//! folders: a variable that is set and absolute, else its default under
//! the home folder. A relative one is ignored, as the XDG spec says.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::path::PathBuf;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    imp::home()
}

/// The user's config folder (`~/.config`): apps keep their settings in a
/// folder of their own under it. The home folder's default without a home
/// is a relative path, as callers had it.
pub fn config() -> PathBuf {
    imp::config()
}

/// The user's data folder (`~/.local/share`).
pub fn data() -> PathBuf {
    imp::data()
}

/// The user's state folder, for logs (`~/.local/state`).
pub fn state() -> PathBuf {
    imp::state()
}

/// The user's cache folder (`~/.cache`).
pub fn cache() -> PathBuf {
    imp::cache()
}

/// The user's own private folder for sockets and locks, gone at logout;
/// none without one (a world-writable temp folder is no place for a socket
/// or link another user could plant first).
pub fn runtime() -> Option<PathBuf> {
    imp::runtime()
}

/// `runtime`, else the temp folder: for sockets that may live there.
pub fn runtime_or_temp() -> PathBuf {
    runtime().unwrap_or_else(std::env::temp_dir)
}

/// The config folders, the user's first, then the system's; each once.
pub fn config_dirs() -> Vec<PathBuf> {
    imp::config_dirs()
}

/// The data folders, the user's first, then the system's; each once.
pub fn data_dirs() -> Vec<PathBuf> {
    imp::data_dirs()
}

/// The desktops the session says it runs, lower case, for a desktop file's
/// `OnlyShowIn` and `NotShowIn`.
pub fn desktop_names() -> Vec<String> {
    imp::desktop_names()
}

/// The folder X servers keep their sockets and lock files in.
pub fn x_display_dir() -> PathBuf {
    imp::x_display_dir()
}

/// The names of the variables that move the user's folders, for a program
/// gerdr starts that must find them where another would (herdr's server
/// is told `config` by `CONFIG_VAR`).
pub const CONFIG_VAR: &str = imp::CONFIG_VAR;
pub const DATA_VAR: &str = imp::DATA_VAR;
pub const RUNTIME_VAR: &str = imp::RUNTIME_VAR;
pub const STATE_VAR: &str = imp::STATE_VAR;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_absolute_with_a_home() {
        if home().is_none() {
            return;
        }
        for dir in [config(), data(), state(), cache()] {
            assert!(dir.is_absolute(), "{}", dir.display());
        }
        assert!(config_dirs().first() == Some(&config()));
        assert!(data_dirs().first() == Some(&data()));
    }
}
