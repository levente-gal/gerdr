//! What a gerdr with a window adds to `ui`.

use super::*;

/// The UI model: what gerdr shows and how it takes input, apart from the
/// shell (the compositor, windows and backend). So far the keyboard's and
/// the pointer's state (see `keys` and `pointer`), the popups and panels
/// over the apps, what the pointer is over in the chrome, and the toasts.
#[derive(Default)]
pub struct Ui {
    pub keys: crate::state::KeyState,
    pub mouse: crate::state::Mouse,
    pub overlays: crate::state::Overlays,
    pub hover: crate::state::Hover,
    /// The notes shown over the apps, oldest first (see `toast`).
    pub toasts: std::collections::VecDeque<toast::Toast>,
}
