//! The dialog connecting a machine (see `crate::machines`): its SSH target,
//! the name it goes by, how far connecting got, and why it failed with what
//! to do about it.

#[cfg(feature = "desktop")]
mod desktop;

use super::{FieldSpot, Rect, field_text, font_size};
use crate::geometry::{Logical, Point};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How wide the labels left of the fields are.
const LABEL_W: i32 = 80;
/// The room between the last row and the buttons, past the line gap.
const ROWS_END: i32 = 6;

/// What has the keyboard in the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MachineFocus {
    #[default]
    Target,
    Name,
}

impl MachineFocus {
    pub fn other(self) -> Self {
        match self {
            Self::Target => Self::Name,
            Self::Name => Self::Target,
        }
    }
}

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineView {
    /// What it is for, or how far connecting got.
    pub body: String,
    pub target: Line,
    pub name: Line,
    /// What it is called when no name is given.
    pub name_hint: String,
    pub focus: MachineFocus,
    /// What is wrong, as a sentence.
    pub error: Option<String>,
    /// What to do about it.
    pub how: Option<String>,
    /// Its buttons' labels; the last is the default.
    pub buttons: Vec<String>,
    /// Connecting: the fields wait.
    pub busy: bool,
    pub hover: Option<MachineHit>,
    /// The keys besides the buttons, said left of them.
    pub keys: Vec<(&'static str, &'static str)>,
}

/// What the pointer is over in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineHit {
    Target,
    Name,
    Button(usize),
}

/// Where the dialog's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// The labels' room, then the fields'.
    pub labels: [Rect; 2],
    pub target: Rect,
    pub name: Rect,
    pub error: Option<Rect>,
    pub how: Option<Rect>,
    pub buttons: Vec<Rect>,
}

impl MachineLayout {
    /// What `pos` is over.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<MachineHit> {
        let on = |r: &Rect| r.to_f64().contains(pos);
        if let Some(button) = self.buttons.iter().position(on) {
            return Some(MachineHit::Button(button));
        }
        // A click on a label goes to its field, as on a form.
        if on(&self.labels[0].merge(self.target)) {
            return Some(MachineHit::Target);
        }
        if on(&self.labels[1].merge(self.name)) {
            return Some(MachineHit::Name);
        }
        None
    }
}

/// The dialog's field with the keyboard, laid out as `layout`, as the
/// caret and the pointer care; none while it connects.
pub fn machine_field(view: &MachineView, layout: &MachineLayout, scale: f64) -> Option<FieldSpot> {
    if view.busy {
        return None;
    }
    let (area, line) = match view.focus {
        MachineFocus::Target => (layout.target, &view.target),
        MachineFocus::Name => (layout.name, &view.name),
    };
    Some(FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line: line.clone(),
    })
}
