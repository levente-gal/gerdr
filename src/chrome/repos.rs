//! The repositories panel: the project's repositories as one, nearly as big
//! as the output. On the left a tree, a row per repository (a checkbox,
//! its branch, where it stands, what is being done to it) with its changed
//! files under it, each with a checkbox; on the right every change of
//! every repository as one diff (repository and file headers banded,
//! the file in view's pinned at the top, added and removed lines tinted
//! with their changed words tinted more), or the selected repository's
//! log; under both a field (a commit message), the last batch's result
//! and the actions.
//! A sheet over it asks before a batch that could conflict, or that can't
//! be taken back, and lists the keys. At the left of the header, a
//! branch picker: the branch the repositories acted on are on, and a menu
//! of the ones they all have to switch them to, with a row creating the
//! branch typed in its search. The line between the tree
//! and the detail can be dragged; both scroll, with a bar saying where.
//! Actions the footer has no room for go behind a "more" button.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    ButtonStyle, DOCK_GAP, Density, FIELD_GAP, FieldSpot, HELP_MARGIN, HELP_PADDING, LineState,
    Palette, QUIT_BUTTON_GAP, Rect, Rgb, SHADOW, SearchBar, SearchPart, code_font_size,
    detail_font_size, field_text, font_size, label_font_size, line, mix, rect_px,
    search_field_text, small_font_size,
};
use std::ops::Range;

use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::git::repos::Grouping;
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
use super::measure_mono;
#[cfg(feature = "desktop")]
pub use desktop::*;

/// The panel: at most this wide and high, a margin in from the output's
/// edges.
const REPOS_MAX_WIDTH: i32 = 1600;
const REPOS_MAX_HEIGHT: i32 = 1200;
/// A button's height and the error line's height.
fn row_button_px() -> i32 {
    line(font_size(), 13)
}
fn error_height() -> i32 {
    line(small_font_size(), 9)
}
/// The header row with the title and the summary, and the gap between
/// them.
pub fn repos_header() -> i32 {
    line(label_font_size(), 27)
}
const HEADER_GAP: i32 = 12;
/// The tree's share of the panel's width unless dragged, the least and
/// most it can be dragged to, the narrowest it gets (unless that is more
/// than half), and how far either side of the line between the tree and
/// the detail a press takes hold of it.
pub const REPOS_TREE_SHARE: f64 = 0.42;
pub const REPOS_TREE_SHARE_MIN: f64 = 0.2;
pub const REPOS_TREE_SHARE_MAX: f64 = 0.8;
/// The file list's share of a feature's code review, whose diff wants the
/// room more than the repositories panel's does.
pub const REVIEW_TREE_SHARE: f64 = 0.25;
/// How wide a feature's code review must be to have its file list beside
/// the diff, logical pixels.
pub const REVIEW_TREE_MIN_PANEL: i32 = 640;
/// The tree's least width: about nine letters of a name in its filter
/// beside the toolbar's buttons, so it grows with the text.
fn repos_tree_min() -> i32 {
    (font_size() * 20.0) as i32
}
pub const SPLITTER_GRAB: i32 = 5;
/// The room above and below the tree's lines and the detail's, and beside
/// the tree's.
const REPOS_PAD: i32 = 6;
/// A tree line at each density, the room before its checkbox, and how
/// far a file's line is indented under its repository's.
pub fn repos_row(density: Density) -> i32 {
    match density {
        Density::Comfortable => line(font_size(), 15),
        Density::Compact => line(font_size(), 11),
    }
}
const REPOS_LINE_INSET: i32 = 4;
const REPOS_INDENT: i32 = 24;
/// How much further a line is indented per folder it is in, and the room
/// of a folder's icon.
const REPOS_LEVEL: i32 = 20;
const REPOS_FOLDER: i32 = 20;
/// The branch icon on a repository's header, in the tree and the diff.
const BRANCH_ICON: i32 = 14;
/// The room between the tree's toolbar's groups of buttons.
const REPOS_TOOL_GAP: i32 = 12;
/// The tree's filter's count, and the least its field keeps beside it.
const FILTER_COUNT: i32 = 72;
const FILTER_FIELD_MIN: i32 = 120;
/// The scrollbar at the right of the tree and of the detail: its width
/// (its thumb's least height is every scrollbar's, see `Thumb::of`).
const SCROLLBAR: i32 = 6;
/// A checkbox's clickable room, a repository's expander's, and a file's
/// status letter column with the gap before it.
const REPOS_CHECK: i32 = 28;
const REPOS_EXPANDER: i32 = 20;
const REPOS_CODE: i32 = 16;
const REPOS_CODE_GAP: i32 = 2;
/// A repository's chip: its height, the room either side of its text and
/// its corners.
fn chip_height() -> i32 {
    line(detail_font_size(), 8)
}
const CHIP_PAD: i32 = 6;
const CHIP_RADIUS: f32 = 4.0;
/// The detail pane: its title row, a line of a diff or log at each
/// density, and the size of the monospace font they are in.
fn repos_detail_title() -> i32 {
    line(font_size(), 25)
}
pub fn repos_detail_line(density: Density) -> i32 {
    match density {
        Density::Comfortable => line(code_font_size(), 8),
        Density::Compact => line(code_font_size(), 5),
    }
}
/// How strongly a finding's heading band takes its severity's colour.
const COMMENT_HEAD_TINT: f32 = 0.24;
/// Between the parts of a comment's heading.
const COMMENT_HEAD_GAP: i32 = 8;
/// A finding's "AI review" tag's padding.
const COMMENT_TAG_PAD: i32 = 6;
/// A file's header in the diff: its fold chevron's room, its checkbox's,
/// and its status letter's pill; how far in a diff line's text starts,
/// past the bar marking it added or removed, and that bar's width.
const DIFF_FOLD: i32 = 18;
const DIFF_CHECK: i32 = 26;
const DIFF_BADGE: i32 = 18;
pub(super) const DIFF_INSET: i32 = 8;
pub(super) const DIFF_BAR: i32 = 3;
/// A review comment's text, in from its card's edge.
const COMMENT_INDENT: i32 = 12;
/// How far the line and shadow under the pinned header reach down.
const PIN_SHADOW: i32 = 5;
/// A button on a diff row: its padding, the gap between two, and how far
/// in from the row's ends and edges it sits.
const ROW_CHIP_PAD: i32 = 8;
pub(super) const ROW_CHIP_GAP: i32 = 4;
const ROW_CHIP_INSET: i32 = 2;
/// How strongly an added or removed line is tinted, and its changed
/// words.
pub(super) const DIFF_TINT: f32 = 0.10;
/// How strongly a repository's header is tinted, in the tree and the
/// diff: it heads what is under it.
const HEADER_TINT: f32 = 0.07;
pub(super) const DIFF_WORD_TINT: f32 = 0.28;
/// How far the cursor's row is lit toward `selected`.
pub(super) const PICKED_LIT: f32 = 0.5;
/// How wide each of the Diff, Log and Stashes tabs is: 64 at the default
/// text, growing with it so "Stashes" keeps its room.
fn repos_tab_width() -> i32 {
    (small_font_size() * 64.0 / 15.0).round() as i32
}
/// How far apart those tabs are.
const REPOS_TAB_GAP: i32 = 4;
/// The field's row, and the field in it.
fn repos_field_row() -> i32 {
    line(font_size(), 29)
}
fn repos_field_px() -> i32 {
    line(font_size(), 17)
}
/// The result bar, and the gap between its buttons.
fn repos_result() -> i32 {
    line(font_size(), 21)
}
const REPOS_BUTTON_GAP: i32 = 6;
/// The footer: the room above and below its rows of actions, a row, the
/// most rows (the rest go behind the "more" button), the gap between
/// actions and the room inside either end of one.
const REPOS_FOOTER_PAD: i32 = 4;
fn repos_hint_row() -> i32 {
    line(small_font_size(), 19)
}
const REPOS_FOOTER_ROWS: usize = 2;
const HINT_GAP: i32 = 4;
const HINT_PAD: i32 = 6;
/// Without a font to measure with, how wide a character is guessed to be
/// (logical pixels): of a label in the small font, of a key on a keycap,
/// and of a sheet button's label; and what is added for a whole text.
const SMALL_CHAR: f64 = 5.4;
const KEY_CHAR: f64 = 4.9;
const BUTTON_CHAR: f64 = 6.6;
const GUESS_SLACK: f64 = 4.0;
/// The sheet: at most this wide; the room inside it, its title row, a
/// line, the gap after the title and before the buttons, the buttons and
/// the room either side of their labels, and the share of a line its
/// repository's name takes.
const SHEET_WIDTH: i32 = 640;
const SHEET_PAD: i32 = 18;
fn sheet_title_px() -> i32 {
    line(label_font_size(), 11)
}
fn sheet_line() -> i32 {
    line(font_size(), 13)
}
const SHEET_GAP: i32 = 10;
fn sheet_button() -> i32 {
    line(font_size(), 19)
}
const SHEET_BUTTON_GAP: i32 = QUIT_BUTTON_GAP;
const SHEET_BUTTON_PAD: i32 = 16;
const SHEET_BUTTON_MIN: i32 = 84;
const SHEET_NAME_SHARE: f32 = 0.32;
/// How dark the panel is under a sheet, as a share of the palette's
/// shadow.
const SCRIM: f32 = 0.5;
/// The branch picker's button: the room inside either end, its icon's and
/// chevron's room, the gap after the icon and before the chevron, and the
/// narrowest it gets.
const PICKER_PAD: i32 = 10;
const PICKER_ICON: i32 = 18;
const PICKER_CHEVRON: i32 = 14;
const PICKER_GAP: i32 = 6;
const PICKER_MIN: i32 = 140;
/// The branch menu: at most this many rows in view, the gap between it
/// and the button, the room above and below its rows, the room inside
/// either end of a row and a row's check mark's room, and the widest it
/// gets.
pub const BRANCH_MENU_ROWS: usize = 10;
const BRANCH_MENU_GAP: i32 = 4;
const BRANCH_MENU_PAD: i32 = 4;
const BRANCH_ROW_PAD: i32 = 10;
const BRANCH_CHECK: i32 = 22;
const BRANCH_MENU_MAX: i32 = 420;

