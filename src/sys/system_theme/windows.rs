//! The system's look on Windows: not read yet, so it is "no preference"
//! and the look stays as it was.

/// The system's preference, read at once: none.
pub struct Reading;

/// Start reading whether the system prefers dark.
pub fn read() -> Reading {
    Reading
}

impl Reading {
    /// Whether the system prefers dark: no preference.
    pub fn wait(self) -> Option<bool> {
        None
    }
}

/// Follow the system's preference: nothing to follow.
pub fn watch(_first: Option<Reading>, _send: impl Fn(bool) + Send + 'static) {}
