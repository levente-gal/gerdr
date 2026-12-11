//! The footer along the bottom of the window, under everything else: a
//! chip per background task (a git fetch, an app kept running, agents
//! paused...) with its dot, and at its right end how many there are. A
//! click opens the tasks panel over it: each task with what it is up to
//! and buttons to act on it.

#[cfg(feature = "desktop")]
mod desktop;

use crate::geometry::{Logical, Point, Rectangle, Size};

use super::{
    DIALOG_WIDTH, DOT, Density, Dot, Rect, detail_font_size, font_size, label_font_size, line,
    small_font_size,
};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How high the footer is at `density`.
pub fn status_bar_height(density: Density) -> i32 {
    match density {
        Density::Comfortable => line(small_font_size(), 11),
        Density::Compact => line(small_font_size(), 7),
    }
}

/// Room left of the first chip and right of the count.
const EDGE: i32 = 8;
/// A chip's room around its dot and label, and between chips.
const CHIP_PAD: i32 = 8;
const CHIP_GAP: i32 = 2;
const DOT_GAP: i32 = 6;
/// The widest a chip's label gets.
const CHIP_MAX: i32 = 220;
/// The chips stop this far before the count.
const COUNT_GAP: i32 = 16;

/// A background task, as the footer and the tasks panel show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskView {
    pub title: String,
    /// What its footer chip says.
    pub chip: String,
    /// What it is up to: a version and port, what runs.
    pub detail: String,
    pub dot: Dot,
    /// Its buttons' labels, in order.
    pub buttons: Vec<String>,
}

/// What the footer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FooterView {
    pub tasks: Vec<TaskView>,
    pub hover: Option<FooterHit>,
}

/// What the pointer is over in the footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterHit {
    /// A task's chip, by index.
    Task(usize),
    /// The count at the right end, with the chips left out.
    Count,
}

/// Where the footer's parts go, in footer coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FooterLayout {
    /// One per task shown, in order: the first tasks that fit.
    pub chips: Vec<Rect>,
    pub count: Rect,
}

/// What the count at the right end says.
fn count_text(tasks: usize) -> String {
    match tasks {
        0 => "No background tasks".to_owned(),
        1 => "1 background task".to_owned(),
        n => format!("{n} background tasks"),
    }
}

impl FooterLayout {
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<FooterHit> {
        if let Some(i) = self.chips.iter().position(|r| r.to_f64().contains(pos)) {
            return Some(FooterHit::Task(i));
        }
        self.count
            .to_f64()
            .contains(pos)
            .then_some(FooterHit::Count)
    }
}

/// Where a chip's dot goes.
fn chip_dot(chip: Rect) -> Rect {
    Rectangle::new(
        (chip.loc.x + CHIP_PAD, chip.loc.y + (chip.size.h - DOT) / 2).into(),
        (DOT, DOT).into(),
    )
}

/// The dots that blink, in footer coordinates: the busy tasks', in the
/// footer laid out as `layout`.
pub fn footer_blinkers(view: &FooterView, layout: &FooterLayout) -> Vec<Rect> {
    layout
        .chips
        .iter()
        .zip(&view.tasks)
        .filter(|(_, task)| task.dot.blinks())
        .map(|(chip, _)| chip_dot(*chip))
        .collect()
}

/// How wide the tasks panel is, at the most: as wide as a dialog.
const PANEL_WIDTH: i32 = DIALOG_WIDTH;
/// Room around its edges, and between it and the footer.
const PANEL_PAD: i32 = 12;
const PANEL_MARGIN: i32 = 6;
fn title_h() -> i32 {
    line(label_font_size(), 5)
}
const TITLE_GAP: i32 = 8;
fn row_h() -> i32 {
    line(font_size(), 15) + line(detail_font_size(), 4)
}
const ROW_GAP: i32 = 2;
fn empty_h() -> i32 {
    line(font_size(), 15)
}
fn button_h() -> i32 {
    line(font_size(), 11)
}
const BUTTON_PAD: i32 = 10;
const BUTTON_GAP: i32 = 6;
/// A row's dot column and the gap after it.
const ROW_INSET: i32 = 8;
const ROW_DOT: i32 = 14;
/// The key hints' row under the tasks, and the gap above it.
fn hints_h() -> i32 {
    line(small_font_size(), 11)
}
const HINTS_GAP: i32 = 6;
/// The scrollbar's room right of the rows, when not all fit.
const BAR_ROOM: i32 = 8;

/// What the tasks panel shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TasksView {
    /// "Background tasks", or the Phone connections dialog's.
    pub title: &'static str,
    pub rows: Vec<TaskView>,
    /// The first row shown, when not all fit.
    pub first: usize,
    /// The row under the keyboard's cursor.
    pub selected: Option<usize>,
    /// The selected row's button Enter presses.
    pub button: usize,
    pub hover: Option<TasksHit>,
    /// The key hints under the rows: keys, what they do.
    pub hints: Vec<(String, String)>,
}

/// What the pointer is over in the tasks panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TasksHit {
    Panel,
    Row(usize),
    /// Row `.0`'s button `.1`.
    Button(usize, usize),
    /// Key hint `.0`: a click presses its key.
    Hint(usize),
}

/// Where the tasks panel's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TasksLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The row shown first: `rows[0]` is task `first`.
    pub first: usize,
    /// The rows shown, from `first`.
    pub rows: Vec<Rect>,
    /// Each shown row's buttons, in order.
    pub buttons: Vec<Vec<Rect>>,
    /// The key hints, as (index into the view's hints, rect).
    pub hints: Vec<(usize, Rect)>,
    /// The scrollbar's track, when not all rows fit.
    pub track: Option<Rect>,
}

/// How many of `rows` tasks fit on an output of `output` over a footer
/// `footer` high: at least one.
pub fn tasks_shown(rows: usize, output: Size<i32, Logical>, footer: i32) -> usize {
    let fixed = 2 * PANEL_MARGIN + 2 * PANEL_PAD + title_h() + TITLE_GAP + HINTS_GAP + hints_h();
    let room = output.h - footer - fixed + ROW_GAP;
    let fit = (room / (row_h() + ROW_GAP)).max(1) as usize;
    rows.min(fit)
}

impl TasksLayout {
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<TasksHit> {
        if !self.panel.to_f64().contains(pos) {
            return None;
        }
        if let Some((i, _)) = self.hints.iter().find(|(_, r)| r.to_f64().contains(pos)) {
            return Some(TasksHit::Hint(*i));
        }
        for (k, buttons) in self.buttons.iter().enumerate() {
            if let Some(b) = buttons.iter().position(|r| r.to_f64().contains(pos)) {
                return Some(TasksHit::Button(self.first + k, b));
            }
        }
        let row = self.rows.iter().position(|r| r.to_f64().contains(pos));
        Some(row.map_or(TasksHit::Panel, |k| TasksHit::Row(self.first + k)))
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        self.buttons
            .iter()
            .flatten()
            .copied()
            .chain(self.hints.iter().map(|(_, r)| *r))
            .collect()
    }
}
