//! The key help: up while the prefix is armed, or pinned open (see
//! `chrome::help`); its glue to the popup router.

#[cfg(feature = "desktop")]
mod desktop;

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct HelpPopup;
