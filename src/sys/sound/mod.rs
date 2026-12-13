//! A sound when an agent needs you or finishes, in sight or not: the
//! system's sound theme, or files the `[notifications]` table names, played
//! by PipeWire's or PulseAudio's player off the event loop.
//!
//! The OS seam for sounds (ADR 0017).

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// Play the sound for an agent that needs the user (`blocked`) or is done.
pub use imp::play;
