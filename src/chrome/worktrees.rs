//! The worktrees popup: the worktrees of a workspace's repository, or of
//! every repository the workspaces are in, a section per repository, under
//! a field filtering them; each with where it stands and, on the selected
//! or hovered row, buttons to review, check out, merge and delete it.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    FieldSpot, HELP_MARGIN, PROJECT_MENU_PADDING, ROW_BUTTON_INSET, Rect, font_size, footer_height,
    label_font_size, line, project_menu_input, project_menu_row, project_menu_section, row_button,
    search::query_text,
};
use crate::geometry::{Logical, Rectangle, Size};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The popup: at most this wide, its title row this high.
const WORKTREES_WIDTH: i32 = 640;
fn worktrees_title() -> i32 {
    line(label_font_size(), 27)
}
/// The fewest and most entries it shows; it scrolls for more.
const WORKTREES_MIN_ROWS: i32 = 3;
const WORKTREES_MAX_ROWS: i32 = 14;
/// The gap between a row's buttons, and the room either side of a
/// button's label.
const WORKTREE_BUTTON_GAP: i32 = 4;
const WORKTREE_BUTTON_PAD: i32 = 10;
/// How high a worktree's row is, and a repository's label.
pub fn worktrees_row() -> i32 {
    project_menu_row()
}
pub fn worktrees_label() -> i32 {
    project_menu_section()
}

/// What the worktrees popup shows.
#[derive(Clone, Debug, PartialEq)]
pub struct WorktreesView {
    /// The entries in view, scrolled, then those under the list shown in
    /// part (in its last rows' room, or as it scrolls part of a row).
    pub entries: Vec<WorktreeEntry>,
    /// How high the list is kept, whatever is in view, so it does not
    /// change as it scrolls; entries past it show in part.
    pub list_height: i32,
    /// The selected entry, by index into `entries`.
    pub selected: Option<usize>,
    pub hover: Option<WorktreesHit>,
    /// The footer's key hints, as (key, what it does).
    pub hints: Vec<(String, String)>,
    /// What the list is filtered by.
    pub query: Line,
    /// Every repository's worktrees are listed, not just the workspace's.
    pub all: bool,
    /// The workspace's repository, by its folder's name; `None` when the
    /// workspace isn't in one (and there is no choice).
    pub repo: Option<String>,
    /// What the list says when it is empty.
    pub empty: String,
    /// The part of the first worktree scrolled past, 0 to 1.
    pub part: f64,
    /// How far the entries are moved down (up when negative) past an end
    /// of the list, in logical pixels, as it stretches or bounces.
    pub overscroll: f64,
    /// Where the list stands, for its scrollbar; none while it all shows.
    pub bar: Option<super::ListBar>,
}

/// An entry of the worktrees popup.
#[derive(Clone, Debug, PartialEq)]
pub enum WorktreeEntry {
    /// A repository's section label, its folder's name; not selectable.
    Repo(String),
    Worktree(WorktreeLine),
}

/// A worktree's row.
#[derive(Clone, Debug, PartialEq)]
pub struct WorktreeLine {
    /// Its branch, else its folder's name.
    pub name: String,
    /// Where it is, from its repository's main worktree.
    pub path: String,
    pub dirty: bool,
    /// Where it stands: "unmerged", "gone", "merged", "main worktree".
    pub tag: String,
    pub state: LineState,
    /// What it can have done, shown on it when selected or hovered.
    pub buttons: Vec<WorktreeButton>,
}

/// What a worktree's row says besides its tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineState {
    /// Done with, or the main worktree: in muted colours.
    Settled,
    /// It needs a look: its tag in the warning colour.
    Attention,
    /// Delete was asked for once: what a second time does.
    Armed(String),
    /// Something is being done to it, as "deleting…".
    Busy(String),
}

/// A button on a worktree's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeButton {
    Diff,
    Checkout,
    Merge,
    Delete,
}

/// What the pointer is over in the worktrees popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreesHit {
    /// An entry, by index into `WorktreesView::entries`.
    Entry(usize),
    /// A button on an entry's row.
    Button(usize, WorktreeButton),
    /// The filter field.
    Query,
    /// The scope toggle's segment for every repository (`true`) or the
    /// workspace's.
    Scope(bool),
    /// A key hint in the footer, by index into `WorktreesView::hints`.
    Hint(usize),
    /// Inside the panel, on nothing.
    Panel,
}

/// Where the worktrees popup's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreesLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The scope toggle's segments, as (for every repository, rect); none
    /// without a choice.
    pub scope: Vec<(bool, Rect)>,
    pub query: Rect,
    /// Per entry, its rect and its buttons' (none unless selected or
    /// hovered). A scrolled list's entries reach out of `list`.
    pub entries: Vec<(Rect, Vec<(WorktreeButton, Rect)>)>,
    /// Where the entries show.
    pub list: Rect,
    pub footer: Rect,
    /// The footer's key hints, by index into `WorktreesView::hints`.
    pub hints: Vec<(usize, Rect)>,
}

