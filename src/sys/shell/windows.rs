//! The shell on Windows: Git for Windows' `sh`, which must be on `PATH`, as
//! gerdr's scripts are written for `sh`.

use std::path::PathBuf;

pub(crate) const NAME: &str = "sh";

pub(crate) fn login() -> PathBuf {
    // Git Bash sets SHELL; elsewhere the user's shell is `sh` too.
    std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .map_or_else(|| PathBuf::from(NAME), PathBuf::from)
}
