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

pub(crate) fn runtime() -> Option<PathBuf> {
    absolute(RUNTIME_VAR)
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
