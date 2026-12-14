//! gerdr's own UI: the workspace sidebar on the left (each workspace with
//! what its tabs show put together, and a card per coding agent herdr sees
//! in it), the tab strip above the apps
//! (each tab with what runs in it, as herdr reports;
//! the light/dark switch at its right end), a bar over each terminal pane
//! (what runs in it, and buttons to restart and stop it), a placeholder
//! over each pane whose window is still to come, and the key help
//! panel shown while the prefix is armed, the switcher, the project menu
//! under the sidebar header, the context menus, the tooltip and the
//! toasts over the apps; the welcome screen covering it all, and the quit
//! dialog over that. All are drawn on the CPU into memory buffers at
//! physical resolution (crisp at fractional scales) and only redrawn when
//! they change. The popups fade in and out (see `crate::ui::anim`): only a
//! part whose opacity moves is handed to the renderer anew.
//!
//! The look follows Zed's default themes, One Dark and One Light.

mod agent_chat;
mod badge;
#[cfg(feature = "desktop")]
mod canvas;
#[cfg(feature = "desktop")]
mod cards;
mod checkout;
mod confirm;
mod consts;
mod criteria_strip;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
mod doc_layout;
mod doc_page;
#[cfg(feature = "desktop")]
mod drawn;
#[cfg(feature = "desktop")]
mod drop;
mod features;
mod finding_dialog;
mod footer;
#[cfg(feature = "desktop")]
mod glyphs;
#[cfg(test)]
#[cfg(feature = "desktop")]
mod golden;
mod help;
#[cfg(feature = "desktop")]
mod hints;
#[cfg(feature = "desktop")]
mod home_setup;
mod identity;
mod inbox;
#[cfg(feature = "desktop")]
mod layers;
mod machines;
mod machines_panel;
mod menu;
mod painter;
#[cfg(feature = "desktop")]
mod pane_bar;
#[cfg(feature = "desktop")]
mod placeholder;
mod project_menu;
mod quit;
mod repos;
mod restart;
mod scrollback;
mod search;
#[cfg(feature = "desktop")]
mod shapes;
mod shot_viewer;
mod sidebar;
mod stats;
#[cfg(feature = "desktop")]
mod switcher;
mod tabs;
mod theme;
mod thumb;
mod toast;
#[cfg(feature = "desktop")]
mod tooltip;
mod welcome;
mod worktrees;
#[cfg(feature = "desktop")]
mod wrap_field;

use crate::geometry::{Logical, Rectangle};

// One surface per module; the rest of gerdr reaches all of it as
// `chrome::X`. The canvas and the shapes stay inside.
/// A chat view for tests out of `chrome`.
#[cfg(all(test, feature = "desktop"))]
pub(crate) use agent_chat::tests::view as test_chat_view;
pub use agent_chat::*;
pub use badge::*;
#[cfg(feature = "desktop")]
use canvas::*;
pub use checkout::*;
pub use confirm::*;
pub use consts::*;
pub use criteria_strip::*;
#[cfg(feature = "desktop")]
pub use desktop::*;
pub use doc_page::*;
#[cfg(feature = "desktop")]
pub use drawn::Drawn;
#[cfg(feature = "desktop")]
pub use drop::*;
pub use features::*;
pub use finding_dialog::*;
pub use footer::*;
pub use help::*;
#[cfg(feature = "desktop")]
pub use hints::*;
#[cfg(feature = "desktop")]
pub use home_setup::*;
pub use identity::*;
pub use inbox::*;
#[cfg(feature = "desktop")]
pub use layers::ChromeElement;
#[cfg(feature = "desktop")]
use layers::*;
pub use machines::*;
pub use machines_panel::*;
pub use menu::*;
pub use painter::*;
#[cfg(feature = "desktop")]
pub use pane_bar::*;
#[cfg(feature = "desktop")]
pub use placeholder::*;
pub use project_menu::*;
pub use quit::*;
pub use repos::*;
pub use restart::*;
pub use scrollback::*;
pub use search::*;
#[cfg(feature = "desktop")]
use shapes::*;
pub use shot_viewer::*;
pub use sidebar::*;
pub use stats::*;
#[cfg(feature = "desktop")]
pub use switcher::*;
pub use tabs::*;
pub use theme::*;
pub use thumb::*;
pub use toast::*;
#[cfg(feature = "desktop")]
pub use tooltip::*;
pub use welcome::*;
pub use worktrees::*;
#[cfg(feature = "desktop")]
pub use wrap_field::*;

pub(crate) type Rect = Rectangle<i32, Logical>;
