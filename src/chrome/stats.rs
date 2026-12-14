//! The stats panel on the features' AI work (see `crate::ai_work::panel`),
//! centred on the output: its title and scope (the open project or all of
//! them; a feature's detail has Back there instead), the tabs Features |
//! Agents | Checks beside the search, a table of rows that scrolls, and
//! the key hints under it. Rows a read hasn't brought, or couldn't, say so
//! in their place, and F1 lists every key there.

#[cfg(feature = "desktop")]
mod desktop;

use crate::geometry::{Logical, Rectangle, Size};

use super::{
    FieldSpot, HELP_MARGIN, ListBar, PROJECT_MENU_PADDING, Rect, Thumb, field_text, font_size,
    gutter_track, hints_height, label_font_size, line, project_menu_input, query_text,
    small_font_size,
};
use crate::{agents::icons::AgentIcon, ui::text_field::Line};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The least the panel takes of the output, room allowing: it fits an
/// output 870 px wide with no room to spare.
const STATS_WIDTH: i32 = 870;
const STATS_HEIGHT: i32 = 640;
/// The most it grows to on a big output, as a share of it then: a history
/// read in tables wants the room.
const STATS_MAX_WIDTH: i32 = 1400;
const STATS_MAX_HEIGHT: i32 = 1100;
/// The title row, the row of tabs and search under it, the columns'
/// titles and the footer.
fn title_px() -> i32 {
    line(label_font_size(), 27)
}
fn bar_px() -> i32 {
    project_menu_input()
}
fn head() -> i32 {
    line(small_font_size(), 13)
}
fn footer_px() -> i32 {
    hints_height() + 12
}
/// A row of the table.
pub fn stats_row() -> i32 {
    line(small_font_size(), 15)
}
/// A page of the rail.
fn rail_row() -> i32 {
    line(small_font_size(), 17)
}
/// The room around the list, and between its columns.
const PAD: i32 = PROJECT_MENU_PADDING;
const COL_GAP: i32 = 10;
/// The room for the scrollbar right of the rows.
const GUTTER: i32 = 6;
/// The tabs' segments, and the scope's.
const TAB_SEGMENT: i32 = 86;
const SCOPE_ALL: i32 = 108;
const SCOPE_MIN: i32 = 96;
const SCOPE_MAX: i32 = 220;
/// The rail's width, at most, and a page's inset under another.
const RAIL: i32 = 210;
const RAIL_UNDER: i32 = 16;
/// The room either side of a row's button's label, and the widest the box
/// opening a row's menu gets.
const ROW_ACTION_PAD: i32 = 8;
/// The room the line down the rows takes of their first cells, and its dots'
/// size; a cell's icon's.
const STOP_ROOM: i32 = 22;
const STOP_DOT: i32 = 8;
const CELL_ICON: i32 = 14;
const MENU_BOX: i32 = 320;
/// The room either side of a segment's label.
const SEGMENT_PAD: i32 = 24;
/// The keys listed (F1): a row's height, the heading's over them, the
/// room for a row's keycaps before what it does.
fn keys_row() -> i32 {
    line(small_font_size(), 13)
}
fn keys_heading() -> i32 {
    line(font_size(), 19)
}
const KEYS_CAPS: i32 = 220;

/// The tabs' labels, in order.
pub const STATS_TABS: [&str; 3] = ["Features", "Agents", "Checks"];

/// Where the keys go in the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatsFocus {
    Tabs,
    Scope,
    #[default]
    List,
}

/// A column of the table: its title, how wide it is (0 takes the room
/// left) and whether its cells end at its right edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsColumn {
    pub title: String,
    pub width: i32,
    pub right: bool,
}

/// A row of the table, laid out in the columns of set `set`; a heading
/// names them. `delete`: a trash button in its last column, which takes no
/// cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsRow {
    pub set: usize,
    pub cells: Vec<String>,
    pub heading: bool,
    pub delete: bool,
    /// A form's: its first cell is bold, as it heads the rows under it.
    pub group: bool,
    /// The cells said quietly (by index): what nothing was set to.
    pub quiet: Vec<usize>,
    /// What its right end says, and whether that wants a look.
    pub mark: (String, bool),
    /// Its buttons, at its right end.
    pub buttons: Vec<&'static str>,
    /// What its cells (by index) are set with, in place of their text alone.
    pub controls: Vec<(usize, StatsControl)>,
    /// An icon ahead of a cell's text, by the cell's index.
    pub icon: Option<(usize, AgentIcon)>,
    /// Where it is on the line down the first cells.
    pub stop: Option<StatsStop>,
    /// Only read: no press takes it, and the pointer over it is no hand.
    pub inert: bool,
}

