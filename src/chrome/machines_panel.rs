//! The machines panel: the machines gerdr reaches over SSH listed on the
//! left (and a row adding one), the selected one on the right: how its link
//! stands, what of this gerdr's features runs there with buttons to show or
//! stop it, and buttons acting on the machine (see `machines_panel`).

#[cfg(feature = "desktop")]
mod desktop;

use crate::geometry::{Logical, Point, Rectangle, Size};

use super::{
    ButtonStyle, DOT, Dot, HELP_MARGIN, HELP_PADDING, QUIT_LINE_GAP, Rect, detail_font_size,
    font_size, help_title_height, hints_height, label_font_size, line, quit_button,
    small_font_size,
};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How wide the panel is, at the most; it shrinks with the output, keeping
/// `MARGIN` around it.
const PANEL_WIDTH: i32 = 860;
const MARGIN: i32 = HELP_MARGIN;
/// Room inside the panel's edges and the detail's.
const PAD: i32 = HELP_PADDING;
fn title_h() -> i32 {
    help_title_height()
}
/// The list's column, at the most a third of the panel.
const LIST_W: i32 = 240;
/// Room either side of a tab's label in the title row.
const TAB_PAD: i32 = 10;
/// Room around the list's rows.
const LIST_PAD: i32 = 8;
/// A list row or a run row: its title line and its detail line.
fn row_h() -> i32 {
    line(font_size(), 11) + line(detail_font_size(), 8)
}
const ROW_GAP: i32 = 2;
/// A row's dot column and the gap after it.
const ROW_INSET: i32 = 8;
const ROW_DOT: i32 = 14;
const DOT_GAP: i32 = 6;
/// A two-line row's lines, as (top in the row, height): as the tasks
/// panel's.
fn top_line() -> (i32, i32) {
    (6, line(font_size(), 5))
}
fn low_line() -> (i32, i32) {
    (top_line().0 + top_line().1, line(detail_font_size(), 4))
}
/// The detail, from the top: room, its heading, a line per fact, the
/// problem and what to do about it, the runs' subheading, the runs.
const DETAIL_TOP: i32 = 10;
fn head_h() -> i32 {
    line(label_font_size(), 11)
}
fn fact_h() -> i32 {
    line(small_font_size(), 7)
}
fn line_h() -> i32 {
    line(font_size(), 5)
}
const SECTION_GAP: i32 = 10;
fn subhead_h() -> i32 {
    line(small_font_size(), 13)
}
fn empty_h() -> i32 {
    line(font_size(), 15)
}
/// A run's buttons, right-aligned on its row.
fn run_button_h() -> i32 {
    line(font_size(), 11)
}
const RUN_BUTTON_PAD: i32 = 10;
const RUN_BUTTON_GAP: i32 = 6;
/// Room above the machine's buttons.
const BUTTONS_GAP: i32 = 12;
/// The key hints' band along the bottom.
fn footer_h() -> i32 {
    hints_height() + 12
}
/// The scrollbar's room right of the rows, when not all fit.
const BAR_ROOM: i32 = 8;
/// The most lines the problem, or what to do about it, wraps to.
const MOST_LINES: usize = 3;
/// The edit form: room under the heading, then its rows as the connect
/// dialog's (a label column, a field `quit_button()` high per row,
/// `QUIT_LINE_GAP` apart).
const EDIT_TOP: i32 = 4;
const EDIT_LABEL_W: i32 = 80;
/// The labels left of the name and the first address; the first says
/// "Addresses" when there are several, the next ones have none.
const NAME_LABEL: &str = "Name";
const ADDRESS_LABEL: &str = "Address";
const ADDRESSES_LABEL: &str = "Addresses";
/// The × taking an address out, at the right end of its row (on two
/// addresses or more), and the room between it and the field.
const REMOVE_W: i32 = 28;
const REMOVE_GAP: i32 = 4;
/// The "+ Add address" row under the addresses, in the field column.
const ADD_GAP: i32 = 6;
fn add_h() -> i32 {
    line(font_size(), 13)
}
const ADD_ADDRESS: &str = "Add address";
const NAME_HINT: &str = "What to call it";
const ADDRESS_HINT: &str = "user@host";

/// What the detail says on the add row.
const ADD_NOTE: &str = "Connect a machine over SSH to run agents and checks there";
const ADD_LABEL: &str = "Add machine\u{2026}";
const RUNS_HEAD: &str = "Runs there";
const STAGES_HEAD: &str = "Stages";

