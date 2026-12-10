//! The dialog asking for a finding's text (see `crate::features::stages::finding_dialog`):
//! why it is dismissed, its fix and the user's comment, or a comment of the
//! user's own. Its fields hold lines, wrapped to the field.

#[cfg(feature = "desktop")]
mod desktop;

use super::{DIALOG_WIDTH, PADDING, QUIT_PADDING, Rect, font_size, line};
use crate::geometry::{Logical, Point, Size};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How high a line of a field is.
fn row_px() -> i32 {
    line(font_size(), 7)
}
/// The room above and below a field's lines.
const FIELD_PAD: i32 = 6;
/// The Cancel button's index, then the action's.
pub const FINDING_DIALOG_ACTION: usize = 1;
/// The room for the caret at a line's end.
const CARET_ROOM: i32 = 4;

/// A field of the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingFieldView {
    pub label: &'static str,
    pub line: Line,
    pub placeholder: &'static str,
    /// How many lines it shows; the caret's is always among them.
    pub rows: i32,
}

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingDialogView {
    pub title: String,
    /// What it is about: the finding's title; for a squash's message, what
    /// else it does, a line each (the Ship sheet's steps).
    pub about: String,
    pub fields: Vec<FindingFieldView>,
    /// The field with the keyboard.
    pub focus: usize,
    /// What its main button says.
    pub action: &'static str,
    /// What the button left of it says: "Cancel", which keeps what was
    /// typed as a draft, or on a comment being written "Discard", which
    /// throws it away as an inline comment's does.
    pub cancel: &'static str,
    /// What is wrong with the form, as a sentence.
    pub error: Option<String>,
    pub hover: Option<FindingDialogHit>,
    /// The keys besides the buttons, said left of them.
    pub keys: Vec<(&'static str, &'static str)>,
    /// The checkbox taking a screenshot with a comment, and whether it is
    /// ticked; none where it isn't offered.
    pub shot: Option<bool>,
}

/// What the screenshot checkbox says.
pub const FINDING_DIALOG_SHOT: &str = "Add a screenshot of the page";
/// The key ticking it, said after its label: the footer has no room left.
pub const FINDING_DIALOG_SHOT_KEY: &str = "Alt+C";

/// What the pointer is over in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindingDialogHit {
    Field(usize),
    /// 0 Cancel, 1 the action.
    Button(usize),
    /// The screenshot checkbox.
    Shot,
}

/// Where the dialog's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingDialogLayout {
    pub panel: Rect,
    pub title: Rect,
    pub about: Rect,
    pub labels: Vec<Rect>,
    pub fields: Vec<Rect>,
    pub error: Option<Rect>,
    /// The screenshot checkbox's row.
    pub shot: Option<Rect>,
    pub buttons: [Rect; 2],
}

impl FindingDialogLayout {
    /// What `pos` is over.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<FindingDialogHit> {
        let on = |r: &Rect| r.to_f64().contains(pos);
        if let Some(button) = self.buttons.iter().position(on) {
            return Some(FindingDialogHit::Button(button));
        }
        if self.shot.as_ref().is_some_and(on) {
            return Some(FindingDialogHit::Shot);
        }
        // A click on a label goes to its field, as on a form.
        let row = |i: usize| on(&self.labels[i].merge(self.fields[i]));
        (0..self.fields.len())
            .find(|i| row(*i))
            .map(FindingDialogHit::Field)
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        self.buttons.iter().chain(&self.shot).copied().collect()
    }
}

/// How wide the text of a field of an output `size` wide may run.
fn text_width(size: Size<i32, Logical>) -> f32 {
    (DIALOG_WIDTH.min(size.w) - 2 * QUIT_PADDING - 2 * PADDING as i32 - CARET_ROOM).max(1) as f32
}

/// How wide the text of field `rect` may run: as `text_width` of the
/// output it was laid out on.
fn field_text_width(rect: Rect) -> f32 {
    (rect.size.w - 2 * PADDING as i32 - CARET_ROOM).max(1) as f32
}

/// How far `pos` is past field `i`'s shown rows, in logical pixels: above
/// them negative, below positive, none within. Laid out as `layout`.
pub fn finding_field_edge(
    view: &FindingDialogView,
    i: usize,
    layout: &FindingDialogLayout,
    pos: Point<f64, Logical>,
) -> f64 {
    let (Some(field), Some(rect)) = (view.fields.get(i), layout.fields.get(i)) else {
        return 0.0;
    };
    let top = (rect.loc.y + FIELD_PAD) as f64;
    let bottom = top + (field.rows.max(1) * row_px()) as f64;
    match pos.y {
        y if y < top => y - top,
        y if y >= bottom => y - bottom + 1.0,
        _ => 0.0,
    }
}
