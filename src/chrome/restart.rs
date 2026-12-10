//! The restart dialog over everything: which of a workspace's commands
//! restarting it runs again (see `crate::projects::restart`).

#[cfg(feature = "desktop")]
mod desktop;

use super::{Rect, checkbox_row};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The keys the dialog takes besides its buttons, said by them while all
/// rows show.
const KEYS: [(&str, &str); 1] = [("Space", "check")];
/// The gap between rows, and the room between the last and the buttons.
const ROW_GAP: i32 = 4;
const ROWS_END: i32 = 16;
/// How far a row's checkbox sits in from the row's left edge.
const ROW_INSET: i32 = 6;
/// The gap between a command and its folder.
const PLACE_GAP: i32 = 12;
/// The room kept above and below the dialog on a short output.
const MARGIN: i32 = 40;

/// What the restart dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartView {
    /// What it asks.
    pub title: String,
    /// What the checked ones do.
    pub body: &'static str,
    /// The label of the button going on.
    pub action: &'static str,
    pub rows: Vec<RestartRow>,
    /// The row under the keyboard's cursor.
    pub cursor: usize,
    /// The first row shown, when not all fit.
    pub top: usize,
    /// The selected button: 0 Cancel, 1 Restart.
    pub selected: usize,
    pub hover: Option<RestartHit>,
}

/// A command of the restart dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartRow {
    pub label: String,
    /// Where it runs.
    pub place: String,
    pub exited: bool,
    pub checked: bool,
}

/// What the pointer is over in the restart dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartHit {
    /// Index as in `RestartView::rows` (not counting from `top`).
    Row(usize),
    /// Index as in `RestartView::selected`.
    Button(usize),
}

/// Where the parts of the restart dialog go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// One per row that fits: the slots the rows from `RestartView::top`
    /// are shown in.
    pub rows: Vec<Rect>,
    /// Cancel, and the button going on.
    pub buttons: [Rect; 2],
}

/// How far one row of the restart dialog is below the one before it: a
/// wheel's row.
pub fn restart_row_pitch() -> f64 {
    (checkbox_row() + ROW_GAP) as f64
}
