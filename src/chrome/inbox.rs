//! The inbox panel: what wants the user across the shown project, a
//! section per kind (agents, repos, pull requests, tickets), as a grouped
//! list on the
//! left under a field filtering it (and composing todos), the selected
//! item's detail on the right, and the footer's key hints.
//!
//! This module only knows what it draws: the model (`crate::inbox`) turns
//! its items into an `InboxView`.

use super::{
    BUTTON_RADIUS, Badge, Canvas, DOT, DOT_SLOT, Dot, FIELD_GAP, FieldSpot, HELP_MARGIN,
    HELP_PADDING, MENU_MARK_GAP, MENU_MARK_WIDTH, MENU_RADIUS, PADDING, POPUP_RADIUS,
    PROJECT_MENU_PADDING, Painter, Palette, ROW_BUTTON_INSET, Rect, Rgb, SHADOW, STROKE,
    agent_icon, band, cross, detail_font_size, dot_slot, folder, font_size, footer_height,
    footer_hint_spots, git_branch, hint_at, hint_strs, icon_sdf, label_font_size, line, measure,
    mix, mono_font_size, pencil, phys, plus, project_menu_input, rect_px, robot, rounded_rect,
    row_button, row_dot, row_fill, search::query_text, segment, small_font_size, status_dot, tray,
};
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::git::{GitStatus, InProgress};
use crate::ui::text_field::Line;

/// The panel: at most this wide and high, a margin in from the output's
/// edges.
const INBOX_MAX_WIDTH: i32 = 1400;
const INBOX_MAX_HEIGHT: i32 = 1000;
/// Its title row, and the field's under it.
fn inbox_title_px() -> i32 {
    line(label_font_size(), 27)
}
fn inbox_field_px() -> i32 {
    project_menu_input()
}
/// How high an item's row is, and a section's label.
pub fn inbox_row_px() -> i32 {
    2 * ROW_TITLE_TOP + row_title() + row_subtitle()
}
pub fn inbox_label() -> i32 {
    line(small_font_size(), 21)
}
/// The list's share of the panel's width, and the narrowest it gets
/// (short of half the panel).
const INBOX_LIST_SHARE: f64 = 0.4;
const INBOX_LIST_MIN: i32 = 260;
/// The room above and below the list's rows, and beside them.
const INBOX_PAD: i32 = PROJECT_MENU_PADDING;
/// The list's scrollbar, as wide as every popup's, and the gap before
/// it.
const SCROLLBAR: i32 = 4;
const SCROLLBAR_GAP: i32 = 4;
/// The scope toggle's segments in a title row: "This workspace" and
/// "All", and how far it keeps from the right edge. The worktrees popup
/// has the same toggle.
const SCOPE_OWN: i32 = 124;
const SCOPE_ALL: i32 = 52;
const SCOPE_INSET: i32 = 14;
/// How far the toggle's track reaches out round its segments.
const SCOPE_TRACK_PAD: i32 = 3;
/// The gap between buttons, and the room either side of a label on one.
const BUTTON_GAP: i32 = 4;
const BUTTON_PAD: i32 = 10;
/// How much of an item's row its buttons leave for its title.
const ROW_TEXT_MIN: i32 = 120;
/// An item's mark: a tinted square this wide, its corners' radius, how
/// far in from the row's left it sits, and the gap after it.
const BADGE: i32 = 30;
const BADGE_RADIUS: f32 = 8.0;
const BADGE_INSET: i32 = 8;
const BADGE_GAP: i32 = 12;
/// How much of the tone a mark's ground takes.
const BADGE_TINT: f32 = 0.16;
/// The detail's title mark, larger.
const DETAIL_BADGE: i32 = 36;
/// A section label's count: its pill's height and the room either side
/// of the number.
fn count_height() -> i32 {
    line(detail_font_size(), 6)
}
const COUNT_PAD: i32 = 7;
/// How far above a section label's bottom its line sits: low, near the
/// items it heads.
const LABEL_LOW: i32 = 6;
/// The lines of an item's row: the title's band from the top, then the
/// subtitle's.
const ROW_TITLE_TOP: i32 = 6;
fn row_title() -> i32 {
    line(font_size(), 5)
}
fn row_subtitle() -> i32 {
    line(small_font_size(), 3)
}
/// The detail: its title row, a field's line, the widest its labels'
/// column gets, the heading over its block, a line of the block in the
/// monospace font (`mono_font_size()`), and the room inside the block.
fn detail_title() -> i32 {
    line(label_font_size(), 15) + line(small_font_size(), 15)
}
fn detail_line() -> i32 {
    line(font_size(), 9)
}
const DETAIL_LABEL_MAX: i32 = 140;
fn detail_heading() -> i32 {
    line(detail_font_size(), 16)
}
fn block_line() -> i32 {
    line(mono_font_size(), 6)
}
const BLOCK_PAD: i32 = 6;
/// The detail's buttons: their height, the gap between their rows, and
/// the most rows (the rest are left out; their keys still work).
fn detail_button() -> i32 {
    line(small_font_size(), 17)
}
const DETAIL_BUTTON_ROWS: usize = 2;
/// The chip at the end of the field while composing: its height and the
/// room either side of what it says, the widest share of the field it
/// takes, and its arrow's width.
fn chip_height() -> i32 {
    line(small_font_size(), 11)
}
const CHIP_PAD: i32 = 8;
const CHIP_SHARE: f64 = 0.4;
const CHIP_ARROW: i32 = 12;
/// What the chip says without a workspace.
const NO_WORKSPACE: &str = "no workspace";

/// What the inbox panel shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboxView {
    /// The shown project's name, after "Inbox" in the title row.
    pub project: Option<String>,
    /// The scope toggle: every workspace's items (`true`) or the active
    /// one's. `None` without a choice (no active workspace).
    pub all: Option<bool>,
    /// What the list is filtered by.
    pub query: Line,
    /// What the field says while empty.
    pub placeholder: String,
    /// A todo being written (Ctrl+N, Ctrl+E): it takes the field's place.
    pub compose: Option<InboxCompose>,
    /// The list's rows from `first` on, as many as may show: section
    /// labels and items.
    pub rows: Vec<InboxRow>,
    /// Where `rows` start among all the list's rows, and how many there
    /// are: where the list's scrollbar stands.
    pub first: usize,
    pub total: usize,
    /// The selected row, by index into `rows`.
    pub selected: Option<usize>,
    pub hover: Option<InboxHit>,
    /// The selected item's detail; `None` with nothing selected.
    pub detail: Option<InboxDetailView>,
    /// The footer's key hints, as (key, what it does).
    pub hints: Vec<(String, String)>,
    /// What the list says when it is empty.
    pub empty: String,
    /// Hidden (dismissed, snoozed) items are listed too (Alt+H).
    pub show_hidden: bool,
    /// The part of the first row scrolled past, 0 up to 1.
    pub part: f64,
    /// How far the rows are moved down past where `first` and `part` put
    /// them (up, negative), in logical pixels: the list stretched past an
    /// end.
    pub over: f64,
}

/// A todo being written in the inbox panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboxCompose {
    pub text: Line,
    /// The workspace it is linked to, by name (Tab cycles it); `None`: no
    /// workspace.
    pub workspace: Option<String>,
    /// Editing an existing todo, rather than a new one.
    pub editing: bool,
    /// A ticket repository being written, not a todo: no workspace chip.
    pub tickets: bool,
}

/// A row of the inbox list.
#[derive(Clone, Debug, PartialEq)]
pub enum InboxRow {
    /// A section's label, as `Repos 2 · 1 hidden`; not selectable.
    Label {
        icon: InboxIcon,
        title: String,
        count: usize,
        hidden: usize,
        /// What can be done to the whole section ("Dismiss all"), always
        /// shown at its right.
        buttons: Vec<InboxButton>,
    },
    Item(InboxLine),
}

/// An item's row.
#[derive(Clone, Debug, PartialEq)]
pub struct InboxLine {
    /// The item's id, as `crate::inbox::ItemId` holds it.
    pub id: String,
    pub title: String,
    /// Under the title: `workspace · status`.
    pub subtitle: String,
    /// The mark before the title, in the colour of `tone`.
    pub icon: InboxIcon,
    pub tone: InboxTone,
    /// At the right: `5m`, `2h`, `3d`; empty when unknown.
    pub age: String,
    /// Dismissed or snoozed, listed with Alt+H: muted.
    pub hidden: bool,
    /// What it can have done, shown on it when selected or hovered.
    pub buttons: Vec<InboxButton>,
    /// A repository's or worktree's Git marks, after its subtitle.
    pub marks: Option<InboxMarks>,
}

/// A repository's Git marks on its inbox line, as the repositories
/// panel's tree marks it: a cross for an operation stopped half-way or a
/// conflict, a dot for changes, arrows with the commits to push and pull,
/// then how many stashes it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InboxMarks {
    pub stopped: bool,
    pub dirty: bool,
    pub ahead: u32,
    pub behind: u32,
    pub stashes: u32,
}

/// What an item's mark (and its detail's title mark) shows, and a
/// section label's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InboxIcon {
    /// A feature gate waiting for the user: a flag.
    Gate,
    /// An agent, as the Agents section's label shows it.
    Agent,
    /// An agent or test run: its badge (see `badge`) on the tinted square.
    Badge(Badge),
    /// A repository needing a look: a branch.
    Repo,
    /// A worktree needing a look: a folder.
    Worktree,
    /// A branch whose CI failed: a cross.
    Failed,
    /// A pull request.
    PullRequest,
    /// A ticket, an issue.
    #[default]
    Ticket,
    /// One of gerdr's todos: a box to tick.
    Todo,
}

/// What colour an item's mark (and its detail's title mark) is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InboxTone {
    /// An agent waiting for input: the blocked colour.
    Blocked,
    /// An agent done with unseen work.
    Done,
    /// An agent at work.
    Working,
    /// CI failed.
    Failed,
    /// Git needing a look: dirty, ahead/behind, an op in progress.
    Attention,
    /// A pull request asking for review.
    Review,
    /// The rest: todos, issues.
    #[default]
    Info,
}

/// A button on an item's row or in the detail: its label and the key that
/// does the same (shown in tooltips and the detail), as `("Snooze",
/// "Ctrl+H")`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxButton {
    pub label: String,
    pub key: String,
}

/// The right side: what the selected item is, in detail.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboxDetailView {
    pub title: String,
    /// Under the title: as the item's row says it.
    pub subtitle: String,
    pub icon: InboxIcon,
    pub tone: InboxTone,
    /// Label and value lines: `Status`, `Workspace`, `Branch`…
    pub fields: Vec<(String, String)>,
    /// A heading over `block`: `Last output`, `Changes`, `Checks`.
    pub block_title: Option<String>,
    /// Monospace lines: the pane's last lines, the changed files, the
    /// failing checks.
    pub block: Vec<String>,
    /// What matters of `block` is at its end (a pane's last lines, an
    /// agent's question): cut short at its start rather than its end.
    pub block_tail: bool,
    /// What can be done to it.
    pub buttons: Vec<InboxButton>,
}

/// What the pointer is over in the inbox panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxHit {
    /// A row, by index into `InboxView::rows`.
    Row(usize),
    /// Button `k` on row `i`: an item's, or a section label's.
    Button(usize, usize),
    /// Button `k` of the detail.
    DetailButton(usize),
    /// The filter (or compose) field.
    Query,
    /// The scope toggle's segment for every workspace (`true`) or the
    /// active one's.
    Scope(bool),
    /// A key hint in the footer, by index into `InboxView::hints`.
    Hint(usize),
    /// Inside the panel, on nothing.
    Panel,
}

/// Where the inbox panel's parts go, in output coordinates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The scope toggle's segments, as (for every workspace, rect); none
    /// without a choice.
    pub scope: Vec<(bool, Rect)>,
    /// The filter (or compose) field.
    pub query: Rect,
    /// The list, left.
    pub list: Rect,
    /// Per row in view, its rect and its buttons' (none unless selected or
    /// hovered). A scrolled list's first and last rows reach out of
    /// `window`.
    pub rows: Vec<(Rect, Vec<Rect>)>,
    /// Where the rows show, inside `list`'s padding.
    pub window: Rect,
    /// The detail, right.
    pub detail: Rect,
    pub detail_buttons: Vec<Rect>,
    pub footer: Rect,
    /// The footer's key hints, by index into `InboxView::hints`.
    pub hints: Vec<(usize, Rect)>,
}

/// How wide `text` is at `size` in logical pixels; without a font, a
/// guess on the wide side.
fn extent(text: &str, size: f32) -> i32 {
    measure(text, size)
        .unwrap_or(text.chars().count() as f32 * size * 0.6)
        .ceil() as i32
}

/// The panel on an output of `size`: centred, a margin in from its edges.
fn panel_rect(size: Size<i32, Logical>) -> Rect {
    let w = INBOX_MAX_WIDTH.min(size.w - 2 * HELP_MARGIN).max(1);
    let h = INBOX_MAX_HEIGHT.min(size.h - 2 * HELP_MARGIN).max(1);
    Rectangle::new(
        (((size.w - w) / 2).max(0), ((size.h - h) / 2).max(0)).into(),
        (w, h).into(),
    )
}