/// What the repositories panel shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ReposView {
    /// The project's name.
    pub title: String,
    /// After the title: `feat/x · 3 of 4 on it · 2 dirty · 1 conflict ·
    /// fetched 2m ago`.
    pub summary: String,
    /// The colour of `summary`: muted, unless it says something settled.
    pub summary_tone: Tone,
    /// The tree's lines in view, scrolled.
    pub lines: Vec<TreeLine>,
    /// The part of the first line scrolled past, 0 to 1; with some,
    /// `lines` has one more under the tree, shown in part.
    pub part: f64,
    /// How far the lines are moved down (up when negative), logical
    /// pixels, while the tree is pulled past an end.
    pub over: f64,
    /// Where `lines` start among all the tree's lines, and how many there
    /// are: where the tree's scrollbar stands.
    pub first: usize,
    pub total: usize,
    /// The selected line, by index into `lines`.
    pub selected: Option<usize>,
    pub hover: Option<ReposHit>,
    /// The field: the commit message being typed.
    pub field: Line,
    /// The field has the keyboard (else the tree has).
    pub field_focused: bool,
    /// What the field says while empty.
    pub placeholder: String,
    /// Under the field, in the error colour: why the last action wasn't
    /// done (an empty message, a bad branch name typed in the menu).
    pub error: Option<String>,
    /// The last batch's result.
    pub result: Option<ResultBar>,
    /// The actions for what is selected, in the footer.
    pub hints: Vec<Hint>,
    pub detail: DetailView,
    /// A question over the panel, which then has the keyboard.
    pub sheet: Option<SheetView>,
    /// What the tree says when the project has no repository.
    pub empty: String,
    /// The header's branch picker.
    pub branch: BranchPicker,
    /// How much room the chrome takes.
    pub density: Density,
    /// The tree's share of the panel's width.
    pub tree_share: f64,
    /// What the tree's title says in place of its name, and in what tone: how
    /// many of a code review's files are left.
    pub tree_note: Option<(String, Tone)>,
    /// How the tree lists the files: the toolbar over it says.
    pub grouping: Grouping,
    /// The tree's filter, while open: its field takes the toolbar's title.
    pub tree_filter: Option<SearchBar>,
    /// The toolbar has a button opening the filter (the repositories
    /// panel's; a code review's file list has none).
    pub filterable: bool,
    /// The diff alone across the panel, `title` its heading: no tree,
    /// branch picker, tabs, field or footer (a worktree's diff).
    pub diff_only: bool,
    /// With `diff_only`: the tree beside the diff all the same, its lines
    /// and toolbar (a feature's code review).
    pub diff_tree: bool,
    /// With `diff_tree`: its files have no checkboxes (a fix round's diff,
    /// only to read).
    pub unchecked: bool,
    /// The tree's toolbar going to the previous and the next file not
    /// viewed (a feature's code review): whether one is left to go to.
    pub tree_nav: Option<bool>,
    /// Laid flat into a tab rather than floating over the app: no shadow,
    /// border or rounded corners.
    pub flat: bool,
    /// No header row of its own: what it is laid into names it (the page's
    /// bar over Code review on the feature tab).
    pub no_header: bool,
    /// The share of the panel's width under the header the detail takes,
    /// a file's page showing in the rest (see `doc_tab`): 1 for none of
    /// the page, 0 for the page alone.
    pub detail_share: f64,
    /// The switch between what a file's tab shows, at the header's right.
    pub modes: Option<ModeSwitch>,
}

/// A switch of a few choices at the panel's header's right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModeSwitch {
    pub labels: Vec<String>,
    /// The choice shown, by index into `labels`.
    pub on: usize,
}

impl ReposView {
    /// The panel with a diff alone across it, `title` its heading.
    pub fn diff_only(
        title: String,
        summary: String,
        hover: Option<ReposHit>,
        hints: Vec<Hint>,
        detail: DetailView,
        sheet: Option<SheetView>,
        density: Density,
    ) -> Self {
        ReposView {
            title,
            summary,
            summary_tone: Tone::Muted,
            lines: Vec::new(),
            part: 0.0,
            over: 0.0,
            first: 0,
            total: 0,
            selected: None,
            hover,
            field: Default::default(),
            field_focused: false,
            placeholder: String::new(),
            error: None,
            result: None,
            hints,
            detail,
            sheet,
            empty: String::new(),
            branch: Default::default(),
            density,
            tree_share: 0.0,
            tree_note: None,
            grouping: Default::default(),
            tree_filter: None,
            filterable: false,
            diff_only: true,
            diff_tree: false,
            unchecked: false,
            tree_nav: None,
            flat: false,
            no_header: false,
            detail_share: 1.0,
            modes: None,
        }
    }
}

/// The header's branch picker: the branch the repositories acted on are
/// on, and its menu while open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchPicker {
    /// The branch they are all on, else `mixed branches`.
    pub label: String,
    /// The label says they differ (or that there are none): it is muted.
    pub mixed: bool,
    /// There are repositories to switch, and no batch running.
    pub enabled: bool,
    pub menu: Option<BranchMenuView>,
}

/// The branch picker's menu: the branches the repositories acted on all
/// have, in view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchMenuView {
    pub rows: Vec<String>,
    /// Per row: whether it has a local branch to delete, with a button.
    pub deletable: Vec<bool>,
    /// The row of the branch they are all on, by index into `rows`.
    pub current: Option<usize>,
    /// The row Enter picks, by index into `rows`.
    pub picked: Option<usize>,
    /// What it says without rows.
    pub empty: String,
    /// What is typed to find a branch, and what it says while empty.
    pub query: Line,
    pub placeholder: String,
    /// The row creating the branch typed, under the search.
    pub create: Option<BranchCreate>,
    /// The groups' headings (`Local`, `Remote`), each over the row of its
    /// index; `rows.len()` puts one under them all.
    pub headings: Vec<(usize, String)>,
    /// The part of the first line (a heading or a row) scrolled past, 0
    /// to 1; with some, the lines have one more under the list, shown in
    /// part.
    pub part: f64,
    /// How far the lines are moved down (up when negative), logical
    /// pixels, while the menu is pulled past an end.
    pub over: f64,
    /// The longest of all its branches, in view or not: the menu is wide
    /// enough for them.
    pub widest: Vec<String>,
}

/// The branch menu's row creating the branch typed in its search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchCreate {
    /// `Create feat/x from main`, or why it can't be.
    pub label: String,
    /// Why the name typed can't be a branch's: the row is muted.
    pub problem: Option<String>,
    /// Enter creates it.
    pub picked: bool,
}

/// A button of the tree's toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TreeTool {
    /// Unfold every repository and folder.
    Expand,
    /// Fold every repository and folder.
    Collapse,
    /// List the files flat, or by folder.
    List,
    Folders,
    /// Go to the file not viewed before the one shown, or after it (a
    /// feature's code review).
    PrevUnviewed,
    NextUnviewed,
}

/// A line of the tree.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeLine {
    Repo(RepoLine),
    Dir(DirLine),
    File(FileLine),
    /// The heading over the repositories with nothing to do, after the
    /// others.
    Clean(CleanLine),
}

/// The heading over the repositories with nothing to do: `Clean · 3`.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanLine {
    /// Its repositories show.
    pub open: bool,
    pub count: usize,
    /// It is the heading over the shipped features, `Shipped · 2`.
    pub shipped: bool,
}

/// A repository's line.
#[derive(Clone, Debug, PartialEq)]
pub struct RepoLine {
    pub check: Check,
    /// `Some(open)` when it has files to show or hide.
    pub expanded: Option<bool>,
    /// Its workspace's name.
    pub label: String,
    /// Its branch; `None` on a detached HEAD.
    pub branch: Option<String>,
    pub dirty: bool,
    pub ahead: u32,
    pub behind: u32,
    /// Its branch has no upstream yet.
    pub no_upstream: bool,
    pub stashes: u32,
    /// How many files it has changed, and the lines added and removed in
    /// them as its diff has it (none while it is read).
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// What it is in the middle of, or what went wrong: `MERGING · 2`,
    /// `REBASING 2/5`, `login needed`, `detached`.
    pub chip: Option<Chip>,
    /// What is being done to it, `pushing…`, or a second press's warning.
    pub state: LineState,
    /// How many headings it is under: a feature's worktree is under its
    /// feature's.
    pub depth: usize,
    /// A feature's heading: how many worktrees it is over; none on a
    /// repository's line.
    pub repos: usize,
}

/// A folder's line, with changed files under it.
#[derive(Clone, Debug, PartialEq)]
pub struct DirLine {
    /// On when all its files are checked, partly when some are.
    pub check: Check,
    /// Its files show.
    pub open: bool,
    /// Its path from its folder's line, `src/chrome` for one holding only
    /// a folder.
    pub name: String,
    /// How many folders it is in.
    pub depth: usize,
}

