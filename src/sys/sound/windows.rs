//! Sounds on Windows: none yet, so agents finish and ask in silence.

use crate::config::Sounds;

/// Play the sound for an agent that needs input (`blocked`) or finished:
/// nothing plays on this system yet.
pub fn play(_sounds: &Sounds, _blocked: bool) {}