/// The list and the detail beside it, between the field and a footer
/// `footer_h` high in `panel`.
fn body(panel: Rect, footer_h: i32) -> (Rect, Rect) {
    let top = panel.loc.y + inbox_title_px() + inbox_field_px();
    let h = (panel.loc.y + panel.size.h - footer_h - top).max(0);
    let w = panel.size.w;
    let list_w = ((w as f64 * INBOX_LIST_SHARE).round() as i32).max(INBOX_LIST_MIN.min(w / 2));
    (
        Rectangle::new((panel.loc.x, top).into(), (list_w, h).into()),
        Rectangle::new((panel.loc.x + list_w, top).into(), (w - list_w, h).into()),
    )
}

/// Where the list's rows go across `list`, as (left, width): short of the
/// scrollbar at its right.
fn row_span(list: Rect) -> (i32, i32) {
    let w = list.size.w - INBOX_PAD - 2 * SCROLLBAR_GAP - SCROLLBAR;
    (list.loc.x + INBOX_PAD, w.max(0))
}

/// How high `row` is.
fn row_height(row: &InboxRow) -> i32 {
    match row {
        InboxRow::Label { .. } => inbox_label(),
        InboxRow::Item(_) => inbox_row_px(),
    }
}

/// Where the rows show in `list`: inside its padding, above and below.
fn list_window(list: Rect) -> Rect {
    Rectangle::new(
        (list.loc.x, list.loc.y + INBOX_PAD).into(),
        (list.size.w, (list.size.h - 2 * INBOX_PAD).max(0)).into(),
    )
}

/// The top of each of `view`'s rows down `window`, in logical pixels to
/// a fraction: the first scrolled up by its part, all moved by the
/// stretch past an end.
fn row_tops(view: &InboxView, window: Rect) -> Vec<f64> {
    let first = view.rows.first().map_or(0, row_height) as f64;
    let mut y = window.loc.y as f64 - view.part * first + view.over;
    view.rows
        .iter()
        .map(|row| {
            let top = y;
            y += row_height(row) as f64;
            top
        })
        .collect()
}

/// Where the scrollbar's thumb goes along `track` for `view`, `page`
/// rows shown at once: its top left (to a fraction) and its size. None
/// while the whole list shows.
fn thumb_place(
    view: &InboxView,
    track: Rect,
    page: usize,
) -> Option<(Point<f64, Logical>, Size<i32, Logical>)> {
    let thumb = list_thumb(view, track, page)?;
    Some((
        (track.loc.x as f64, thumb.top).into(),
        (track.size.w, thumb.h as i32).into(),
    ))
}

/// The scrollbar along `track` for `view`, `page` rows shown at once, as
/// every popup's (`chrome::Thumb`), in rows: the list stands at its first
/// row shown and the part of it scrolled past.
fn list_thumb(view: &InboxView, track: Rect, page: usize) -> Option<super::Thumb> {
    if page == 0 {
        return None;
    }
    let bar = super::ListBar {
        down: view.first as f64 + view.part,
        total: view.total as f64,
    };
    super::Thumb::of(track, page as f64, bar)
}

/// The list's scrollbar in `layout` for `view` on an `output`, where the
/// list does not all show.
pub fn inbox_thumb(
    view: &InboxView,
    layout: &InboxLayout,
    output: Size<i32, Logical>,
) -> Option<super::Thumb> {
    list_thumb(view, scroll_track(layout.list), inbox_page(output))
}

/// The list's scrollbar track, at the right of `list`.
fn scroll_track(list: Rect) -> Rect {
    Rectangle::new(
        (
            list.loc.x + list.size.w - SCROLLBAR_GAP - SCROLLBAR,
            list.loc.y + INBOX_PAD,
        )
            .into(),
        (SCROLLBAR, (list.size.h - 2 * INBOX_PAD).max(0)).into(),
    )
}

/// How many item rows the inbox list shows at once on an output of `size`:
/// as many as fit with the footer at its highest, so a page of rows always
/// fits (a section's label is lower than an item's row).
pub fn inbox_page(size: Size<i32, Logical>) -> usize {
    let (list, _) = body(panel_rect(size), footer_height(usize::MAX));
    ((list.size.h - 2 * INBOX_PAD) / inbox_row_px()).max(1) as usize
}

/// How wide a row's button is: its label and the room either side.
fn row_button_width(button: &InboxButton) -> i32 {
    extent(&button.label, font_size()) + 2 * BUTTON_PAD
}

/// The first of `buttons` that fit at the right end of a row in `rect`,
/// leaving its title `ROW_TEXT_MIN`, vertically centred; by index into
/// `buttons`.
fn row_buttons(buttons: &[InboxButton], rect: Rect) -> Vec<Rect> {
    let room = rect.size.w - ROW_BUTTON_INSET - ROW_TEXT_MIN;
    let mut widths = Vec::new();
    let mut used = -BUTTON_GAP;
    for button in buttons {
        let w = row_button_width(button);
        if used + BUTTON_GAP + w > room {
            break;
        }
        used += BUTTON_GAP + w;
        widths.push(w);
    }
    let mut x = rect.loc.x + rect.size.w - ROW_BUTTON_INSET - used.max(0);
    let top = rect.loc.y + (rect.size.h - row_button()) / 2;
    widths
        .into_iter()
        .map(|w| {
            let r = Rectangle::new((x, top).into(), (w, row_button()).into());
            x += w + BUTTON_GAP;
            r
        })
        .collect()
}

/// How wide a detail's button is: its label with room either side.
fn detail_button_width(button: &InboxButton) -> i32 {
    2 * BUTTON_PAD + extent(&button.label, small_font_size())
}

/// Where the parts of the detail showing `detail` go in `rect`.
struct DetailParts {
    title: Rect,
    /// A rect per field shown, the first ones that fit.
    fields: Vec<Rect>,
    /// How wide the fields' labels' column is.
    label_w: i32,
    /// The heading over the block, and the block, when they fit.
    heading: Option<Rect>,
    block: Option<Rect>,
    /// The first of its buttons that fit, along the bottom.
    buttons: Vec<Rect>,
}

/// The detail's parts in `rect`: its title row; its fields, then the
/// heading and its block from the top; its buttons in rows from the
/// bottom.
fn detail_parts(detail: &InboxDetailView, rect: Rect) -> DetailParts {
    let x = rect.loc.x + HELP_PADDING;
    let w = (rect.size.w - 2 * HELP_PADDING).max(0);
    let bottom = rect.loc.y + rect.size.h - HELP_PADDING;

    // The buttons, flowed in rows; those that don't fit are left out.
    let mut rows: Vec<Vec<i32>> = Vec::new();
    let mut row_w = 0;
    for button in &detail.buttons {
        let bw = detail_button_width(button).min(w);
        let fits = !rows.is_empty() && row_w + BUTTON_GAP + bw <= w;
        if fits && let Some(row) = rows.last_mut() {
            row.push(bw);
            row_w += BUTTON_GAP + bw;
        } else if rows.len() < DETAIL_BUTTON_ROWS && bw > 0 {
            rows.push(vec![bw]);
            row_w = bw;
        } else {
            break;
        }
    }
    let row_step = detail_button() + 2 * BUTTON_GAP;
    let buttons_top = bottom - rows.len() as i32 * row_step + 2 * BUTTON_GAP;
    let buttons = rows
        .iter()
        .enumerate()
        .flat_map(|(r, widths)| {
            let y = buttons_top + r as i32 * row_step;
            let mut bx = x;
            widths.iter().map(move |&bw| {
                let b = Rectangle::new((bx, y).into(), (bw, detail_button()).into());
                bx += bw + BUTTON_GAP;
                b
            })
        })
        .collect();
    let end = if rows.is_empty() {
        bottom
    } else {
        buttons_top - HELP_PADDING
    };

    let title = Rectangle::new(rect.loc, (rect.size.w, detail_title()).into());
    let mut y = rect.loc.y + detail_title() + BLOCK_PAD;
    let mut fields = Vec::new();
    for _ in &detail.fields {
        if y + detail_line() > end {
            break;
        }
        fields.push(Rectangle::new((x, y).into(), (w, detail_line()).into()));
        y += detail_line();
    }
    let widest = detail
        .fields
        .iter()
        .map(|(label, _)| extent(label, small_font_size()))
        .max()
        .unwrap_or(0);
    let label_w = (widest + 2 * FIELD_GAP).min(DETAIL_LABEL_MAX).min(w / 2);

    let mut heading = None;
    if detail.block_title.is_some() && y + BLOCK_PAD + detail_heading() <= end {
        y += BLOCK_PAD;
        heading = Some(Rectangle::new((x, y).into(), (w, detail_heading()).into()));
        y += detail_heading();
    } else if !fields.is_empty() {
        y += BLOCK_PAD;
    }
    let mut block = None;
    let room = end - y;
    if !detail.block.is_empty() && room >= block_line() + 2 * BLOCK_PAD {
        let wanted = detail.block.len() as i32 * block_line() + 2 * BLOCK_PAD;
        block = Some(Rectangle::new((x, y).into(), (w, wanted.min(room)).into()));
    }
    DetailParts {
        title,
        fields,
        label_w,
        heading,
        block,
        buttons,
    }
}

/// What the chip at the end of the field says while composing.
fn chip_label(compose: &InboxCompose) -> &str {
    compose.workspace.as_deref().unwrap_or(NO_WORKSPACE)
}

/// The chip at the right end of the field `query` saying which workspace
/// the todo being composed is linked to.
fn compose_chip(compose: &InboxCompose, query: Rect) -> Rect {
    let arrow = if compose.workspace.is_some() {
        CHIP_ARROW + BUTTON_GAP
    } else {
        0
    };
    let w = (2 * CHIP_PAD + arrow + extent(chip_label(compose), small_font_size()))
        .min((query.size.w as f64 * CHIP_SHARE) as i32);
    Rectangle::new(
        (
            query.loc.x + query.size.w - HELP_PADDING - w,
            query.loc.y + (query.size.h - chip_height()) / 2,
        )
            .into(),
        (w, chip_height()).into(),
    )
}

/// Where the text of the field `query` goes (physical pixels): after its
/// mark, up to its end or, while composing, the chip.
fn field_text(view: &InboxView, query: Rect, scale: f64) -> (f32, f32) {
    let (x, end) = query_text(query, scale);
    match &view.compose {
        Some(compose) if !compose.tickets => {
            let chip = compose_chip(compose, query);
            let to = ((chip.loc.x - FIELD_GAP) as f64 * scale).round() as f32;
            (x, end.min(to).max(x))
        }
        _ => (x, end),
    }
}

/// The scope toggle's segments at the right of the title row `title`, as
/// (for every workspace, rect): "This workspace", then "All".
pub(super) fn scope_segments(title: Rect) -> Vec<(bool, Rect)> {
    let y = title.loc.y + (title.size.h - row_button()) / 2;
    let all_x = title.loc.x + title.size.w - SCOPE_INSET - SCOPE_ALL;
    let own_x = all_x - SCOPE_OWN;
    vec![
        (
            false,
            Rectangle::new((own_x, y).into(), (SCOPE_OWN, row_button()).into()),
        ),
        (
            true,
            Rectangle::new((all_x, y).into(), (SCOPE_ALL, row_button()).into()),
        ),
    ]
}

/// Where the parts of the inbox panel showing `view` go, on an output of
/// `size`: the title row (the scope toggle at its right), the field, the
/// list at the left and the detail at the right, then the footer.
pub fn inbox_layout(view: &InboxView, size: Size<i32, Logical>) -> InboxLayout {
    let panel = panel_rect(size);
    let (x, top, w) = (panel.loc.x, panel.loc.y, panel.size.w);
    let title = Rectangle::new(panel.loc, (w, inbox_title_px()).into());
    let scope = if view.all.is_some() {
        scope_segments(title)
    } else {
        Vec::new()
    };
    let query = Rectangle::new(
        (x, top + inbox_title_px()).into(),
        (w, inbox_field_px()).into(),
    );
    let hints = hint_strs(&view.hints);
    let footer_h = super::measured_footer_height(&hints, w);
    let footer = Rectangle::new(
        (x, top + panel.size.h - footer_h).into(),
        (w, footer_h).into(),
    );
    let (list, detail) = body(panel, footer_h);

    let window = list_window(list);
    let (row_x, row_w) = row_span(list);
    let (start, end) = (window.loc.y as f64, (window.loc.y + window.size.h) as f64);
    // The selected row has its buttons, and so has the one under the
    // pointer: the buttons follow the selection, the pointer reaches them.
    let hovered = match view.hover {
        Some(InboxHit::Row(i) | InboxHit::Button(i, _)) => Some(i),
        _ => None,
    };
    let with_buttons = |i: usize| view.selected == Some(i) || hovered == Some(i);
    let rows = view
        .rows
        .iter()
        .zip(row_tops(view, window))
        .enumerate()
        .map(|(i, (row, top))| {
            let h = row_height(row);
            // Rows out of the window take no room; those cut by it reach
            // out of it.
            let shown = top < end && top + h as f64 > start;
            let h = if shown { h } else { 0 };
            let rect = Rectangle::new((row_x, top.round() as i32).into(), (row_w, h).into());
            let buttons = match row {
                _ if !shown => Vec::new(),
                InboxRow::Item(line) if with_buttons(i) => {
                    row_buttons(&line.buttons, item_line(rect))
                }
                InboxRow::Label { buttons, .. } => row_buttons(buttons, label_line(rect)),
                _ => Vec::new(),
            };
            (rect, buttons)
        })
        .collect();
    let detail_buttons = view
        .detail
        .as_ref()
        .map(|d| detail_parts(d, detail).buttons)
        .unwrap_or_default();
    InboxLayout {
        panel,
        title,
        scope,
        query,
        list,
        rows,
        window,
        detail,
        detail_buttons,
        footer,
        hints: footer_hint_spots(&hints, footer),
    }
}