/// A changed file's line, under its repository.
#[derive(Clone, Debug, PartialEq)]
pub struct FileLine {
    pub check: Check,
    /// `git::Change::code`.
    pub code: char,
    /// From the repository's top folder, or its name under its folder's
    /// line; a rename as `old → new`.
    pub path: String,
    pub conflicted: bool,
    /// How many folders' lines it is under.
    pub depth: usize,
    /// The lines added and removed in it, as its diff has it (none while
    /// it is read).
    pub added: usize,
    pub removed: usize,
    /// It was edited from the diff since the panel opened (`u` undoes
    /// it there).
    pub edited: bool,
    /// How many review comments are on it.
    pub comments: usize,
    /// It is read and done with: it steps back, what is left standing out.
    pub viewed: bool,
}

/// A checkbox: a repository's is `Partial` when only some of its files are
/// checked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    #[default]
    Off,
    On,
    Partial,
}

/// A small tag on a repository's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    pub tone: Tone,
    /// What it means, over it while the pointer is on it.
    pub tip: String,
}

/// What colour something is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    Muted,
    #[default]
    Normal,
    Success,
    Warning,
    Error,
    /// A medium-severity finding's own colour, apart from `Warning`.
    Medium,
}

/// The last batch's result, between the field and the footer: `Commit and
/// push: 2 done · 1 conflict`, and what can be done about it.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultBar {
    pub text: String,
    pub tone: Tone,
    /// `Undo`, `RetryFailed`: their keys in their tips, as `without_key`.
    pub buttons: Vec<Hint>,
}

/// An action in the footer: a button with its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub button: ReposButton,
    /// What it says: the button's label, a merge's with its branch
    /// (`Merge main`).
    pub label: String,
    /// As shown: `Ctrl+N`.
    pub key: String,
    /// `None` when it can be done now, else why not (in a tooltip-like
    /// muted line when hovered).
    pub disabled: Option<String>,
    /// How it looks as a button of its own (a title button): `Primary` for
    /// the one to press next, else `Plain`. Footer hints ignore it.
    pub style: ButtonStyle,
}

/// Marks the title button to press next `Primary`, the rest `Plain`: what
/// a feature's diff waits for (Plan fixes, once it can be pressed); else the rightmost of what goes on that can be pressed (a
/// file's Approve or Send back, the fix plan's Make fixes, the plan's Write
/// final plan). One filled button, at the right.
pub fn mark_primary(title: &mut [Hint]) {
    let enabled = |b: ReposButton| title.iter().any(|h| h.button == b && h.disabled.is_none());
    let main = if enabled(ReposButton::PlanFixes) {
        Some(ReposButton::PlanFixes)
    } else {
        (title.iter().rev())
            .find(|h| {
                h.disabled.is_none()
                    && matches!(
                        h.button,
                        ReposButton::Approve | ReposButton::SendBack | ReposButton::GoOn
                    )
            })
            .map(|h| h.button)
    };
    for hint in title {
        hint.style = match Some(hint.button) == main && hint.disabled.is_none() {
            true => ButtonStyle::Primary,
            false => ButtonStyle::Plain,
        };
    }
}

/// The right side: every change of every repository one after another,
/// or the selected repository's log or stashes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DetailView {
    pub tab: DetailTab,
    /// Above it: `All changes · 2 repositories · 5 files`, or the
    /// repository's name.
    pub title: String,
    /// The rows in view, scrolled; with `sticky`, the first is the header
    /// of the file the rest start in, pinned at the top over them.
    pub rows: Vec<DetailRow>,
    pub sticky: bool,
    /// Where the pinned header is, logical pixels down from the top of the
    /// rows: 0 pinned there, less while the next file's header pushes it
    /// up, more while the rows are pulled down past the start.
    pub pin: f64,
    /// The pinned header is scrolled past its own place: it casts a
    /// shadow on the rows under it.
    pub stuck: bool,
    /// How each of `rows` is marked: the diff's cursor, the range it
    /// reaches back to, a comment on it. Empty for none.
    pub marks: Vec<RowMark>,
    /// Actions at the right of the title row (copying the review), and
    /// on rows of `rows` by index (commenting on the lines picked, the
    /// comment being written kept or dropped), right-aligned on them.
    pub title_buttons: Vec<Hint>,
    pub row_buttons: Vec<(usize, Hint)>,
    /// The part of the first row scrolled (under the pinned header, if
    /// any) past, 0 to 1; with some, `rows` has one more under the pane,
    /// shown in part.
    pub part: f64,
    /// How far the rows are moved down (up when negative), logical
    /// pixels, while the pane is pulled past an end.
    pub over: f64,
    /// Where the rows start among them all, and how many there are: where
    /// the scrollbar stands.
    pub first: usize,
    pub total: usize,
    /// The detail has the keyboard.
    pub focused: bool,
    /// The diff's search, in the title row in place of the title while
    /// open.
    pub search: Option<SearchBar>,
    /// Per row of `rows`, the places the search found on it, by char
    /// index into what it shows, each with whether it is the one gone to.
    /// Empty for none.
    pub found: Vec<Vec<(Range<usize>, bool)>>,
    /// The chars selected in visual mode, per row of `rows` with some.
    pub chosen: Vec<(usize, Range<usize>)>,
    /// The row of `rows` the caret is on and the char of its line.
    pub caret: Option<(usize, usize)>,
    /// The row of `rows` the caret is on and the word at it there, by
    /// char index: what `*` searches for, underlined.
    pub word: Option<(usize, Range<usize>)>,
    /// Where the places found are on the scrollbar: shares of all the
    /// rows from the top, each with whether it is the one gone to.
    pub ticks: Vec<(f64, bool)>,
    /// It shows a file as a page, not as a change: one column of line
    /// numbers, no tint.
    pub plain: bool,
    /// How many digits the line numbers before the diff's lines take: as
    /// many as the widest in view; 0 for no numbers.
    pub gutter: usize,
    /// A row of `rows` (the caret's) whose line is shown from a char on,
    /// to keep the caret in view: the row and how many chars are left
    /// off its start (its ranges already moved by as many).
    pub skipped: Option<(usize, usize)>,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum DetailTab {
    #[default]
    Diff,
    Log,
    /// The repository's stashes.
    Stashes,
}

/// How a row of the diff is marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowMark {
    /// The cursor is on it, or it is between the cursor and where its
    /// range reaches back to: the rows lit and outlined as one.
    pub selected: bool,
    /// The first of those rows and the last: the outline closes there.
    pub top: bool,
    pub bottom: bool,
    /// A comment is on it.
    pub noted: bool,
}

/// A row of the detail pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailRow {
    /// A line of a log, or what the pane says (`Reading…`).
    Text(DetailLine),
    /// A repository's header over its files.
    Repo(DiffRepo),
    /// A file's header over its hunks.
    File(DiffFile),
    /// Between hunks: what git says they are in (a function's first line),
    /// and the line the hunk starts at.
    Hunk {
        context: String,
        number: usize,
    },
    Line(crate::git::diff::Line),
    /// What isn't a hunk: `Binary file`, an untracked folder's files.
    Note(String),
    /// A review comment's heading: who wrote it and where it is among
    /// those of its kind (`place`: `finding 2 of 5`). The first of its card.
    CommentHead {
        /// Who wrote it, in a word: "AI review" on a reviewer's (a tag),
        /// "Your comment" or "Your suggestion" on the user's.
        who: &'static str,
        /// What the AI reviewer found; none for the user's own.
        finding: Option<FindingHead>,
        place: String,
        /// It is the user's comment on a finding: inside that card, of this
        /// tone.
        within: Option<Tone>,
    },
    /// A row of a review comment: the last of its rows rounds its card. An
    /// AI review finding's card takes its `tone` (by severity, muted once
    /// dismissed); the user's own have none.
    Comment {
        text: String,
        first: bool,
        last: bool,
        tone: Option<Tone>,
        /// It is of the user's comment on a finding: inside that card, of
        /// this tone. `last` is of them both.
        within: Option<Tone>,
    },
    /// A row of the comment being written: with the caret on it, its byte
    /// in `text`; the selection on it, by bytes in `text`.
    Editor {
        text: String,
        caret: Option<usize>,
        selection: Range<usize>,
        first: bool,
        last: bool,
        /// It writes the user's comment on a finding: inside that card, of
        /// this tone.
        within: Option<Tone>,
    },
}

/// What an AI review finding's heading says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingHead {
    /// `high`.
    pub severity: String,
    /// `to fix`; none while undecided.
    pub state: Option<String>,
    pub tone: Tone,
}

/// A repository's header in the diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffRepo {
    pub label: String,
    pub branch: Option<String>,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// A file's header in the diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffFile {
    /// Its repository's name, on the header pinned at the top.
    pub repo: Option<String>,
    /// From the repository's top folder; a rename as `old → new`.
    pub path: String,
    /// `git::Change::code`.
    pub code: char,
    /// Its checkbox: none where files aren't checked.
    pub check: Option<Check>,
    pub folded: bool,
    pub added: usize,
    pub removed: usize,
    /// It is the tree's selected line.
    pub selected: bool,
    /// Said muted before its counts: `changed since viewed`.
    pub note: Option<String>,
}

/// A line of a log, in the monospace font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailLine {
    pub text: String,
    pub tone: DiffTone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiffTone {
    #[default]
    Plain,
    /// A command run.
    Header,
    /// What a failed command printed.
    Error,
}

/// A question over the panel: what the check before a batch found, per
/// repository, or which way to pull diverged ones.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetView {
    pub title: String,
    /// Per repository: its name, what was found (`clean`, `conflicts:
    /// a.rs, b.rs`, `blocked: detached HEAD`) and its colour.
    pub lines: Vec<(String, String, Tone)>,
    /// Cancel (or what backs out) on the left, what goes ahead on the
    /// right.
    pub buttons: Vec<ReposButton>,
    /// The button Enter presses, by index into `buttons`: ringed.
    pub default: usize,
    /// The button on the right loses what can't be got back: it is in
    /// the error colour, not the accent.
    pub danger: bool,
}

