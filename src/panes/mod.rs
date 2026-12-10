//! What runs in the panes: herdr's terminals and their layout, launched
//! apps, X11 apps, web pages, and the scrollback viewer.

pub(crate) mod app_icons;
#[cfg(feature = "desktop")]
pub(crate) mod control;
pub(crate) mod desktop;
#[cfg(feature = "desktop")]
pub(crate) mod drag;
pub(crate) mod herdr;
pub(crate) mod keep;
pub(crate) mod launch;
pub(crate) mod layout;
#[cfg(feature = "desktop")]
pub(crate) mod moves;
pub(crate) mod prepare;
pub(crate) mod profile_import;
pub(crate) mod scrollback;
pub(crate) mod web_control;
#[cfg(feature = "desktop")]
pub(crate) mod web_pages;
#[cfg(feature = "desktop")]
pub(crate) mod x11;
