//! `Gerdr`'s side of the feature tab: pointer, menus, scrolling, its view and sidebar rows.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct FeaturesPopup;