/// Everything the panel can be asked to do with a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ReposButton {
    Commit,
    CommitPush,
    /// The last commit amended with the checked files, and the message if
    /// one is typed.
    Amend,
    Push,
    ForcePush,
    Fetch,
    Pull,
    Merge,
    Rebase,
    /// Merge a branch picked in the branch menu, or rebase onto it.
    MergeFrom,
    RebaseFrom,
    OpenInZed,
    MarkResolved,
    Continue,
    Abort,
    Undo,
    RetryFailed,
    RunInTerminal,
    /// Ask for the name and email git wants for commits.
    SetIdentity,
    OpenWorkspace,
    /// Select the line of the worktree a branch is checked out in.
    GoToRow,
    /// Check that branch out here instead, the other worktree detached.
    TakeHere,
    /// Give a feature's branch back to its detached worktree.
    TakeBack,
    /// Push a feature's guarded branch past Ship.
    PushAnyway,
    /// The selected repository's stashes.
    Stash,
    StashPop,
    StashDrop,
    /// The commit picked in the Log tab, its diff shown.
    ShowCommit,
    /// The panel's keys, on a sheet.
    Help,
    /// On a confirm sheet, for a branch picked in the menu.
    DeleteBranch,
    /// On the preflight sheet.
    All,
    CleanOnly,
    /// On the divergence sheet.
    PullRebase,
    PullMerge,
    SkipDiverged,
    Cancel,
    /// On the keys sheet.
    Close,
    /// On the sheet saying the branch to create exists already: switch
    /// to it, create it where it is missing, or edit its name.
    SwitchExisting,
    CreateMissing,
    EditName,
    /// The diff's review comments, copied for an agent; and dropped
    /// (asked first, on a sheet).
    CopyReview,
    /// The cursor's line, or what is selected, to the clipboard.
    CopyLines,
    ClearReview,
    /// The review, sent to the agent running in its workspace.
    SendReview,
    /// A comment on the diff lines picked; the comment being written
    /// kept, dropped, or (one written before) deleted.
    Comment,
    /// Write a comment on the whole of the file under review.
    CommentFile,
    /// Ask for the fix of the AI review finding the cursor is on.
    EditFix,
    SaveComment,
    DiscardComment,
    DeleteComment,
    /// The change at the diff's cursor, or a hunk, put back as it was.
    Restore,
    /// Read the repositories' status and diffs again.
    Refresh,
    /// The branch menu, to pick a local branch to delete.
    DeleteBranchMenu,
    /// Stop the batches running.
    Stop,
    /// Throw away the selected file's or folder's changes (asked first).
    DiscardFile,
    /// Delete the review comments on lines no longer in the diff (asked
    /// first).
    DropOutdated,
    /// A feature stage's file under review (`worktree_diff::DocOf`):
    /// approved as it is, or sent back to its agent with the comments.
    Approve,
    SendBack,
    /// That file approved: reopened, or on to the stage the feature is at.
    Reopen,
    GoOn,
    /// An AI review finding in a feature's code review
    /// (`feature_diff`): to fix, dismissed (a reason asked first), or
    /// back to undecided.
    FixFinding,
    DismissFinding,
    ReopenFinding,
    /// A feature's code review: mark the file at the cursor viewed, or not.
    MarkViewed,
    /// A feature's code review: go to the next file not viewed.
    NextUnviewed,
    /// A feature's diff (`feature_diff::FeatureOf::buttons`): a comment on no
    /// line or file, every undecided finding marked to fix, a fix round
    /// started on what is to fix, and the plan it wrote read.
    AddComment,
    FixAllFindings,
    PlanFixes,
    MakeFixes,
    ReviewFixPlan,
    /// Go to the next review comment or finding in the diff, or the one
    /// before.
    NextComment,
    PrevComment,
    /// A feature's code review after fixes: all the changes since its base,
    /// or back to only those since the last review.
    AllChanges,
    SinceReview,
}

impl ReposButton {
    /// What it says.
    pub fn label(self) -> &'static str {
        match self {
            ReposButton::Commit => "Commit",
            ReposButton::CommitPush => "Commit and push",
            ReposButton::Amend => "Amend last commit",
            ReposButton::Push => "Push",
            ReposButton::ForcePush => "Force push",
            ReposButton::Fetch => "Fetch",
            ReposButton::Pull => "Pull",
            ReposButton::Merge => "Merge default branch in",
            ReposButton::Rebase => "Rebase onto default branch",
            ReposButton::MergeFrom => "Merge from…",
            ReposButton::RebaseFrom => "Rebase onto…",
            ReposButton::OpenInZed => "Open in Zed",
            ReposButton::MarkResolved => "Resolved",
            ReposButton::Continue => "Continue",
            ReposButton::Abort => "Abort",
            ReposButton::Undo => "Undo",
            ReposButton::RetryFailed => "Retry failed",
            ReposButton::RunInTerminal => "Run in terminal",
            ReposButton::SetIdentity => "Set name and email\u{2026}",
            ReposButton::OpenWorkspace => "Open workspace",
            ReposButton::GoToRow => "Go to its row",
            ReposButton::TakeHere => "Take it here",
            ReposButton::TakeBack => "Take branch back",
            ReposButton::PushAnyway => "Push anyway",
            ReposButton::Stash => "Stash",
            ReposButton::StashPop => "Pop stash",
            ReposButton::StashDrop => "Drop stash",
            ReposButton::ShowCommit => "Show commit",
            ReposButton::Help => "Keys",
            ReposButton::DeleteBranch => "Delete",
            ReposButton::All => "All",
            ReposButton::CleanOnly => "Clean only",
            ReposButton::PullRebase => "Rebase",
            ReposButton::PullMerge => "Merge",
            ReposButton::SkipDiverged => "Skip those",
            ReposButton::Cancel => "Cancel",
            ReposButton::Close => "Close",
            ReposButton::SwitchExisting => "Switch to it",
            ReposButton::CreateMissing => "Create where missing",
            ReposButton::EditName => "Edit name",
            ReposButton::CopyReview => "Copy review",
            ReposButton::CopyLines => "Copy",
            ReposButton::SendReview => "Send to agent",
            ReposButton::ClearReview => "Clear review",
            ReposButton::Comment => "Comment",
            ReposButton::CommentFile => "Comment on file",
            ReposButton::SaveComment => "Save",
            ReposButton::DiscardComment => "Discard",
            ReposButton::DeleteComment => "Delete",
            ReposButton::EditFix => "Edit fix\u{2026}",
            ReposButton::Restore => "Restore",
            ReposButton::Refresh => "Refresh",
            ReposButton::DeleteBranchMenu => "Delete a branch…",
            ReposButton::Stop => "Stop",
            ReposButton::DiscardFile => "Discard changes",
            ReposButton::DropOutdated => "Drop outdated",
            ReposButton::Approve => "Approve",
            ReposButton::SendBack => "Send back",
            ReposButton::Reopen => "Reopen",
            ReposButton::GoOn => "Go to current stage",
            ReposButton::FixFinding => "Fix",
            ReposButton::DismissFinding => "Dismiss…",
            ReposButton::ReopenFinding => "Reopen",
            ReposButton::MarkViewed => "Viewed",
            ReposButton::NextUnviewed => "Next unviewed",
            ReposButton::AddComment => "Add comment\u{2026}",
            ReposButton::FixAllFindings => "Fix all open",
            ReposButton::PlanFixes => "Plan fixes",
            ReposButton::MakeFixes => "Make fixes",
            ReposButton::ReviewFixPlan => "Review fix plan",
            ReposButton::NextComment => "Next comment",
            ReposButton::PrevComment => "Previous comment",
            ReposButton::AllChanges => "All changes",
            ReposButton::SinceReview => "Since last review",
        }
    }
}

/// What the pointer is over in the repositories panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ReposHit {
    /// A tree line, by index into `ReposView::lines`.
    Line(usize),
    /// Its checkbox.
    Check(usize),
    /// A repository's or a folder's line's expander.
    Expander(usize),
    /// A repository line's chip: it says what it means.
    Chip(usize),
    Field,
    /// A footer action, a result bar button or a sheet button.
    Button(ReposButton),
    /// A choice of the switch at the header's right.
    Mode(usize),
    DetailTab(DetailTab),
    /// The detail pane (for the wheel).
    Detail,
    /// A row of the detail, by index into `DetailView::rows`.
    DiffRow(usize),
    /// A file header's checkbox, and its fold chevron.
    DiffCheck(usize),
    DiffFold(usize),
    /// A row's Restore button: at the cursor, or on a hunk's header.
    DiffRestore(usize),
    /// The branch picker's button.
    BranchButton,
    /// A row of the branch menu, by index into `BranchMenuView::rows`.
    BranchRow(usize),
    /// A branch menu row's delete button, by the same index.
    BranchDelete(usize),
    /// The branch menu's row creating the branch typed.
    BranchCreate,
    /// The branch menu, on no row (for the wheel).
    BranchMenu,
    /// A mark on a repository's line, by index into `ReposView::lines`:
    /// it says what it means.
    Mark(usize, RepoMark),
    /// The footer's "more" button, for the actions it has no room for.
    More,
    /// The line between the tree and the detail, to drag.
    Splitter,
    /// A button of the tree's toolbar.
    Tool(TreeTool),
    /// A part of the diff's search.
    Search(SearchPart),
    /// A part of the tree's filter: its button, field or close button.
    Filter(SearchPart),
    /// Inside the panel, on nothing.
    Panel,
}

