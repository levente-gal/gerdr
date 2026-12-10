//! What the desktop pushes to the phones (`push_phone`), held until the
//! user is away, and the runtime folder gerdr's sockets are in (`dir`).
//! A web client reaches the flow daemon only (ADR 0018): nothing here
//! listens for it.

#[cfg(feature = "desktop")]
mod desktop;

use std::{path::PathBuf, time::Instant};

use crate::phone::web_push::Note;

/// A reminder goes to the phones only if nothing with its tag went for
/// this long.
const REMIND_PHONE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// How often held notes look whether the user has gone (see `push_phone`).
const HOLD_LOOK: std::time::Duration = std::time::Duration::from_secs(5);

/// The folder of the sockets: `$XDG_RUNTIME_DIR/gerdr`.
pub fn dir() -> Option<PathBuf> {
    Some(crate::panes::herdr::runtime_dir()?.join("gerdr"))
}