/// A row on a line from the first row to the last: the line starts or ends
/// there, or the row is beside a stop without being one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsStop {
    pub first: bool,
    pub last: bool,
    pub aside: bool,
}

/// What a row's cell is set with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatsControl {
    /// A box that opens its menu.
    Menu,
    /// A box it is typed in.
    Field,
    /// One of these, the one picked by index.
    Choice(Vec<&'static str>, usize),
}

/// A page the rail lists: its name, what to know of it, and whether it is
/// under the one before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsPage {
    pub label: String,
    pub tag: &'static str,
    pub under: bool,
}

/// A row's cell being edited in place, in the project settings panel.
#[derive(Clone, Debug, PartialEq)]
pub struct StatsEdit {
    /// The row and the cell in it, by index.
    pub row: usize,
    pub cell: usize,
    pub line: Line,
    pub placeholder: String,
}

/// The side of a row's trash button.
const DELETE_BUTTON: i32 = 24;
/// The width of the column a row's trash button goes in.
pub const STATS_DELETE_COLUMN: i32 = DELETE_BUTTON;

/// What the stats panel shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatsView {
    pub title: String,
    /// The tabs' labels, in order: `STATS_TABS`, or the project settings
    /// panel's sections, which it paints through this panel's table.
    pub tabs: Vec<String>,
    /// The pages listed down the left in the tabs' place, while not empty.
    pub rail: Vec<StatsPage>,
    /// The first page of the rail shown; none keeps the one picked in view.
    pub rail_first: Option<usize>,
    /// The tab shown, by index into `tabs`, or the page by one into `rail`.
    pub tab: usize,
    /// The scope's choice: the open project's name (none without one) and
    /// whether all projects are shown. `None` in a feature's detail.
    pub scope: Option<(Option<String>, bool)>,
    /// A feature's detail: a Back button in the title row.
    pub back: bool,
    pub focus: StatsFocus,
    pub query: Line,
    /// The query has the keys.
    pub searching: bool,
    pub placeholder: String,
    /// The sets of columns rows are laid out in.
    pub columns: Vec<Vec<StatsColumn>>,
    /// The first set's titles over the list.
    pub header: bool,
    pub rows: Vec<StatsRow>,
    /// The first row shown.
    pub first: usize,
    pub selected: Option<usize>,
    /// Said in place of the rows: reading, nothing kept, or why the read
    /// failed (the bool: it is an error).
    pub note: Option<(String, bool)>,
    pub hints: Vec<(String, String)>,
    /// Every key it takes and what it does, listed in place of the rows
    /// while not empty (F1).
    pub keys: Vec<(String, String)>,
    /// What they are the keys of, said over them.
    pub keys_title: String,
    /// The cell being edited, if one is: its field has the keys.
    pub edit: Option<StatsEdit>,
    /// What is under the pointer.
    pub hover: Option<StatsHit>,
}

/// What the pointer is over in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsHit {
    /// A tab, by index into `StatsView::tabs`, or a page of its rail.
    Tab(usize),
    /// The scope's choice: all projects, or the open one.
    Scope(bool),
    Back,
    Query,
    Row(usize),
    /// The field of the cell being edited.
    Edit,
    /// A row's trash button.
    Delete(usize),
    /// A row's button, by its index there.
    Button(usize, usize),
    /// A row's control: its choice by index, or the box of a cell by the
    /// cell's.
    Control(usize, usize),
    Hint(usize),
    /// Anywhere else on it.
    Panel,
}

/// Where the panel's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The scope's track, and its segments: the open project's, then all.
    pub scope: Option<(Rect, [Rect; 2])>,
    pub back: Option<Rect>,
    /// The tabs' track, and a segment each; or the rail, and its pages
    /// shown.
    pub tabs: (Rect, Vec<Rect>),
    /// The first page the rail shows; none without a rail.
    pub rail_first: Option<usize>,
    pub query: Rect,
    /// The first set's column titles.
    pub header: Option<Rect>,
    /// The list's ground, and the rows shown on it (by index).
    pub list: Rect,
    pub rows: Vec<(usize, Rect)>,
    /// Those of them only read (`StatsRow::inert`), by index.
    pub inert: Vec<usize>,
    /// The trash buttons of the rows shown that have one (by index).
    pub deletes: Vec<(usize, Rect)>,
    /// The buttons and the controls of the rows shown, by row and index.
    pub buttons: Vec<((usize, usize), Rect)>,
    pub controls: Vec<((usize, usize), Rect)>,
    /// The field of the cell being edited, while its row shows.
    pub edit: Option<Rect>,
    pub footer: Rect,
    /// Where each of the hints that fit goes, by index.
    pub hints: Vec<(usize, Rect)>,
}