/// A mark after a repository's branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RepoMark {
    /// A dot: changes not committed.
    Dirty,
    /// An arrow up and a count: commits to push.
    Ahead,
    /// An arrow down and a count: commits to pull.
    Behind,
    /// `2 stashed`, after the marks.
    Stashes,
}

impl RepoMark {
    /// What the mark says of `repo`, over it while the pointer is on it.
    pub fn tip(self, repo: &RepoLine) -> String {
        let commits = |n: u32| match n {
            1 => "1 commit".to_owned(),
            n => format!("{n} commits"),
        };
        match self {
            RepoMark::Dirty => "Changes not committed".into(),
            RepoMark::Ahead => format!("{} to push: click to push", commits(repo.ahead)),
            RepoMark::Behind => format!("{} to pull: click to pull", commits(repo.behind)),
            RepoMark::Stashes => "Click to list the stashes".into(),
        }
    }
}

/// Where a repository line's parts go, between `x` and `right` at `s`
/// pixels a logical pixel, its text measured by `width(text, size)`:
/// the painter and the hit test work it out alike.
struct LineSpans {
    /// Where its counts start, at the right.
    counts: Option<f32>,
    /// The chip's left edge and width.
    chip: Option<(f32, f32)>,
    /// Where the label, branch and marks end at the latest.
    end: f32,
    /// Where the branch starts, when there is room for it.
    branch: Option<f32>,
    marks: Vec<MarkSpan>,
    /// Where `no upstream` starts, when there is room for it.
    no_upstream: Option<f32>,
    /// Where the notes start.
    pen: f32,
}

/// What a repository line says of its stashes.
fn stash_note(repo: &RepoLine) -> String {
    format!("{} stashed", repo.stashes)
}

/// A mark that fits: its shape from `x`, `w` wide, then its count up to
/// `end`.
struct MarkSpan {
    mark: RepoMark,
    x: f32,
    w: f32,
    end: f32,
}

/// What a diff's counts say, in their tones: `lead` (`3 files`), the
/// lines added and those removed, each left out when there is none.
fn count_parts(lead: Option<String>, (added, removed): (usize, usize)) -> Vec<(String, Tone)> {
    let mut parts = Vec::new();
    parts.extend(lead.map(|lead| (lead, Tone::Muted)));
    if added > 0 {
        parts.push((format!("+{added}"), Tone::Success));
    }
    if removed > 0 {
        parts.push((format!("−{removed}"), Tone::Error));
    }
    parts
}

/// The gap between two of a diff's counts, physical pixels.
fn count_gap(s: f32) -> f32 {
    (6.0 * s).round()
}

/// A repository line's counts: its files while folded (they show else),
/// and its lines added and removed.
fn repo_counts(repo: &RepoLine) -> Vec<(String, Tone)> {
    let files = (repo.expanded == Some(false) && repo.files > 0).then(|| files_text(repo.files));
    // A feature's heading counts its worktrees, and their files.
    let lead = match (repo.repos, files) {
        (0, files) => files,
        (n, None) => Some(repos_text(n)),
        (n, Some(files)) => Some(format!("{} · {files}", repos_text(n))),
    };
    count_parts(lead, (repo.added, repo.removed))
}

/// `1 repo`, `3 repos`.
fn repos_text(n: usize) -> String {
    match n {
        1 => "1 repo".to_string(),
        n => format!("{n} repos"),
    }
}

/// `1 file`, `3 files`.
pub fn files_text(n: usize) -> String {
    match n {
        1 => "1 file".to_string(),
        n => format!("{n} files"),
    }
}

/// How wide a text is at a size, physical pixels: in the UI font, or the
/// bold one.
type Width<'a> = &'a dyn Fn(&str, f32) -> f32;

/// The room of the branch icon before a repository's branch, with the gap
/// after it, physical pixels.
fn branch_icon(gap: f32, s: f32) -> f32 {
    (BRANCH_ICON as f32 * s).round() + (gap / 2.0).round()
}

/// Where the repositories panel's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReposLayout {
    pub panel: Rect,
    pub header: Rect,
    /// The tree's area.
    pub tree: Rect,
    /// The buttons of the tree's toolbar, over its lines.
    pub tree_tools: Vec<(TreeTool, Rect)>,
    /// The tree's filter left of them: its button while closed; open, its
    /// field, and its button closing it.
    pub tree_filter: Vec<(SearchPart, Rect)>,
    /// Where the filter says how many repositories it lets through, when
    /// the toolbar has room.
    pub tree_filter_count: Option<Rect>,
    /// Per tree line: its rect, its checkbox's, and a repository line's
    /// expander's. A scrolled tree's first and last lines reach out of
    /// `tree_list`.
    pub lines: Vec<(Rect, Rect, Option<Rect>)>,
    /// Where the tree's lines show, across the tree.
    pub tree_list: Rect,
    /// The marks on repository lines, by index into `lines`.
    pub marks: Vec<(usize, RepoMark, Rect)>,
    /// The chips on repository lines, by index into `lines`.
    pub chips: Vec<(usize, Rect)>,
    /// The line between the tree and the detail, as wide as a press takes
    /// hold of it.
    pub splitter: Rect,
    pub detail: Rect,
    pub detail_tabs: Vec<(DetailTab, Rect)>,
    /// Per detail row in view, its rect; a file header's checkbox and
    /// fold chevron, by index into them. A scrolled pane's first and last
    /// rows reach out of `detail_list`.
    pub detail_rows: Vec<Rect>,
    /// Where the detail's scrolled rows show, across the pane: under the
    /// header pinned at the top, if any.
    pub detail_list: Rect,
    pub detail_checks: Vec<(usize, Rect)>,
    pub detail_folds: Vec<(usize, Rect)>,
    /// The buttons of the detail's title row, and of its rows by index
    /// into `detail_rows`.
    pub detail_title_buttons: Vec<(ReposButton, Rect)>,
    pub detail_row_buttons: Vec<(usize, ReposButton, Rect)>,
    /// The diff's search in the title row: the button opening it, or its
    /// field and buttons; and where it says how many it found.
    pub detail_search: Vec<(SearchPart, Rect)>,
    pub detail_search_count: Option<Rect>,
    pub field: Rect,
    pub result: Option<Rect>,
    /// The result bar's buttons, the footer's, and the sheet's.
    pub buttons: Vec<(ReposButton, Rect)>,
    pub footer: Rect,
    /// The footer's "more" button, when it has no room for every action,
    /// and the actions behind it, by index into `ReposView::hints`.
    pub more: Option<Rect>,
    pub overflow: Vec<usize>,
    pub sheet: Option<Rect>,
    /// The branch picker's button, and its menu with a rect per row while
    /// open.
    pub branch: Rect,
    pub branch_menu: Option<(Rect, Vec<Rect>)>,
    /// The branch menu's search, at its top, and the row under it creating
    /// the branch typed.
    pub branch_search: Option<Rect>,
    pub branch_create: Option<Rect>,
    /// The delete buttons of the menu's rows that have one, by row.
    pub branch_deletes: Vec<(usize, Rect)>,
    /// The menu's group headings in view, by index into
    /// `BranchMenuView::headings`.
    pub branch_headings: Vec<(usize, Rect)>,
    /// Where the menu's headings and rows show; a scrolled menu's first
    /// and last lines reach out of it.
    pub branch_list: Option<Rect>,
    /// The switch at the header's right: its track, and a rect per choice.
    pub modes: Option<(Rect, Vec<Rect>)>,
    /// The part left open for a file's page, which shows through.
    pub page: Option<Rect>,
    /// The gap between the detail and that page, which drags their split.
    pub page_gap: Option<Rect>,
}

/// Inside the panel's parts: what the painter needs besides `ReposLayout`.
struct Parts {
    layout: ReposLayout,
    /// The line under the field saying what went wrong.
    error: Option<Rect>,
    /// The result bar's buttons, by index into `ResultBar::buttons`.
    result_buttons: Vec<(usize, Rect)>,
    /// The footer's buttons, by index into `ReposView::hints`.
    hints: Vec<(usize, Rect)>,
    /// The sheet's title, a rect per line shown, and its buttons by index
    /// into `SheetView::buttons`.
    sheet_title: Option<Rect>,
    sheet_lines: Vec<Rect>,
    sheet_buttons: Vec<(usize, Rect)>,
}

/// The panel as a popup on an output of `size`: centred, a margin in from
/// its edges, at most `REPOS_MAX_WIDTH` by `REPOS_MAX_HEIGHT`.
pub fn repos_panel_rect(size: Size<i32, Logical>) -> Rect {
    let w = REPOS_MAX_WIDTH.min(size.w - 2 * HELP_MARGIN).max(1);
    let h = REPOS_MAX_HEIGHT.min(size.h - 2 * HELP_MARGIN).max(1);
    Rectangle::new(
        (((size.w - w) / 2).max(0), ((size.h - h) / 2).max(0)).into(),
        (w, h).into(),
    )
}

/// `hint` as a button outside the footer draws it: its label alone. Only
/// the footer shows keys; the others' are in their tips.
fn without_key(hint: &Hint) -> Hint {
    Hint {
        key: String::new(),
        ..hint.clone()
    }
}

/// Where the buttons `widths` wide go on a diff row in `row`: in order,
/// right-aligned on it.
fn chip_rects(row: Rect, widths: impl DoubleEndedIterator<Item = i32>) -> Vec<Rect> {
    let mut end = row.loc.x + row.size.w - ROW_CHIP_INSET;
    let mut rects: Vec<Rect> = widths
        .rev()
        .map(|w| {
            end -= w;
            let rect = Rectangle::new(
                (end, row.loc.y + ROW_CHIP_INSET).into(),
                (w, (row.size.h - 2 * ROW_CHIP_INSET).max(1)).into(),
            );
            end -= ROW_CHIP_GAP;
            rect
        })
        .collect();
    rects.reverse();
    rects
}