/// Where the worktrees popup's top is on an output of `size`: a sixth of
/// the way down.
fn worktrees_top(size: Size<i32, Logical>) -> i32 {
    (size.h / 6).max(HELP_MARGIN)
}

/// How many entries the worktrees popup shows at once on an output of
/// `size`: as many as fit between its top and the bottom margin with the
/// footer at its tallest.
pub fn worktrees_page(size: Size<i32, Logical>) -> usize {
    let room = size.h
        - worktrees_top(size)
        - HELP_MARGIN
        - worktrees_title()
        - project_menu_input()
        - 2 * PROJECT_MENU_PADDING
        - footer_height(usize::MAX);
    (room / project_menu_row()).clamp(WORKTREES_MIN_ROWS, WORKTREES_MAX_ROWS) as usize
}

/// The scrollbar of the popup's list laid out as `layout`, in the gutter
/// right of its entries; none while they all show.
pub fn worktrees_thumb(view: &WorktreesView, layout: &WorktreesLayout) -> Option<super::Thumb> {
    let list = layout.list;
    let track = super::gutter_track(list.loc.x + list.size.w, list);
    super::Thumb::of(track, list.size.h as f64, view.bar?)
}

/// How high `entry` is in the list.
fn height(entry: &WorktreeEntry) -> i32 {
    match entry {
        WorktreeEntry::Repo(_) => worktrees_label(),
        WorktreeEntry::Worktree(_) => worktrees_row(),
    }
}

/// The list's first entry is the label of the first worktree's repository,
/// kept on top as the worktrees under it scroll.
fn pinned(view: &WorktreesView) -> bool {
    matches!(view.entries.first(), Some(WorktreeEntry::Repo(_)))
}

/// How far up `view`'s entries are moved by the part of its first
/// worktree scrolled past, and how far its label on top: not at all, but
/// for the next repository's label pushing it out (logical pixels, to the
/// fraction).
///
/// Scrolling one worktree moves the next one up to where the first is:
/// the first's height, and the next one's label's when it has one.
fn scrolled_by(view: &WorktreesView) -> (f64, f64) {
    let skip = usize::from(pinned(view));
    let mut rest = view.entries.iter().skip(skip);
    let Some(first) = rest.next() else {
        return (0.0, 0.0);
    };
    let label = rest
        .next()
        .filter(|entry| matches!(entry, WorktreeEntry::Repo(_)))
        .map_or(0, height);
    let shift = view.part.clamp(0.0, 1.0) * (height(first) + label) as f64;
    let pushed = if label > 0 {
        (shift - height(first) as f64).max(0.0)
    } else {
        0.0
    };
    (shift, pushed)
}

/// Where the tops of `view`'s entries go, the list starting at `start`
/// (logical pixels, to the fraction): moved up as scrolled (see
/// `scrolled_by`) and with the overscroll. The label on top keeps its
/// place past the end, the worktrees going on under it.
fn entry_tops(view: &WorktreesView, start: i32) -> Vec<f64> {
    let (shift, pushed) = scrolled_by(view);
    let pin = pinned(view);
    let mut y = start;
    view.entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let top = if i == 0 && pin {
                y as f64 - pushed + view.overscroll.max(0.0)
            } else {
                y as f64 - shift + view.overscroll
            };
            y += height(entry);
            top
        })
        .collect()
}

/// What a worktree's dirty dot says.
pub const UNCOMMITTED: &str = "Changes not committed";

/// The worktrees popup's filter field, which has the keyboard, laid out
/// as `layout`.
pub fn worktrees_field(view: &WorktreesView, layout: &WorktreesLayout, scale: f64) -> FieldSpot {
    let area = layout.query;
    FieldSpot {
        size: font_size(),
        area,
        text: query_text(area, scale),
        line: view.query.clone(),
    }
}

/// What a worktree's row (or a repository's label) is drawn from: not
/// where it is, so scrolling it draws nothing again.
#[derive(Clone, Debug, PartialEq)]
struct RowKey {
    entry: WorktreeEntry,
    size: Size<i32, Logical>,
    selected: bool,
    /// Its buttons show.
    buttons: bool,
    /// Under the pointer, on the button it holds if any.
    hover: Option<Option<WorktreeButton>>,
    theme: super::Theme,
    scale: f64,
}

/// What of `view` the popup's frame shows, as its cache key: neither the
/// entries nor how far they are scrolled, nor the pointer over them; what
/// the list says when it is empty only while it is.
fn frame_view(view: &WorktreesView) -> WorktreesView {
    WorktreesView {
        entries: Vec::new(),
        list_height: view.list_height,
        selected: None,
        hover: view
            .hover
            .filter(|hit| matches!(hit, WorktreesHit::Scope(_) | WorktreesHit::Hint(_))),
        hints: view.hints.clone(),
        query: view.query.clone(),
        all: view.all,
        repo: view.repo.clone(),
        empty: if view.entries.is_empty() {
            view.empty.clone()
        } else {
            String::new()
        },
        part: 0.0,
        overscroll: 0.0,
        bar: None,
    }
}
