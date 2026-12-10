//! The ignored files offered to a fresh clone from another checkout of its repository.

use std::path::{Path, PathBuf};

use super::CopyFile;

/// Stub: the add agent's.
pub fn offer(_: &Path, _: &[PathBuf]) -> Vec<CopyFile> {
    Vec::new()
}

/// Stub: the add agent's.
pub fn copy(_: &[CopyFile]) -> Result<(), String> {
    Ok(())
}
