//! The inbox panel: what wants the user across the shown project, a
//! section per kind (agents, repos, pull requests, tickets), as a grouped
//! list on the
//! left under a field filtering it (and composing todos), the selected
//! item's detail on the right, and the footer's key hints.
//!
//! This module only knows what it draws: the model (`crate::inbox`) turns
//! its items into an `InboxView`.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    Badge, DOT_SLOT, FIELD_GAP, HELP_MARGIN, HELP_PADDING, PADDING, PROJECT_MENU_PADDING, Palette,
    ROW_BUTTON_INSET, Rect, Rgb, detail_font_size, font_size, footer_height, label_font_size, line,
    mix, mono_font_size, project_menu_input, row_button, row_dot, small_font_size,
};
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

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

/// What the chip at the end of the field says while composing.
fn chip_label(compose: &InboxCompose) -> &str {
    compose.workspace.as_deref().unwrap_or(NO_WORKSPACE)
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

/// What the inbox panel's frame is drawn from: the view as `frame_view`
/// keeps it, the output's size, the theme and the scale.
type FrameKey = (InboxView, Size<i32, Logical>, super::Theme, f64);