/// What the machines panel shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachinesPanelView {
    /// The page shown: the machines, or where the open project's stages run.
    pub tab: MachinesTab,
    /// The machines saved, by name. The row adding one comes after them.
    /// None on the Placement page, which has no list.
    pub rows: Vec<MachineRowView>,
    /// The row under the keyboard's cursor: `rows.len()` is the add row.
    pub selected: usize,
    /// The first list row shown, when not all fit.
    pub first: usize,
    /// The selected machine; none on the add row.
    pub detail: Option<MachineDetailView>,
    /// What the keyboard is on.
    pub focus: MachinesFocus,
    /// The first run shown in the detail, when not all fit.
    pub runs_first: usize,
    pub hover: Option<MachinesHit>,
    /// The key hints along the bottom: keys, what they do.
    pub hints: Vec<(String, String)>,
}

/// A machine's row in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineRowView {
    pub name: String,
    /// The address its link uses, or the one saved.
    pub address: String,
    /// How its link stands, shortly: "connected", "away", "off"...
    pub state: String,
    pub dot: Dot,
    /// Del was pressed once on it: the row says "Press Del again".
    pub armed: bool,
}

/// The selected machine, on the right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineDetailView {
    pub name: String,
    pub dot: Dot,
    /// Lines about its link, top first: its address, then "up 2h · herdr
    /// 0.9.3 · load 1.2 / 8", then its id.
    pub facts: Vec<String>,
    /// Why it isn't connected, and what to do about it, when it isn't.
    pub problem: Option<String>,
    pub how: Option<String>,
    /// What of this gerdr's features runs there.
    pub runs: Vec<MachineRunView>,
    /// What the runs list says when it is empty: "Nothing runs there",
    /// "Connect it to see what runs there".
    pub no_runs: String,
    /// The buttons acting on the machine, left to right; the last is the
    /// primary one.
    pub buttons: Vec<String>,
    /// The form editing its name and address, while it is open: it takes
    /// the place of the facts, the problem and the machine's buttons (the
    /// runs stay under it).
    pub edit: Option<MachineEditView>,
}

/// The form editing a machine's name and address, in its detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineEditView {
    pub name: crate::ui::text_field::Line,
    /// Its addresses, in the order they are tried: at least one.
    pub addresses: Vec<crate::ui::text_field::Line>,
    /// What is wrong with the form, or why the address didn't connect.
    pub error: Option<String>,
    /// What to do about it, when gerdr knows.
    pub how: Option<String>,
    /// How far trying the new address got, while it is tried.
    pub progress: Option<String>,
    /// The form's buttons, left to right; the last is the primary one.
    pub buttons: Vec<String>,
    /// While the new address is tried: the fields wait.
    pub busy: bool,
}

/// A run on the machine: an agent, a feature's checks, a sandbox, what a
/// gone feature left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineRunView {
    /// "asset-tag · Build agent".
    pub title: String,
    /// "Claude · working · 12m".
    pub detail: String,
    pub dot: Dot,
    pub buttons: Vec<String>,
}

/// What the keyboard is on in the machines panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MachinesFocus {
    /// The list: Up/Down move through the machines.
    #[default]
    List,
    /// Run `.0`'s button `.1`.
    Run(usize, usize),
    /// The machine's button `.0`.
    Button(usize),
    /// The edit form's name field.
    EditName,
    /// The edit form's address field `.0`.
    EditAddress(usize),
    /// The edit form's button `.0`.
    EditButton(usize),
}

/// The machines panel's pages, as tabs in its title row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MachinesTab {
    /// The machines, with what runs on the one selected.
    #[default]
    Machines,
    /// Where the open project's stages run by default: the detail's runs
    /// are its stages, each with a button choosing its machine.
    Placement,
}

impl MachinesTab {
    pub const ALL: [Self; 2] = [Self::Machines, Self::Placement];

    fn label(self) -> &'static str {
        match self {
            Self::Machines => "Machines",
            Self::Placement => "Placement",
        }
    }
}

/// What the pointer is over in the machines panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachinesHit {
    Panel,
    /// The tab `.0` of `MachinesTab::ALL`, in the title row.
    Tab(usize),
    /// The list's row `.0`; `rows.len()` is the add row.
    Row(usize),
    /// Run `.0`, off its buttons.
    Run(usize),
    /// Run `.0`'s button `.1`.
    RunButton(usize, usize),
    /// The machine's button `.0`.
    Button(usize),
    /// The edit form's name field, or address field `.0`.
    EditName,
    EditAddress(usize),
    /// The × taking address `.0` out of the form.
    EditRemoveAddress(usize),
    /// The "+ Add address" row under the addresses.
    EditAddAddress,
    /// The edit form's button `.0`.
    EditButton(usize),
    /// Key hint `.0`: a click presses its key.
    Hint(usize),
}