/// What `pos` (output coordinates) is over in the inbox panel; `None`
/// outside it.
pub fn inbox_hit(
    view: &InboxView,
    layout: &InboxLayout,
    pos: Point<f64, Logical>,
) -> Option<InboxHit> {
    if !layout.panel.to_f64().contains(pos) {
        return None;
    }
    let on = |r: &Rect| r.to_f64().contains(pos);
    if let Some(i) = hint_at(&hint_strs(&view.hints), &layout.hints, pos) {
        return Some(InboxHit::Hint(i));
    }
    if let Some((all, _)) = layout.scope.iter().find(|(_, r)| on(r)) {
        return Some(InboxHit::Scope(*all));
    }
    if on(&layout.query) {
        return Some(InboxHit::Query);
    }
    // Rows scrolled out of the window are not hit.
    let rows = if on(&layout.window) {
        &layout.rows[..]
    } else {
        &[]
    };
    for (i, (rect, buttons)) in rows.iter().enumerate() {
        if let Some(k) = buttons.iter().position(on) {
            return Some(InboxHit::Button(i, k));
        }
        if on(rect) {
            return Some(InboxHit::Row(i));
        }
    }
    if let Some(k) = layout.detail_buttons.iter().position(on) {
        return Some(InboxHit::DetailButton(k));
    }
    Some(InboxHit::Panel)
}

/// The inbox panel's field with the keyboard (the filter, or the todo
/// being composed), laid out as `layout`.
pub fn inbox_field(view: &InboxView, layout: &InboxLayout, scale: f64) -> FieldSpot {
    let area = layout.query;
    let line = match &view.compose {
        Some(compose) => compose.text.clone(),
        None => view.query.clone(),
    };
    FieldSpot {
        size: font_size(),
        area,
        text: field_text(view, area, scale),
        line,
    }
}

/// The title's, the subtitle's and the mark's colours of a row listed
/// light (hidden, or an ignored error): faded on the panel's ground; on
/// a selected or hovered one (`lit`), where faded ones would read under
/// 4.5:1 (text) or 3:1 (marks), the title and subtitle as any row's and
/// the mark in the neutral muted.
fn dim_colors(p: &Palette, lit: bool) -> (Rgb, Rgb, Rgb) {
    if lit {
        (p.text, p.muted, p.muted)
    } else {
        (
            p.placeholder,
            p.placeholder,
            mix(p.elevated, p.placeholder, 0.8),
        )
    }
}

/// The colour of an item's mark of `tone` in `p`.
fn tone_color(tone: InboxTone, p: &Palette) -> Rgb {
    match tone {
        InboxTone::Blocked | InboxTone::Attention => p.warning,
        InboxTone::Done => p.success,
        InboxTone::Working => p.accent,
        InboxTone::Failed => p.error,
        // ANSI magenta and cyan: apart from the rest, readable in both
        // looks.
        InboxTone::Review => p.ansi[5],
        InboxTone::Info => p.ansi[6],
    }
}

/// How big an agent's logo is on an item's mark grown by `grow`.
const BADGE_LOGO: f32 = 12.0;
/// How much bigger the detail's mark is than a row's.
const DETAIL_GROW: f32 = DETAIL_BADGE as f32 / BADGE as f32;

fn logo_size(grow: f32) -> i32 {
    (BADGE_LOGO * grow).round() as i32
}

/// Where the mark of the item row at `rect` goes: at its left, centred.
fn row_badge(rect: Rect) -> Rect {
    Rectangle::new(
        (
            rect.loc.x + BADGE_INSET,
            rect.loc.y + (rect.size.h - BADGE) / 2,
        )
            .into(),
        (BADGE, BADGE).into(),
    )
}

/// What of the item row at `rect` its buttons take, `ROW_BUTTON_INSET`
/// in from its end: all but the dot's column at its right end and the
/// padding past it, which every item keeps, so that their ages line up.
fn item_line(rect: Rect) -> Rect {
    let keep = DOT_SLOT + PADDING as i32 - ROW_BUTTON_INSET;
    Rectangle::new(rect.loc, ((rect.size.w - keep).max(0), rect.size.h).into())
}

/// What of the label row at `rect` its buttons take: as far across as
/// an item's (see `item_line`), a button high round the label's line.
fn label_line(rect: Rect) -> Rect {
    let mid = rect.loc.y + rect.size.h - LABEL_LOW - count_height() / 2;
    let w = item_line(rect).size.w;
    Rectangle::new(
        (rect.loc.x, mid - row_button() / 2).into(),
        (w, row_button()).into(),
    )
}

/// Where the dot of the agent's item row at `rect` goes: at its right
/// end, inside its padding.
fn item_dot(rect: Rect) -> Rect {
    row_dot(item_dot_line(rect))
}

fn item_dot_line(rect: Rect) -> Rect {
    Rectangle::new(
        rect.loc,
        ((rect.size.w - PADDING as i32).max(0), rect.size.h).into(),
    )
}

/// The gap between the detail's title and its dot.
const DETAIL_DOT_GAP: i32 = 8;

/// The line of `detail`'s title, in the detail at `rect` whose title row
/// is at `title`: the row, or with a subtitle its top part, the two
/// centred on the mark.
fn detail_title_line(detail: &InboxDetailView, rect: Rect, title: Rect) -> Rect {
    if detail.subtitle.is_empty() {
        return title;
    }
    let top = detail_badge(rect, title).loc.y - 2;
    Rectangle::new(
        (title.loc.x, top).into(),
        (title.size.w, line(label_font_size(), 5)).into(),
    )
}

/// Where the text of the detail's title starts, in its title row at
/// `title`: after its mark.
fn detail_text_x(title: Rect) -> i32 {
    title.loc.x + HELP_PADDING + DETAIL_BADGE + FIELD_GAP * 3 / 2
}

/// Where the dot of `detail` goes, in the detail at `rect` whose title
/// row is at `title`: just after its title, centred on the title's line;
/// at the row's end when the title reaches it.
fn detail_dot(detail: &InboxDetailView, rect: Rect, title: Rect) -> Rect {
    let line = detail_title_line(detail, rect, title);
    let after = detail_text_x(title) + extent(&detail.title, label_font_size()) + DETAIL_DOT_GAP;
    let most = title.loc.x + title.size.w - HELP_PADDING - DOT;
    Rectangle::new(
        (after.min(most), line.loc.y + (line.size.h - DOT) / 2).into(),
        (DOT, DOT).into(),
    )
}

/// Where the detail's mark goes, in the detail at `rect` whose title is
/// at `title`: at its left, centred on the title.
fn detail_badge(rect: Rect, title: Rect) -> Rect {
    Rectangle::new(
        (
            rect.loc.x + HELP_PADDING,
            title.loc.y + (title.size.h - DETAIL_BADGE) / 2,
        )
            .into(),
        (DETAIL_BADGE, DETAIL_BADGE).into(),
    )
}

/// Where the blinking dots of the inbox `view` go, laid out as `layout`
/// (output coordinates): one per row of an agent at work, not hidden,
/// where the list shows it, and one on the detail's mark.
pub fn inbox_blinkers(view: &InboxView, layout: &InboxLayout) -> Vec<Rect> {
    let blinks = |icon: InboxIcon| matches!(icon, InboxIcon::Badge(b) if b.dot.blinks());
    // A row the list cuts shows the part of its dot it shows of it.
    let window = layout.window;
    let shows = |r: &Rect| r.overlaps(window);
    let mut dots: Vec<Rect> = layout
        .rows
        .iter()
        .zip(&view.rows)
        .filter_map(|((rect, _), row)| match row {
            InboxRow::Item(line) if !line.hidden && blinks(line.icon) && rect.size.h > 0 => {
                Some(item_dot(*rect))
            }
            _ => None,
        })
        .filter(shows)
        .collect();
    if let Some(detail) = view.detail.as_ref().filter(|d| blinks(d.icon)) {
        let title = detail_parts(detail, layout.detail).title;
        dots.push(detail_dot(detail, layout.detail, title));
    }
    dots
}

/// Signed distance to `icon`'s shape centred on the origin, about 12
/// logical pixels across.
fn icon_shape(icon: InboxIcon, x: f32, y: f32, s: f32) -> f32 {
    let ring =
        |cx: f32, cy: f32, r: f32| ((x - cx * s).hypot(y - cy * s) - r * s).abs() - STROKE * s;
    let line = |ax: f32, ay: f32, bx: f32, by: f32| {
        segment(x, y, ax * s, ay * s, bx * s, by * s) - STROKE * s
    };
    match icon {
        // A head with two eyes and an antenna.
        // Drawn by `agent_badge` instead; a robot if it ever got here.
        InboxIcon::Agent | InboxIcon::Badge(_) => robot(x, y, s),
        // A flag on its pole: the feature waits here for the user.
        InboxIcon::Gate => line(-3.8, -5.6, -3.8, 5.8).min(pennant(x, y, s)),
        InboxIcon::Repo => git_branch(x, y, s),
        InboxIcon::Worktree => folder(x, y, 0.72 * s) - 0.25 * s,
        InboxIcon::Failed => cross(x, y, 1.05 * s) - 0.2 * s,
        // Two branches' ends joined on the left; on the right, a line up
        // to an arrow pointing back at them.
        InboxIcon::PullRequest => ring(-3.6, -4.2, 1.7)
            .min(ring(-3.6, 4.2, 1.7))
            .min(ring(3.6, 4.2, 1.7))
            .min(line(-3.6, -2.5, -3.6, 2.5))
            .min(line(3.6, 2.5, 3.6, -2.0))
            .min(line(3.6, -2.0, 1.6, -4.2))
            .min(line(1.6, -4.2, -0.4, -4.2))
            .min(line(-0.4, -4.2, 1.4, -6.0))
            .min(line(-0.4, -4.2, 1.4, -2.4)),
        // An open issue: a ring round a dot.
        InboxIcon::Ticket => ring(0.0, 0.0, 5.4).min(x.hypot(y) - 1.6 * s),
        InboxIcon::Todo => {
            rounded_rect(x, y, -4.8 * s, -4.8 * s, 9.6 * s, 9.6 * s, 2.2 * s).abs() - STROKE * s
        }
    }
}

/// Signed distance to a gate's flag, filled: a triangle off the pole at
/// its left, pointing right.
fn pennant(x: f32, y: f32, s: f32) -> f32 {
    let corners = [(-3.8, -5.0), (4.8, -2.4), (-3.8, 0.6)];
    // Clockwise on screen: inside is left of each edge, at a positive
    // cross product.
    (0..3)
        .map(|k| {
            let (ax, ay) = corners[k];
            let (bx, by) = corners[(k + 1) % 3];
            let (ex, ey) = ((bx - ax) * s, (by - ay) * s);
            let cross = ex * (y - ay * s) - ey * (x - ax * s);
            -cross / ex.hypot(ey)
        })
        .fold(f32::MIN, f32::max)
}

/// Signed distance to a right arrow centred on the origin: the compose
/// chip's link to a workspace.
fn link_arrow(x: f32, y: f32, s: f32) -> f32 {
    let shaft = segment(x, y, -5.0 * s, 0.0, 5.0 * s, 0.0);
    let up = segment(x, y, 5.0 * s, 0.0, 1.5 * s, -3.5 * s);
    let down = segment(x, y, 5.0 * s, 0.0, 1.5 * s, 3.5 * s);
    shaft.min(up).min(down) - STROKE * s
}

impl Painter {
    /// The inbox panel for an output of `size`, inside a margin of `SHADOW`
    /// holding its drop shadow: its frame with the rows in view and the
    /// scrollbar's thumb drawn in, as `InboxLayers` shows them.
    #[cfg(test)]
    pub(super) fn inbox(
        &self,
        view: &InboxView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> smithay::backend::renderer::element::memory::MemoryRenderBuffer {
        let mut c = self.inbox_frame(&frame_view(view), size, scale, p);
        let layout = inbox_layout(view, size);
        let (origin, _) = super::shadowed(layout.panel);
        // Where a part at `loc` (output coordinates) lands in the buffer,
        // rounded as the renderer rounds it, and the window the rows are
        // cut to.
        let px = |v: f64| (v * scale).round() as i32;
        let (ox, oy) = (px(origin.x as f64), px(origin.y as f64));
        let at = |loc: Point<f64, Logical>| (px(loc.x) - ox, px(loc.y) - oy);
        let window: smithay::utils::Rectangle<i32, smithay::utils::Physical> =
            smithay::utils::Rectangle::from(layout.window).to_physical_precise_round(scale);
        let (wx, wy) = (window.loc.x - ox, window.loc.y - oy);
        let clip = [wx, wy, wx + window.size.w, wy + window.size.h];
        for (key, loc) in row_keys(view, &layout) {
            let row = self.inbox_row_canvas(&key, scale, p);
            let (x, y) = at(loc);
            blit(&mut c, &row, x, y, clip);
        }
        if let Some((loc, size)) = thumb_place(view, scroll_track(layout.list), inbox_page(size)) {
            let thumb = self.inbox_thumb(size, scale, p);
            let (x, y) = at(loc);
            let all = [0, 0, c.w, c.h];
            blit(&mut c, &thumb, x, y, all);
        }
        c.into_buffer(false)
    }

    /// The inbox panel's frame: all but its list's rows and the
    /// scrollbar's thumb, from `view` as `frame_view` keeps it.
    fn inbox_frame(
        &self,
        view: &InboxView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> Canvas {
        let layout = inbox_layout(view, size);
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let border = px(1).max(1);
        let by = Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y));
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);
        let divider = |c: &mut Canvas, y: i32| {
            c.fill(
                px(SHADOW) + border,
                y,
                px(panel.size.w) - 2 * border,
                border,
                p.border_variant,
            );
        };

