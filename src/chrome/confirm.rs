//! The confirm dialog over everything: whether to do something that can't
//! be undone (see `crate::ui::confirm`). Also where every modal dialog's
//! buttons go (`dialog_buttons`, painted by `Painter::button`), and the
//! keys a dialog takes besides them, said at the left of its buttons
//! (`Painter::dialog_keys`).

#[cfg(feature = "desktop")]
mod desktop;

use super::{DIALOG_WIDTH, QUIT_PADDING, Rect, font_size};
use crate::geometry::{Logical, Size};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// What the confirm dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmView {
    pub title: String,
    /// What it does: a line, or several split by `\n` (the Ship sheet's
    /// steps).
    pub body: String,
    /// The label of the button doing it.
    pub go: &'static str,
    /// The label of a button doing the other way of it, between Cancel and
    /// `go`, plain (the fix round's "Keep this agent").
    pub other: Option<&'static str>,
    /// The selected button, in `labels`: 0 Cancel, the last the one doing it.
    pub selected: usize,
    /// The button under the pointer.
    pub hover: Option<usize>,
    /// Doing it loses something: its button is in the error colour, else
    /// the primary one. Red is kept for what can't be had back.
    pub loses: bool,
}

impl ConfirmView {
    /// Its buttons' labels, left to right: Cancel, `other`, `go`.
    pub fn labels(&self) -> Vec<&'static str> {
        std::iter::once("Cancel")
            .chain(self.other)
            .chain([self.go])
            .collect()
    }
}

/// Where the parts of the confirm dialog go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// Cancel, then the other way if there is one, then the one doing it.
    pub buttons: Vec<Rect>,
}

/// Where the confirm dialog's parts go, centred on an output of `size`,
/// its button doing it sized for a label as short as Cancel; the dialog
/// itself is laid out by `confirm_lines_layout`, for its label.
#[cfg(all(test, feature = "desktop"))]
pub fn confirm_layout(size: Size<i32, Logical>) -> ConfirmLayout {
    confirm_dialog_layout(size, "")
}

/// Where the confirm dialog's parts go, centred on an output of `size`,
/// its button doing it labelled `go`, its body one line.
#[cfg(all(test, feature = "desktop"))]
pub fn confirm_dialog_layout(size: Size<i32, Logical>, go: &str) -> ConfirmLayout {
    confirm_lines_layout(size, &["Cancel", go], 1)
}