/// Where the machines panel's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachinesLayout {
    /// The edit form's fields and buttons, while it is open.
    pub edit_name: Option<Rect>,
    /// The address fields, in order, each with the × taking it out (none
    /// on a single address), and the "+ Add address" row under them.
    pub edit_addresses: Vec<Rect>,
    pub edit_removes: Vec<Option<Rect>>,
    pub edit_add: Option<Rect>,
    pub edit_buttons: Vec<Rect>,
    /// The edit form's labels left of its fields, name's then address's;
    /// empty while it is shut.
    pub edit_labels: Vec<Rect>,
    /// Under the fields: how far trying the address got (while it is
    /// tried), or what is wrong and what to do about it, wrapped.
    pub edit_progress: Vec<(String, Rect)>,
    pub edit_error: Vec<(String, Rect)>,
    pub edit_how: Vec<(String, Rect)>,
    pub panel: Rect,
    pub title: Rect,
    /// The list's column.
    pub list: Rect,
    /// The list row shown first: `rows[0]` is row `first`.
    pub first: usize,
    /// The list rows shown, from `first`; the add row is among them when
    /// it shows.
    pub rows: Vec<Rect>,
    /// The list's scrollbar track, when not all rows fit.
    pub track: Option<Rect>,
    /// The detail's column.
    pub detail: Rect,
    /// The detail's heading: the machine's dot and name, or on the add row
    /// what adding one is for.
    pub heading: Rect,
    /// A line per fact about the machine.
    pub facts: Vec<Rect>,
    /// The problem's lines, wrapped, then what to do about it's.
    pub problem: Vec<(String, Rect)>,
    pub how: Vec<(String, Rect)>,
    /// The "Runs there" subheading, and where the runs list says it is
    /// empty, when it is.
    pub runs_head: Rect,
    pub no_runs: Option<Rect>,
    /// The run shown first: `runs[0]` is run `runs_first`.
    pub runs_first: usize,
    /// The runs shown, from `runs_first`.
    pub runs: Vec<Rect>,
    /// Each shown run's buttons, in order.
    pub run_buttons: Vec<Vec<Rect>>,
    /// The runs' scrollbar track, when not all fit.
    pub runs_track: Option<Rect>,
    /// The machine's buttons, in order.
    pub buttons: Vec<Rect>,
    /// The key hints' band, with a line on top.
    pub footer: Rect,
    /// The key hints, as (index into the view's hints, rect).
    pub hints: Vec<(usize, Rect)>,
    /// The tabs in the title row, as `MachinesTab::ALL` has them.
    pub tabs: Vec<Rect>,
}

/// The panel's width on an output `w` wide, and its list column's.
fn widths(w: i32) -> (i32, i32) {
    let panel = PANEL_WIDTH.min(w - 2 * MARGIN).max(1);
    (panel, list_width(panel))
}

/// The list column's width in a panel `panel` wide.
fn list_width(panel: i32) -> i32 {
    LIST_W.min(panel / 3)
}

/// How high the list and the detail can be on an output `h` high.
fn body_room(h: i32) -> i32 {
    h - 2 * MARGIN - title_h() - footer_h()
}

/// How wide the detail's text is in a panel `panel` wide.
fn detail_inner(panel: i32) -> i32 {
    (panel - list_width(panel) - 2 * PAD).max(1)
}

/// How high `lines` lines are under what comes before them: none, or a
/// half gap and a `line_h()` each.
fn lines_h(lines: usize) -> i32 {
    if lines > 0 {
        SECTION_GAP / 2 + lines as i32 * line_h()
    } else {
        0
    }
}

/// How high a row of buttons is under what comes before it.
fn buttons_h(buttons: &[String]) -> i32 {
    if buttons.is_empty() {
        0
    } else {
        BUTTONS_GAP + quit_button()
    }
}

/// How high the edit form's rows are: the name, an address each, the add
/// row (none while the address is tried).
fn edit_rows_h(e: &MachineEditView) -> i32 {
    let add = if e.busy { 0 } else { ADD_GAP + add_h() };
    quit_button() + e.addresses.len() as i32 * (QUIT_LINE_GAP + quit_button()) + add
}

/// How many list rows (machines and the add row) fit on an output of
/// `output`: at least one.
pub fn machines_shown(rows: usize, output: Size<i32, Logical>) -> usize {
    let room = body_room(output.h) - 2 * LIST_PAD + ROW_GAP;
    let fit = (room / (row_h() + ROW_GAP)).max(1) as usize;
    rows.min(fit).max(1)
}

/// Rows `h` high from `top`, `ROW_GAP` apart, `count` of them.
fn stack(x: i32, top: i32, w: i32, count: usize) -> Vec<Rect> {
    (0..count as i32)
        .map(|i| {
            Rectangle::new(
                (x, top + i * (row_h() + ROW_GAP)).into(),
                (w, row_h()).into(),
            )
        })
        .collect()
}

