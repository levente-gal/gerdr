//! The machines panel: the machines gerdr reaches over SSH listed on the
//! left (and a row adding one), the selected one on the right: how its link
//! stands, what of this gerdr's features runs there with buttons to show or
//! stop it, and buttons acting on the machine (see `machines_panel`).

use crate::geometry::{Logical, Point, Rectangle, Size};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

use super::{
    ButtonStyle, Canvas, DOT, Dot, HELP_MARGIN, HELP_PADDING, ListBar, POPUP_RADIUS, Painter,
    Palette, QUIT_BUTTON_GAP, QUIT_LINE_GAP, Rect, Rgb, SHADOW, Thumb, band, button_width, cross,
    detail_font_size, dot_shape, font_size, help_title_height, hint_spots, hint_strs, hints_height,
    icon_sdf, label_font_size, line, measure, phys, quit_button, rect_px, small_font_size,
};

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

fn text_w(text: &str, size: f32) -> i32 {
    measure(text, size)
        .unwrap_or(text.chars().count() as f32 * size * 0.6)
        .ceil() as i32
}

/// The tabs' rects in the title row `title`, from its left.
fn tab_rects(title: Rect) -> Vec<Rect> {
    let mut x = title.loc.x;
    MachinesTab::ALL
        .iter()
        .map(|tab| {
            // As wide as its bold label: the tab shown is in bold.
            let bold = super::measure_bold(tab.label(), label_font_size()).map(|w| w.ceil() as i32);
            let w = bold.unwrap_or_else(|| text_w(tab.label(), label_font_size())) + 2 * TAB_PAD;
            let rect = Rectangle::new((x - TAB_PAD, title.loc.y).into(), (w, title.size.h).into());
            x += w;
            rect
        })
        .collect()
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

/// `text` wrapped to `width` at `size`, at most `MOST_LINES` lines.
fn wrap(text: &str, size: f32, width: i32) -> Vec<String> {
    let mut lines = super::features::wrap_all(text, size, width);
    lines.truncate(MOST_LINES);
    lines
}

/// The detail's lines: the problem's, then the how's.
fn detail_lines(d: &MachineDetailView, width: i32) -> (Vec<String>, Vec<String>) {
    let problem = (d.problem.as_deref()).map_or_else(Vec::new, |t| wrap(t, font_size(), width));
    let how = (d.how.as_deref()).map_or_else(Vec::new, |t| wrap(t, small_font_size(), width));
    (problem, how)
}

/// The edit form's lines under its fields: how far trying the address
/// got while it is tried, else what is wrong and what to do about it.
fn edit_lines(e: &MachineEditView, width: i32) -> [Vec<String>; 3] {
    let lines = |text: &Option<String>, size| {
        (text.as_deref()).map_or_else(Vec::new, |t| wrap(t, size, width))
    };
    if e.busy {
        [lines(&e.progress, font_size()), Vec::new(), Vec::new()]
    } else {
        [
            Vec::new(),
            lines(&e.error, font_size()),
            lines(&e.how, small_font_size()),
        ]
    }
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

/// How high the edit form is, under the heading.
fn edit_h(e: &MachineEditView, width: i32) -> i32 {
    let lines: usize = edit_lines(e, width).iter().map(Vec::len).sum();
    EDIT_TOP + edit_rows_h(e) + lines_h(lines) + buttons_h(&e.buttons)
}

/// How high the detail is without its runs (or its empty line).
fn detail_fixed(d: &MachineDetailView, width: i32) -> i32 {
    // The form takes the place of the facts, the problem and the
    // machine's buttons.
    let (upper, buttons) = match &d.edit {
        Some(e) => (edit_h(e, width), 0),
        None => {
            let (problem, how) = detail_lines(d, width);
            (
                d.facts.len() as i32 * fact_h() + lines_h(problem.len() + how.len()),
                buttons_h(&d.buttons),
            )
        }
    };
    DETAIL_TOP + head_h() + upper + SECTION_GAP + subhead_h() + buttons + PAD
}

/// How many list rows (machines and the add row) fit on an output of
/// `output`: at least one.
pub fn machines_shown(rows: usize, output: Size<i32, Logical>) -> usize {
    let room = body_room(output.h) - 2 * LIST_PAD + ROW_GAP;
    let fit = (room / (row_h() + ROW_GAP)).max(1) as usize;
    rows.min(fit).max(1)
}

/// How many runs fit in the detail on an output of `output`: at least one.
pub fn machine_runs_shown(view: &MachinesPanelView, output: Size<i32, Logical>) -> usize {
    let Some(d) = &view.detail else {
        return 1;
    };
    let (panel, _) = widths(output.w);
    let room = body_room(output.h) - detail_fixed(d, detail_inner(panel)) + ROW_GAP;
    let fit = (room / (row_h() + ROW_GAP)).max(1) as usize;
    d.runs.len().min(fit).max(1)
}

/// Where `buttons` go right-aligned on `row`, each as wide as its label.
fn run_buttons(row: Rect, buttons: &[String]) -> Vec<Rect> {
    let mut right = row.loc.x + row.size.w - ROW_INSET;
    let y = row.loc.y + (row_h() - run_button_h()) / 2;
    let mut rects: Vec<Rect> = (buttons.iter().rev())
        .map(|label| {
            let w = text_w(label, font_size()) + 2 * RUN_BUTTON_PAD;
            right -= w;
            let rect = Rectangle::new((right, y).into(), (w, run_button_h()).into());
            right -= RUN_BUTTON_GAP;
            rect
        })
        .collect();
    rects.reverse();
    rects
}

/// Where `labels`' buttons go in a row at `y`, ending at `right`, each as
/// wide as its label.
fn button_row(right: i32, y: i32, labels: &[String]) -> Vec<Rect> {
    let bw: Vec<i32> = labels.iter().map(|l| button_width(l)).collect();
    let all = bw.iter().sum::<i32>() + (bw.len() as i32 - 1).max(0) * QUIT_BUTTON_GAP;
    let mut bx = right - all;
    (bw.into_iter())
        .map(|w| {
            let rect = Rectangle::new((bx, y).into(), (w, quit_button()).into());
            bx += w + QUIT_BUTTON_GAP;
            rect
        })
        .collect()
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

/// Where the machines panel's parts go on an output of `output`: centred,
/// as tall as its list or its detail needs, at most the output's height;
/// the rows and runs past that scroll.
pub fn machines_layout(view: &MachinesPanelView, output: Size<i32, Logical>) -> MachinesLayout {
    let placing = view.tab == MachinesTab::Placement;
    let (width, list_w) = widths(output.w);
    let (list_w, inner) = match placing {
        true => (0, (width - 2 * PAD).max(1)),
        false => (list_w, detail_inner(width)),
    };
    let total = if placing { 0 } else { view.rows.len() + 1 };
    let shown = if placing {
        0
    } else {
        machines_shown(total, output)
    };
    let first = view.first.min(total - shown);
    let list_h = if placing {
        0
    } else {
        2 * LIST_PAD + stack_h(shown)
    };
    let (runs_total, runs_shown) = view.detail.as_ref().map_or((0, 0), |d| {
        let n = d.runs.len();
        (
            n,
            if n == 0 {
                0
            } else {
                machine_runs_shown(view, output)
            },
        )
    });
    let runs_first = view.runs_first.min(runs_total - runs_shown);
    let detail_h = match &view.detail {
        Some(d) => {
            let runs_h = if runs_shown == 0 {
                empty_h()
            } else {
                stack_h(runs_shown)
            };
            detail_fixed(d, inner) + runs_h
        }
        None => DETAIL_TOP + head_h() + PAD,
    };
    let body_h = list_h.max(detail_h);
    let height = (title_h() + body_h + footer_h()).min((output.h - 2 * MARGIN).max(1));
    let panel = Rectangle::new(
        (
            ((output.w - width) / 2).max(0),
            ((output.h - height) / 2).max(0),
        )
            .into(),
        (width, height).into(),
    );
    let (x, y) = (panel.loc.x, panel.loc.y);
    let title = Rectangle::new((x + PAD, y).into(), (width - 2 * PAD, title_h()).into());
    let body_top = y + title_h();
    let body_h = (height - title_h() - footer_h()).max(0);
    let list = Rectangle::new((x, body_top).into(), (list_w, body_h).into());
    let detail = Rectangle::new(
        (x + list_w, body_top).into(),
        (width - list_w, body_h).into(),
    );

    // The list.
    let scrolls = shown < total;
    let row_x = x + LIST_PAD;
    let row_w = list_w - 2 * LIST_PAD - if scrolls { BAR_ROOM } else { 0 };
    let rows_top = body_top + LIST_PAD;
    let rows = stack(row_x, rows_top, row_w.max(1), shown);
    let track = scrolls.then(|| {
        super::gutter_track(
            row_x + row_w + 1,
            Rectangle::new((row_x, rows_top).into(), (row_w, stack_h(shown)).into()),
        )
    });

    // The detail, top down.
    let dx = detail.loc.x + PAD;
    let line = |top: i32, h: i32| Rectangle::new((dx, top).into(), (inner, h).into());
    let mut top = body_top + DETAIL_TOP;
    let heading = line(top, head_h());
    top += head_h();
    let mut facts = Vec::new();
    let mut problem = Vec::new();
    let mut how = Vec::new();
    let mut runs_head = line(top, 0);
    let mut no_runs = None;
    let mut runs = Vec::new();
    let mut runs_buttons = Vec::new();
    let mut runs_track = None;
    let mut buttons = Vec::new();
    let mut edit_name = None;
    let mut edit_addresses = Vec::new();
    let mut edit_removes = Vec::new();
    let mut edit_add = None;
    let mut edit_buttons = Vec::new();
    let mut edit_labels = Vec::new();
    let mut edit_progress = Vec::new();
    let mut edit_error = Vec::new();
    let mut edit_how = Vec::new();
    if let Some(d) = &view.detail {
        let (texts, outs) = if let Some(e) = &d.edit {
            // The form, its rows as the connect dialog's: a label, then a
            // field; the addresses' after the name's, each with its × on
            // two or more, then the row adding one.
            top += EDIT_TOP;
            let field_x = dx + EDIT_LABEL_W;
            let field_w = (inner - EDIT_LABEL_W).max(1);
            let label =
                |top: i32| Rectangle::new((dx, top).into(), (EDIT_LABEL_W, quit_button()).into());
            edit_labels.push(label(top));
            edit_name = Some(Rectangle::new(
                (field_x, top).into(),
                (field_w, quit_button()).into(),
            ));
            top += quit_button();
            // Shortened for the × on two or more, while tried too: the
            // fields stay where they were.
            let several = e.addresses.len() > 1;
            let address_w = if several {
                (field_w - REMOVE_W - REMOVE_GAP).max(1)
            } else {
                field_w
            };
            for i in 0..e.addresses.len() {
                top += QUIT_LINE_GAP;
                if i == 0 {
                    edit_labels.push(label(top));
                }
                edit_addresses.push(Rectangle::new(
                    (field_x, top).into(),
                    (address_w, quit_button()).into(),
                ));
                edit_removes.push((several && !e.busy).then(|| {
                    Rectangle::new(
                        (field_x + field_w - REMOVE_W, top).into(),
                        (REMOVE_W, quit_button()).into(),
                    )
                }));
                top += quit_button();
            }
            if !e.busy {
                top += ADD_GAP;
                edit_add = Some(Rectangle::new(
                    (field_x, top).into(),
                    (field_w, add_h()).into(),
                ));
                top += add_h();
            }
            let [progress_lines, error_lines, how_lines] = edit_lines(e, inner);
            (
                vec![progress_lines, error_lines, how_lines],
                vec![&mut edit_progress, &mut edit_error, &mut edit_how],
            )
        } else {
            for _ in &d.facts {
                facts.push(line(top, fact_h()));
                top += fact_h();
            }
            let (problem_lines, how_lines) = detail_lines(d, inner);
            (vec![problem_lines, how_lines], vec![&mut problem, &mut how])
        };
        if texts.iter().any(|t| !t.is_empty()) {
            top += SECTION_GAP / 2;
        }
        for (lines, out) in texts.into_iter().zip(outs) {
            for text in lines {
                out.push((text, line(top, line_h())));
                top += line_h();
            }
        }
        if let Some(e) = d.edit.as_ref().filter(|e| !e.buttons.is_empty()) {
            top += BUTTONS_GAP;
            edit_buttons = button_row(dx + inner, top, &e.buttons);
            top += quit_button();
        }
        top += SECTION_GAP;
        runs_head = line(top, subhead_h());
        top += subhead_h();
        if runs_shown == 0 {
            no_runs = Some(line(top, empty_h()));
        } else {
            let scrolls = runs_shown < runs_total;
            let run_w = inner - if scrolls { BAR_ROOM } else { 0 };
            runs = stack(dx, top, run_w, runs_shown);
            runs_buttons = (runs.iter())
                .zip(&d.runs[runs_first..])
                .map(|(row, run)| run_buttons(*row, &run.buttons))
                .collect();
            runs_track = scrolls.then(|| {
                super::gutter_track(
                    dx + run_w + 1,
                    Rectangle::new((dx, top).into(), (run_w, stack_h(runs_shown)).into()),
                )
            });
        }
        if d.edit.is_none() {
            let by = detail.loc.y + detail.size.h - PAD - quit_button();
            buttons = button_row(dx + inner, by, &d.buttons);
        }
    }

    let footer = Rectangle::new(
        (x, y + height - footer_h()).into(),
        (width, footer_h()).into(),
    );
    let hints_rect = Rectangle::new(
        (x + PAD, footer.loc.y + (footer_h() - hints_height()) / 2).into(),
        (width - 2 * PAD, hints_height()).into(),
    );
    MachinesLayout {
        edit_name,
        edit_addresses,
        edit_removes,
        edit_add,
        edit_buttons,
        edit_labels,
        edit_progress,
        edit_error,
        edit_how,
        panel,
        title,
        list,
        first,
        rows,
        track,
        detail,
        heading,
        facts,
        problem,
        how,
        runs_head,
        no_runs,
        runs_first,
        runs,
        run_buttons: runs_buttons,
        runs_track,
        buttons,
        footer,
        hints: hint_spots(&hint_strs(&view.hints), hints_rect),
        tabs: tab_rects(title),
    }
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

/// Paint `dot` still at `spot`.
fn paint_dot(c: &mut Canvas, spot: Rect, dot: Dot, scale: f64, p: &Palette) {
    let d = DOT as f32 * scale as f32;
    icon_sdf(c, spot, scale, dot.color(p), |x, y| dot_shape(dot, x, y, d));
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

impl Painter {
    /// `text` in `rect` (buffer coordinates), from its left, cut with "…"
    /// at its right.
    #[allow(clippy::too_many_arguments)]
    fn line_in(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        rect: Rect,
        bold: bool,
        scale: f64,
        color: Rgb,
    ) {
        let (x, end) = phys(rect, scale);
        if bold {
            self.bold_text(c, text, size, x, end, band(rect, scale), scale, color);
        } else {
            self.text(c, text, size, x, end, band(rect, scale), scale, color);
        }
    }

    /// A two-line row in `row` (buffer coordinates): `dot`, `title` and
    /// under it `detail` in `detail_color`, ending at `end`.
    #[allow(clippy::too_many_arguments)]
    fn two_lines(
        &self,
        c: &mut Canvas,
        row: Rect,
        end: i32,
        dot: Dot,
        (title, bold): (&str, bool),
        (detail, detail_color): (&str, Rgb),
        scale: f64,
        p: &Palette,
    ) {
        paint_dot(c, row_dot(row), dot, scale, p);
        let text_x = row.loc.x + ROW_INSET + ROW_DOT + DOT_GAP;
        let w = (end - text_x).max(1);
        let first = Rectangle::new(
            (text_x, row.loc.y + top_line().0).into(),
            (w, top_line().1).into(),
        );
        self.line_in(c, title, font_size(), first, bold, scale, p.text);
        let second = Rectangle::new(
            (text_x, row.loc.y + low_line().0).into(),
            (w, low_line().1).into(),
        );
        self.line_in(
            c,
            detail,
            detail_font_size(),
            second,
            false,
            scale,
            detail_color,
        );
    }

    /// The machines panel on an output of `output`, inside a margin of
    /// `SHADOW` holding its shadow.
    #[cfg(test)]
    pub(super) fn machines_panel(
        &self,
        view: &MachinesPanelView,
        output: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        self.machines_panel_in(view, &machines_layout(view, output), scale, p)
    }

    /// The machines panel showing `view`, laid out as `layout`.
    pub(super) fn machines_panel_in(
        &self,
        view: &MachinesPanelView,
        layout: &MachinesLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let by = Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y));
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let border = px(1).max(1);

        // The tabs: the one shown in the text colour, the other muted until
        // the pointer is on it.
        for (i, (tab, rect)) in MachinesTab::ALL.iter().zip(&layout.tabs).enumerate() {
            let shown = *tab == view.tab;
            let lit = view.hover == Some(MachinesHit::Tab(i));
            let rect = shift(*rect);
            let label = Rectangle::new(
                (rect.loc.x + TAB_PAD, rect.loc.y).into(),
                ((rect.size.w - 2 * TAB_PAD).max(1), rect.size.h).into(),
            );
            let colour = if shown || lit { p.text } else { p.muted };
            self.line_in(
                &mut c,
                tab.label(),
                label_font_size(),
                label,
                shown,
                scale,
                colour,
            );
        }
        // The lines under the title, over the hints, and between the list
        // and the detail.
        let across = |c: &mut Canvas, y: i32| {
            c.fill(
                px(SHADOW) + border,
                y,
                px(panel.size.w) - 2 * border,
                border,
                p.border_variant,
            );
        };
        let list = shift(layout.list);
        across(&mut c, px(list.loc.y) - border);
        across(&mut c, px(shift(layout.footer).loc.y));
        if list.size.w > 0 {
            c.fill(
                px(list.loc.x + list.size.w) - border,
                px(list.loc.y),
                border,
                px(list.size.h),
                p.border_variant,
            );
        }

        let hints: Vec<(usize, Rect)> = layout.hints.iter().map(|(i, r)| (*i, shift(*r))).collect();
        let hint_hover = match view.hover {
            Some(MachinesHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(
            &mut c,
            &hint_strs(&view.hints),
            &hints,
            hint_hover,
            scale,
            p,
        );

        self.machines_list(&mut c, view, layout, &shift, scale, p);
        match &view.detail {
            Some(d) => self.machine_detail(&mut c, view, d, layout, &shift, scale, p),
            None => self.line_in(
                &mut c,
                ADD_NOTE,
                font_size(),
                shift(layout.heading),
                false,
                scale,
                p.muted,
            ),
        }
        c.into_buffer(false)
    }

    /// The machines panel's list, its rows shifted into `c` by `shift`.
    fn machines_list(
        &self,
        c: &mut Canvas,
        view: &MachinesPanelView,
        layout: &MachinesLayout,
        shift: &dyn Fn(Rect) -> Rect,
        scale: f64,
        p: &Palette,
    ) {
        if let Some(track) = layout.track {
            let bar = ListBar {
                down: layout.first as f64,
                total: (view.rows.len() + 1) as f64,
            };
            if let Some(thumb) = Thumb::of(shift(track), layout.rows.len() as f64, bar) {
                self.thumb_in(c, &thumb, scale, p);
            }
        }
        let on_list = view.focus == MachinesFocus::List;
        for (k, row) in layout.rows.iter().enumerate() {
            let i = layout.first + k;
            let row = shift(*row);
            let lit = view.hover == Some(MachinesHit::Row(i));
            let selected = view.selected == i;
            // Selected while the keyboard is in the detail: lit as a
            // hovered row, so the detail's own cursor stands out.
            let ground = match (selected, on_list) {
                (true, true) => (true, 0.0),
                (true, false) => (false, 1.0),
                _ => (false, if lit { 1.0 } else { 0.0 }),
            };
            self.row_highlight(c, row, ground, scale, p);
            let end = row.loc.x + row.size.w - ROW_INSET;
            let Some(machine) = view.rows.get(i) else {
                // The add row.
                let plus = Rectangle::new(
                    (row.loc.x + ROW_INSET, row.loc.y).into(),
                    (ROW_DOT, row_h()).into(),
                );
                self.centered(c, "+", font_size(), plus, scale, p.muted);
                let text_x = row.loc.x + ROW_INSET + ROW_DOT + DOT_GAP;
                let label = Rectangle::new(
                    (text_x, row.loc.y).into(),
                    ((end - text_x).max(1), row_h()).into(),
                );
                self.line_in(c, ADD_LABEL, font_size(), label, false, scale, p.text);
                continue;
            };
            let detail = if machine.armed {
                ("Press Del again".to_owned(), p.error)
            } else if machine.address.is_empty() {
                (machine.state.clone(), p.muted)
            } else {
                (
                    format!("{} \u{b7} {}", machine.address, machine.state),
                    p.muted,
                )
            };
            self.two_lines(
                c,
                row,
                end,
                machine.dot,
                (&machine.name, true),
                (&detail.0, detail.1),
                scale,
                p,
            );
        }
    }

    /// The selected machine's detail, shifted into `c` by `shift`.
    #[allow(clippy::too_many_arguments)]
    fn machine_detail(
        &self,
        c: &mut Canvas,
        view: &MachinesPanelView,
        d: &MachineDetailView,
        layout: &MachinesLayout,
        shift: &dyn Fn(Rect) -> Rect,
        scale: f64,
        p: &Palette,
    ) {
        let heading = shift(layout.heading);
        let spot = Rectangle::new(
            (
                heading.loc.x + (ROW_DOT - DOT) / 2,
                heading.loc.y + (head_h() - DOT) / 2,
            )
                .into(),
            (DOT, DOT).into(),
        );
        let name_x = match view.tab {
            MachinesTab::Machines => {
                paint_dot(c, spot, d.dot, scale, p);
                heading.loc.x + ROW_DOT + DOT_GAP
            }
            MachinesTab::Placement => heading.loc.x,
        };
        let name = Rectangle::new(
            (name_x, heading.loc.y).into(),
            ((heading.loc.x + heading.size.w - name_x).max(1), head_h()).into(),
        );
        self.line_in(c, &d.name, label_font_size(), name, true, scale, p.text);
        if let Some(e) = &d.edit {
            self.machine_edit(c, view, e, layout, shift, scale, p);
        }
        for (i, (fact, rect)) in d.facts.iter().zip(&layout.facts).enumerate() {
            let color = if i == 0 { p.text } else { p.muted };
            self.line_in(
                c,
                fact,
                small_font_size(),
                shift(*rect),
                false,
                scale,
                color,
            );
        }
        for (text, rect) in &layout.problem {
            self.line_in(c, text, font_size(), shift(*rect), false, scale, p.error);
        }
        for (text, rect) in &layout.how {
            self.line_in(
                c,
                text,
                small_font_size(),
                shift(*rect),
                false,
                scale,
                p.muted,
            );
        }
        let head = shift(layout.runs_head);
        let head_text = match view.tab {
            MachinesTab::Machines => RUNS_HEAD,
            MachinesTab::Placement => STAGES_HEAD,
        };
        self.line_in(c, head_text, small_font_size(), head, true, scale, p.muted);
        if let Some(rect) = layout.no_runs {
            self.line_in(
                c,
                &d.no_runs,
                font_size(),
                shift(rect),
                false,
                scale,
                p.muted,
            );
        }
        if let Some(track) = layout.runs_track {
            let bar = ListBar {
                down: layout.runs_first as f64,
                total: d.runs.len() as f64,
            };
            if let Some(thumb) = Thumb::of(shift(track), layout.runs.len() as f64, bar) {
                self.thumb_in(c, &thumb, scale, p);
            }
        }
        for (k, (row, buttons)) in layout.runs.iter().zip(&layout.run_buttons).enumerate() {
            let r = layout.runs_first + k;
            let Some(run) = d.runs.get(r) else {
                continue;
            };
            let row = shift(*row);
            let lit = matches!(
                view.hover,
                Some(MachinesHit::Run(h) | MachinesHit::RunButton(h, _)) if h == r
            );
            let focused = matches!(view.focus, MachinesFocus::Run(f, _) if f == r);
            self.row_highlight(c, row, (focused, if lit { 1.0 } else { 0.0 }), scale, p);
            let end = buttons
                .first()
                .map_or(row.loc.x + row.size.w - ROW_INSET, |b| {
                    shift(*b).loc.x - RUN_BUTTON_GAP
                });
            self.two_lines(
                c,
                row,
                end,
                run.dot,
                (&run.title, false),
                (&run.detail, p.muted),
                scale,
                p,
            );
            for (b, (rect, label)) in buttons.iter().zip(&run.buttons).enumerate() {
                let hovered = view.hover == Some(MachinesHit::RunButton(r, b));
                let on = view.focus == MachinesFocus::Run(r, b);
                self.button(c, label, shift(*rect), (hovered, on), false, scale, p);
            }
        }
        if d.edit.is_some() {
            return;
        }
        let n = d.buttons.len();
        for (b, (rect, label)) in layout.buttons.iter().zip(&d.buttons).enumerate() {
            let hovered = view.hover == Some(MachinesHit::Button(b));
            let on = view.focus == MachinesFocus::Button(b);
            self.button(
                c,
                label,
                shift(*rect),
                (hovered, on),
                button_style(label, b, n),
                scale,
                p,
            );
        }
    }
}

impl Painter {
    /// The form editing the machine's name and address, shifted into `c`
    /// by `shift`: its rows as the connect dialog's, the lines under them,
    /// its buttons.
    #[allow(clippy::too_many_arguments)]
    fn machine_edit(
        &self,
        c: &mut Canvas,
        view: &MachinesPanelView,
        e: &MachineEditView,
        layout: &MachinesLayout,
        shift: &dyn Fn(Rect) -> Rect,
        scale: f64,
        p: &Palette,
    ) {
        let address_label = if e.addresses.len() > 1 {
            ADDRESSES_LABEL
        } else {
            ADDRESS_LABEL
        };
        for (label, rect) in [NAME_LABEL, address_label].iter().zip(&layout.edit_labels) {
            self.line_in(c, label, font_size(), shift(*rect), false, scale, p.muted);
        }
        let name = (
            layout.edit_name,
            &e.name,
            NAME_HINT,
            MachinesFocus::EditName,
        );
        let addresses = (layout.edit_addresses.iter().zip(&e.addresses).enumerate()).map(
            |(i, (rect, line))| {
                (
                    Some(*rect),
                    line,
                    ADDRESS_HINT,
                    MachinesFocus::EditAddress(i),
                )
            },
        );
        for (rect, line, hint, focus) in std::iter::once(name).chain(addresses) {
            let Some(rect) = rect.map(shift) else {
                continue;
            };
            if e.busy && !line.is_empty() {
                // Waiting while the address is tried: the field's text
                // muted, no caret.
                let empty = crate::ui::text_field::Line::default();
                self.field(c, &empty, "", rect, false, scale, p);
                let (x, end) = super::field_text(rect, scale);
                self.text(
                    c,
                    line,
                    font_size(),
                    x,
                    end,
                    band(rect, scale),
                    scale,
                    p.muted,
                );
            } else {
                let focused = !e.busy && view.focus == focus;
                self.field(c, line, hint, rect, focused, scale, p);
            }
        }
        let s = scale as f32;
        for (i, rect) in layout.edit_removes.iter().enumerate() {
            let Some(rect) = rect.map(shift) else {
                continue;
            };
            // As a pane bar's ×: muted, lit in a round pill under the
            // pointer.
            let hovered = view.hover == Some(MachinesHit::EditRemoveAddress(i));
            if hovered {
                let side = (rect.size.w.min(rect.size.h) - 4).max(0);
                let pill = Rectangle::new(
                    (
                        rect.loc.x + (rect.size.w - side) / 2,
                        rect.loc.y + (rect.size.h - side) / 2,
                    )
                        .into(),
                    (side, side).into(),
                );
                let (x, y, w, h) = rect_px(pill, scale);
                c.rounded(x, y, w, h, w.min(h) / 2.0, p.selected);
            }
            let color = if hovered { p.text } else { p.muted };
            icon_sdf(c, rect, scale, color, |x, y| cross(x, y, 0.8 * s));
        }
        if let Some(row) = layout.edit_add.map(shift) {
            // As the list's add row: muted, lit under the pointer.
            let lit = view.hover == Some(MachinesHit::EditAddAddress);
            self.row_highlight(c, row, (false, if lit { 1.0 } else { 0.0 }), scale, p);
            let plus = Rectangle::new(
                (row.loc.x + ROW_INSET, row.loc.y).into(),
                (ROW_DOT, row.size.h).into(),
            );
            self.centered(c, "+", font_size(), plus, scale, p.muted);
            let text_x = row.loc.x + ROW_INSET + ROW_DOT + DOT_GAP;
            let label = Rectangle::new(
                (text_x, row.loc.y).into(),
                (
                    (row.loc.x + row.size.w - ROW_INSET - text_x).max(1),
                    row.size.h,
                )
                    .into(),
            );
            let color = if lit { p.text } else { p.muted };
            self.line_in(c, ADD_ADDRESS, font_size(), label, false, scale, color);
        }
        let lines = [
            (&layout.edit_progress, font_size(), p.muted),
            (&layout.edit_error, font_size(), p.error),
            (&layout.edit_how, small_font_size(), p.muted),
        ];
        for (lines, size, color) in lines {
            for (text, rect) in lines {
                self.line_in(c, text, size, shift(*rect), false, scale, color);
            }
        }
        let n = e.buttons.len();
        for (b, (rect, label)) in layout.edit_buttons.iter().zip(&e.buttons).enumerate() {
            let hovered = view.hover == Some(MachinesHit::EditButton(b));
            let on = view.focus == MachinesFocus::EditButton(b);
            self.button(
                c,
                label,
                shift(*rect),
                (hovered, on),
                edit_button_style(b, n, e.busy),
                scale,
                p,
            );
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::inside;

    fn row(name: &str) -> MachineRowView {
        MachineRowView {
            name: name.to_owned(),
            address: format!("ana@{name}"),
            state: "connected".to_owned(),
            dot: Dot::Done,
            armed: false,
        }
    }

    fn run(i: usize) -> MachineRunView {
        MachineRunView {
            title: format!("feature-{i} \u{b7} Build agent"),
            detail: "Claude \u{b7} working \u{b7} 12m".to_owned(),
            dot: Dot::Working,
            buttons: vec!["Show".to_owned(), "Stop".to_owned()],
        }
    }

    fn view(machines: usize, runs: usize) -> MachinesPanelView {
        MachinesPanelView {
            tab: MachinesTab::Machines,
            rows: (0..machines).map(|i| row(&format!("box-{i}"))).collect(),
            selected: 0,
            first: 0,
            detail: Some(MachineDetailView {
                name: "box-0".to_owned(),
                dot: Dot::Done,
                facts: vec![
                    "ana@box-0".to_owned(),
                    "up 2h \u{b7} herdr 0.9.3 \u{b7} load 1.2 / 8".to_owned(),
                ],
                problem: None,
                how: None,
                runs: (0..runs).map(run).collect(),
                no_runs: "Nothing runs there".to_owned(),
                buttons: vec!["Remove".to_owned(), "Disconnect".to_owned()],
                edit: None,
            }),
            focus: MachinesFocus::List,
            runs_first: 0,
            hover: None,
            hints: vec![
                ("Tab".to_owned(), "next".to_owned()),
                ("Esc".to_owned(), "close".to_owned()),
            ],
        }
    }

    fn mid(r: Rect) -> Point<f64, Logical> {
        Point::from((
            r.loc.x as f64 + r.size.w as f64 / 2.0,
            r.loc.y as f64 + r.size.h as f64 / 2.0,
        ))
    }

    /// Every part inside the panel, the list's left of the detail's.
    fn fits(l: &MachinesLayout, output: Size<i32, Logical>) {
        let screen = Rectangle::new((0, 0).into(), output);
        assert!(inside(screen, l.panel), "{:?} on {output:?}", l.panel);
        assert!(l.panel.loc.x >= MARGIN && l.panel.loc.y >= MARGIN);
        for r in l.rows.iter().chain(l.track.iter()) {
            assert!(inside(l.list, *r), "{r:?} out of {:?}", l.list);
        }
        let parts = (l.runs.iter())
            .chain(l.run_buttons.iter().flatten())
            .chain(l.runs_track.iter())
            .chain(&l.buttons)
            .chain(&l.facts)
            .chain(std::iter::once(&l.heading));
        for r in parts {
            assert!(inside(l.detail, *r), "{r:?} out of {:?}", l.detail);
        }
        for (k, buttons) in l.run_buttons.iter().enumerate() {
            for b in buttons {
                assert!(inside(l.runs[k], *b));
            }
        }
        if let (Some(last), Some(b)) = (l.runs.last(), l.buttons.first()) {
            assert!(last.loc.y + last.size.h <= b.loc.y);
        }
        for (_, h) in &l.hints {
            assert!(inside(l.footer, *h));
        }
    }

    #[test]
    fn it_fits_a_small_output_and_a_large_one() {
        for output in [(870, 600).into(), (1920, 1080).into()] {
            let l = machines_layout(&view(3, 3), output);
            fits(&l, output);
            assert!(l.panel.size.w <= PANEL_WIDTH);
            assert_eq!(l.rows.len(), 4);
            assert_eq!(l.runs.len(), 3);
            assert!(l.track.is_none() && l.runs_track.is_none());
            // Centred.
            assert_eq!(l.panel.loc.x, (output.w - l.panel.size.w) / 2);
        }
        let narrow: Size<i32, Logical> = (870, 600).into();
        let l = machines_layout(&view(3, 3), narrow);
        assert_eq!(l.panel.size.w, 870 - 2 * MARGIN);
        let wide = machines_layout(&view(3, 3), (1920, 1080).into());
        assert_eq!(wide.panel.size.w, PANEL_WIDTH);
        assert_eq!(wide.list.size.w, LIST_W);
        // As tall as it needs, no more.
        assert!(wide.panel.size.h < 1080 - 2 * MARGIN);
    }

    #[test]
    fn hits_map_rows_buttons_hints_and_the_add_row() {
        let mut v = view(30, 20);
        v.first = 10;
        v.runs_first = 5;
        let output = (870, 600).into();
        let l = machines_layout(&v, output);
        fits(&l, output);
        assert_eq!(l.first, 10);
        assert_eq!(l.runs_first, 5);
        assert_eq!(l.hit(mid(l.rows[0])), Some(MachinesHit::Row(10)));
        assert_eq!(l.hit(mid(l.rows[2])), Some(MachinesHit::Row(12)));
        let run = l.runs[1];
        let off = Point::from((run.loc.x as f64 + 3.0, run.loc.y as f64 + 3.0));
        assert_eq!(l.hit(off), Some(MachinesHit::Run(6)));
        assert_eq!(
            l.hit(mid(l.run_buttons[1][1])),
            Some(MachinesHit::RunButton(6, 1))
        );
        assert_eq!(l.hit(mid(l.buttons[1])), Some(MachinesHit::Button(1)));
        let (i, hint) = l.hints[1];
        assert_eq!(l.hit(mid(hint)), Some(MachinesHit::Hint(i)));
        assert_eq!(l.hit(mid(l.title)), Some(MachinesHit::Panel));
        assert_eq!(l.hit(Point::from((2.0, 2.0))), None);
        // Every press is among the controls.
        let controls = l.controls();
        for r in l
            .rows
            .iter()
            .chain(&l.buttons)
            .chain(l.run_buttons.iter().flatten())
        {
            assert!(controls.contains(r));
        }

        // Scrolled to the end, the add row shows last and is hit as
        // `rows.len()`.
        v.first = usize::MAX;
        let l = machines_layout(&v, output);
        let add = *l.rows.last().unwrap();
        assert_eq!(l.hit(mid(add)), Some(MachinesHit::Row(30)));
    }

    #[test]
    fn scrolling_clamps_to_what_shows() {
        let output: Size<i32, Logical> = (870, 600).into();
        let mut v = view(40, 30);
        v.first = 1000;
        v.runs_first = 1000;
        let l = machines_layout(&v, output);
        let shown = machines_shown(41, output);
        assert!(shown < 41 && l.track.is_some());
        assert_eq!(l.rows.len(), shown);
        assert_eq!(l.first, 41 - shown);
        let runs = machine_runs_shown(&v, output);
        assert!(runs < 30 && l.runs_track.is_some());
        assert_eq!(l.runs.len(), runs);
        assert_eq!(l.runs_first, 30 - runs);
        // Everything fits all the same.
        fits(&l, output);
        assert!(l.panel.size.h <= 600 - 2 * MARGIN);
        // A list that all shows doesn't scroll.
        v = view(2, 0);
        v.first = 5;
        v.runs_first = 5;
        let l = machines_layout(&v, output);
        assert_eq!((l.first, l.runs_first), (0, 0));
        assert!(l.runs.is_empty() && l.no_runs.is_some());
        assert_eq!(machines_shown(0, output), 1);
    }

    #[test]
    fn many_runs_scroll_and_a_tiny_output_shows_one_of_each() {
        let output: Size<i32, Logical> = (1920, 1080).into();
        let mut v = view(2, 60);
        v.runs_first = 20;
        let l = machines_layout(&v, output);
        assert!(l.runs.len() < 60 && l.runs_track.is_some());
        assert_eq!(l.runs_first, 20);
        assert_eq!(l.hit(mid(l.runs[0])), Some(MachinesHit::Run(20)));
        fits(&l, output);
        let tiny: Size<i32, Logical> = (400, 200).into();
        assert_eq!(machines_shown(10, tiny), 1);
        assert_eq!(machine_runs_shown(&v, tiny), 1);
    }

    #[test]
    fn the_add_row_has_no_detail_and_problems_wrap() {
        let output: Size<i32, Logical> = (870, 600).into();
        let mut v = view(1, 0);
        v.selected = 1;
        v.detail = None;
        let l = machines_layout(&v, output);
        assert!(l.buttons.is_empty() && l.runs.is_empty() && l.no_runs.is_none());
        assert_eq!(l.hit(mid(l.rows[1])), Some(MachinesHit::Row(1)));
        let mut v = view(1, 0);
        if let Some(d) = v.detail.as_mut() {
            d.problem = Some("It didn't accept any of your SSH keys. ".repeat(4));
            d.how = Some("Add a key with ssh-copy-id ana@box-0.".to_owned());
        }
        let l = machines_layout(&v, output);
        assert!(l.problem.len() > 1 && l.problem.len() <= MOST_LINES);
        assert_eq!(l.how.len(), 1);
        let below = l.how[0].1.loc.y > l.problem.last().unwrap().1.loc.y;
        assert!(below && l.runs_head.loc.y > l.how[0].1.loc.y);
        fits(&l, output);
    }

    fn editing(runs: usize, busy: bool, error: bool) -> MachinesPanelView {
        addresses(runs, busy, error, 1)
    }

    /// The form with `n` addresses: "ana@box-0", "ana@box-0-1"...
    fn addresses(runs: usize, busy: bool, error: bool, n: usize) -> MachinesPanelView {
        let mut v = view(3, runs);
        if let Some(d) = v.detail.as_mut() {
            d.edit = Some(MachineEditView {
                name: "box-0".into(),
                addresses: (0..n)
                    .map(|i| match i {
                        0 => "ana@box-0".into(),
                        _ => format!("ana@box-0-{i}").as_str().into(),
                    })
                    .collect(),
                error: error.then(|| "That address reaches another machine. ".repeat(4)),
                how: error.then(|| "Check the address.".to_owned()),
                progress: busy.then(|| "SSH reached, looking around\u{2026}".to_owned()),
                buttons: if busy {
                    vec!["Stop".to_owned()]
                } else {
                    vec!["Cancel".to_owned(), "Save".to_owned()]
                },
                busy,
            });
        }
        v.focus = MachinesFocus::EditAddress(0);
        v
    }

    /// The form's parts inside the detail, top down: fields, lines,
    /// buttons, then the runs.
    fn form_fits(l: &MachinesLayout) {
        let (name, address) = (l.edit_name.unwrap(), l.edit_addresses[0]);
        let last = *l.edit_addresses.last().unwrap();
        let parts = (std::iter::once(name))
            .chain(l.edit_addresses.iter().copied())
            .chain(l.edit_removes.iter().flatten().copied())
            .chain(l.edit_add)
            .chain(l.edit_labels.iter().copied())
            .chain(l.edit_buttons.iter().copied())
            .chain(
                (l.edit_progress.iter())
                    .chain(&l.edit_error)
                    .map(|(_, r)| *r),
            )
            .chain(l.edit_how.iter().map(|(_, r)| *r));
        for r in parts {
            assert!(inside(l.detail, r), "{r:?} out of {:?}", l.detail);
        }
        assert!(l.heading.loc.y + l.heading.size.h <= name.loc.y);
        assert!(name.loc.y + name.size.h <= address.loc.y);
        assert_eq!(
            (name.size.h, address.size.h),
            (quit_button(), quit_button())
        );
        assert_eq!(l.edit_removes.len(), l.edit_addresses.len());
        // The addresses one under the other in the name's column, each ×
        // right of its field, at the name's right end.
        let mut above = name.loc.y + name.size.h;
        for (field, remove) in l.edit_addresses.iter().zip(&l.edit_removes) {
            assert_eq!(field.loc.x, name.loc.x);
            assert!(field.loc.y >= above);
            above = field.loc.y + field.size.h;
            match remove {
                Some(x) => {
                    assert!(field.loc.x + field.size.w <= x.loc.x);
                    assert_eq!(x.loc.x + x.size.w, name.loc.x + name.size.w);
                    assert_eq!((x.loc.y, x.size.h), (field.loc.y, field.size.h));
                }
                None => assert!(field.loc.x + field.size.w <= name.loc.x + name.size.w),
            }
        }
        if let Some(add) = l.edit_add {
            assert!(add.loc.y >= last.loc.y + last.size.h);
            assert_eq!(add.loc.x, name.loc.x);
            above = add.loc.y + add.size.h;
        }
        let lines = (l.edit_progress.iter())
            .chain(&l.edit_error)
            .chain(&l.edit_how);
        for (_, r) in lines {
            assert!(r.loc.y >= above);
            above = r.loc.y + r.size.h;
        }
        for b in &l.edit_buttons {
            assert!(b.loc.y >= above);
            assert!(b.loc.y + b.size.h <= l.runs_head.loc.y);
        }
        // Right-aligned with the fields.
        if let Some(last) = l.edit_buttons.last() {
            assert_eq!(last.loc.x + last.size.w, name.loc.x + name.size.w);
        }
        // The form takes the place of the facts, the problem and the
        // machine's buttons.
        assert!(l.facts.is_empty() && l.problem.is_empty() && l.how.is_empty());
        assert!(l.buttons.is_empty());
    }

    #[test]
    fn the_edit_form_fits_a_small_output_and_a_large_one() {
        for output in [(870, 600).into(), (1920, 1080).into()] {
            for (busy, error) in [(false, false), (true, false), (false, true)] {
                let v = editing(3, busy, error);
                let l = machines_layout(&v, output);
                fits(&l, output);
                form_fits(&l);
                assert_eq!(l.runs.len(), 3);
                assert_eq!(l.edit_buttons.len(), if busy { 1 } else { 2 });
                assert_eq!(l.edit_progress.len(), usize::from(busy));
                if error {
                    assert!(l.edit_error.len() > 1 && l.edit_error.len() <= MOST_LINES);
                    assert_eq!(l.edit_how.len(), 1);
                } else {
                    assert!(l.edit_error.is_empty() && l.edit_how.is_empty());
                }
            }
            // The panel grows to fit the form, capped by the output.
            let shut = machines_layout(&view(3, 3), output);
            let open = machines_layout(&editing(3, false, true), output);
            assert!(open.panel.size.h > shut.panel.size.h);
            let many = machines_layout(&editing(40, false, true), output);
            fits(&many, output);
            form_fits(&many);
            assert!(many.runs_track.is_some());
            assert!(many.panel.size.h <= output.h - 2 * MARGIN);
        }
    }

    #[test]
    fn hits_map_the_edit_form() {
        let output = (870, 600).into();
        let l = machines_layout(&editing(2, false, true), output);
        let name = l.edit_name.unwrap();
        let address = l.edit_addresses[0];
        assert_eq!(l.hit(mid(name)), Some(MachinesHit::EditName));
        assert_eq!(l.hit(mid(address)), Some(MachinesHit::EditAddress(0)));
        // A label goes to its field.
        assert_eq!(l.hit(mid(l.edit_labels[0])), Some(MachinesHit::EditName));
        assert_eq!(
            l.hit(mid(l.edit_labels[1])),
            Some(MachinesHit::EditAddress(0))
        );
        assert_eq!(
            l.hit(mid(l.edit_buttons[1])),
            Some(MachinesHit::EditButton(1))
        );
        assert_eq!(l.hit(mid(l.runs[0])), Some(MachinesHit::Run(0)));
        assert_eq!(l.hit(mid(l.edit_error[0].1)), Some(MachinesHit::Panel));
        let controls = l.controls();
        for r in l.edit_buttons.iter().chain([&name, &address]) {
            assert!(controls.contains(r));
        }
        // Shut, the form is nowhere.
        let l = machines_layout(&view(2, 2), output);
        assert!(l.edit_name.is_none() && l.edit_addresses.is_empty());
        assert!(l.edit_buttons.is_empty() && l.edit_labels.is_empty());
    }

    #[test]
    fn the_caret_goes_in_the_focused_field_and_nowhere_while_busy() {
        let output: Size<i32, Logical> = (870, 600).into();
        let mut v = editing(1, false, false);
        let l = machines_layout(&v, output);
        let spot = machines_panel_field(&v, &machines_layout(&v, output), 2.0).unwrap();
        assert_eq!(spot.area, l.edit_addresses[0]);
        assert_eq!(spot.line, "ana@box-0");
        assert_eq!(spot.text, super::super::field_text(spot.area, 2.0));
        v.focus = MachinesFocus::EditName;
        let spot = machines_panel_field(&v, &machines_layout(&v, output), 1.0).unwrap();
        assert_eq!(spot.area, l.edit_name.unwrap());
        assert_eq!(spot.line, "box-0");
        v.focus = MachinesFocus::EditButton(0);
        assert!(machines_panel_field(&v, &machines_layout(&v, output), 1.0).is_none());
        let mut v = editing(1, true, false);
        assert!(machines_panel_field(&v, &machines_layout(&v, output), 1.0).is_none());
        v.focus = MachinesFocus::EditName;
        assert!(machines_panel_field(&v, &machines_layout(&v, output), 1.0).is_none());
        // Shut: none.
        let mut v = view(1, 1);
        v.focus = MachinesFocus::EditName;
        assert!(machines_panel_field(&v, &machines_layout(&v, output), 1.0).is_none());
    }

    #[test]
    fn one_two_and_five_addresses_fit_a_small_output_and_a_large_one() {
        let outputs: [Size<i32, Logical>; 2] = [(870, 600).into(), (1920, 1080).into()];
        for output in outputs {
            let mut tall = 0;
            for n in [1, 2, 5] {
                for (busy, error) in [(false, false), (true, false), (false, true)] {
                    // Five addresses under a three-line error and its how
                    // leave no room for a run 600 high.
                    if n == 5 && error && output.h < 1000 {
                        continue;
                    }
                    let v = addresses(1, busy, error, n);
                    let l = machines_layout(&v, output);
                    fits(&l, output);
                    form_fits(&l);
                    assert_eq!(l.edit_addresses.len(), n);
                    assert_eq!(l.edit_labels.len(), 2);
                    assert_eq!(l.runs.len(), 1);
                    let removes = l.edit_removes.iter().flatten().count();
                    assert_eq!(removes, if n > 1 && !busy { n } else { 0 });
                    assert_eq!(l.edit_add.is_some(), !busy);
                    // The runs stay under the form, inside the detail.
                    let run = l.runs[0];
                    assert!(inside(l.detail, run), "{n} addresses on {output:?}");
                    if !busy && !error {
                        // The panel grows with the rows.
                        assert!(l.panel.size.h > tall);
                        tall = l.panel.size.h;
                    }
                }
            }
        }
        // Five fit 600 high with nothing running there (six did at 15 px
        // text; the form does not scroll).
        let small = (870, 600).into();
        let l = machines_layout(&addresses(0, false, false, 5), small);
        fits(&l, small);
        form_fits(&l);
        assert!(inside(l.detail, l.no_runs.unwrap()));
        // "Addresses" fits its label column.
        assert!(text_w(ADDRESSES_LABEL, font_size()) < EDIT_LABEL_W);
    }

    #[test]
    fn hits_map_each_address_its_remove_and_the_add_row() {
        let output = (870, 600).into();
        let l = machines_layout(&addresses(1, false, false, 3), output);
        for i in 0..3 {
            let field = l.edit_addresses[i];
            assert_eq!(l.hit(mid(field)), Some(MachinesHit::EditAddress(i)));
            let x = l.edit_removes[i].unwrap();
            assert_eq!(l.hit(mid(x)), Some(MachinesHit::EditRemoveAddress(i)));
        }
        // The first address's label goes to it; the room left of the next
        // ones is no field's.
        assert_eq!(
            l.hit(mid(l.edit_labels[1])),
            Some(MachinesHit::EditAddress(0))
        );
        let next = l.edit_addresses[1];
        let off = Point::from((next.loc.x as f64 - 20.0, next.loc.y as f64 + 10.0));
        assert_eq!(l.hit(off), Some(MachinesHit::Panel));
        let add = l.edit_add.unwrap();
        assert_eq!(l.hit(mid(add)), Some(MachinesHit::EditAddAddress));
        assert_eq!(
            l.hit(mid(l.edit_name.unwrap())),
            Some(MachinesHit::EditName)
        );
        let controls = l.controls();
        for r in (l.edit_addresses.iter())
            .chain(l.edit_removes.iter().flatten())
            .chain([&add])
        {
            assert!(controls.contains(r));
        }

        // One address: no ×, the field full width.
        let l = machines_layout(&addresses(1, false, false, 1), output);
        assert_eq!(l.edit_removes, vec![None]);
        let name = l.edit_name.unwrap();
        assert_eq!(l.edit_addresses[0].size.w, name.size.w);
        let end = Point::from((
            (name.loc.x + name.size.w) as f64 - 4.0,
            l.edit_addresses[0].loc.y as f64 + 10.0,
        ));
        assert_eq!(l.hit(end), Some(MachinesHit::EditAddress(0)));

        // While tried: no × and no add row, the fields where they were.
        let busy = machines_layout(&addresses(1, true, false, 3), output);
        let idle = machines_layout(&addresses(1, false, false, 3), output);
        assert!(busy.edit_removes.iter().all(Option::is_none));
        assert!(busy.edit_add.is_none());
        assert_eq!(busy.edit_addresses.len(), 3);
        for (b, i) in busy.edit_addresses.iter().zip(&idle.edit_addresses) {
            assert_eq!(b.size, i.size);
        }
        let x = idle.edit_removes[1].unwrap();
        let shifted = Point::from((
            mid(x).x,
            mid(x).y + (busy.edit_addresses[1].loc.y - idle.edit_addresses[1].loc.y) as f64,
        ));
        assert_ne!(busy.hit(shifted), Some(MachinesHit::EditRemoveAddress(1)));
        let x = Rectangle::new((x.loc.x, busy.edit_addresses[1].loc.y).into(), x.size);
        assert!(!busy.controls().contains(&x));
    }

    #[test]
    fn the_caret_goes_in_the_third_address_shortened_for_its_remove() {
        let output: Size<i32, Logical> = (870, 600).into();
        let mut v = addresses(1, false, false, 3);
        v.focus = MachinesFocus::EditAddress(2);
        let l = machines_layout(&v, output);
        for scale in [1.0, 2.0] {
            let spot = machines_panel_field(&v, &machines_layout(&v, output), scale).unwrap();
            assert_eq!(spot.area, l.edit_addresses[2]);
            assert_eq!(spot.line, "ana@box-0-2");
            assert_eq!(spot.text, super::super::field_text(spot.area, scale));
            // Its text ends left of the ×.
            let x = l.edit_removes[2].unwrap();
            assert!(spot.text.1 <= (x.loc.x as f64 * scale) as f32);
        }
        v.focus = MachinesFocus::EditAddress(3);
        assert!(machines_panel_field(&v, &machines_layout(&v, output), 1.0).is_none());
    }

    #[test]
    fn the_forms_last_button_is_primary_unless_busy() {
        assert_eq!(edit_button_style(0, 2, false), ButtonStyle::Plain);
        assert_eq!(edit_button_style(1, 2, false), ButtonStyle::Primary);
        assert_eq!(edit_button_style(0, 1, true), ButtonStyle::Plain);
    }

    #[test]
    fn remove_is_plain_and_never_the_primary() {
        assert_eq!(button_style("Remove", 0, 2), ButtonStyle::Plain);
        assert_eq!(button_style("Remove", 1, 2), ButtonStyle::Plain);
        assert_eq!(button_style("Connect", 1, 2), ButtonStyle::Primary);
        assert_eq!(button_style("Edit", 0, 2), ButtonStyle::Plain);
    }
}
