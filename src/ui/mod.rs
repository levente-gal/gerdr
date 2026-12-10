//! gerdr's own widgets and their motion: dialogs, menus, toasts, tooltips,
//! text fields, scrolled lists, key tables, the tasks panel.

pub(crate) mod anim;
pub(crate) mod confirm;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub(crate) mod help;
pub(crate) mod key_table;
#[cfg(feature = "desktop")]
pub(crate) mod keys;
pub(crate) mod menu;
#[cfg(feature = "desktop")]
pub(crate) mod pointer;
pub(crate) mod rename;
pub(crate) mod scroll;
#[cfg(feature = "desktop")]
pub(crate) mod scrollbars;
#[cfg(feature = "desktop")]
pub(crate) mod scrolling;
pub(crate) mod tasks;
pub(crate) mod text_field;
pub(crate) mod toast;
#[cfg(feature = "desktop")]
pub(crate) mod tooltip;
#[cfg(feature = "desktop")]
pub use desktop::Ui;