/// How high `count` rows stacked are.
fn stack_h(count: usize) -> i32 {
    (count as i32 * (row_h() + ROW_GAP) - ROW_GAP).max(0)
}

impl MachinesLayout {
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<MachinesHit> {
        let on = |r: &Rect| r.to_f64().contains(pos);
        if !on(&self.panel) {
            return None;
        }
        if let Some((i, _)) = self.hints.iter().find(|(_, r)| on(r)) {
            return Some(MachinesHit::Hint(*i));
        }
        if let Some(i) = self.tabs.iter().position(on) {
            return Some(MachinesHit::Tab(i));
        }
        for (k, buttons) in self.run_buttons.iter().enumerate() {
            if let Some(b) = buttons.iter().position(on) {
                return Some(MachinesHit::RunButton(self.runs_first + k, b));
            }
        }
        if let Some(b) = self.buttons.iter().position(on) {
            return Some(MachinesHit::Button(b));
        }
        if let Some(b) = self.edit_buttons.iter().position(on) {
            return Some(MachinesHit::EditButton(b));
        }
        // The × before the field it takes out, should they ever meet.
        let remove = self
            .edit_removes
            .iter()
            .position(|r| r.is_some_and(|r| on(&r)));
        if let Some(i) = remove {
            return Some(MachinesHit::EditRemoveAddress(i));
        }
        // A click on a label goes to its field, as on a form: the name's
        // is the first label, the first address's the second.
        let with_label =
            |field: Rect, label: Option<&Rect>| label.map_or(field, |l| l.merge(field));
        for (i, field) in self.edit_addresses.iter().enumerate() {
            let label = if i == 0 {
                self.edit_labels.get(1)
            } else {
                None
            };
            if on(&with_label(*field, label)) {
                return Some(MachinesHit::EditAddress(i));
            }
        }
        if self.edit_add.is_some_and(|r| on(&r)) {
            return Some(MachinesHit::EditAddAddress);
        }
        if let Some(name) = self.edit_name
            && on(&with_label(name, self.edit_labels.first()))
        {
            return Some(MachinesHit::EditName);
        }
        if let Some(k) = self.runs.iter().position(on) {
            return Some(MachinesHit::Run(self.runs_first + k));
        }
        if let Some(k) = self.rows.iter().position(on) {
            return Some(MachinesHit::Row(self.first + k));
        }
        Some(MachinesHit::Panel)
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        (self.buttons.iter())
            .chain(&self.edit_buttons)
            .chain(self.edit_name.iter())
            .chain(self.edit_addresses.iter())
            .chain(self.edit_removes.iter().flatten())
            .chain(self.edit_add.iter())
            .chain(self.run_buttons.iter().flatten())
            .chain(self.rows.iter())
            .copied()
            .chain(self.hints.iter().map(|(_, r)| *r))
            .collect()
    }
}

/// How a machine's button labelled `label`, `i` of `n`, is painted: the
/// last primary, the rest plain. Remove is plain too, and never the
/// primary one: it offers Undo, or asks first.
fn button_style(label: &str, i: usize, n: usize) -> ButtonStyle {
    if i + 1 == n && label != "Remove" {
        ButtonStyle::Primary
    } else {
        ButtonStyle::Plain
    }
}

/// How the edit form's button `i` of `n` is painted: the last primary, the
/// rest plain; all plain while the address is tried (only "Stop" is
/// there then), as the connect dialog's while it connects.
fn edit_button_style(i: usize, n: usize, busy: bool) -> ButtonStyle {
    if i + 1 == n && !busy {
        ButtonStyle::Primary
    } else {
        ButtonStyle::Plain
    }
}

/// Where a two-line row's dot goes, on its title line.
fn row_dot(row: Rect) -> Rect {
    Rectangle::new(
        (
            row.loc.x + ROW_INSET + (ROW_DOT - DOT) / 2,
            row.loc.y + top_line().0 + 2 + (top_line().1 - 2 - DOT) / 2,
        )
            .into(),
        (DOT, DOT).into(),
    )
}

/// The edit form's field with the keyboard, as the caret and the pointer care;
/// none while the form is shut, its address is tried, or the keyboard is on
/// one of its buttons.
pub fn machines_panel_field(
    view: &MachinesPanelView,
    layout: &MachinesLayout,
    scale: f64,
) -> Option<super::FieldSpot> {
    let edit = view.detail.as_ref()?.edit.as_ref().filter(|e| !e.busy)?;
    let (area, line) = match view.focus {
        MachinesFocus::EditName => (layout.edit_name?, &edit.name),
        MachinesFocus::EditAddress(i) => (*layout.edit_addresses.get(i)?, edit.addresses.get(i)?),
        _ => return None,
    };
    Some(super::FieldSpot {
        area,
        text: super::field_text(area, scale),
        size: font_size(),
        line: line.clone(),
    })
}
