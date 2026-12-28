//! The quit dialog over everything; also asked when switching projects.

#[cfg(feature = "desktop")]
mod desktop;

use super::Rect;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The gap between rows, and the room between the last and the buttons.
const ROW_GAP: i32 = 4;
const ROWS_END: i32 = 16;
/// How far a row's checkbox sits in from the row's left edge.
const ROW_INSET: i32 = 6;
/// The gap between a row's label and its detail.
const DETAIL_GAP: i32 = 12;

/// What the quit dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuitView {
    /// Why the project couldn't be stopped, said in place of the line under
    /// the title.
    pub failed: Option<String>,
    /// The project's name.
    pub project: String,
    /// The checkboxes: what to stop, then "Don't ask again" when quitting.
    pub rows: Vec<QuitRow>,
    /// The row under the keyboard's cursor.
    pub cursor: usize,
    /// The selected button: 0 Cancel, 1 Quit; 0 Cancel, 1 Switch, 2 Open
    /// in new gerdr (`new_gerdr`) when switching.
    pub selected: usize,
    pub hover: Option<QuitHit>,
    /// The project to switch to, when switching.
    pub switch_to: Option<String>,
    /// A new gerdr can do the switch instead: its button shows.
    pub new_gerdr: bool,
}

/// A checkbox of the quit dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuitRow {
    pub label: String,
    /// Said after the label, dimmed.
    pub detail: String,
    pub checked: bool,
}

/// What the pointer is over in the quit dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitHit {
    /// Index as in `QuitView::rows`.
    Row(usize),
    /// Index as in `QuitView::selected`.
    Button(usize),
}

/// Where the parts of the quit dialog go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuitLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// One per row.
    pub rows: Vec<Rect>,
    /// Cancel, Quit; Cancel, Switch, Open in new gerdr when switching.
    pub buttons: Vec<Rect>,
}

impl QuitView {
    /// Whether going on stops something: a row other than "Don't ask
    /// again" is checked. Then its button is painted as destructive.
    pub fn stops_any(&self) -> bool {
        let stops = if self.switch_to.is_some() {
            &self.rows[..]
        } else {
            &self.rows[..self.rows.len().saturating_sub(1)]
        };
        stops.iter().any(|row| row.checked)
    }
}

/// The keys the quit dialog takes besides its buttons, said by them.
pub fn quit_keys(view: &QuitView) -> &'static [(&'static str, &'static str)] {
    match (&view.switch_to, view.new_gerdr) {
        (None, _) => &[("Q", "quit"), ("Space", "check")],
        (Some(_), true) => &[("S", "switch"), ("N", "new gerdr")],
        (Some(_), false) => &[("S", "switch"), ("Space", "check")],
    }
}

/// The buttons' labels: Cancel, Quit; Cancel, Switch, and Open in new gerdr
/// if one can, when switching projects.
fn buttons(view: &QuitView) -> &'static [&'static str] {
    match (&view.switch_to, view.new_gerdr) {
        (None, _) => &["Cancel", "Quit"],
        (Some(_), true) => &["Cancel", "Switch", "Open in new gerdr"],
        (Some(_), false) => &["Cancel", "Switch"],
    }
}