/// The panel's place on an output of `size`.
fn panel_rect(size: Size<i32, Logical>) -> Rect {
    let w = (size.w * 3 / 5).clamp(STATS_WIDTH, STATS_MAX_WIDTH);
    let h = (size.h * 3 / 4).clamp(STATS_HEIGHT, STATS_MAX_HEIGHT);
    let w = w.min(size.w - 2 * HELP_MARGIN).max(1);
    let h = h.min(size.h - 2 * HELP_MARGIN).max(1);
    Rectangle::new(
        (((size.w - w) / 2).max(0), ((size.h - h) / 2).max(0)).into(),
        (w, h).into(),
    )
}

/// The scrollbar of a list at `list` showing `shown` of `view`'s rows,
/// while they don't all show.
fn list_thumb(view: &StatsView, list: Rect, shown: usize) -> Option<Thumb> {
    let right = list.loc.x + list.size.w - PAD - GUTTER;
    let inner = Rectangle::new(
        (list.loc.x, list.loc.y + PAD).into(),
        (list.size.w, (list.size.h - 2 * PAD).max(1)).into(),
    );
    let bar = ListBar {
        down: view.first as f64 * stats_row() as f64,
        total: view.rows.len() as f64 * stats_row() as f64,
    };
    Thumb::of(
        gutter_track(right, inner),
        (shown as i32 * stats_row()) as f64,
        bar,
    )
}

/// The list's scrollbar, in window coordinates, while the rows show and
/// don't all fit: its thumb can be held.
pub fn stats_thumb(view: &StatsView, layout: &StatsLayout) -> Option<Thumb> {
    if !view.keys.is_empty() || view.note.is_some() {
        return None;
    }
    list_thumb(view, layout.list, layout.rows.len())
}

/// Where the cells of a row in `row` go, one per column of `columns`: the
/// fixed ones as wide as they say, the one of width 0 taking the rest.
fn cells(columns: &[StatsColumn], row: Rect) -> Vec<Rect> {
    let inner = row.size.w - 2 * PAD;
    let fixed: i32 = columns.iter().map(|c| c.width).sum();
    let gaps = COL_GAP * (columns.len() as i32 - 1).max(0);
    let flex = (inner - fixed - gaps).max(0);
    let mut x = row.loc.x + PAD;
    columns
        .iter()
        .map(|c| {
            let w = if c.width == 0 { flex } else { c.width };
            let rect = Rectangle::new((x, row.loc.y).into(), (w, row.size.h).into());
            x += w + COL_GAP;
            rect
        })
        .collect()
}

/// The field with the keys, for the caret and selection, in the panel laid
/// out as `layout`: the cell's being edited, else the query's.
pub fn stats_field(view: &StatsView, layout: &StatsLayout, scale: f64) -> Option<FieldSpot> {
    if let Some(edit) = &view.edit {
        let area = layout.edit?;
        return Some(FieldSpot {
            size: font_size(),
            area,
            text: field_text(area, scale),
            line: edit.line.clone(),
        });
    }
    if !view.searching {
        return None;
    }
    let area = layout.query;
    Some(FieldSpot {
        size: font_size(),
        area,
        text: query_text(area, scale),
        line: view.query.clone(),
    })
}

/// The panel's rects a press can land on, for outlining them.
pub(super) fn stats_hit_rects(layout: &StatsLayout) -> Vec<Rect> {
    let mut rects: Vec<Rect> = layout.tabs.1.clone();
    rects.extend(layout.scope.iter().flat_map(|(_, segs)| *segs));
    rects.extend(layout.back);
    rects.push(layout.query);
    let pressed = layout
        .rows
        .iter()
        .filter(|(i, _)| !layout.inert.contains(i));
    rects.extend(pressed.map(|(_, r)| *r));
    rects.extend(layout.deletes.iter().map(|(_, r)| *r));
    rects.extend(layout.buttons.iter().map(|(_, r)| *r));
    rects.extend(layout.controls.iter().map(|(_, r)| *r));
    rects.extend(layout.edit);
    rects.extend(layout.hints.iter().map(|(_, r)| *r));
    rects
}
