//! The user's folders on Linux: the XDG base folders.

use std::{collections::HashSet, path::PathBuf};

pub(crate) const CONFIG_VAR: &str = "XDG_CONFIG_HOME";
pub(crate) const DATA_VAR: &str = "XDG_DATA_HOME";
pub(crate) const RUNTIME_VAR: &str = "XDG_RUNTIME_DIR";
pub(crate) const STATE_VAR: &str = "XDG_STATE_HOME";

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// `$var` when set and absolute, else `default` under the home folder.
fn base(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home().unwrap_or_default().join(default))
}

pub(crate) fn config() -> PathBuf {
    base(CONFIG_VAR, ".config")
}

pub(crate) fn data() -> PathBuf {
    base(DATA_VAR, ".local/share")
}

pub(crate) fn state() -> PathBuf {
    base(STATE_VAR, ".local/state")
}

pub(crate) fn cache() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}

pub(crate) fn runtime() -> Option<PathBuf> {
    std::env::var_os(RUNTIME_VAR)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
}

pub(crate) fn config_dirs() -> Vec<PathBuf> {
    xdg_dirs(CONFIG_VAR, ".config", "XDG_CONFIG_DIRS", "/etc/xdg")
}

pub(crate) fn data_dirs() -> Vec<PathBuf> {
    xdg_dirs(
        DATA_VAR,
        ".local/share",
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    )
}

/// The folders of an XDG base directory kind, the one to look in first
/// first: the user's (`home_var`, else `home_suffix` under the home folder),
/// then the system's (`dirs_var`, colon-separated, else `default_dirs`);
/// absolute ones only, each once.
fn xdg_dirs(home_var: &str, home_suffix: &str, dirs_var: &str, default_dirs: &str) -> Vec<PathBuf> {
    let absolute = |dir: &PathBuf| dir.is_absolute();
    let user = std::env::var_os(home_var)
        .map(PathBuf::from)
        .filter(absolute);
    let user = user.or_else(|| Some(home()?.join(home_suffix)));
    let dirs = std::env::var(dirs_var).ok().filter(|dirs| !dirs.is_empty());
    let dirs = dirs.unwrap_or_else(|| default_dirs.to_owned());
    let mut all: Vec<PathBuf> = user
        .into_iter()
        .chain(dirs.split(':').map(PathBuf::from).filter(absolute))
        .collect();
    let mut seen = HashSet::new();
    all.retain(|dir| seen.insert(dir.clone()));
    all
}

pub(crate) fn desktop_names() -> Vec<String> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktops
        .split(':')
        .filter(|d| !d.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub(crate) fn x_display_dir() -> PathBuf {
    PathBuf::from("/tmp")
}