/// `chip_rects` of diff row `row`, laid in `rect`: on a line of the diff
/// (numbers of `gutter`'s digits and `plain` before it), right after its
/// text when they fit there, so a line's actions sit beside what they act
/// on, not across a wide pane.
/// Where a page card's row on `rect` is drawn: the review insets its
/// cards, so out by as much they line up with the page's text.
fn page_card_rect(rect: Rect) -> Rect {
    Rectangle::new(
        (rect.loc.x - DIFF_INSET, rect.loc.y).into(),
        (rect.size.w + 2 * DIFF_INSET, rect.size.h).into(),
    )
}

/// What the footer's "more" button says with `n` actions behind it.
fn more_label(n: usize) -> String {
    format!("{n} more…")
}

/// How high the footer is with `rows` rows of actions.
fn footer_h(rows: usize) -> i32 {
    2 * REPOS_FOOTER_PAD + rows.max(1) as i32 * repos_hint_row()
}

/// The tree's width in a panel `w` wide, with `share` of it.
fn tree_width(w: i32, share: f64) -> i32 {
    let share = share.clamp(REPOS_TREE_SHARE_MIN, REPOS_TREE_SHARE_MAX);
    ((w as f64 * share).round() as i32)
        .max(repos_tree_min().min(w / 2))
        .min(w)
}

/// The tree's share of the panel for a press dragging the line between
/// the tree and the detail to `x` (output coordinates), in `panel`.
pub fn repos_share_at(x: f64, panel: Rect) -> f64 {
    let share = (x - panel.loc.x as f64) / panel.size.w.max(1) as f64;
    share.clamp(REPOS_TREE_SHARE_MIN, REPOS_TREE_SHARE_MAX)
}

/// How many tree lines and detail lines `panel` shows at once: with the error line, the result bar and the footer's
/// rows all there, so that the page doesn't change as they come and go.
pub fn repos_page(panel: Rect, density: Density) -> (usize, usize) {
    let bottom = repos_field_row() + error_height() + repos_result() + footer_h(REPOS_FOOTER_ROWS);
    let middle = panel.size.h - repos_header() - bottom;
    let tree = (middle - repos_detail_title() - 2 * REPOS_PAD) / repos_row(density);
    let detail = (middle - repos_detail_title() - 2 * REPOS_PAD) / repos_detail_line(density);
    (tree.max(1) as usize, detail.max(1) as usize)
}

/// How many lines a sheet over `panel` shows at once, with the error line, the result bar and the footer all there
/// (as `repos_page`); with the diff alone across the panel when
/// `diff_only`.
pub fn repos_sheet_rows(panel: Rect, diff_only: bool) -> usize {
    let bottom = match diff_only {
        true => footer_h(REPOS_FOOTER_ROWS),
        false => repos_field_row() + error_height() + repos_result() + footer_h(REPOS_FOOTER_ROWS),
    };
    let middle = panel.size.h - repos_header() - bottom;
    let fixed = 2 * SHEET_PAD + sheet_title_px() + 2 * SHEET_GAP + sheet_button();
    ((middle - 2 * REPOS_PAD - fixed) / sheet_line()).max(1) as usize
}

/// `area` shared across: `share` of its width on the left, then a gap, then
/// the rest. All of it on the left from 1 up, all on the right from 0 down,
/// without a gap: the other two are then empty, at the edge.
pub fn split_rects(area: Rect, share: f64) -> (Rect, Rect, Rect) {
    let (x, y) = (area.loc.x, area.loc.y);
    let (w, h) = (area.size.w, area.size.h);
    let empty = |at: i32| Rectangle::new((at, y).into(), (0, h).into());
    if share >= 1.0 {
        return (area, empty(x + w), empty(x + w));
    }
    if share <= 0.0 {
        return (empty(x), empty(x), area);
    }
    let left = (w as f64 * share).round() as i32;
    let right = (w - left - DOCK_GAP).max(0);
    (
        Rectangle::new((x, y).into(), (left, h).into()),
        Rectangle::new((x + left, y).into(), (DOCK_GAP, h).into()),
        Rectangle::new((x + w - right, y).into(), (right, h).into()),
    )
}

/// What of `outer` is around `hole`, inside it: up to four rects.
fn around(outer: Rect, hole: Rect) -> Vec<Rect> {
    let (x, y, w, h) = (outer.loc.x, outer.loc.y, outer.size.w, outer.size.h);
    let (hx, hy) = (hole.loc.x, hole.loc.y);
    let (hend, vend) = (hx + hole.size.w, hy + hole.size.h);
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle::new((x, y).into(), (w, h).into());
    [
        rect(x, y, w, hy - y),
        rect(x, vend, w, y + h - vend),
        rect(x, hy, hx - x, hole.size.h),
        rect(hend, hy, x + w - hend, hole.size.h),
    ]
    .into_iter()
    .filter(|r| r.size.w > 0 && r.size.h > 0)
    .collect()
}

/// How many diff rows the panel shows at once with the diff alone across
/// it (`ReposView::diff_only`), in `panel`: with the footer's rows all
/// there, as `repos_page`.
pub fn diff_only_page(panel: Rect, density: Density) -> usize {
    let middle = panel.size.h - repos_header() - footer_h(REPOS_FOOTER_ROWS);
    let detail = (middle - repos_detail_title() - 2 * REPOS_PAD) / repos_detail_line(density);
    detail.max(1) as usize
}

/// How many lines the file list beside a diff shows at once in `panel`:
/// with the footer's rows all there, as `diff_only_page`.
pub fn diff_tree_page(panel: Rect, density: Density) -> usize {
    let middle = panel.size.h - repos_header() - footer_h(REPOS_FOOTER_ROWS);
    let tree = (middle - repos_detail_title() - 2 * REPOS_PAD) / repos_row(density);
    tree.max(1) as usize
}

/// The room between the line numbers before a diff line, and between
/// them and its text.
const GUTTER_GAP: i32 = 6;

/// How far up a scrolled list's rows `height` high are moved, logical
/// pixels: by the `part` of its first row scrolled past, less how far it
/// is pulled down past an end (`over`).
fn scrolled_by(part: f64, over: f64, height: i32) -> f64 {
    part * height as f64 - over
}

/// The tree's toolbar over its lines, in `tree`: its buttons at its
/// right, with `nav` first those going to the previous and the next file
/// not viewed, then apart from them those unfolding and folding
/// everything, then apart again one per way of listing the files.
fn tree_tools(tree: Rect, nav: bool) -> Vec<(TreeTool, Rect)> {
    use TreeTool::*;
    let y = tree.loc.y + (repos_detail_title() - row_button_px()) / 2;
    let mut x = tree.loc.x + tree.size.w - HELP_PADDING;
    let mut tools = Vec::new();
    let all = [Folders, List, Collapse, Expand, NextUnviewed, PrevUnviewed];
    for tool in &all[..if nav { all.len() } else { 4 }] {
        x -= row_button_px();
        tools.push((
            *tool,
            Rectangle::new((x, y).into(), (row_button_px(), row_button_px()).into()),
        ));
        x -= match tool {
            List | Expand => REPOS_TOOL_GAP,
            _ => REPOS_TAB_GAP,
        };
    }
    tools.reverse();
    tools
}

/// The tree's filter in its toolbar's row, left of its `tools`: its
/// button while closed; `open`, its field from the row's start, how many it
/// lets through when the field keeps `FILTER_FIELD_MIN` with it, and its
/// close button.
fn filter_spots(
    tree: Rect,
    tools: &[(TreeTool, Rect)],
    open: bool,
) -> (Vec<(SearchPart, Rect)>, Option<Rect>) {
    let y = tree.loc.y + (repos_detail_title() - row_button_px()) / 2;
    let right = tools
        .first()
        .map_or(tree.loc.x + tree.size.w - HELP_PADDING, |(_, r)| {
            r.loc.x - REPOS_TOOL_GAP
        });
    let square = |x: i32| Rectangle::new((x, y).into(), (row_button_px(), row_button_px()).into());
    if !open {
        return (
            vec![(SearchPart::Open, square(right - row_button_px()))],
            None,
        );
    }
    let close = square(right - row_button_px());
    let left = tree.loc.x + HELP_PADDING;
    let mut end = close.loc.x - REPOS_TAB_GAP;
    let count = (end - FILTER_COUNT - FIELD_GAP - left >= FILTER_FIELD_MIN).then(|| {
        end -= FILTER_COUNT;
        let count = Rectangle::new((end, y).into(), (FILTER_COUNT, row_button_px()).into());
        end -= FIELD_GAP;
        count
    });
    let field = Rectangle::new(
        (left, y).into(),
        ((end - left).max(0), row_button_px()).into(),
    );
    (
        vec![(SearchPart::Field, field), (SearchPart::Close, close)],
        count,
    )
}

/// Where a buffer holding the panel `panel` and its shadow has its top
/// left, in output coordinates negated: what moves a rect onto it.
fn buffer_origin(panel: Rect) -> Point<i32, Logical> {
    Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y))
}

/// `rect` moved by `by`.
fn moved(rect: Rect, by: Point<i32, Logical>) -> Rect {
    Rectangle::new(rect.loc + by, rect.size)
}

/// The tree's scrollbar in `layout`, and how many of `view`'s lines it
/// shows whole.
fn tree_bar(view: &ReposView, layout: &ReposLayout) -> (Rect, usize) {
    let tree = layout.tree;
    let track = Rectangle::new(
        (
            tree.loc.x + tree.size.w - REPOS_PAD - SCROLLBAR,
            tree.loc.y + repos_detail_title() + REPOS_PAD,
        )
            .into(),
        (
            SCROLLBAR,
            (tree.size.h - repos_detail_title() - 2 * REPOS_PAD).max(0),
        )
            .into(),
    );
    let whole = view
        .lines
        .len()
        .saturating_sub(usize::from(view.part > 0.0));
    (track, layout.lines.len().min(whole))
}