        let scope: Vec<_> = layout.scope.iter().map(|(a, r)| (*a, shift(*r))).collect();
        self.inbox_title(&mut c, view, shift(layout.title), &scope, scale, p);
        let query = shift(layout.query);
        self.inbox_query(&mut c, view, query, scale, p);
        divider(&mut c, px(query.loc.y + query.size.h) - border);

        let list = shift(layout.list);
        let listed = view.total > 0;
        if !listed {
            self.centered(&mut c, &view.empty, font_size(), list, scale, p.placeholder);
        }
        // The line between the list and the detail.
        c.fill(
            px(list.loc.x + list.size.w) - border,
            px(list.loc.y),
            border,
            px(list.size.h),
            p.border_variant,
        );

        let detail = shift(layout.detail);
        match &view.detail {
            Some(d) => self.inbox_detail(&mut c, view, d, detail, scale, p),
            None if listed => {
                self.centered(
                    &mut c,
                    "Nothing selected",
                    font_size(),
                    detail,
                    scale,
                    p.placeholder,
                );
            }
            None => {}
        }

        let footer = shift(layout.footer);
        divider(&mut c, px(footer.loc.y));
        let spots: Vec<_> = layout.hints.iter().map(|(i, r)| (*i, shift(*r))).collect();
        let hover = match view.hover {
            Some(InboxHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(&mut c, &hint_strs(&view.hints), &spots, hover, scale, p);
        c
    }

    /// A row of the list drawn from `key`, on the list's ground.
    fn inbox_row_canvas(&self, key: &RowKey, scale: f64, p: &Palette) -> Canvas {
        let size = Size::from((key.w, row_height(&key.row)));
        let mut c = Canvas::new(super::physical(size, scale));
        let (w, h) = (c.w, c.h);
        c.fill(0, 0, w, h, p.elevated);
        self.inbox_row(&mut c, key, Rectangle::from_size(size), scale, p);
        c
    }

    /// The scrollbar's thumb, of `size`, as `bar_thumb` draws it, to blit.
    #[cfg(test)]
    fn inbox_thumb(&self, size: Size<i32, Logical>, scale: f64, p: &Palette) -> Canvas {
        let mut c = Canvas::new(super::physical(size, scale));
        let (w, h) = (c.w as f32, c.h as f32);
        c.rounded(0.0, 0.0, w, h, w / 2.0, mix(p.elevated, p.muted, 0.45));
        c
    }

    /// Draw `text` as `text` does, but the runs of characters the UI font
    /// lacks (`→`, `↑`) in the monospace font; cut off with "…" before
    /// `max_x`. Returns where it ends.
    #[allow(clippy::too_many_arguments)]
    fn any_text(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        let lacks = |ch: char| ch != ' ' && !self.has_glyph(ch);
        if !text.chars().any(lacks) {
            return self.text(c, text, size, x, max_x, band, scale, color);
        }
        let mut pen = x;
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let mono = lacks(first);
            let end = rest
                .char_indices()
                .find(|&(_, ch)| lacks(ch) != mono)
                .map_or(rest.len(), |(i, _)| i);
            let (run, after) = rest.split_at(end);
            let width = if mono {
                self.mono_width(run, size, scale)
            } else {
                self.text_width(run, size, scale)
            };
            // The last run, or one running past the end: what fits of it,
            // with "…", from the UI font.
            let ellipsis = self.text_width("…", size, scale);
            if !after.is_empty() && pen + width + ellipsis > max_x || pen + width > max_x {
                if mono {
                    return self.text(c, "…", size, pen, max_x, band, scale, color);
                }
                // Cut short even where it would just fit, for the "…".
                let limit = if after.is_empty() {
                    max_x
                } else {
                    max_x.min(pen + width - 0.5)
                };
                return self.text(c, run, size, pen, limit, band, scale, color);
            }
            pen = if mono {
                self.mono_text(c, run, size, pen, f32::MAX, band, scale, color)
            } else {
                self.text(c, run, size, pen, f32::MAX, band, scale, color)
            };
            rest = after;
        }
        pen
    }

    /// An item's mark in `rect` (logical, buffer coordinates): `icon` in
    /// `color` on a rounded square of `ground` tinted with it, the icon
    /// grown by `grow`. An agent's logo is `BADGE_LOGO` big, grown; its
    /// dot goes elsewhere.
    #[allow(clippy::too_many_arguments)]
    fn inbox_badge(
        &self,
        c: &mut Canvas,
        rect: Rect,
        icon: InboxIcon,
        color: Rgb,
        ground: Rgb,
        grow: f32,
        scale: f64,
    ) {
        let (x, y, w, h) = rect_px(rect, scale);
        let r = BADGE_RADIUS * grow * scale as f32;
        let fill = mix(ground, color, BADGE_TINT);
        c.rounded(x, y, w, h, r, fill);
        if let InboxIcon::Badge(badge) = icon {
            agent_icon(c, rect, logo_size(grow), badge.icon, color, scale);
            return;
        }
        let s = grow * scale as f32;
        icon_sdf(c, rect, scale, color, |x, y| icon_shape(icon, x, y, s));
    }

    /// The title row in `title`: "Inbox", the project's name, a tag while
    /// hidden items are listed, and the scope toggle's segments.
    fn inbox_title(
        &self,
        c: &mut Canvas,
        view: &InboxView,
        title: Rect,
        scope: &[(bool, Rect)],
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as f32;
        let s = scale as f32;
        let gap = (FIELD_GAP as f32 * s).round();
        let (x, mut right) = phys(title, scale);
        let x = x + ((PROJECT_MENU_PADDING as f32 + PADDING) * s).round();
        if let Some((_, first)) = scope.first() {
            right = px(first.loc.x) - gap;
        }
        // The tray over the field's magnifier, the title over its text.
        let mark = Rectangle::new(
            (
                title.loc.x + PROJECT_MENU_PADDING + PADDING as i32,
                title.loc.y,
            )
                .into(),
            (MENU_MARK_WIDTH, title.size.h).into(),
        );
        icon_sdf(c, mark, scale, p.accent, |x, y| tray(x, y, 0.95 * s));
        let x = x + px(MENU_MARK_WIDTH + MENU_MARK_GAP);
        let title_band = band(title, scale);
        let mut after = self.text(
            c,
            "Inbox",
            label_font_size(),
            x,
            right,
            title_band,
            scale,
            p.text,
        );
        if let Some(project) = &view.project {
            after = self.any_text(
                c,
                project,
                font_size(),
                after + 1.5 * gap,
                right,
                title_band,
                scale,
                p.placeholder,
            );
        }
        if view.show_hidden {
            self.text(
                c,
                "· hidden items",
                small_font_size(),
                after + gap,
                right,
                title_band,
                scale,
                p.warning,
            );
        }
        let hover = match view.hover {
            Some(InboxHit::Scope(all)) => Some(all),
            _ => None,
        };
        if let Some(on) = view.all {
            self.scope_toggle(c, scope, on, hover, scale, p);
        }
    }

    /// The scope toggle of `segments` (see `scope_segments`), as
    /// `Painter::segmented` draws a toggle: the scope shown (every
    /// workspace when `all`) filled, the one under the pointer (`hover`)
    /// lit. The inbox and the worktrees popup draw it alike.
    pub(super) fn scope_toggle(
        &self,
        c: &mut Canvas,
        segments: &[(bool, Rect)],
        all: bool,
        hover: Option<bool>,
        scale: f64,
        p: &Palette,
    ) {
        let (Some((_, first)), Some((_, last))) = (segments.first(), segments.last()) else {
            return;
        };
        let track = first.merge(*last);
        let pad = SCOPE_TRACK_PAD;
        let track = Rectangle::new(
            (track.loc.x - pad, track.loc.y - pad).into(),
            (track.size.w + 2 * pad, track.size.h + 2 * pad).into(),
        );
        let labelled: Vec<(&str, Rect)> = segments
            .iter()
            .map(|&(every, rect)| (if every { "All" } else { "This workspace" }, rect))
            .collect();
        let at = |scope: bool| segments.iter().position(|(s, _)| *s == scope);
        let on = at(all).unwrap_or(0);
        self.segmented(c, track, &labelled, on, hover.and_then(at), scale, p);
    }

