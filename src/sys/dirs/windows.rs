//! The user's folders on Windows: the XDG variables when set, as gerdr and
//! the agents it runs read them; else the user's AppData folders.

use std::path::PathBuf;

pub(crate) const CONFIG_VAR: &str = "XDG_CONFIG_HOME";
pub(crate) const DATA_VAR: &str = "XDG_DATA_HOME";
pub(crate) const RUNTIME_VAR: &str = "XDG_RUNTIME_DIR";
pub(crate) const STATE_VAR: &str = "XDG_STATE_HOME";

pub(crate) fn home() -> Option<PathBuf> {
    absolute("USERPROFILE")
}

/// `$var` when set and absolute.
fn absolute(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
}

/// `$var` when set and absolute, else `$fallback` (an AppData folder), else
/// a relative path as on Linux without a home.
fn base(var: &str, fallback: &str) -> PathBuf {
    absolute(var).or_else(|| absolute(fallback)).unwrap_or_default()
}

pub(crate) fn config() -> PathBuf {
    base(CONFIG_VAR, "APPDATA")
}

pub(crate) fn data() -> PathBuf {
    base(DATA_VAR, "APPDATA")
}

pub(crate) fn state() -> PathBuf {
    base(STATE_VAR, "LOCALAPPDATA")
}

pub(crate) fn cache() -> PathBuf {
    base("XDG_CACHE_HOME", "LOCALAPPDATA")
}

/// Windows has no runtime folder; the user's local app data stands in, as
/// only its owner may write there.
/// shortcut: it isn't emptied at logout, so a socket file can outlive its
/// gerdr; fine while binding over a dead one works.
pub(crate) fn runtime() -> Option<PathBuf> {
    absolute(RUNTIME_VAR).or_else(|| absolute("LOCALAPPDATA"))
}

pub(crate) fn config_dirs() -> Vec<PathBuf> {
    vec![config()]
}

pub(crate) fn data_dirs() -> Vec<PathBuf> {
    vec![data()]
}

pub(crate) fn desktop_names() -> Vec<String> {
    Vec::new()
}

pub(crate) fn x_display_dir() -> PathBuf {
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_runtime_folder_without_xdg() {
        // Windows sets LOCALAPPDATA for every user.
        assert!(super::runtime().is_some_and(|dir| dir.is_absolute()));
    }
}