/// The scrollbar in `track` of a list of `total` rows showing `shown` of
/// them from row `pos` (to the fraction), as every scrollbar is placed
/// (`Thumb::of`); none when they all fit.
fn rows_thumb(track: Rect, pos: f64, shown: usize, total: usize) -> Option<super::Thumb> {
    let bar = super::ListBar {
        down: pos,
        total: total as f64,
    };
    super::Thumb::of(track, shown as f64, bar)
}

/// The scrollbars of the tree and of the detail in `layout`, each where
/// its list does not all show.
pub fn repos_thumbs(view: &ReposView, layout: &ReposLayout) -> [Option<super::Thumb>; 2] {
    let (tree, shown) = tree_bar(view, layout);
    let tree = rows_thumb(tree, view.first as f64 + view.part, shown, view.total);
    let detail = &view.detail;
    let (track, shown) = detail_bar(view, layout);
    let pos = detail.first as f64 + detail.part;
    [tree, rows_thumb(track, pos, shown, detail.total)]
}

/// How wide the detail's rows are in a pane `w` wide: short of its
/// padding and its scrollbar.
fn body_width(w: i32) -> i32 {
    (w - 2 * HELP_PADDING - SCROLLBAR).max(0)
}

/// The detail's scrollbar in `layout`, and how many of `view`'s rows it
/// shows: a page.
fn detail_bar(view: &ReposView, layout: &ReposLayout) -> (Rect, usize) {
    let pane = layout.detail;
    let line_h = repos_detail_line(view.density);
    let track = Rectangle::new(
        (
            pane.loc.x + pane.size.w - HELP_PADDING / 2 - SCROLLBAR,
            pane.loc.y + repos_detail_title() + REPOS_PAD,
        )
            .into(),
        (
            SCROLLBAR,
            (pane.size.h - repos_detail_title() - 2 * REPOS_PAD).max(0),
        )
            .into(),
    );
    let shown = layout.detail_list.size.h / line_h.max(1);
    (track, shown.max(1) as usize)
}

/// A row of the detail as drawn: what its pixels come from, but its
/// place.
#[derive(Clone, Debug, PartialEq)]
struct DetailLook {
    row: DetailRow,
    mark: RowMark,
    /// Its buttons, in order.
    buttons: Vec<Hint>,
    /// What the pointer is over on it, as on the first row.
    hover: Option<ReposHit>,
    /// The detail has the keyboard.
    focused: bool,
    /// The places the search found on it (`DetailView::found`).
    found: Vec<(Range<usize>, bool)>,
    /// The chars selected on it (`DetailView::chosen`).
    chosen: Option<Range<usize>>,
    /// The char the caret is on on it (`DetailView::caret`).
    caret: Option<usize>,
    /// The word at the caret on it (`DetailView::word`).
    word: Option<Range<usize>>,
    /// The digits of the line numbers before a line (`DetailView::gutter`).
    gutter: usize,
    /// One column of them, no tint (`DetailView::plain`).
    plain: bool,
    /// Its line is shown from a char on (`DetailView::skipped`).
    skipped: bool,
}

/// Row `i` of `view`'s detail, as drawn.
fn detail_look(view: &ReposView, i: usize) -> DetailLook {
    use ReposHit::*;
    let buttons: Vec<Hint> = view
        .detail
        .row_buttons
        .iter()
        .filter(|(j, _)| *j == i)
        .map(|(_, hint)| hint.clone())
        .collect();
    let hover = match view.hover {
        Some(DiffRow(j)) if j == i => Some(DiffRow(0)),
        Some(DiffCheck(j)) if j == i => Some(DiffCheck(0)),
        Some(DiffFold(j)) if j == i => Some(DiffFold(0)),
        Some(DiffRestore(j)) if j == i => Some(Button(ReposButton::Restore)),
        Some(Button(b)) if buttons.iter().any(|h| h.button == b) => Some(Button(b)),
        _ => None,
    };
    DetailLook {
        row: view.detail.rows[i].clone(),
        mark: view.detail.marks.get(i).copied().unwrap_or_default(),
        buttons,
        hover,
        focused: view.detail.focused,
        found: view.detail.found.get(i).cloned().unwrap_or_default(),
        chosen: (view.detail.chosen.iter())
            .find(|(j, _)| *j == i)
            .map(|(_, chars)| chars.clone()),
        caret: (view.detail.caret)
            .filter(|(j, _)| *j == i)
            .map(|(_, col)| col),
        word: (view.detail.word.as_ref())
            .filter(|(j, _)| *j == i)
            .map(|(_, word)| word.clone()),
        gutter: view.detail.gutter,
        plain: view.detail.plain,
        skipped: view.detail.skipped.is_some_and(|(j, _)| j == i),
    }
}

/// A line of the branch menu's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuItem {
    /// By index into `BranchMenuView::headings`.
    Heading(usize),
    /// By index into `BranchMenuView::rows`.
    Row(usize),
}

/// The first `laid` lines of `menu`'s list, top down: each group's
/// heading over its rows.
fn menu_items(menu: &BranchMenuView, laid: usize) -> Vec<MenuItem> {
    let (mut headings, mut rows) = (0, 0);
    let mut items = Vec::with_capacity(laid);
    for _ in 0..laid {
        if menu
            .headings
            .get(headings)
            .is_some_and(|&(at, _)| at == rows)
        {
            items.push(MenuItem::Heading(headings));
            headings += 1;
        } else if rows < menu.rows.len() {
            items.push(MenuItem::Row(rows));
            rows += 1;
        }
    }
    items
}

/// A line of the branch menu as drawn: what its pixels come from, but
/// its place.
#[derive(Clone, Debug, PartialEq, Eq)]
enum MenuLook {
    Heading(String),
    Branch {
        label: String,
        /// Enter picks it.
        picked: bool,
        /// They are all on it.
        current: bool,
        /// It has a local branch to delete.
        deletable: bool,
        /// What the pointer is over on it, as on the first row.
        hover: Option<ReposHit>,
    },
}

/// Line `item` of `view`'s branch menu `menu`, as drawn.
fn menu_look(view: &ReposView, menu: &BranchMenuView, item: MenuItem) -> MenuLook {
    match item {
        MenuItem::Heading(i) => MenuLook::Heading(
            menu.headings
                .get(i)
                .map_or(String::new(), |(_, l)| l.clone()),
        ),
        MenuItem::Row(i) => MenuLook::Branch {
            label: menu.rows[i].clone(),
            picked: menu.picked == Some(i),
            current: menu.current == Some(i),
            deletable: menu.deletable.get(i) == Some(&true),
            hover: match view.hover {
                Some(ReposHit::BranchRow(j)) if j == i => Some(ReposHit::BranchRow(0)),
                Some(ReposHit::BranchDelete(j)) if j == i => Some(ReposHit::BranchDelete(0)),
                _ => None,
            },
        },
    }
}

/// The lines of `menu` as `layout` has them, top down, each with its
/// rect; `rows` the rows'.
fn menu_rects(menu: &BranchMenuView, layout: &ReposLayout, rows: &[Rect]) -> Vec<(MenuItem, Rect)> {
    let laid = layout.branch_headings.len() + rows.len();
    menu_items(menu, laid)
        .into_iter()
        .filter_map(|item| {
            let rect = match item {
                MenuItem::Heading(i) => layout.branch_headings.iter().find(|(j, _)| *j == i)?.1,
                MenuItem::Row(i) => *rows.get(i)?,
            };
            Some((item, rect))
        })
        .collect()
}

/// What of the branch menu `menu` its card is drawn from: all but its
/// lines and where they stand. `empty` is what it says, empty while it
/// has rows.
fn menu_card_view(menu: &BranchMenuView) -> BranchMenuView {
    BranchMenuView {
        empty: match menu.rows.is_empty() {
            true => menu.empty.clone(),
            false => String::new(),
        },
        query: menu.query.clone(),
        placeholder: menu.placeholder.clone(),
        create: menu.create.clone(),
        ..BranchMenuView::default()
    }
}

/// A tree line as drawn: what its pixels come from, but its place.
#[derive(Clone, Debug, PartialEq)]
struct TreeRow {
    line: TreeLine,
    /// It is the tree's first line: a repository's has no rule over it.
    top: bool,
    selected: bool,
    /// Selected while the field has the keyboard: lit less.
    dim: bool,
    /// What the pointer is over on it, as on the first line.
    hover: Option<ReposHit>,
    /// It has no checkbox (`ReposView::unchecked`).
    unchecked: bool,
    /// It is the file list of a feature's code review (`ReposView::diff_tree`):
    /// a file's half box there means changed since viewed, said by a tag.
    review: bool,
}

/// Tree line `i` of `view`, as drawn.
fn tree_row(view: &ReposView, i: usize) -> TreeRow {
    use ReposHit::*;
    let hover = match view.hover {
        Some(Line(j)) if j == i => Some(Line(0)),
        Some(Check(j)) if j == i => Some(Check(0)),
        Some(Expander(j)) if j == i => Some(Expander(0)),
        Some(Chip(j)) if j == i => Some(Chip(0)),
        Some(Mark(j, mark)) if j == i => Some(Mark(0, mark)),
        _ => None,
    };
    let selected = view.selected == Some(i);
    TreeRow {
        line: view.lines[i].clone(),
        top: view.first + i == 0,
        selected,
        dim: selected && view.field_focused,
        hover,
        unchecked: view.unchecked,
        review: view.diff_tree,
    }
}