    /// An outlined pill in `rect`, filled with `fill`.
    fn inbox_pill(&self, c: &mut Canvas, rect: Rect, fill: Rgb, scale: f64, p: &Palette) {
        let (x, y, w, h) = rect_px(rect, scale);
        let b = ((scale.round() as i32).max(1)) as f32;
        let r = BUTTON_RADIUS * scale as f32;
        c.rounded(x, y, w, h, r, p.border);
        c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, fill);
    }

    /// The field in `query`: a magnifier before the filter, or a plus (a
    /// pencil when editing) before the todo or ticket repository being
    /// composed, a todo with the chip saying which workspace it is linked
    /// to at its end.
    fn inbox_query(&self, c: &mut Canvas, view: &InboxView, query: Rect, scale: f64, p: &Palette) {
        let s = scale as f32;
        let mark = Rectangle::new(
            (
                query.loc.x + PROJECT_MENU_PADDING + PADDING as i32,
                query.loc.y,
            )
                .into(),
            (MENU_MARK_WIDTH, query.size.h).into(),
        );
        let line = match &view.compose {
            Some(compose) if compose.editing => {
                icon_sdf(c, mark, scale, p.accent, |x, y| pencil(x, y, s));
                &compose.text
            }
            Some(compose) => {
                icon_sdf(c, mark, scale, p.accent, |x, y| {
                    plus(x, y, 0.0, 0.0, 5.5 * s, s)
                });
                &compose.text
            }
            None => {
                let placeholder = &view.placeholder;
                return self.query_field(c, &view.query, placeholder, query, true, scale, p);
            }
        };
        self.edit_line(
            c,
            line,
            &view.placeholder,
            field_text(view, query, scale),
            band(query, scale),
            true,
            font_size(),
            scale,
            p,
        );
        let Some(compose) = view.compose.as_ref().filter(|c| !c.tickets) else {
            return;
        };
        let chip = compose_chip(compose, query);
        self.inbox_pill(c, chip, p.element, scale, p);
        let (x, right) = phys(chip, scale);
        let mut pen = x + (CHIP_PAD as f32 * s).round();
        let color = match compose.workspace {
            Some(_) => {
                let arrow = Rectangle::new(
                    (chip.loc.x + CHIP_PAD, chip.loc.y).into(),
                    (CHIP_ARROW, chip.size.h).into(),
                );
                icon_sdf(c, arrow, scale, p.accent, |x, y| link_arrow(x, y, s));
                pen += ((CHIP_ARROW + BUTTON_GAP) as f32 * s).round();
                p.text
            }
            None => p.placeholder,
        };
        let end = right - (CHIP_PAD as f32 * s).round() + s;
        self.any_text(
            c,
            chip_label(compose),
            small_font_size(),
            pen,
            end,
            band(chip, scale),
            scale,
            color,
        );
    }

    /// A row of the list drawn from `key` in `rect` (buffer coordinates,
    /// its buttons' as offset from there): a section's label (its icon,
    /// title and count, under a rule unless first), or an item's mark,
    /// title and age over its subtitle, on the selection's ground when
    /// selected and a lighter one under the pointer; a hidden item's
    /// faded (see `dim_colors`).
    fn inbox_row(&self, c: &mut Canvas, key: &RowKey, rect: Rect, scale: f64, p: &Palette) {
        let buttons: Vec<Rect> = key
            .buttons
            .iter()
            .map(|b| Rectangle::new(b.loc + rect.loc, b.size))
            .collect();
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let gap = (FIELD_GAP as f32 * s).round();
        let (x, y, w, _) = rect_px(rect, scale);
        let right = x + w - PADDING * s;
        let text_x = px(rect.loc.x + BADGE_INSET + BADGE + BADGE_GAP) as f32;
        let line = match &key.row {
            InboxRow::Label {
                icon,
                title,
                count,
                hidden,
                buttons: labels,
            } => {
                if !key.top {
                    let border = px(1).max(1);
                    let inset = px(BADGE_INSET);
                    c.fill(
                        x as i32 + inset,
                        y as i32 + px(4),
                        w as i32 - 2 * inset,
                        border,
                        p.border_variant,
                    );
                }
                // The label sits low, near the items it heads.
                let low = Rectangle::new(
                    (
                        rect.loc.x,
                        rect.loc.y + rect.size.h - count_height() - LABEL_LOW,
                    )
                        .into(),
                    (rect.size.w, count_height()).into(),
                );
                for (k, &button) in buttons.iter().enumerate() {
                    let label = labels.get(k).map_or("", |b| b.label.as_str());
                    let hot = key.hot == Some(k);
                    self.button(c, label, button, (hot, false), false, scale, p);
                }
                // The text stops short of the buttons.
                let right = match buttons.first() {
                    Some(first) => px(first.loc.x) as f32 - gap,
                    None => right,
                };
                let mark = Rectangle::new(
                    (rect.loc.x + BADGE_INSET, low.loc.y).into(),
                    (BADGE, low.size.h).into(),
                );
                icon_sdf(c, mark, scale, p.muted, |x, y| {
                    icon_shape(*icon, x, y, 0.9 * s)
                });
                let label_band = band(low, scale);
                let after = self.text(
                    c,
                    title,
                    small_font_size(),
                    text_x,
                    right,
                    label_band,
                    scale,
                    p.muted,
                );
                let number = count.to_string();
                let pill_w = extent(&number, detail_font_size()) + 2 * COUNT_PAD;
                let pill_x = after + gap;
                if pill_x + px(pill_w) as f32 <= right {
                    let (_, py, _, ph) = rect_px(low, scale);
                    let pw = px(pill_w) as f32;
                    c.rounded(pill_x, py, pw, ph, ph / 2.0, p.element);
                    let nw = self.text_width(&number, detail_font_size(), scale);
                    self.text(
                        c,
                        &number,
                        detail_font_size(),
                        pill_x + (pw - nw) / 2.0,
                        right,
                        label_band,
                        scale,
                        p.muted,
                    );
                    if *hidden > 0 {
                        self.text(
                            c,
                            &format!("{hidden} hidden"),
                            detail_font_size(),
                            pill_x + pw + gap,
                            right,
                            label_band,
                            scale,
                            p.placeholder,
                        );
                    }
                }
                return;
            }
            InboxRow::Item(line) => line,
        };

        // The highlight stops short of the rows above and below.
        let lit = Rectangle::new(
            (rect.loc.x, rect.loc.y + 2).into(),
            (rect.size.w, rect.size.h - 4).into(),
        );
        let hover = if key.hovered { 1.0 } else { 0.0 };
        self.row_highlight(c, lit, (key.selected, hover), scale, p);
        let ground = row_fill(p, key.selected, hover).unwrap_or(p.elevated);

        // The title's line, and the subtitle's under it; without a
        // subtitle, the title across the row.
        let (title_rect, subtitle_rect) = if line.subtitle.is_empty() {
            (rect, None)
        } else {
            let t = Rectangle::new(
                (rect.loc.x, rect.loc.y + ROW_TITLE_TOP).into(),
                (rect.size.w, row_title()).into(),
            );
            let st = Rectangle::new(
                (rect.loc.x, rect.loc.y + ROW_TITLE_TOP + row_title()).into(),
                (rect.size.w, row_subtitle()).into(),
            );
            (t, Some(st))
        };
        let tone = tone_color(line.tone, p);
        let dim = dim_colors(p, key.selected || key.hovered);
        let mark_color = if line.hidden { dim.2 } else { tone };
        // A hidden line's dot doesn't blink: nothing is composed over it.
        let icon = match line.icon {
            InboxIcon::Badge(badge) if line.hidden => InboxIcon::Badge(Badge {
                dot: Dot::Idle,
                ..badge
            }),
            icon => icon,
        };
        let badge = row_badge(rect);
        self.inbox_badge(c, badge, icon, mark_color, ground, 1.0, scale);
        if let InboxIcon::Badge(badge) = icon {
            status_dot(c, item_dot(rect), badge.dot, scale, p);
        }

        for (k, &button) in buttons.iter().enumerate() {
            let label = line.buttons.get(k).map_or("", |b| b.label.as_str());
            let hot = key.hot == Some(k);
            self.button(c, label, button, (hot, false), false, scale, p);
        }
        let end = match buttons.first() {
            Some(first) => px(first.loc.x) as f32 - gap,
            None => px(dot_slot(item_dot_line(rect)).loc.x) as f32,
        };
        let (title_color, subtitle_color) = if line.hidden {
            (dim.0, dim.1)
        } else {
            (p.text, p.muted)
        };
        let title_band = band(title_rect, scale);
        let mut title_end = end;
        if !line.age.is_empty() {
            let age_w = self.text_width(&line.age, small_font_size(), scale);
            let age_x = end - age_w;
            // Only where it leaves the title some room.
            if age_x > text_x + 4.0 * gap {
                self.text(
                    c,
                    &line.age,
                    small_font_size(),
                    age_x,
                    end + s,
                    title_band,
                    scale,
                    p.placeholder,
                );
                title_end = age_x - gap;
            }
        }
        self.any_text(
            c,
            &line.title,
            font_size(),
            text_x,
            title_end,
            title_band,
            scale,
            title_color,
        );
        if let Some(st) = subtitle_rect {
            let st_band = band(st, scale);
            let after = self.any_text(
                c,
                &line.subtitle,
                small_font_size(),
                text_x,
                end,
                st_band,
                scale,
                subtitle_color,
            );
            if let Some(marks) = &line.marks {
                self.inbox_marks(c, marks, after, end, st_band, scale, p);
            }
        }
    }

    /// `marks` from `x` to at most `max_x` (physical pixels) in the band
    /// `(top, height)`: as `git_marks` draws a branch's, then the stash
    /// count as the repositories panel says it.
    #[allow(clippy::too_many_arguments)]
    fn inbox_marks(
        &self,
        c: &mut Canvas,
        marks: &InboxMarks,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        p: &Palette,
    ) {
        let git = GitStatus {
            dirty: marks.dirty,
            ahead: marks.ahead,
            behind: marks.behind,
            // Any operation: it only says one stopped.
            op: marks.stopped.then_some(InProgress::Merge),
            ..GitStatus::default()
        };
        let after = self.git_marks(c, &git, x, max_x, band, scale, p);
        if marks.stashes > 0 {
            let gap = (FIELD_GAP as f32 * scale as f32).round();
            let note = format!("{} stashed", marks.stashes);
            self.text(
                c,
                &note,
                small_font_size(),
                after + gap,
                max_x,
                band,
                scale,
                p.placeholder,
            );
        }
    }

    /// The selected item's `detail` in `rect` (buffer coordinates): its
    /// dot and title, its fields as label and value, the heading over its
    /// block of monospace lines (cut short with a line saying how many
    /// more there are, or at its start with `block_tail`), and its buttons
    /// along the bottom.
    #[allow(clippy::too_many_arguments)]
    fn inbox_detail(
        &self,
        c: &mut Canvas,
        view: &InboxView,
        detail: &InboxDetailView,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let gap = (FIELD_GAP as f32 * s).round();
        let border = px(1).max(1);
        let parts = detail_parts(detail, rect);

        let title = parts.title;
        let (_, tright) = phys(title, scale);
        let badge = detail_badge(rect, title);
        let color = tone_color(detail.tone, p);
        let grow = DETAIL_GROW;
        self.inbox_badge(c, badge, detail.icon, color, p.elevated, grow, scale);
        let text_x = px(detail_text_x(title)) as f32;
        let text_end = tright - px(HELP_PADDING) as f32;
        // An agent's dot after its title, which stops short of it.
        let title_end = match detail.icon {
            InboxIcon::Badge(b) => {
                let dot = detail_dot(detail, rect, title);
                status_dot(c, dot, b.dot, scale, p);
                px(dot.loc.x - DETAIL_DOT_GAP / 2) as f32
            }
            _ => text_end,
        };
        // The title over the subtitle, the two centred on the mark.
        let title_line = detail_title_line(detail, rect, title);
        let title_band = band(title_line, scale);
        let subtitle_band = (!detail.subtitle.is_empty()).then(|| {
            let st = Rectangle::new(
                (title.loc.x, title_line.loc.y + title_line.size.h).into(),
                (title.size.w, line(small_font_size(), 5)).into(),
            );
            band(st, scale)
        });
        self.any_text(
            c,
            &detail.title,
            label_font_size(),
            text_x,
            title_end,
            title_band,
            scale,
            p.text,
        );
        if let Some(subtitle_band) = subtitle_band {
            self.any_text(
                c,
                &detail.subtitle,
                small_font_size(),
                text_x,
                text_end,
                subtitle_band,
                scale,
                p.muted,
            );
        }
        c.fill(
            px(rect.loc.x) + border,
            px(title.loc.y + title.size.h) - border,
            px(rect.loc.x + rect.size.w) - px(rect.loc.x) - 2 * border,
            border,
            p.border_variant,
        );

        for (field, (label, value)) in parts.fields.iter().zip(&detail.fields) {
            let (fx, fright) = phys(*field, scale);
            let field_band = band(*field, scale);
            let value_x = fx + px(parts.label_w) as f32;
            self.text(
                c,
                label,
                small_font_size(),
                fx,
                value_x - gap,
                field_band,
                scale,
                p.placeholder,
            );
            self.any_text(
                c,
                value,
                font_size(),
                value_x,
                fright,
                field_band,
                scale,
                p.text,
            );
        }

        if let (Some(heading), Some(text)) = (parts.heading, &detail.block_title) {
            let (hx, hright) = phys(heading, scale);
            self.text(
                c,
                &text.to_uppercase(),
                detail_font_size(),
                hx,
                hright,
                band(heading, scale),
                scale,
                p.placeholder,
            );
        }
        if let Some(block) = parts.block {
            let (bx, by, bw, bh) = rect_px(block, scale);
            c.rounded(bx, by, bw, bh, MENU_RADIUS * s, p.tab_active);
            let fit = ((block.size.h - 2 * BLOCK_PAD) / block_line()).max(0) as usize;
            let cut = detail.block.len() > fit && fit >= 2;
            let shown = if cut { fit.saturating_sub(1) } else { fit };
            let (lx, lright) = (
                bx + px(BLOCK_PAD + 2) as f32,
                bx + bw - px(BLOCK_PAD + 2) as f32,
            );
            let line_at = |n: usize| {
                Rectangle::new(
                    (
                        block.loc.x,
                        block.loc.y + BLOCK_PAD + n as i32 * block_line(),
                    )
                        .into(),
                    (block.size.w, block_line()).into(),
                )
            };
            let more = detail.block.len().saturating_sub(shown);
            // With the tail kept, the line saying what is cut goes first.
            let (lines, top, cut_at) = if detail.block_tail {
                (&detail.block[more..], usize::from(cut), 0)
            } else {
                (&detail.block[..shown.min(detail.block.len())], 0, shown)
            };
            for (n, text) in lines.iter().enumerate() {
                let text = text.replace('\t', "    ");
                self.mono_text(
                    c,
                    &text,
                    mono_font_size(),
                    lx,
                    lright,
                    band(line_at(top + n), scale),
                    scale,
                    p.text,
                );
            }
            if cut {
                let what = if detail.block_tail { "earlier" } else { "more" };
                self.text(
                    c,
                    &format!("… {more} {what}"),
                    small_font_size(),
                    lx,
                    lright,
                    band(line_at(cut_at), scale),
                    scale,
                    p.placeholder,
                );
            }
        }

        for (k, (&button, b)) in parts.buttons.iter().zip(&detail.buttons).enumerate() {
            let hot = view.hover == Some(InboxHit::DetailButton(k));
            // The first is what Enter does: in the accent.
            let primary = k == 0;
            let label_color = if primary { p.on_accent } else { p.text };
            // The button's own look; its label goes on it here, in the
            // small font.
            self.button(c, "", button, (hot, false), primary, scale, p);
            let (x, right) = phys(button, scale);
            let button_band = band(button, scale);
            let pad = px(BUTTON_PAD) as f32;
            self.text(
                c,
                &b.label,
                small_font_size(),
                x + pad,
                right - pad + s,
                button_band,
                scale,
                label_color,
            );
        }
    }
}

/// What a row of the list is drawn from, but where it goes: the key of
/// its buffer.
#[derive(Clone, Debug, PartialEq)]
struct RowKey {
    row: InboxRow,
    /// How wide it is; it is as high as its kind of row.
    w: i32,
    /// The list's first row: a label there has no rule over it.
    top: bool,
    selected: bool,
    hovered: bool,
    /// Its buttons, from its top left.
    buttons: Vec<Rect>,
    /// The one under the pointer.
    hot: Option<usize>,
}

/// The rows of `view` that show in `layout`, each with where it goes (its
/// top left, to a fraction).
fn row_keys(view: &InboxView, layout: &InboxLayout) -> Vec<(RowKey, Point<f64, Logical>)> {
    let tops = row_tops(view, layout.window);
    view.rows
        .iter()
        .zip(&layout.rows)
        .zip(tops)
        .enumerate()
        .filter(|(_, ((_, (rect, _)), _))| rect.size.h > 0)
        .map(|(i, ((row, (rect, buttons)), top))| {
            let item = matches!(row, InboxRow::Item(_));
            let hovered = matches!(
                view.hover,
                Some(InboxHit::Row(j) | InboxHit::Button(j, _)) if j == i
            );
            let key = RowKey {
                row: row.clone(),
                w: rect.size.w,
                top: view.first + i == 0,
                selected: item && view.selected == Some(i),
                hovered: item && hovered,
                buttons: buttons
                    .iter()
                    .map(|b| Rectangle::new(b.loc - rect.loc, b.size))
                    .collect(),
                hot: match view.hover {
                    Some(InboxHit::Button(j, k)) if j == i => Some(k),
                    _ => None,
                },
            };
            (key, (rect.loc.x as f64, top).into())
        })
        .collect()
}

