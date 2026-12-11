//! The criteria strip over a sandbox's app (see `crate::features::stages::criteria_strip`):
//! a feature's acceptance criteria, one at a time, to try in the app and mark
//! passed or failed there, without going back to the feature tab. It floats at
//! the bottom of the pane, or folds to a chip in its corner.
//!
//! Its one row: ‹ › to step through the criteria (those not passed, unless
//! the check beside them is on), the criterion's dot, id and
//! title (a click shows its steps), the buttons its card on the page has, Page
//! and the fold button. Above the row, while unfolded, its steps, what went
//! wrong, and the note being written with the screenshot button.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    ButtonStyle, FieldSpot, Palette, Rect, Rgb, field_text, font_size, line, small_font_size,
};
use crate::geometry::{Logical, Point};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How far the strip stays in from its pane's sides and bottom.
const MARGIN: i32 = 12;
/// How wide it gets at most: room for a criterion's row with its title
/// beside its buttons (a comment's, with more, puts its title above them). One width for every row, so ‹ › stay put
/// while stepping.
const MAX_WIDTH: i32 = 960;
/// The row of its buttons, and the room inside its edge.
fn row_px() -> i32 {
    line(font_size(), 25)
}
const INSET: i32 = 8;
/// The gap between buttons, and before the ones at the right end.
const GAP: i32 = 6;
/// The key hints' row under the row, while the strip has the keys.
fn hints_h_px() -> i32 {
    line(small_font_size(), 11)
}
const GROUP_GAP: i32 = 12;
/// A line of its steps or note.
fn line_px() -> i32 {
    line(small_font_size(), 7)
}
/// The room for the dot before the criterion's id.
const DOT_ROOM: i32 = 14;
/// The least room the title keeps beside the row's buttons: with less, it
/// goes on a line of its own above them, as on a narrow pane or a row of
/// many buttons.
const TITLE_MIN: i32 = 220;
/// The folded chip: its height, and the room for its chevron.
fn chip_px() -> i32 {
    line(small_font_size(), 17)
}
const CHIP_ICON: i32 = 18;
/// How many lines each step wraps to at most.
const STEP_LINES: usize = 2;

/// How the criterion shown went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StripTag {
    NotRun,
    Passed,
    Failed,
}

impl StripTag {
    fn color(self, p: &Palette) -> Rgb {
        match self {
            Self::NotRun => p.muted,
            Self::Passed => p.success,
            Self::Failed => p.error,
        }
    }
}

/// What the strip shows.
#[derive(Clone, Debug, PartialEq)]
pub struct CriteriaStripView {
    /// The pane it floats over, in output coordinates.
    pub pane: Rect,
    /// Folded to its chip.
    pub folded: bool,
    /// Its steps show.
    pub open: bool,
    /// "AC-3 · 3/7".
    pub place: String,
    pub title: String,
    pub tag: StripTag,
    /// "fix made: try again", "being fixed" or "in fix plan", or nothing.
    pub state: String,
    /// Its Given, When and Then, a line each.
    pub steps: Vec<String>,
    /// What went wrong, as saved, while no note is written.
    pub note: String,
    /// The note being written.
    pub field: Option<Line>,
    /// "1 screenshot", "taking a screenshot…", or nothing.
    pub shots: String,
    /// The criterion's buttons, as its card on the page has them.
    pub buttons: Vec<(String, ButtonStyle)>,
    /// Whether it has more than one criterion to step through.
    pub steps_through: bool,
    /// The arrows step through passed criteria too: its check button is on.
    pub passed: bool,
    pub hover: Option<StripHit>,
    /// It has the keyboard: its edge is in the accent.
    pub keys: bool,
    /// The key hints under its row while it has the keys: keys, what they
    /// do.
    pub hints: Vec<(String, String)>,
}

/// What the pointer is over on the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StripHit {
    Prev,
    Next,
    /// The check button beside the arrows: they step through passed
    /// criteria too, or skip them.
    Passed,
    /// The criterion's dot, id and title: its steps show, or hide.
    Title,
    /// One of the criterion's buttons, by index.
    Button(usize),
    Page,
    Fold,
    /// The folded chip: unfolds it.
    Chip,
    Field,
    Shot,
    Done,
    /// Key hint `.0`: a click presses its key.
    Hint(usize),
    /// Anywhere else on it.
    Panel,
}

/// Where the strip's parts go, in output coordinates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripLayout {
    pub panel: Rect,
    /// What can be pressed, front to back.
    pub hits: Vec<(StripHit, Rect)>,
    /// Where the dot, the id and the title go.
    pub title: Rect,
    /// The lines above the row: its steps, then what went wrong, each with
    /// whether it is dim.
    pub lines: Vec<(String, Rect, bool)>,
    pub field: Option<Rect>,
    /// Where "1 screenshot" goes, by the field's buttons.
    pub shots: Option<Rect>,
    /// The key hints under the row, as (index into the view's hints, rect).
    pub hints: Vec<(usize, Rect)>,
}

impl StripLayout {
    /// What `pos` is over, if it is on the strip.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<StripHit> {
        if !self.panel.to_f64().contains(pos) {
            return None;
        }
        let on = |r: &Rect| r.to_f64().contains(pos);
        Some(
            (self.hits.iter())
                .find(|(_, r)| on(r))
                .map_or(StripHit::Panel, |(hit, _)| *hit),
        )
    }

    /// Where `hit` is, if the strip has it.
    pub fn rect_of(&self, hit: StripHit) -> Option<Rect> {
        self.hits.iter().find(|(h, _)| *h == hit).map(|(_, r)| *r)
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        self.hits.iter().map(|(_, r)| *r).collect()
    }
}

/// Where the note's text goes in the strip showing `view`, laid out as
/// `layout`, while one is written: for the caret a click puts.
pub fn criteria_strip_field(
    view: &CriteriaStripView,
    layout: &StripLayout,
    scale: f64,
) -> Option<FieldSpot> {
    let line = view.field.clone()?;
    let area = layout.field?;
    Some(FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line,
    })
}

/// A filled dot `d` across, or a ring when `ring`.
fn dot(ring: bool, x: f32, y: f32, d: f32) -> f32 {
    let r = d / 2.0;
    let dist = x.hypot(y) - r;
    if ring { dist.abs() - d / 7.0 } else { dist }
}