/// `inner` lies wholly in `outer`.
/// Where a branch menu row's check mark goes, at its right end.
fn branch_check(row: Rect) -> Rect {
    Rectangle::new(
        (
            row.loc.x + row.size.w - BRANCH_ROW_PAD / 2 - BRANCH_CHECK,
            row.loc.y,
        )
            .into(),
        (BRANCH_CHECK, row.size.h).into(),
    )
}

fn within(outer: Rect, inner: Rect) -> bool {
    inner.loc.x >= outer.loc.x
        && inner.loc.y >= outer.loc.y
        && inner.loc.x + inner.size.w <= outer.loc.x + outer.size.w
        && inner.loc.y + inner.size.h <= outer.loc.y + outer.size.h
}

/// The row a page card's row on `rect` is drawn on (`page_card_row`).
pub(super) fn page_card_x(rect: Rect) -> i32 {
    page_card_rect(rect).loc.x
}

/// The panel's field, for the caret and selection, in `panel`.
pub fn repos_field(view: &ReposView, layout: &ReposLayout, scale: f64) -> FieldSpot {
    // The open branch menu's search has the keyboard, else the diff's
    // while it has.
    let diff_search = layout
        .detail_search
        .iter()
        .find(|(part, _)| *part == SearchPart::Field);
    let tree_filter = (layout.tree_filter.iter()).find(|(part, _)| *part == SearchPart::Field);
    // Both searches start with a magnifier; the commit message doesn't.
    let (area, line, text) = match (&view.branch.menu, layout.branch_search) {
        (Some(menu), Some(search)) => (search, &menu.query, search_field_text(search, scale)),
        _ => match (&view.detail.search, diff_search) {
            (Some(bar), Some(&(_, field))) if bar.focused => {
                (field, &bar.query, search_field_text(field, scale))
            }
            _ => match (&view.tree_filter, tree_filter) {
                (Some(bar), Some(&(_, field))) if bar.focused => {
                    (field, &bar.query, search_field_text(field, scale))
                }
                _ => (layout.field, &view.field, field_text(layout.field, scale)),
            },
        },
    };
    FieldSpot {
        size: font_size(),
        area,
        text,
        line: line.clone(),
    }
}

/// The colour of a change's status letter (`git::Change::code`) in `p`.
fn code_color(code: char, p: &Palette) -> Rgb {
    match code {
        'A' => p.success,
        'D' | 'U' => p.error,
        'R' | 'C' => p.accent,
        '?' => p.muted,
        _ => p.warning,
    }
}

/// A file's path as shown name first: its name, then its folder and,
/// renamed, where it was (`src/chrome  ← src/old.rs`). A rename comes as
/// `old → new`.
pub fn name_first(path: &str) -> (&str, String) {
    let (from, to) = match path.split_once(" → ") {
        Some((from, to)) => (Some(from), to),
        None => (None, path),
    };
    // A folder git lists whole keeps its `/`.
    let cut = to.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1);
    let mut rest = to[..cut].trim_end_matches('/').to_owned();
    if let Some(from) = from {
        if !rest.is_empty() {
            rest.push_str("  ");
        }
        rest.push_str("← ");
        rest.push_str(from);
    }
    (&to[cut..], rest)
}

/// The colour of the words on a solid `tone` tag ("AI review").
fn comment_tag_ink(tone: Tone, p: &Palette) -> Rgb {
    match tone {
        Tone::Normal | Tone::Muted => p.elevated,
        _ => p.on_accent,
    }
}

/// The colour of a finding's heading words on its band, dim as its card's
/// once dismissed.
fn comment_head_word(tone: Tone, p: &Palette) -> Rgb {
    match tone {
        Tone::Muted => p.muted,
        _ => p.text,
    }
}

/// The colour of `tone` in `p`.
fn tone_color(tone: Tone, p: &Palette) -> Rgb {
    match tone {
        Tone::Muted => p.muted,
        Tone::Normal => p.text,
        Tone::Success => p.success,
        Tone::Warning => p.warning,
        Tone::Error => p.error,
        Tone::Medium => p.medium,
    }
}

/// What of `view` the panel's frame is drawn from: all but the tree's
/// lines and the detail's rows and where they stand, the branch menu (but
/// that it is open), the sheet, and the pointer on what those show.
/// `empty` is what the tree says, empty while it has lines.
fn frame_view(view: &ReposView) -> ReposView {
    use ReposHit::*;
    let on_row = |b: ReposButton| view.detail.row_buttons.iter().any(|(_, h)| h.button == b);
    let hover = view.hover.filter(|hit| match *hit {
        Button(b) => !on_row(b),
        hit => !matches!(
            hit,
            Line(_)
                | Check(_)
                | Expander(_)
                | Chip(_)
                | Mark(..)
                | DiffRow(_)
                | DiffCheck(_)
                | DiffFold(_)
                | DiffRestore(_)
                | BranchRow(_)
                | BranchDelete(_)
                | BranchCreate
                | BranchMenu
        ),
    });
    let detail = &view.detail;
    let menu = view.branch.menu.as_ref().map(|_| BranchMenuView::default());
    ReposView {
        title: view.title.clone(),
        summary: view.summary.clone(),
        summary_tone: view.summary_tone,
        lines: Vec::new(),
        part: 0.0,
        over: 0.0,
        first: 0,
        total: 0,
        selected: None,
        hover,
        field: view.field.clone(),
        field_focused: view.field_focused,
        placeholder: view.placeholder.clone(),
        error: view.error.clone(),
        result: view.result.clone(),
        hints: view.hints.clone(),
        detail: DetailView {
            tab: detail.tab,
            title: detail.title.clone(),
            title_buttons: detail.title_buttons.clone(),
            focused: detail.focused,
            search: detail.search.clone(),
            ..DetailView::default()
        },
        sheet: None,
        empty: match view.lines.is_empty() {
            true => view.empty.clone(),
            false => String::new(),
        },
        branch: BranchPicker {
            label: view.branch.label.clone(),
            mixed: view.branch.mixed,
            enabled: view.branch.enabled,
            menu,
        },
        density: view.density,
        tree_share: view.tree_share,
        tree_note: view.tree_note.clone(),
        grouping: view.grouping,
        tree_filter: view.tree_filter.clone(),
        filterable: view.filterable,
        diff_only: view.diff_only,
        diff_tree: view.diff_tree,
        unchecked: view.unchecked,
        tree_nav: view.tree_nav,
        flat: view.flat,
        no_header: view.no_header,
        detail_share: view.detail_share,
        modes: view.modes.clone(),
    }
}

/// The frame's inputs: the view as `frame_view` has it, the panel, the
/// theme and the scale.
type FrameKey = (ReposView, Rect, super::Theme, f64);
/// A tree line's: the line as drawn, its size, the theme and the scale.
type TreeKey = (TreeRow, Size<i32, Logical>, super::Theme, f64);
/// A detail row's: the row as drawn, its size, the theme and the scale.
type DetailKey = (DetailLook, Size<i32, Logical>, super::Theme, f64);
/// A scrollbar thumb's, and the pinned header's shadow's: its size, the
/// theme and the scale.
type ThumbKey = (Size<i32, Logical>, super::Theme, f64);
/// The search's ticks on the detail's scrollbar: the ticks, the track's
/// size, the theme and the scale.
type TicksKey = (Vec<(f64, bool)>, Size<i32, Logical>, super::Theme, f64);
/// The branch menu's card's: the menu as `menu_card_view` has it, what
/// the pointer is over on it, the card, the density, the theme and the
/// scale.
type MenuKey = (
    BranchMenuView,
    Option<ReposHit>,
    Rect,
    Density,
    super::Theme,
    f64,
);
/// A branch menu line's: the line as drawn, its size, the theme and the
/// scale.
type MenuLineKey = (MenuLook, Size<i32, Logical>, super::Theme, f64);
/// The sheet's: the sheet, what the pointer is over, its card, the panel,
/// the theme and the scale.
type SheetKey = (
    SheetView,
    Option<ReposHit>,
    Option<Rect>,
    Rect,
    super::Theme,
    f64,
);

/// The colours `view` is drawn in: laid flat into a tab it is a page.
fn look(view: &ReposView, theme: super::Theme) -> &'static Palette {
    if view.flat {
        theme.page_palette()
    } else {
        theme.palette()
    }
}

/// How wide the line numbers before the diff's lines are, logical pixels,
/// with `digits` digits each (old, then new; on a `plain` page, the one):
/// none for none.
fn gutter_width(digits: usize, plain: bool) -> i32 {
    if digits == 0 {
        return 0;
    }
    let advance = measure_mono("0", small_font_size())
        .filter(|a| *a > 0.0)
        .unwrap_or(small_font_size() * 0.6);
    let columns = if plain { 1.0 } else { 2.0 };
    (columns * digits as f32 * advance).ceil() as i32 + 2 * GUTTER_GAP
}

/// How many chars of a diff line fit on its row past numbers of `digits`
/// digits (`plain`: of the one column), where a comment's row holds `cols`
/// (`repos_detail_cols`).
pub fn diff_line_room(cols: usize, digits: usize, plain: bool) -> usize {
    let advance = measure_mono("0", code_font_size())
        .filter(|a| *a > 0.0)
        .unwrap_or(code_font_size() * 0.6);
    let px = cols as f32 * advance + COMMENT_INDENT as f32 - gutter_width(digits, plain) as f32;
    ((px / advance).floor() as usize).max(8)
}

/// How wide `text` is in the code font: only a window has fonts to tell.
#[cfg(not(feature = "desktop"))]
fn measure_mono(_text: &str, _size: f32) -> Option<f32> {
    None
}