/// `view` as the panel's frame shows it: without its rows, where it is
/// scrolled, or which row is selected or under the pointer; whether it
/// lists anything is kept, as a `total` of 0 or 1.
fn frame_view(view: &InboxView) -> InboxView {
    InboxView {
        rows: Vec::new(),
        first: 0,
        total: usize::from(!view.rows.is_empty()),
        selected: None,
        hover: view
            .hover
            .filter(|h| !matches!(h, InboxHit::Row(_) | InboxHit::Button(..))),
        part: 0.0,
        over: 0.0,
        ..view.clone()
    }
}

/// Draw `src` over `c` with its top left at (`x`, `y`), only within
/// `clip` (left, top, right and bottom edges); physical pixels.
pub(super) fn blit(
    c: &mut Canvas,
    src: &Canvas,
    x: i32,
    y: i32,
    [left, top, right, bottom]: [i32; 4],
) {
    let (x0, x1) = (x.max(left).max(0), (x + src.w).min(right).min(c.w));
    let (y0, y1) = (y.max(top).max(0), (y + src.h).min(bottom).min(c.h));
    let (w, from_px) = (c.w, &*src.px);
    let to_px = &mut *c.px;
    for py in y0..y1 {
        for px in x0..x1 {
            let from = (((py - y) * src.w + px - x) * 4) as usize;
            let to = ((py * w + px) * 4) as usize;
            let keep = 255 - from_px[from + 3] as u32;
            for k in 0..4 {
                let under = to_px[to + k] as u32 * keep / 255;
                to_px[to + k] = (from_px[from + k] as u32 + under).min(255) as u8;
            }
        }
    }
}

/// What the inbox panel's frame is drawn from: the view as `frame_view`
/// keeps it, the output's size, the theme and the scale.
type FrameKey = (InboxView, Size<i32, Logical>, super::Theme, f64);

/// The inbox panel as the chrome shows it, fading in and out (see
/// `Overlay`): its frame, a buffer per row of the list in view, and the
/// scrollbar's thumb, so scrolling the list only moves buffers.
#[derive(Default)]
pub(super) struct InboxLayers {
    overlay: super::Overlay<FrameKey>,
    rows: super::layers::RowCache<(RowKey, super::Theme, f64)>,
    /// The thumb, by its size.
    thumb: super::Cached<(Size<i32, Logical>, super::Theme, f64)>,
    /// Where the last `parts` laid the panel out, while it showed.
    pub(super) drawn: Option<InboxLayout>,
}

