//! The keyring on Windows: Credential Manager has no lock to wait for, so
//! apps never wait for it.

use super::State;

/// The keyring as last read: there is none to wait for.
pub fn state() -> State {
    State::Absent
}

/// Ask the user to unlock the keyring: nothing to unlock.
pub fn ask() {}
