//! The context menu: a popup under its anchor with a row per item, each
//! with the key doing the same at its right (see `crate::ui::menu` for what
//! opens one and what its items do).

#[cfg(feature = "desktop")]
mod desktop;

use super::{MENU_PADDING, Rect, font_size, line, menu_item_height};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How much wider a menu is when its rows carry key hints.
const MENU_HINT_ROOM: i32 = 80;
/// How wide a menu holding a message is (the problems button's): its
/// lines hold `crate::nav::tab_strip`'s `PROBLEM_LINE` characters.
const MENU_NOTE_WIDTH: i32 = 460;
/// The gap between the menu and its anchor.
pub const MENU_GAP: i32 = 2;
/// The gap between a row's label and its key hint.
const MENU_HINT_GAP: i32 = 16;
/// How tall a row of a message is: its lines close, as a paragraph's.
fn menu_note_height() -> i32 {
    line(font_size(), 5)
}
/// How tall a rule between groups of rows is (a note with no text).
const MENU_RULE_HEIGHT: i32 = 9;

/// One row of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow {
    pub label: String,
    /// The key that does the same, at the right.
    pub hint: Option<String>,
    pub enabled: bool,
    /// A line of a message, not a choice: shorter, its lines read as one.
    pub note: bool,
    /// It loses something (Abandon): its label in the error colour, but
    /// while lit, where the text colour reads better on the highlight.
    pub danger: bool,
}

/// How tall `row` is in its menu.
fn row_height(row: &MenuRow) -> i32 {
    match row.note {
        true if row.label.is_empty() => MENU_RULE_HEIGHT,
        true => menu_note_height(),
        false => menu_item_height(),
    }
}

/// What a menu shows: its rows, under `anchor` (window coordinates), and
/// the row under the pointer or picked with the arrow keys.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    pub anchor: Rect,
    pub rows: Vec<MenuRow>,
    pub hover: Option<usize>,
}

/// How high a menu of `rows` is: what it takes above a button to open
/// upward (see `menu_layout`, which keeps it `MENU_GAP` off its anchor).
pub fn menu_height(rows: &[MenuRow]) -> i32 {
    2 * MENU_PADDING + rows.iter().map(row_height).sum::<i32>()
}

/// How many rows a menu has room for on an output `height` high: a menu
/// with more shows only these (see `crate::ui::menu::ContextMenu`).
pub fn menu_rows_fitting(height: i32) -> usize {
    ((height - 2 * MENU_PADDING) / menu_item_height()).max(1) as usize
}