impl InboxLayers {
    /// The parts showing the inbox panel at `now`, front to back.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn parts(
        &mut self,
        view: Option<InboxView>,
        output: Size<i32, Logical>,
        theme: super::Theme,
        scale: f64,
        now: std::time::Instant,
        painter: &Painter,
        blink: super::layers::Blink,
    ) -> Vec<super::layers::Part> {
        use super::layers::{Part, dot_parts};
        let laid = view.as_ref().map(|view| inbox_layout(view, output));
        self.drawn = laid.clone();
        let placed = view.as_ref().zip(laid.as_ref()).map(|(view, layout)| {
            let (loc, size) = super::shadowed(layout.panel);
            ((frame_view(view), output, theme, scale), loc, size)
        });
        let (rows, thumb) = (&mut self.rows, &mut self.thumb);
        let p = theme.palette();
        let more = |_: &FrameKey| {
            let (Some(view), Some(layout)) = (&view, &laid) else {
                return Vec::new();
            };
            // The dots of the agents at work, in front of their rows.
            let at: Vec<_> = (layout.rows.iter())
                .zip(row_tops(view, layout.window))
                .map(|((rect, _), top)| (*rect, Point::from((rect.loc.x as f64, top))))
                .collect();
            let dots = inbox_blinkers(view, layout);
            let mut parts = dot_parts(blink, dots, &at, layout.window);
            let track = scroll_track(layout.list);
            if let Some((loc, size)) = thumb_place(view, track, inbox_page(output)) {
                let buffer = thumb.get((size, theme, scale), |(size, ..)| {
                    painter.bar_thumb(*size, scale, p)
                });
                parts.push(Part::new(buffer, track.loc, size, 1.0).at(loc));
            }
            for (key, loc) in row_keys(view, layout) {
                let size = Size::from((key.w, row_height(&key.row)));
                let buffer = rows.get((key, theme, scale), size, scale, |(key, ..)| {
                    painter.inbox_row_canvas(key, scale, p).into_buffer(true)
                });
                let part = Part::new(&buffer, track.loc, size, 1.0);
                parts.push(part.at(loc).clipped(layout.window));
            }
            parts
        };
        let parts = self.overlay.parts(
            placed,
            now,
            true,
            |(frame, output, ..)| {
                painter
                    .inbox_frame(frame, *output, scale, p)
                    .into_buffer(false)
            },
            more,
        );
        self.rows.sweep();
        // Gone for good: so are its rows.
        if view.is_none() && parts.is_empty() {
            self.rows.clear();
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{Theme, inside};

    fn button(label: &str, key: &str) -> InboxButton {
        InboxButton {
            label: label.into(),
            key: key.into(),
        }
    }

    #[test]
    fn a_detail_buttons_key_takes_no_room_on_it() {
        assert_eq!(
            detail_button_width(&button("Snooze", "Ctrl+Shift+H")),
            detail_button_width(&button("Snooze", ""))
        );
    }

    fn item(id: &str, title: &str, subtitle: &str, tone: InboxTone, age: &str) -> InboxRow {
        InboxRow::Item(InboxLine {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            icon: InboxIcon::Ticket,
            tone,
            age: age.into(),
            hidden: false,
            buttons: vec![
                button("Go to", "Enter"),
                button("Snooze", "Ctrl+H"),
                button("Dismiss", "Del"),
            ],
            marks: None,
        })
    }

    fn label(title: &str, count: usize, hidden: usize) -> InboxRow {
        InboxRow::Label {
            icon: InboxIcon::Repo,
            title: title.into(),
            count,
            hidden,
            buttons: Vec::new(),
        }
    }

    fn detail_buttons() -> Vec<InboxButton> {
        vec![
            button("Go to", "Enter"),
            button("Snooze 1h", "Ctrl+H"),
            button("Until tomorrow", "Ctrl+Shift+H"),
            button("Dismiss", "Del"),
        ]
    }

    fn agent_detail() -> InboxDetailView {
        let mut block: Vec<String> = (1..=17)
            .map(|n| format!("  {n:>3} │ let value = compute(input, {n});"))
            .collect();
        block.push("Do you want to make this edit to src/chrome/inbox.rs?".into());
        block.push("❯ 1. Yes".into());
        block.push("  2. Yes, and don't ask again this session (shift+tab)".into());
        block.push("  3. No, and tell Claude what to do differently (esc)".into());
        InboxDetailView {
            title: "claude · reviewer".into(),
            subtitle: String::new(),
            icon: InboxIcon::Ticket,
            tone: InboxTone::Blocked,
            fields: vec![
                ("Status".into(), "Blocked, waiting for input".into()),
                ("Model".into(), "claude-opus-5-5".into()),
                ("Workspace".into(), "backend".into()),
                ("Waiting".into(), "12m".into()),
            ],
            block_title: Some("Last output".into()),
            block,
            block_tail: true,
            buttons: detail_buttons(),
        }
    }

    fn git_detail() -> InboxDetailView {
        InboxDetailView {
            title: "backend".into(),
            subtitle: String::new(),
            icon: InboxIcon::Ticket,
            tone: InboxTone::Attention,
            fields: vec![
                ("Branch".into(), "feat/inbox → origin/feat/inbox".into()),
                ("Ahead".into(), "2 ahead, 1 behind".into()),
                ("Stashes".into(), "1".into()),
                ("In progress".into(), "merge".into()),
                ("Worktrees".into(), ".claude/worktrees/topic (dirty)".into()),
            ],
            block_title: Some("Changes".into()),
            block: vec![
                "M  src/inbox.rs".into(),
                "M  src/chrome/inbox.rs".into(),
                "A  src/inbox_store.rs".into(),
                "?? notes/a-very-long-path/that/goes/on/and/on/and/on/for/a/while/longer/than/the/pane/is/wide.md".into(),
                "UU src/main.rs".into(),
            ],
            block_tail: false,
            buttons: detail_buttons(),
        }
    }

    fn ci_detail() -> InboxDetailView {
        InboxDetailView {
            title: "Show every repository's changes as one diff".into(),
            subtitle: String::new(),
            icon: InboxIcon::Ticket,
            tone: InboxTone::Failed,
            fields: vec![
                ("Pull request".into(), "#142".into()),
                ("Repository".into(), "lgal/gerdr".into()),
                ("State".into(), "Failed".into()),
            ],
            block_title: Some("Checks".into()),
            block: vec![
                "failed  clippy".into(),
                "failed  test (ubuntu)".into(),
                "passed  build".into(),
            ],
            block_tail: false,
            buttons: vec![
                button("Open", "Enter"),
                button("Copy link", "Ctrl+C"),
                button("Snooze", "Ctrl+H"),
                button("Dismiss", "Del"),
            ],
        }
    }

    fn issue_detail() -> InboxDetailView {
        InboxDetailView {
            title: "Inbox: Linear issues assigned to me".into(),
            subtitle: String::new(),
            icon: InboxIcon::Ticket,
            tone: InboxTone::Info,
            fields: vec![
                ("Source".into(), "Linear".into()),
                ("Key".into(), "ENG-1234".into()),
                ("State".into(), "In Progress".into()),
                ("Labels".into(), "feature, ui".into()),
                ("Updated".into(), "3h ago".into()),
                (
                    "Link".into(),
                    "https://linear.app/acme/issue/ENG-1234/inbox-linear-issues-assigned-to-me"
                        .into(),
                ),
            ],
            block_title: None,
            block: Vec::new(),
            block_tail: false,
            buttons: vec![
                button("Open", "Enter"),
                button("Copy link", "Ctrl+C"),
                button("Snooze", "Ctrl+H"),
                button("Dismiss", "Del"),
            ],
        }
    }

    fn todo_detail() -> InboxDetailView {
        InboxDetailView {
            title: "Write the release notes for the inbox".into(),
            subtitle: String::new(),
            icon: InboxIcon::Ticket,
            tone: InboxTone::Info,
            fields: vec![
                ("Workspace".into(), "backend".into()),
                ("Created".into(), "2d ago".into()),
            ],
            block_title: None,
            block: Vec::new(),
            block_tail: false,
            buttons: vec![
                button("Go to", "Enter"),
                button("Edit", "Ctrl+E"),
                button("Done", "Del"),
                button("Delete", "Shift+Del"),
            ],
        }
    }

    fn rows() -> Vec<InboxRow> {
        vec![
            label("Agents", 2, 1),
            item(
                "agent:p1",
                "claude · reviewer",
                "backend · blocked",
                InboxTone::Blocked,
                "12m",
            ),
            item(
                "agent:p2",
                "codex",
                "frontend · working",
                InboxTone::Working,
                "3m",
            ),
            label("Git", 1, 0),
            item(
                "git:/src/backend",
                "backend",
                "feat/inbox · 2↑ 1↓ · merge in progress",
                InboxTone::Attention,
                "",
            ),
            label("GitHub", 2, 0),
            item(
                "ci:github.com/lgal/gerdr:pr/142",
                "Show every repository's changes as one diff in the repositories panel",
                "#142 · CI failed",
                InboxTone::Failed,
                "1h",
            ),
            item(
                "ci:github.com/lgal/gerdr:pr/140",
                "Make the help panel's rows clickable",
                "#140 · review requested",
                InboxTone::Review,
                "5h",
            ),
            label("Todos", 2, 0),
            item(
                "linear:abc",
                "Inbox: Linear issues assigned to me",
                "ENG-1234 · In Progress",
                InboxTone::Info,
                "3h",
            ),
            item(
                "todo:t1",
                "Write the release notes for the inbox",
                "backend",
                InboxTone::Info,
                "2d",
            ),
        ]
    }

    fn hints() -> Vec<(String, String)> {
        [
            ("Enter", "go to"),
            ("Del", "dismiss"),
            ("Ctrl+H", "snooze"),
            ("Ctrl+N", "new todo"),
            ("Alt+H", "hidden"),
            ("Up / Down", "select"),
            ("Esc", "close"),
        ]
        .into_iter()
        .map(|(k, a)| (k.into(), a.into()))
        .collect()
    }

    #[test]
    fn rows_listed_light_read_on_every_ground() {
        use crate::chrome::sidebar::contrast;
        for theme in [Theme::Dark, Theme::Light] {
            let p = theme.palette();
            // On the panel, and lit: selected, or hovered.
            for (what, ground, lit) in [
                ("panel", p.panel, false),
                ("elevated", p.elevated, false),
                ("selected", p.selected, true),
                ("element", p.element, true),
            ] {
                let (title, subtitle, mark) = dim_colors(p, lit);
                let ratio = contrast(title, ground);
                assert!(ratio >= 4.5, "{theme:?}: title on {what} {ratio:.2}:1");
                let ratio = contrast(mark, ground);
                assert!(ratio >= 3.0, "{theme:?}: mark on {what} {ratio:.2}:1");
                if lit {
                    // As any lit row's.
                    assert_eq!(subtitle, p.muted, "{theme:?}: subtitle on {what}");
                } else {
                    let ratio = contrast(subtitle, ground);
                    assert!(ratio >= 4.5, "{theme:?}: subtitle on {what} {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn agents_at_work_blink_but_not_hidden_ones() {
        use crate::agents::icons::AgentIcon;
        let working = InboxIcon::Badge(Badge {
            icon: AgentIcon::Claude,
            dot: Dot::Working,
        });
        let at_work = |hidden: bool| {
            InboxRow::Item(InboxLine {
                icon: working,
                hidden,
                ..match item("agent:p1", "claude", "w · working", InboxTone::Working, "") {
                    InboxRow::Item(line) => line,
                    _ => unreachable!(),
                }
            })
        };
        let mut v = view();
        v.rows = vec![label("Agents", 2, 0), at_work(false), at_work(true)];
        v.total = v.rows.len();
        v.selected = Some(1);
        v.detail = None;
        let output = (1400, 900).into();
        let layout = inbox_layout(&v, output);
        let dots = inbox_blinkers(&v, &layout);
        assert_eq!(dots, vec![item_dot(layout.rows[1].0)]);
        // At the row's right end, clear of its buttons.
        let (row, buttons) = &layout.rows[1];
        assert!(inside(*row, dots[0]) && dots[0].loc.x > row.loc.x + row.size.w / 2);
        assert!(buttons.iter().all(|b| b.loc.x + b.size.w <= dots[0].loc.x));
        // The detail of one at work blinks on its mark too.
        v.detail = Some(InboxDetailView {
            icon: working,
            ..agent_detail()
        });
        let layout = inbox_layout(&v, output);
        let dots = inbox_blinkers(&v, &layout);
        assert_eq!(dots.len(), 2);
        assert!(inside(layout.detail, dots[1]));
        // Just after the title, not at the row's end.
        let title = detail_parts(v.detail.as_ref().unwrap(), layout.detail).title;
        assert!(dots[1].loc.x > detail_text_x(title));
        assert!(dots[1].loc.x < title.loc.x + title.size.w - HELP_PADDING - DOT);
    }

    fn view() -> InboxView {
        let rows = rows();
        InboxView {
            project: Some("gerdr".into()),
            all: Some(true),
            query: Line::default(),
            placeholder: "Filter the inbox…".into(),
            compose: None,
            total: rows.len() + 6,
            first: 0,
            rows,
            selected: Some(1),
            hover: None,
            detail: Some(agent_detail()),
            hints: hints(),
            empty: "Nothing needs you".into(),
            show_hidden: false,
            part: 0.0,
            over: 0.0,
        }
    }

    fn with_detail(selected: usize, detail: InboxDetailView) -> InboxView {
        InboxView {
            selected: Some(selected),
            detail: Some(detail),
            ..view()
        }
    }

    fn compose(workspace: Option<&str>, editing: bool) -> InboxView {
        let text = "Ask about the deploy window";
        InboxView {
            compose: Some(InboxCompose {
                text: Line::from(text),
                workspace: workspace.map(str::to_owned),
                editing,
                tickets: false,
            }),
            placeholder: "New todo…".into(),
            ..with_detail(10, todo_detail())
        }
    }

    fn hidden() -> InboxView {
        let rows = vec![
            label("Agents", 0, 1),
            InboxRow::Item(InboxLine {
                hidden: true,
                subtitle: "frontend · dismissed".into(),
                buttons: vec![button("Restore", "Del"), button("Go to", "Enter")],
                ..match item("agent:p3", "aider", "", InboxTone::Done, "1d") {
                    InboxRow::Item(line) => line,
                    _ => unreachable!(),
                }
            }),
            label("GitHub", 0, 1),
            InboxRow::Item(InboxLine {
                hidden: true,
                subtitle: "#139 · snoozed until 09:00".into(),
                buttons: vec![button("Restore", "Del")],
                ..match item("ci:x", "Fix the CI cache", "", InboxTone::Failed, "2d") {
                    InboxRow::Item(line) => line,
                    _ => unreachable!(),
                }
            }),
        ];
        InboxView {
            total: rows.len(),
            rows,
            show_hidden: true,
            selected: Some(1),
            detail: Some(InboxDetailView {
                title: "aider".into(),
                subtitle: String::new(),
                icon: InboxIcon::Ticket,
                tone: InboxTone::Done,
                fields: vec![
                    ("Status".into(), "Done".into()),
                    ("Hidden".into(), "dismissed 1d ago".into()),
                ],
                block_title: Some("Last output".into()),
                block: vec!["All tests pass.".into()],
                block_tail: true,
                buttons: vec![button("Restore", "Del"), button("Go to", "Enter")],
            }),
            ..view()
        }
    }

    fn empty() -> InboxView {
        InboxView {
            rows: Vec::new(),
            total: 0,
            selected: None,
            detail: None,
            all: None,
            ..view()
        }
    }

    fn views() -> Vec<(&'static str, InboxView)> {
        vec![
            ("agent", view()),
            ("git", with_detail(4, git_detail())),
            ("ci", with_detail(6, ci_detail())),
            ("issue", with_detail(9, issue_detail())),
            ("todo", with_detail(10, todo_detail())),
            ("compose", compose(Some("backend"), false)),
            ("compose_none", compose(None, true)),
            ("hidden", hidden()),
            ("empty", empty()),
            (
                "hover",
                InboxView {
                    hover: Some(InboxHit::Button(2, 1)),
                    ..view()
                },
            ),
            (
                "hover_detail",
                InboxView {
                    hover: Some(InboxHit::DetailButton(1)),
                    ..view()
                },
            ),
        ]
    }

    fn centre(r: Rect) -> Point<f64, Logical> {
        (
            r.loc.x as f64 + r.size.w as f64 / 2.0,
            r.loc.y as f64 + r.size.h as f64 / 2.0,
        )
            .into()
    }

    fn apart(a: Rect, b: Rect) -> bool {
        a.loc.x + a.size.w <= b.loc.x
            || b.loc.x + b.size.w <= a.loc.x
            || a.loc.y + a.size.h <= b.loc.y
            || b.loc.y + b.size.h <= a.loc.y
    }

    const SIZES: [(i32, i32); 5] = [
        (1280, 800),
        (1920, 1080),
        (3840, 2160),
        (900, 600),
        (700, 500),
    ];

    #[test]
    fn every_part_is_inside_the_panel_and_apart() {
        for (w, h) in SIZES {
            let size = Size::from((w, h));
            for (name, v) in views() {
                let l = inbox_layout(&v, size);
                let what = format!("{name} at {w}×{h}");
                assert!(inside(Rectangle::from_size(size), l.panel), "{what}");
                assert!(l.panel.size.w <= INBOX_MAX_WIDTH, "{what}");
                for r in [l.title, l.query, l.list, l.detail, l.footer] {
                    assert!(inside(l.panel, r), "{what}: {r:?}");
                }
                assert!(apart(l.list, l.detail), "{what}");
                assert!(l.list.size.w >= INBOX_LIST_MIN.min(l.panel.size.w / 2));
                assert!(apart(l.query, l.list) && apart(l.list, l.footer), "{what}");
                assert!(
                    apart(l.title, l.query) && apart(l.detail, l.footer),
                    "{what}"
                );
                for (_, r) in &l.scope {
                    assert!(inside(l.title, *r), "{what}");
                }
                for (rect, buttons) in &l.rows {
                    // In the window, or cut by it.
                    let across = Rectangle::new(
                        (l.list.loc.x, rect.loc.y).into(),
                        (l.list.size.w, rect.size.h).into(),
                    );
                    assert!(inside(across, *rect), "{what}: {rect:?}");
                    assert!(
                        rect.size.h == 0 || !apart(*rect, l.window),
                        "{what}: {rect:?}"
                    );
                    for b in buttons {
                        assert!(inside(*rect, *b), "{what}");
                    }
                    assert!(buttons.windows(2).all(|b| apart(b[0], b[1])), "{what}");
                }
                assert!(l.rows.windows(2).all(|r| apart(r[0].0, r[1].0)), "{what}");
                for b in &l.detail_buttons {
                    assert!(inside(l.detail, *b), "{what}: {b:?}");
                }
                assert!(
                    l.detail_buttons.windows(2).all(|b| apart(b[0], b[1])),
                    "{what}"
                );
                for (_, r) in &l.hints {
                    assert!(inside(l.footer, *r), "{what}");
                }
                // The detail's own parts stay in it, above its buttons.
                if let Some(d) = &v.detail {
                    let parts = detail_parts(d, l.detail);
                    let tops = parts.buttons.iter().map(|b| b.loc.y).min();
                    let above = |r: Rect| tops.is_none_or(|t| r.loc.y + r.size.h <= t);
                    let mut all = parts.fields.clone();
                    all.extend(parts.heading);
                    all.extend(parts.block);
                    for r in all {
                        assert!(inside(l.detail, r) && above(r), "{what}: {r:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_of_rows_fits_the_list() {
        for (w, h) in SIZES {
            let size = Size::from((w, h));
            let page = inbox_page(size);
            let rows: Vec<_> = (0..page)
                .map(|n| item(&n.to_string(), "t", "s", InboxTone::Info, ""))
                .collect();
            let v = InboxView { rows, ..view() };
            let l = inbox_layout(&v, size);
            assert_eq!(l.rows.len(), page);
            let last = l.rows.last().map(|(r, _)| *r).unwrap();
            assert!(inside(l.list, last), "{w}×{h}");
            // And one more would not have.
            assert!(
                last.loc.y + last.size.h + inbox_row_px()
                    > l.list.loc.y + l.list.size.h - INBOX_PAD
                    || l.footer.size.h < footer_height(usize::MAX),
                "{w}×{h}"
            );
        }
        assert!(inbox_page((1280, 800).into()) >= 10);
        assert_eq!(inbox_page((300, 120).into()), 1);
    }

    #[test]
    fn a_label_has_its_buttons_always() {
        let size: Size<i32, Logical> = (1280, 800).into();
        let mut v = view();
        let InboxRow::Label { buttons, .. } = &mut v.rows[0] else {
            panic!("row 0 is a label");
        };
        *buttons = vec![button("Dismiss all", "Ctrl+Del")];
        let l = inbox_layout(&v, size);
        let (label, label_buttons) = &l.rows[0];
        assert_eq!(label_buttons.len(), 1);
        let b = label_buttons[0];
        assert!(inside(*label, b));
        assert_eq!(inbox_hit(&v, &l, centre(b)), Some(InboxHit::Button(0, 0)));
        // At the right, where the items' buttons end.
        let item_end = l.rows[1].1.last().map(|r| r.loc.x + r.size.w);
        assert_eq!(Some(b.loc.x + b.size.w), item_end);
    }

    #[test]
    fn hits_land_on_what_is_under_them() {
        let size: Size<i32, Logical> = (1280, 800).into();
        let v = view();
        let l = inbox_layout(&v, size);
        assert_eq!(inbox_hit(&v, &l, (1.0, 1.0).into()), None);
        assert_eq!(inbox_hit(&v, &l, centre(l.title)), Some(InboxHit::Panel));
        assert_eq!(inbox_hit(&v, &l, centre(l.query)), Some(InboxHit::Query));
        // The footer's key hints are buttons, but not one offering keys to
        // choose from.
        assert_eq!(l.hints.len(), v.hints.len());
        for (i, r) in &l.hints {
            let want = (!v.hints[*i].0.contains(" / ")).then_some(InboxHit::Hint(*i));
            let got = inbox_hit(&v, &l, centre(*r));
            assert!(got == want || want.is_none() && got == Some(InboxHit::Panel));
        }
        // The scope toggle's segments.
        assert_eq!(l.scope.len(), 2);
        for (all, r) in &l.scope {
            assert_eq!(inbox_hit(&v, &l, centre(*r)), Some(InboxHit::Scope(*all)));
        }
        assert!(inbox_layout(&empty(), size).scope.is_empty());
        // Rows, by index into the rows in view; the selected one has its
        // buttons, the others none.
        for (i, (r, buttons)) in l.rows.iter().enumerate() {
            let at = (r.loc.x as f64 + 30.0, r.loc.y as f64 + 4.0).into();
            assert_eq!(inbox_hit(&v, &l, at), Some(InboxHit::Row(i)));
            assert_eq!(buttons.is_empty(), i != 1, "row {i}");
        }
        assert_eq!(l.rows[1].1.len(), 3);
        for (k, b) in l.rows[1].1.iter().enumerate() {
            assert_eq!(inbox_hit(&v, &l, centre(*b)), Some(InboxHit::Button(1, k)));
        }
        // Hovering another item shows its buttons too; the selected one
        // keeps its own.
        let hovered = InboxView {
            hover: Some(InboxHit::Row(2)),
            ..v.clone()
        };
        let lh = inbox_layout(&hovered, size);
        assert!(lh.rows[1].1.len() == 3 && lh.rows[2].1.len() == 3);
        assert!(lh.rows[0].1.is_empty());
        // The detail's buttons.
        assert_eq!(l.detail_buttons.len(), 4);
        for (k, b) in l.detail_buttons.iter().enumerate() {
            assert_eq!(
                inbox_hit(&v, &l, centre(*b)),
                Some(InboxHit::DetailButton(k))
            );
        }
        assert_eq!(inbox_hit(&v, &l, centre(l.detail)), Some(InboxHit::Panel));
        // Below the last row, still in the list: on nothing.
        let (last, _) = l.rows.last().unwrap();
        let below = (centre(*last).x, (last.loc.y + last.size.h + 10) as f64).into();
        assert_eq!(inbox_hit(&v, &l, below), Some(InboxHit::Panel));
    }

    /// A label, then `n` items.
    fn long_rows(n: usize) -> Vec<InboxRow> {
        std::iter::once(label("Git", n, 0))
            .chain((0..n).map(|n| item(&n.to_string(), "t", "s", InboxTone::Info, "")))
            .collect()
    }

    #[test]
    fn a_scrolled_list_moves_up_by_part_of_its_first_row_cut_by_its_window() {
        let size: Size<i32, Logical> = (1280, 800).into();
        let page = inbox_page(size);
        let whole = InboxView {
            rows: long_rows(2 * page),
            selected: None,
            ..view()
        };
        let scrolled = InboxView {
            part: 0.5,
            ..whole.clone()
        };
        let (a, b) = (inbox_layout(&whole, size), inbox_layout(&scrolled, size));
        assert_eq!(a.window, b.window);
        assert!(inside(b.list, b.window));
        // Up half the first row, all of them.
        assert_eq!(b.rows[0].0.loc.y, b.window.loc.y - inbox_label() / 2);
        for ((ra, _), (rb, _)) in a.rows.iter().zip(&b.rows) {
            if ra.size.h > 0 && rb.size.h > 0 {
                assert_eq!(rb.loc.y, ra.loc.y - inbox_label() / 2);
            }
        }
        // The last row showing is cut by the window's bottom, and those
        // under it take no room.
        let bottom = b.window.loc.y + b.window.size.h;
        let shown: Vec<_> = b.rows.iter().filter(|(r, _)| r.size.h > 0).collect();
        let last = shown.last().unwrap().0;
        assert!(last.loc.y < bottom && last.loc.y + last.size.h >= bottom);
        assert!(shown.len() < b.rows.len());
        // Above the window, the first row is not hit; at its bottom, the
        // last is.
        let x = b.window.loc.x as f64 + 40.0;
        let above = (x, b.window.loc.y as f64 - 2.0).into();
        assert_eq!(inbox_hit(&scrolled, &b, above), Some(InboxHit::Panel));
        let low = (x, bottom as f64 - 2.0).into();
        assert_eq!(
            inbox_hit(&scrolled, &b, low),
            Some(InboxHit::Row(shown.len() - 1))
        );
        // To the nearest pixel, and moved by a stretch past an end.
        let fraction = InboxView {
            part: 0.3,
            ..whole.clone()
        };
        let l = inbox_layout(&fraction, size);
        let cut = (0.3 * inbox_label() as f64).round() as i32;
        assert_eq!(l.rows[0].0.loc.y, b.window.loc.y - cut);
        for over in [20.0, -20.0] {
            let stretched = InboxView {
                over,
                ..whole.clone()
            };
            let l = inbox_layout(&stretched, size);
            assert_eq!(l.rows[0].0.loc.y, l.window.loc.y + over as i32);
            assert_eq!(l.rows[0].0.size.h, inbox_label());
        }
    }

    #[test]
    fn the_thumb_goes_along_the_track_with_the_list() {
        let size: Size<i32, Logical> = (1280, 800).into();
        let page = inbox_page(size);
        let track = scroll_track(inbox_layout(&view(), size).list);
        let at = |first: usize, part: f64| {
            let v = InboxView {
                rows: long_rows(page),
                total: 4 * page,
                first,
                part,
                ..view()
            };
            thumb_place(&v, track, page).unwrap()
        };
        let (top, size_top) = at(0, 0.0);
        assert_eq!(top.y, track.loc.y as f64);
        // To the nearest pixel, as every thumb (`Thumb::of`).
        assert_eq!(size_top.h, (track.size.h as f64 / 4.0).round() as i32);
        let (end, _) = at(3 * page, 0.0);
        assert_eq!(
            end.y + size_top.h as f64,
            (track.loc.y + track.size.h) as f64
        );
        // A part of a row moves it a part of the way.
        let (a, _) = at(2, 0.0);
        let (b, _) = at(2, 0.5);
        let (c, _) = at(3, 0.0);
        assert!(a.y < b.y && b.y < c.y);
        assert!((b.y - (a.y + c.y) / 2.0).abs() < 1e-9);
        // A list that fits has none.
        let fits = InboxView {
            total: page,
            ..view()
        };
        assert_eq!(thumb_place(&fits, track, page), None);
    }

    #[test]
    fn scrolling_by_part_of_a_row_draws_nothing_again() {
        let painter = Painter::new();
        let mut layers = InboxLayers::default();
        let size: Size<i32, Logical> = (1280, 800).into();
        let page = inbox_page(size);
        let all = long_rows(4 * page);
        let at = |first: usize, part: f64| InboxView {
            rows: all[first..].to_vec(),
            total: all.len(),
            first,
            part,
            // Row 3, an item.
            selected: Some(3 - first),
            ..view()
        };
        // The rows showing, by index into all of them.
        let shown = |v: &InboxView| -> Vec<usize> {
            let l = inbox_layout(v, size);
            (0..v.rows.len())
                .filter(|&i| l.rows[i].0.size.h > 0)
                .map(|i| v.first + i)
                .collect()
        };
        let window = inbox_layout(&view(), size).window;
        let t = std::time::Instant::now();
        // Opened, then faded in.
        let mut was = at(2, 0.25);
        layers.parts(Some(was.clone()), size, Theme::Dark, 1.0, t, &painter, None);
        let later = t + std::time::Duration::from_secs(1);
        let parts = layers.parts(
            Some(was.clone()),
            size,
            Theme::Dark,
            1.0,
            later,
            &painter,
            None,
        );
        let frame = layers.overlay.cached.key.clone();
        let mut drawn = layers.rows.drawn();
        assert_eq!(drawn, shown(&was).len());
        // The thumb, a part per row showing, the frame.
        assert_eq!(parts.len(), shown(&was).len() + 2);
        // A part of a row on, then on past a row, then still: only the
        // rows coming into view are drawn, and the frame not again.
        for (first, part) in [(2, 0.6), (3, 0.1), (3, 0.1)] {
            let v = at(first, part);
            let parts = layers.parts(
                Some(v.clone()),
                size,
                Theme::Dark,
                1.0,
                later,
                &painter,
                None,
            );
            let before = shown(&was);
            let new = shown(&v).iter().filter(|r| !before.contains(r)).count();
            assert_eq!(layers.rows.drawn(), drawn + new, "at {first} {part}");
            assert_eq!(layers.overlay.cached.key, frame);
            // The first row up by its part, to the fraction, in the window.
            let row = &parts[1];
            let want = window.loc.y as f64 - part * inbox_row_px() as f64;
            assert!((row.loc.y - want).abs() < 1e-9, "{} {want}", row.loc.y);
            assert_eq!(row.clip, Some(window));
            drawn = layers.rows.drawn();
            was = v;
        }
        // Closed and faded out, its rows are let go of.
        layers.parts(None, size, Theme::Dark, 1.0, later, &painter, None);
        let gone = later + std::time::Duration::from_secs(1);
        assert!(
            layers
                .parts(None, size, Theme::Dark, 1.0, gone, &painter, None)
                .is_empty()
        );
    }

    #[test]
    fn the_buffer_shows_the_rows_where_the_layers_put_them() {
        let painter = Painter::new();
        let size: Size<i32, Logical> = (1280, 800).into();
        let page = inbox_page(size);
        let v = InboxView {
            rows: long_rows(2 * page),
            total: 2 * page + 1,
            part: 0.5,
            ..view()
        };
        // Drawn either way, the panel buffer and the frame differ only
        // where rows or the thumb go.
        let p = Theme::Dark.palette();
        let mut whole = painter.inbox(&v, size, 1.0, p);
        let mut frame = painter
            .inbox_frame(&frame_view(&v), size, 1.0, p)
            .into_buffer(false);
        let pixels = |b: &mut smithay::backend::renderer::element::memory::MemoryRenderBuffer| {
            let mut out = Vec::new();
            let _ = b.render().draw(|mem| {
                out.extend_from_slice(mem);
                Ok::<_, ()>(Vec::new())
            });
            out
        };
        let (a, b) = (pixels(&mut whole), pixels(&mut frame));
        assert_eq!(a.len(), b.len());
        let layout = inbox_layout(&v, size);
        let (origin, outer) = super::super::shadowed(layout.panel);
        let track = scroll_track(layout.list);
        let mut differ = 0;
        for (i, (x, y)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
            if x != y {
                let at = Point::from((
                    (i as i32 % outer.w) + origin.x,
                    (i as i32 / outer.w) + origin.y,
                ));
                let on = |r: Rect| r.contains(at);
                assert!(on(layout.window) || on(track), "{at:?}");
                differ += 1;
            }
        }
        assert!(differ > 0);
    }

    #[test]
    fn a_narrow_row_keeps_room_for_its_title() {
        let size: Size<i32, Logical> = (700, 500).into();
        let v = InboxView {
            rows: vec![InboxRow::Item(InboxLine {
                buttons: (0..8).map(|n| button(&format!("Act {n}"), "")).collect(),
                ..match item("a", "t", "s", InboxTone::Info, "1m") {
                    InboxRow::Item(line) => line,
                    _ => unreachable!(),
                }
            })],
            selected: Some(0),
            ..view()
        };
        let l = inbox_layout(&v, size);
        let (rect, buttons) = &l.rows[0];
        assert!(!buttons.is_empty() && buttons.len() < 8);
        assert!(buttons[0].loc.x >= rect.loc.x + ROW_TEXT_MIN);
    }

    #[test]
    fn the_field_spot_is_the_field() {
        let size: Size<i32, Logical> = (1280, 800).into();
        let v = InboxView {
            query: Line::from("git"),
            ..view()
        };
        let spot = inbox_field(&v, &inbox_layout(&v, size), 1.0);
        let l = inbox_layout(&v, size);
        assert_eq!(spot.area, l.query);
        assert_eq!(spot.line, Line::from("git"));
        assert_eq!(spot.text, query_text(l.query, 1.0));
        // While composing, the todo's text, ending before the chip.
        let c = compose(Some("backend"), false);
        let spot = inbox_field(&c, &inbox_layout(&c, size), 2.0);
        assert_eq!(spot.line, Line::from("Ask about the deploy window"));
        let chip = compose_chip(c.compose.as_ref().unwrap(), spot.area);
        assert!(inside(spot.area, chip));
        assert!(spot.text.1 <= (chip.loc.x * 2) as f32);
        assert!(spot.text.0 < spot.text.1);
        assert_eq!(
            inbox_hit(&c, &inbox_layout(&c, size), centre(chip)),
            Some(InboxHit::Query)
        );
    }

    #[test]
    fn it_paints() {
        let painter = Painter::new();
        for (_, v) in views() {
            for (w, h) in [(1280, 800), (700, 500), (200, 100)] {
                let _ = painter.inbox(&v, (w, h).into(), 1.0, Theme::Dark.palette());
            }
            let _ = painter.inbox(&v, (1280, 800).into(), 2.0, Theme::Light.palette());
        }
    }

    /// With `GERDR_DUMP_DIR` set, write the panel there as images to look
    /// at (both themes, scale 1 and 2, and a narrow output).
    #[test]
    fn dump_inbox() {
        let Some(dir) = std::env::var_os("GERDR_DUMP_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        let painter = Painter::new();
        let size: Size<i32, Logical> = (1280, 800).into();
        let narrow = Size::from((700, 500));
        for (theme, scale) in [
            (Theme::Dark, 1.0),
            (Theme::Light, 1.0),
            (Theme::Dark, 2.0),
            (Theme::Light, 2.0),
        ] {
            let cases = views()
                .into_iter()
                .map(|(name, v)| (name.to_owned(), v, size))
                .chain([
                    ("narrow".to_owned(), view(), narrow),
                    (
                        "narrow_git".to_owned(),
                        with_detail(4, git_detail()),
                        narrow,
                    ),
                ]);
            for (name, view, size) in cases {
                let panel = inbox_layout(&view, size).panel;
                let w = ((panel.size.w + 2 * SHADOW) as f64 * scale).round() as usize;
                let mut buffer = painter.inbox(&view, size, scale, theme.palette());
                let mut out = Vec::new();
                let _ = buffer.render().draw(|mem| {
                    let h = mem.len() / 4 / w;
                    out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
                    for px in mem.as_chunks::<4>().0 {
                        let a = px[3] as u32;
                        // Premultiplied over a grey ground.
                        for c in [px[2], px[1], px[0]] {
                            out.push((c as u32 + 0x80 * (255 - a) / 255) as u8);
                        }
                    }
                    Ok::<_, ()>(Vec::new())
                });
                let file = format!("inbox_{name}_{}_{scale}.ppm", theme.name());
                let _ = std::fs::write(dir.join(file), out);
            }
        }
    }
}
