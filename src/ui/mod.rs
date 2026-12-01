//! gerdr's own widgets and their motion: dialogs, menus, toasts, tooltips,
//! text fields, scrolled lists, key tables, the tasks panel.

pub(crate) mod anim;
pub(crate) mod confirm;
pub(crate) mod help;
pub(crate) mod key_table;
pub(crate) mod keys;
pub(crate) mod menu;
pub(crate) mod pointer;
pub(crate) mod rename;
pub(crate) mod scroll;
pub(crate) mod scrollbars;
pub(crate) mod scrolling;
pub(crate) mod tasks;
pub(crate) mod text_field;
pub(crate) mod toast;
pub(crate) mod tooltip;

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
