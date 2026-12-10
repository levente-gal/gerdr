//! The git identity dialog (see `crate::git::identity`): the name and
//! email git wants on commits, and whether every repository gets them or
//! only those that failed.

#[cfg(feature = "desktop")]
mod desktop;

use super::{FieldSpot, Rect, field_text, font_size};
use crate::geometry::{Logical, Point};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The dialog's buttons.
pub const IDENTITY_BUTTONS: [&str; 2] = ["Cancel", "Save and retry"];
/// The Save button, after Cancel: the dialog's default.
pub const IDENTITY_SAVE: usize = 1;
/// How wide the labels left of the fields are.
const LABEL_W: i32 = 80;
/// The room between the scope toggle's outline and its segments.
const TRACK_PAD: i32 = 2;
/// The room between the last row and the buttons, past the line gap.
const ROWS_END: i32 = 6;

/// What has the keyboard in the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IdentityFocus {
    #[default]
    Name,
    Email,
    /// Where they are kept: every repository, or only these.
    Scope,
}

impl IdentityFocus {
    /// The next one down (`back`: up), round.
    pub fn step(self, back: bool) -> Self {
        use IdentityFocus::*;
        match (self, back) {
            (Name, false) | (Scope, true) => Email,
            (Email, false) | (Name, true) => Scope,
            (Scope, false) | (Email, true) => Name,
        }
    }
}

/// What the git identity dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityView {
    /// What it is for: "git needs them to commit in gerdr".
    pub body: String,
    pub name: Line,
    pub email: Line,
    pub focus: IdentityFocus,
    /// Kept in the user's git config, for every repository; else in the
    /// failed ones only.
    pub global: bool,
    /// The label of the segment keeping them in those only: "Only gerdr",
    /// "Only these 3".
    pub only: String,
    /// What is wrong with the form, as a sentence.
    pub error: Option<String>,
    pub hover: Option<IdentityHit>,
    /// The keys besides the buttons, said left of them.
    pub keys: Vec<(&'static str, &'static str)>,
}

/// What the pointer is over in the git identity dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentityHit {
    Name,
    Email,
    /// A scope segment: every repository (`true`), or only those failed.
    Scope(bool),
    /// 0 Cancel, 1 Save and retry.
    Button(usize),
}

/// Where the git identity dialog's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// The labels' room, then the fields': name, email, scope.
    pub labels: [Rect; 3],
    pub name: Rect,
    pub email: Rect,
    /// The scope toggle's outline, and its segments: every repository,
    /// only those.
    pub track: Rect,
    pub scope: [Rect; 2],
    pub error: Option<Rect>,
    /// Cancel, Save and retry.
    pub buttons: [Rect; 2],
}

impl IdentityLayout {
    /// What `pos` is over.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<IdentityHit> {
        let on = |r: &Rect| r.to_f64().contains(pos);
        if let Some(button) = self.buttons.iter().position(on) {
            return Some(IdentityHit::Button(button));
        }
        if let Some(i) = self.scope.iter().position(on) {
            return Some(IdentityHit::Scope(i == 0));
        }
        // A click on a label goes to its field, as on a form.
        let row = |label: Rect, field: Rect| on(&label.merge(field));
        if row(self.labels[0], self.name) {
            return Some(IdentityHit::Name);
        }
        if row(self.labels[1], self.email) {
            return Some(IdentityHit::Email);
        }
        None
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        self.scope.iter().chain(&self.buttons).copied().collect()
    }
}

/// The dialog's field with the keyboard, laid out as `layout`, as the
/// caret and the pointer care; none while the scope has it.
pub fn identity_field(
    view: &IdentityView,
    layout: &IdentityLayout,
    scale: f64,
) -> Option<FieldSpot> {
    let (area, line) = match view.focus {
        IdentityFocus::Name => (layout.name, &view.name),
        IdentityFocus::Email => (layout.email, &view.email),
        IdentityFocus::Scope => return None,
    };
    Some(FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line: line.clone(),
    })
}
