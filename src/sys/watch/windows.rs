//! Folder watches on Windows: none yet. `watch_dir` gives none, so callers
//! fall back as they do when the kernel gives no watch; and there is no
//! limit on watches to tell.

use super::Usage;
use std::path::Path;

#[derive(Debug)]
pub(crate) struct Watch;

pub(crate) const LIMIT_FILE: &str = "";

pub(crate) const SYSCTL_FILE: &str = "";

pub(crate) fn raise_line(_limit: usize) -> String {
    String::new()
}

pub(crate) fn usage() -> Option<Usage> {
    None
}

pub(crate) fn watch_dir(_dir: &Path) -> Option<Watch> {
    None
}

pub(crate) fn drain(_watch: &Watch) -> bool {
    false
}
