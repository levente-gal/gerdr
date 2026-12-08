//! The shell on Linux and macOS alike: `sh`.

use std::path::PathBuf;

pub(crate) const NAME: &str = "sh";

pub(crate) fn login() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .map_or_else(|| PathBuf::from("/bin/sh"), PathBuf::from)
}
