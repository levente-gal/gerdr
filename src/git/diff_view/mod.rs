//! The diff view: every change of one or more checkouts one after another,
//! as one diff (per checkout a header, per file a header over its hunks,
//! the words changed within a line marked), with a line cursor and caret,
//! review comments written on its lines (see `review`), a search (see
//! `search`) and vim's deletes, yanks and puts (see `vim`). The
//! repositories panel shows it as its Diff tab, and the worktrees popup
//! for a worktree against what its branch merges into: whatever it learns
//! does both.
//!
//! It knows its checkouts as `Section`s, lent by its host with every call
//! (`Ctx`), and the diffs read for them (`set_diffs`). What it can't do
//! itself it asks for (`Outcome`); what its host follows (the file the
//! cursor went to, the keyboard taken, why a key did nothing) it leaves
//! in `Signals` for the host to take.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

use xkeysym::Keysym;

use crate::{
    chrome::{
        Check, Density, DetailLine, DetailRow, DetailTab, DetailView, DiffFile, DiffRepo, DiffTone,
        FindingHead, Hint, ReposButton, ReposHit, RowMark, Tone,
    },
    feature::review_import::{Decision, FindingState},
    feature::review_items::{self, ItemOf},
    git::Change,
    git::diff::{FILE_LINES, FileDiff, LineKind},
    git::diff_read::Seen,
    git::repos::diff_edit::{FileEdit, Put, Register},
    git::repos::review::{self, Comment, Quoted, Review},
    git::repos::{key, unpad},
    keys::ModifiersState,
    text::find,
    ui::key_table::{self, Binding},
    ui::scroll::{Bounds, Scroll},
    ui::text_field::{Edit, TextField},
};

mod restore;
mod search;
mod vim;

use search::DiffSearch;

pub const NO_REVIEW: &str = "No review comments: in the diff, press c on a line";
/// Why an edit, restore or comment does nothing in a read-only diff.
pub const READ_ONLY: &str = "A commit's diff can't be edited";
/// Why a copy did nothing with no cursor.
pub(crate) const NOWHERE: &str = "Move the cursor to a line first";
/// Why a comment that went to the Build agent can't be changed.
pub const SENT_COMMENT: &str = "That comment went to the Build agent to fix";
/// The button showing the commit a comment's fix was made in, and its key.
pub const SHOW_FIX: &str = "Show fix";
/// Why Shift+O does nothing: the cursor isn't on a comment whose fix is made.
pub const NO_FIX_COMMIT: &str = "Move the cursor to a comment whose fix is made first";
/// Why `f` does nothing on a comment of the user's own.
pub const YOUR_COMMENT: &str = "This is your comment: c edits it, Del deletes it";
/// Why a dismissal did nothing.
pub const NO_REASON: &str = "Not dismissed: say why first";
/// Why a finding can't be decided, commented on or reworded now.
pub(crate) const NOTES_CLOSED: &str = "A finding changes only while AI review decides";
/// The same of a suggestion shown in the plan.
pub(crate) const SUGGESTION_NOTES_CLOSED: &str =
    "A suggestion changes only while Plan review decides";
/// Why `f` does nothing on a suggestion of the user's own.
pub const YOUR_SUGGESTION: &str = "This is your suggestion: c edits it, Del deletes it";
/// Why a rejection did nothing.
pub const NO_REJECT_REASON: &str = "Not rejected: say why first";
/// Why `f` does nothing on a question with no answer yet.
pub const UNANSWERED: &str = "Answer the question first: c writes the answer, then f accepts";
/// Why `]` and `[` did nothing.
pub const NO_COMMENTS: &str = "No findings or comments here";
/// The heading over findings that can't be put on a line of the diff.
pub const OFF_DIFF: &str = "Findings not on a line of the diff";

/// How an AI review finding's card is coloured: by severity, muted once
/// dismissed.
/// How many characters less a row of the user's comment on a finding holds,
/// its card being inside the finding's.
const NOTE_COLS: usize = 4;

/// Whether `comment` is the user's comment on an AI review finding.
fn is_note(comment: &Comment) -> bool {
    comment.flag.as_ref().is_some_and(|flag| flag.note)
}

/// The tone of the finding whose card `comment` is inside, if it is.
fn note_tone(comment: &Comment) -> Option<Tone> {
    (comment.flag.as_ref())
        .filter(|flag| flag.note)
        .map(finding_tone)
}

fn finding_tone(flag: &review::Flag) -> Tone {
    use crate::feature::review_import::Severity;
    match (flag.state, flag.severity) {
        (FindingState::Dismissed | FindingState::Fixed, _) => Tone::Muted,
        (_, Severity::High) => Tone::Error,
        (_, Severity::Medium) => Tone::Medium,
        (_, Severity::Low) => Tone::Normal,
    }
}

/// What a finding's card says of where it stands; none while undecided.
/// A suggestion's words are its own: accepted, rejected.
fn finding_state_word(flag: &review::Flag) -> Option<&'static str> {
    let words = review_items::words_in(flag.of, flag.pr);
    match (flag.of, flag.state) {
        (_, FindingState::Open) => None,
        (_, FindingState::Fix) => Some(words.wanted),
        (_, FindingState::Dismissed) => Some(words.refused),
        (ItemOf::Suggestion, FindingState::Sent | FindingState::Fixed | FindingState::Kept) => None,
        (ItemOf::Finding, FindingState::Sent) => Some(crate::feature::review_import::sent_word(
            flag.made,
            flag.planning,
        )),
        (ItemOf::Finding, FindingState::Fixed) => Some("fixed"),
        (ItemOf::Finding, FindingState::Kept) => Some("kept as it is"),
        (_, FindingState::Posted) => Some("on GitHub"),
    }
}

/// Why `f` does nothing on an item `of` of the user's own.
fn yours_refused(of: ItemOf) -> &'static str {
    match of {
        ItemOf::Finding => YOUR_COMMENT,
        ItemOf::Suggestion => YOUR_SUGGESTION,
    }
}

/// Why a refusal of an item `of` with no reason did nothing.
fn no_reason(of: ItemOf) -> &'static str {
    match of {
        ItemOf::Finding => NO_REASON,
        ItemOf::Suggestion => NO_REJECT_REASON,
    }
}

/// What a flag's decide button says on an item `of`: its kind's words, as
/// its card on the page says them (on a review that posts to GitHub, `pr`,
/// those of a comment). `button` is one of `FixFinding`, `DismissFinding`
/// or `ReopenFinding`; `state` where the item stands.
fn decide_label(of: ItemOf, pr: bool, button: ReposButton, state: FindingState) -> String {
    let words = review_items::words_in(of, pr);
    match (of, button, state) {
        (_, ReposButton::FixFinding, _) => words.want.into(),
        (_, ReposButton::DismissFinding, _) => words.refuse.into(),
        (_, ReposButton::ReopenFinding, FindingState::Fix) => words.unwant.into(),
        (_, ReposButton::ReopenFinding, _) => words.reopen.into(),
        _ => button.label().into(),
    }
}

/// A checkout the diff shows, as its host lends it.
#[derive(Clone, Copy, Debug)]
pub struct Section<'a> {
    /// Its top folder: who it is, as the diff is read again.
    pub root: &'a Path,
    /// What its header calls it.
    pub label: &'a str,
    pub branch: Option<&'a str>,
    /// The commit checked out, for the review copied to say what it was
    /// written against.
    pub head: Option<&'a str>,
    /// Its changed files: none, and it isn't shown.
    pub changes: &'a [Change],
}

/// Where the keyboard is, as the host has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keys {
    /// The diff has it.
    #[default]
    Diff,
    /// Another part of the host has it (the repositories panel's tree).
    Other,
    /// A field of the host has it: typing goes there.
    Field,
}

/// The checkbox of the file at `path` of the checkout at `root`.
pub type CheckOf<'a> = &'a dyn Fn(&Path, &str) -> Check;

/// What a file's header says of it, muted before its counts, by the
/// repository's top folder and the file's path: `changed since viewed`.
pub type NoteOf<'a> = &'a dyn Fn(&Path, &str) -> Option<String>;

/// What the diff's keys, clicks and views need from its host.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// In the order the diff shows them.
    pub sections: &'a [Section<'a>],
    /// How many rows fit.
    pub page: usize,
    /// How many characters a review comment's row holds.
    pub cols: usize,
    pub density: Density,
    pub keys: Keys,
    /// Over the diff, before its counts: `All changes`.
    pub lead: &'a str,
    /// What it says with no changes at all.
    pub empty: &'a str,
    /// The title counts the checkouts with changes too.
    pub count_sections: bool,
    /// Each file's checkbox on its header: none without.
    pub check: Option<CheckOf<'a>>,
    /// What each file's header says of it: none without.
    pub note: Option<NoteOf<'a>>,
    /// The file the host has selected, its header marked.
    pub selected: Option<(&'a Path, &'a str)>,
    /// What its keys and clicks may do, as its host says.
    pub permits: Permits,
}

/// Whether a diff allows something: else the words saying why not.
pub type Permit = Result<(), &'static str>;

/// What a diff lets its keys and clicks do (`Ctx::permits`): each allowed,
/// or refused with the words saying why. Its host decides them once, for
/// the kind of diff it shows; the keys, the clicks and F1 all read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permits {
    /// Changing the files: deletes, pastes, undoing and redoing them.
    pub edit: Permit,
    /// Putting a change back as it was.
    pub restore: Permit,
    /// Review comments on its lines.
    pub comment: Permit,
    /// Opening its code in Zed.
    pub open: Permit,
    /// The user's own review comments, beside notes on flagged items:
    /// refused where the flagged items alone take comments (Plan review's
    /// suggestions in the plan).
    pub own_comment: Permit,
    /// The user's notes on its flagged items (AI review's findings, Plan
    /// review's suggestions): open only while their review decides.
    pub notes: Permit,
}

impl Permits {
    /// The files as they are: everything.
    pub const ALL: Permits = Permits {
        edit: Ok(()),
        restore: Ok(()),
        comment: Ok(()),
        open: Ok(()),
        own_comment: Ok(()),
        notes: Ok(()),
    };

    /// What isn't the files as they are, a commit's diff: only read.
    pub const READ: Permits = Permits {
        edit: Err(READ_ONLY),
        restore: Err(READ_ONLY),
        comment: Err(READ_ONLY),
        open: Ok(()),
        own_comment: Err(READ_ONLY),
        notes: Err(READ_ONLY),
    };

    /// Why `outcome` is refused here, if it is.
    pub fn refuses(&self, outcome: &Outcome) -> Option<&'static str> {
        let permit = match outcome {
            Outcome::Cut(edit) if edit.cut.restored().is_some() => self.restore,
            o if o.edits() => self.edit,
            Outcome::OpenInZed { .. } => self.open,
            _ => Ok(()),
        };
        permit.err()
    }

    /// Whether F1 lists a key needing `needs`.
    fn allows(&self, needs: Needs) -> bool {
        match needs {
            Needs::Nothing => true,
            Needs::Edit => self.edit.is_ok(),
            Needs::Restore => self.restore.is_ok(),
            Needs::Comment => self.comment.is_ok(),
            Needs::NoEdit => self.edit.is_err(),
        }
    }
}

impl Default for Permits {
    fn default() -> Self {
        Permits::ALL
    }
}

/// What a key of the diff needs of its `Permits` for F1 to list it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Needs {
    Nothing,
    Edit,
    Restore,
    Comment,
    /// Only where edits are refused: the words of a row without them.
    NoEdit,
}

impl DiffKey {
    /// What it needs to be offered.
    fn needs(self) -> Needs {
        use ReposButton as B;
        match self {
            DiffKey::Button(B::Comment | B::CommentFile | B::SaveComment)
            | DiffKey::Delete
            | DiffKey::NewLine
            | DiffKey::Keep
            | DiffKey::Discard => Needs::Comment,
            DiffKey::Button(B::Restore) => Needs::Restore,
            _ => Needs::Nothing,
        }
    }
}

impl std::fmt::Debug for Ctx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ctx")
            .field("sections", &self.sections)
            .field("page", &self.page)
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

/// What the diff asked its host for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Put the review, as Markdown, on the clipboard: `count` comments.
    Copy {
        text: String,
        count: usize,
    },
    /// Open these files of the checkout at `root` in its Zed, the first at
    /// `at` (else where Zed puts it).
    OpenInZed {
        root: PathBuf,
        paths: Vec<String>,
        at: Option<Position>,
    },
    /// Check the file at `path` of the checkout at `root`, or uncheck it.
    Toggle {
        root: PathBuf,
        path: String,
    },
    /// Say this briefly.
    Notice(&'static str),
    /// Cut this out of a file, as a delete in the diff asks.
    Cut(FileEdit),
    /// Keep this, to paste, and copy it.
    Yank(Register),
    /// Put what was yanked or deleted last in a file.
    Paste(Put),
    /// Undo the last cut in the file at the caret (by root and path;
    /// with none, the last anywhere); do the last undone there again.
    UndoCut(Option<(PathBuf, String)>),
    RedoCut(Option<(PathBuf, String)>),
    /// Ask whether to delete every review comment (`clear_sheet`), then
    /// `clear_review`.
    Clear,
    /// Ask whether to delete those on lines no longer in the diff, then
    /// `drop_outdated`.
    ClearOutdated,
    /// Show what commit `oid` of the checkout at `root` changed: where a
    /// comment's fix was made ("fix made in 1a2b3c4").
    ShowCommit {
        root: PathBuf,
        oid: String,
    },
}

impl Outcome {
    /// Whether it changes a file: that doesn't fit a diff that isn't the
    /// files as they are. A yank takes what the diff shows: it fits any.
    pub(crate) fn edits(&self) -> bool {
        matches!(
            self,
            Outcome::Cut(_) | Outcome::Paste(_) | Outcome::UndoCut(_) | Outcome::RedoCut(_)
        )
    }
}

/// Where in a file Zed opens it: a line (from 1) and, on one in the file
/// as it is now, the caret's char of it as the diff shows it (tabs as
/// four, as `diff_edit::Spot` has it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub col: Option<usize>,
}

/// Where the diff's cursor went: a checkout's header, or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    Section(PathBuf),
    File(PathBuf, String),
}

/// What the diff's host follows, left for it to take after a call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    /// The cursor went there.
    pub moved: Option<Moved>,
    /// The diff took the keyboard.
    pub focus: bool,
    /// Why the last key did nothing, or `Some(None)` to clear what was
    /// said.
    pub error: Option<Option<String>>,
    /// What the user decided of an item shown as a comment, by its kind
    /// and id (see `review::Flag`): an AI review finding, or a suggestion
    /// in the plan. The decision is in the findings' words: Fix is accept,
    /// Dismiss reject, Reopen clear.
    pub decided: Option<(ItemOf, String, Decision)>,
    /// The user's own item to delete, by its kind and id: their comment
    /// kept as a finding, or their own suggestion (`review::Flag::yours`).
    pub delete_own: Option<(ItemOf, String)>,
    /// The item to edit, by its kind and id: its fix or change, or what the
    /// user's own item says, is asked for in a dialog.
    pub edit_finding: Option<(ItemOf, String)>,
    /// What the user's comment on an item now says, by the item's kind and
    /// id: empty, it is deleted.
    pub noted: Option<(ItemOf, String, String)>,
}

/// What the diff scrolls to: a checkout's header, a file's, or the first
/// file in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Section(&'a Path),
    File(&'a Path, &'a str),
    Dir(&'a Path, &'a str),
}

/// The diff's state, kept by who things are as it is read again.
#[derive(Debug, Default)]
pub struct DiffView {
    /// Where it stands, in rows.
    pub(crate) scroll: Scroll,
    /// The pane of a file's tab a comment written now is written in
    /// (`Comment::made_in`), as its host says.
    pub(crate) made_in: review::MadeIn,
    /// The user's comments written in this pane have no rows: another
    /// pane shows them (`set_hidden`).
    hidden: Option<review::MadeIn>,
    /// Each checkout's diff read, by root: what it was read from (a read
    /// seeing the same reads no diff), and its files.
    pub(crate) diffs: HashMap<PathBuf, (Option<Seen>, Vec<FileDiff>)>,
    /// The checkouts whose diff wants reading again, still shown
    /// meanwhile: their changes were read again, or a file edited.
    pub(crate) wanted: HashSet<PathBuf>,
    /// Files folded, by (root, path).
    pub(crate) folded: HashSet<(PathBuf, String)>,
    /// Long files shown whole, past `diff::FILE_LINES`, by (root, path).
    pub(crate) whole: HashSet<(PathBuf, String)>,
    /// Rows it can be scrolled past its end: a file folded near it keeps
    /// its header where it was. Scrolling back takes them away.
    pub(crate) slack: usize,
    /// Its rows, worked out as what they show changes, not with every
    /// frame; and the roots of the checkouts they index, in
    /// `Ctx::sections`' order as it was.
    pub(crate) rows: Vec<DiffRow>,
    roots: Vec<PathBuf>,
    /// The row shown (by index into those in view) and the char of its
    /// text under the pointer as it was pressed: the caret goes there.
    pub(crate) pointer_char: Option<(usize, usize)>,
    /// The review comments, to copy for an agent; saved by the host when
    /// `review_dirty`.
    pub(crate) review: Review,
    pub(crate) review_dirty: bool,
    /// What was kept of the review couldn't be read: before a save, it is
    /// read again and the comments written since added (`review_caught_up`).
    pub(crate) review_unread: bool,
    /// The line cursor, once moved or clicked.
    pub(crate) cursor: Option<Cursor>,
    /// The comment being written.
    pub(crate) editing: Option<Editing>,
    /// Comments Esc put away unsaved: writing one on the same lines again
    /// goes on with it. Esc never saves, nor throws a draft away.
    drafts: Vec<Editing>,
    /// Each comment's rows (by index into `review.comments`) and the
    /// editor's, as byte ranges into their text, wrapped at `cols`.
    comment_wraps: Vec<Vec<Range<usize>>>,
    editor_wrap: Vec<Range<usize>>,
    /// Every comment placed in the diff, in the order the diff has them
    /// (what `]` and `[` go through), each with its first row; one in a
    /// folded file, or past the lines a long file shows, with the row it
    /// would come at.
    comment_order: Vec<(usize, usize)>,
    cols: usize,
    /// The comments whose lines are gone, as the rows were last worked
    /// out; and the lines comments are on, by `DiffRow::Line`'s indices.
    outdated: HashSet<usize>,
    noted: HashSet<(usize, usize, usize, usize)>,
    /// It shows a file as a page, not as a change: no header rows, every
    /// line, none tinted, long lines going on over more rows (`line_parts`).
    pub(crate) plain: bool,
    /// The lines going on over more rows, by `DiffRow::Line`'s indices: the
    /// chars of each row, in order.
    line_parts: HashMap<(usize, usize, usize, usize), Vec<Range<usize>>>,
    /// The search, while open.
    pub(crate) search: Option<DiffSearch>,
    /// Visual mode, while on.
    pub(crate) visual: Option<vim::Visual>,
    /// What is typed of a vim command so far.
    pending: vim::Pending,
    /// The comment (by index into `review.comments`) a first Del armed:
    /// the next deletes it.
    delete_armed: Option<usize>,
    /// Where the caret goes once the diff is read again after a cut, and
    /// the keys typed meanwhile, held till then.
    caret_after: Option<vim::CaretAfter>,
    queued: Vec<vim::Key>,
    /// What the host takes after a call.
    signals: Signals,
}

/// The diff's line cursor: the row it is on, and the row its range reaches
/// back to (itself for none). On a line, its caret is on char `col` of it
/// (the last, on a shorter one), kept as it goes up and down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) row: usize,
    pub(crate) from: usize,
    col: usize,
    /// Who they are, to find them again as the rows change.
    keys: (Option<RowKey>, Option<RowKey>),
}

/// A comment being written: on these lines of the file at `path` of the
/// repository at `root`; in place of comment `at` (by index into
/// `review.comments`) when it is one written before.
#[derive(Clone, Debug)]
pub(crate) struct Editing {
    pub(crate) at: Option<usize>,
    root: PathBuf,
    path: String,
    lines: Vec<Quoted>,
    pub(crate) field: TextField,
    /// The reason AI review finding `at` (its id here) is dismissed for,
    /// written in place of a comment.
    dismiss: Option<String>,
    /// The user's comment on this AI review finding: under the finding `at`
    /// when it is new, in place of the comment `at` when it is written.
    note_on: Option<String>,
}

impl Editing {
    /// Whether `other` writes the same comment: on the same lines, of the
    /// same kind. Drafts go by it.
    fn same_place(&self, other: &Editing) -> bool {
        (self.at, &self.root, &self.path, &self.lines, &self.note_on)
            == (
                other.at,
                &other.root,
                &other.path,
                &other.lines,
                &other.note_on,
            )
            && self.dismiss == other.dismiss
    }
}

/// A comment card's rows for a file's page (`DiffView::page_cards`): the
/// line it comes after, the row it starts on, its rows drawn.
pub(crate) type PageCardRows = (Option<usize>, usize, Vec<(DetailRow, RowMark)>);
/// A card `DiffView::hidden_cards` gives: the line it comes after, its
/// comment (none for one being written new), its rows, and whether it
/// heads the comments on lines gone.
pub(crate) type HiddenCard = (
    Option<usize>,
    Option<usize>,
    Vec<(DetailRow, RowMark)>,
    bool,
);

/// A diff row by who it is, to find it again as the rows change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowKey {
    Repo(PathBuf),
    File(PathBuf, String),
    Line(PathBuf, String, Quoted),
    /// A comment's first row, by index into `review.comments`.
    Comment(usize),
    /// Any other row, by index.
    At(usize),
}

/// A row of the diff, by index: repository `k` of `DiffView::roots`,
/// file `f` of its diff, hunk `h` of the file, line `l` of the hunk,
/// note `n` of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffRow {
    Repo(usize),
    /// Its diff isn't read yet.
    Reading(usize),
    File(usize, usize),
    Hunk(usize, usize, usize),
    Line(usize, usize, usize, usize),
    /// Part `part` (from 1, the `Line` before it being the first) of a
    /// line too long for one row, on a page (`DiffView::plain`).
    Wrap(usize, usize, usize, usize, usize),
    Note(usize, usize, usize),
    /// After the first `diff::FILE_LINES` lines of a long file: how many
    /// more there are, Enter or a click showing them.
    More(usize, usize),
    /// Comment `c`'s heading (by index into `review.comments`): who wrote
    /// it, over its rows.
    /// The heading of the comments on no line or file, above the diff.
    General,
    CommentHead {
        at: Option<(usize, usize)>,
        c: usize,
    },
    /// Row `i` of comment `c` (by index into `review.comments`), in file
    /// `at` (as `file`), or with the comments whose lines are gone.
    Comment {
        at: Option<(usize, usize)>,
        c: usize,
        i: usize,
    },
    /// Row `i` of the comment being written, and the line under it saying
    /// what the keys do.
    Editor {
        at: Option<(usize, usize)>,
        i: usize,
    },
    EditorHint {
        at: Option<(usize, usize)>,
    },
    /// The heading over the comments whose lines are gone; and over each
    /// of them, by index into `review.comments`, where it was.
    Outdated(Option<usize>),
    /// Room before a repository's header.
    Gap,
}

impl DiffRow {
    /// The file it is, or is in.
    fn file(self) -> Option<(usize, usize)> {
        match self {
            DiffRow::File(k, f)
            | DiffRow::Hunk(k, f, _)
            | DiffRow::Line(k, f, _, _)
            | DiffRow::Wrap(k, f, _, _, _)
            | DiffRow::Note(k, f, _)
            | DiffRow::More(k, f) => Some((k, f)),
            DiffRow::CommentHead { at, .. }
            | DiffRow::Comment { at, .. }
            | DiffRow::Editor { at, .. }
            | DiffRow::EditorHint { at } => at,
            DiffRow::Repo(_)
            | DiffRow::Reading(_)
            | DiffRow::Outdated(_)
            | DiffRow::General
            | DiffRow::Gap => None,
        }
    }

    /// A repository's header or a file's.
    fn is_header(self) -> bool {
        matches!(self, DiffRow::Repo(_) | DiffRow::File(..))
    }
}

/// Where the diff is scrolled to, by who it is: a repository's header or
/// a file's, and how many rows past it. Kept as the rows change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Anchor {
    root: PathBuf,
    path: Option<String>,
    offset: usize,
}
/// Which of the rows `wrap` broke a text into the caret at byte `caret`
/// is on: where a row ends and the next starts, the next.
fn caret_row(wrap: &[Range<usize>], caret: usize) -> usize {
    wrap.iter().rposition(|r| r.start <= caret).unwrap_or(0)
}

/// `n` comments, in words.
fn comments(n: usize) -> String {
    match n {
        1 => "1 comment".into(),
        n => format!("{n} comments"),
    }
}

/// `n` checkouts, in words.
fn repos(n: usize) -> String {
    if n == 1 {
        "1 repository".into()
    } else {
        format!("{n} repositories")
    }
}

/// A detail line in `tone`.
pub fn detail_line(text: &str, tone: DiffTone) -> DetailLine {
    DetailLine {
        text: text.into(),
        tone,
    }
}

/// Where a list with `page` rows in view standing at `pos` (in rows)
/// stands to show its rows `top` to `bottom` whole, moved the least.
pub fn showing(pos: f64, (top, bottom): (usize, usize), page: usize) -> f64 {
    let page = page.max(1);
    if (top as f64) < pos {
        top as f64
    } else if (bottom + 1) as f64 > pos + page as f64 {
        (bottom + 1).saturating_sub(page) as f64
    } else {
        pos
    }
}

/// A list of `len` rows `unit` logical pixels high with `page` of them in
/// view, a notch of the wheel scrolling one.
pub fn bounds(len: usize, page: usize, unit: i32) -> Bounds {
    let page = page.max(1);
    Bounds {
        max: len.saturating_sub(page) as f64,
        notch: 1.0,
        unit: unit as f64,
        next: unit as f64,
        prev: unit as f64,
        view: (page as i32 * unit) as f64,
    }
}

/// Stand `scroll` at `pos` unless it stands there already.
pub fn move_to(scroll: &mut Scroll, pos: f64) {
    if scroll.pos() != pos {
        scroll.jump(pos);
    }
}

/// The key a diff button is pressed with, as its chip says: the panel's
/// one table of keys has it (`repos::key_name`).
fn key_name(button: ReposButton) -> &'static str {
    crate::git::repos::key_name(button)
}

/// A key of the diff's tables. Their rows don't ask where it stands: the
/// handler passes the key on when it can't be done there (a finding's
/// keys off one), as `repos::key_name` reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffKey {
    /// What the button does.
    Button(ReposButton),
    /// Check the file at the cursor, or uncheck it.
    Check,
    /// Open the code at the cursor in Zed.
    Open,
    /// Delete the comment at the cursor, or dismiss the finding.
    Delete,
    /// Fix the finding at the cursor, or take that back.
    Fix,
    /// Show the commit the comment's fix was made in.
    FixCommit,
    /// The file after (1) or before (-1).
    File(i64),
    /// A new line in the comment being written.
    NewLine,
    /// Put the comment being written away as a draft.
    Keep,
    /// Throw the comment being written away.
    Discard,
}

/// The diff's keys while it has the keyboard, after the cursor's moves
/// (`detail_press`). Rows saying the same are one line on F1.
const DIFF_KEYS: &[Binding<(), DiffKey>] = &[
    key!(
        "Alt+Up",
        DiffKey::File(-1),
        "in the diff, the file before or after"
    ),
    key!(
        "Alt+Down",
        DiffKey::File(1),
        "in the diff, the file before or after"
    ),
    key!(
        "c",
        DiffKey::Button(ReposButton::Comment),
        "in the diff, comment on the lines (on a file's header, the file) or edit the comment; delete it"
    ),
    key!(
        "Del",
        DiffKey::Delete,
        "in the diff, comment on the lines (on a file's header, the file) or edit the comment; delete it"
    ),
    key!(
        "Enter",
        DiffKey::Open,
        "in the diff, open the code in Zed at the caret; on a file's name, the file"
    ),
];

/// The diff's keys whose words F1 takes from its host, as they mean more
/// there (`detail_press`): checking a file in the repositories panel marks
/// it viewed in a code review; a finding is a feature's
/// (`FeatureOf::keys`), a page a file under review's.
/// The diff's key pressing `button` (`HOST_KEYS`), as a web page shows it.
pub(crate) fn button_chord(button: ReposButton) -> &'static str {
    (HOST_KEYS.iter())
        .find(|b| (b.does)(&()) == Some(DiffKey::Button(button)))
        .map_or("", |b| b.chord)
}

const HOST_KEYS: &[Binding<(), DiffKey>] = &[
    key!(
        "Space",
        DiffKey::Check,
        "in the diff, check the file, or not"
    ),
    key!(
        "f",
        DiffKey::Fix,
        "in the diff, fix the finding, or take that back"
    ),
    key!(
        "Shift+O",
        DiffKey::FixCommit,
        "in the diff, on a comment whose fix is made, show its commit"
    ),
    key!(
        "Shift+E",
        DiffKey::Button(ReposButton::EditFix),
        "in the diff, on a finding, edit its fix"
    ),
    key!(
        "Shift+C",
        DiffKey::Button(ReposButton::CommentFile),
        "in the diff, on a page, comment on the whole file"
    ),
];

/// The keys of the comment being written (`editor_key`).
const EDITOR_KEYS: &[Binding<(), DiffKey>] = &[
    key!(
        "Enter",
        DiffKey::Button(ReposButton::SaveComment),
        "in a comment, save it"
    ),
    key!(
        "Ctrl+Enter",
        DiffKey::Button(ReposButton::SaveComment),
        "in a comment, save it"
    ),
    key!("Shift+Enter", DiffKey::NewLine, "in a comment, a new line"),
    key!(
        "Esc",
        DiffKey::Keep,
        "in a comment, keep it as a draft, unsaved"
    ),
    key!(
        "Ctrl+Shift+Del",
        DiffKey::Discard,
        "in a comment, discard it"
    ),
];

/// Where the diff's search opens from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Find {
    /// From anywhere in the host.
    Anywhere,
    /// With the diff's keys.
    Here,
}

/// The keys opening the diff's search (`any_key`); `/` is taken as typed.
pub(crate) const FIND_KEYS: &[Binding<(), Find>] = &[
    key!(
        "Ctrl+F",
        Find::Here,
        "in the diff, find its lines, paths, hunks; capitals match case (Ctrl+Shift+F from anywhere)"
    ),
    key!(
        "Ctrl+Shift+F",
        Find::Anywhere,
        "in the diff, find from anywhere"
    ),
];

/// The diff's keys no row's chord names, as F1 lists them: what is typed
/// (`/`, vim's symbols, K8), what takes more than one key (`gg`, `dw`),
/// and the moves (the pages, the keypad's).
const TYPED_F1: &[(&str, &str, Needs)] = &[
    (
        "c / Del Del",
        "in the diff, comment on the lines (on a file's header, the file) or edit the comment; delete it",
        Needs::Comment,
    ),
    (
        "g Space / Ctrl+click",
        "in the diff, open the code in Zed at the caret; on a file's name, the file",
        Needs::Nothing,
    ),
    (
        "/",
        "in the diff, find its lines, paths, hunks; capitals match case (Ctrl+Shift+F from anywhere)",
        Needs::Nothing,
    ),
];

/// The search's and vim's, after the find keys.
const VIM_F1: &[(&str, &str, Needs)] = &[
    (
        "Enter / Shift+Enter",
        "in the search, the next place, the one before",
        Needs::Nothing,
    ),
    (
        "n / N, F3 / Shift+F3",
        "the next place found, the one before",
        Needs::Nothing,
    ),
    (
        "h j k l w b e 0 ^ $",
        "in the diff, move the caret, as in vim",
        Needs::Nothing,
    ),
    (
        "gg G { } Ctrl+U Ctrl+D",
        "in the diff, the top, the end, the hunk before or after, half a page",
        Needs::Nothing,
    ),
    (
        "* / #",
        "find the word at the caret, back for #",
        Needs::Nothing,
    ),
    (
        "x X D dd dw de d$ 3dd",
        "in the diff, delete from the file, as in vim",
        Needs::Edit,
    ),
    (
        "v / V, then d",
        "select by chars, by lines; delete it from the file",
        Needs::Edit,
    ),
    // One row where pastes work, the yanks alone where they don't.
    (
        "yy yw y$ Y, p / P",
        "in the diff, yank (and copy); paste after, before",
        Needs::Edit,
    ),
    ("yy yw y$ Y", "in the diff, yank (and copy)", Needs::NoEdit),
    (
        "u / U",
        "undo the last edit to this file, do it again",
        Needs::Edit,
    ),
];

/// The rest, after vim's own keys.
const MORE_F1: &[(&str, &str, Needs)] = &[
    ("PgUp / PgDn", "a page of lines", Needs::Nothing),
    (
        "Right click",
        "the actions, on a line or anywhere",
        Needs::Nothing,
    ),
];

/// The diff's keys as the keys sheet (F1) lists them, before its host's:
/// those `permits` allows.
pub(crate) fn help_rows(permits: &Permits) -> Vec<(&'static str, &'static str)> {
    let rows = |table: &[Binding<(), DiffKey>]| -> Vec<(&'static str, &'static str, Needs)> {
        (table.iter())
            .filter(|b| !b.f1.is_empty())
            .map(|b| {
                (
                    b.chord,
                    b.f1,
                    (b.does)(&()).map_or(Needs::Nothing, DiffKey::needs),
                )
            })
            .collect()
    };
    let find = key_table::f1_rows(FIND_KEYS).into_iter();
    (rows(DIFF_KEYS).into_iter())
        .chain(TYPED_F1.iter().copied())
        .chain(find.map(|(chord, f1)| (chord, f1, Needs::Nothing)))
        .chain(rows(EDITOR_KEYS))
        .chain(VIM_F1.iter().copied())
        .chain(rows(vim::VIM_KEYS))
        .chain(MORE_F1.iter().copied())
        .filter(|(.., needs)| permits.allows(*needs))
        .map(|(chord, f1, _)| (chord, f1))
        .collect()
}

/// The key pressing `button` in the diff, if one of its rows does.
pub(crate) fn key_of(button: ReposButton) -> Option<&'static str> {
    let of = |table| crate::git::repos::chord_of(table, DiffKey::Button(button));
    of(DIFF_KEYS)
        .or_else(|| of(HOST_KEYS))
        .or_else(|| of(vim::VIM_KEYS))
        .or_else(|| of(EDITOR_KEYS))
}

/// The chord of the diff's row doing `key`.
fn chord(key: DiffKey) -> &'static str {
    (crate::git::repos::chord_of(DIFF_KEYS, key))
        .or_else(|| crate::git::repos::chord_of(HOST_KEYS, key))
        .unwrap_or_default()
}

/// What the checkout at `root` is called: its section's label, else its
/// folder's name.
fn label_of(root: &Path, ctx: &Ctx) -> String {
    ctx.sections.iter().find(|i| i.root == root).map_or_else(
        || {
            root.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into()
        },
        |i| i.label.to_owned(),
    )
}

/// How many chars past the caret show before a long line's row ends.
const CARET_ROOM: usize = 6;

/// `line` shown from char `skip` on: its text, its words' and colours'
/// ranges moved by as many, those before it gone.
fn skip_chars(line: &mut crate::git::diff::Line, skip: usize) {
    let byte = line
        .text
        .char_indices()
        .nth(skip)
        .map_or(line.text.len(), |(b, _)| b);
    line.text.drain(..byte);
    let shift = |r: &Range<usize>| r.start.saturating_sub(skip)..r.end.saturating_sub(skip);
    line.words = line
        .words
        .iter()
        .map(shift)
        .filter(|r| !r.is_empty())
        .collect();
    line.syntax = (line.syntax.iter())
        .map(|(r, kind)| (shift(r), *kind))
        .filter(|(r, _)| !r.is_empty())
        .collect();
}

/// `line`'s chars `part` as a row of their own: `first` keeps its numbers.
fn clip_line(
    line: &crate::git::diff::Line,
    part: &Range<usize>,
    first: bool,
) -> crate::git::diff::Line {
    let mut line = line.clone();
    skip_chars(&mut line, part.start);
    let len = part.len();
    let end = (line.text.char_indices())
        .nth(len)
        .map_or(line.text.len(), |(b, _)| b);
    line.text.truncate(end);
    let clip = |r: &Range<usize>| r.start.min(len)..r.end.min(len);
    line.words = (line.words.iter())
        .map(clip)
        .filter(|r| !r.is_empty())
        .collect();
    line.syntax = (line.syntax.iter())
        .map(|(r, kind)| (clip(r), *kind))
        .filter(|(r, _)| !r.is_empty())
        .collect();
    if !first {
        (line.number, line.old) = (0, 0);
    }
    line
}

/// `text` broken at word ends into rows of `width` chars, as `review::wrap`
/// does: each row's chars.
fn char_parts(text: &str, width: usize) -> Vec<Range<usize>> {
    let mut chars = 0;
    (review::wrap(text, width).into_iter())
        .map(|bytes| {
            let start = chars;
            chars += text[bytes].chars().count();
            start..chars
        })
        .collect()
}

/// The chars of `range` on a row showing chars `part`, by char index into
/// that row: none when it has none of them.
fn in_part(range: &Range<usize>, part: &Range<usize>) -> Option<Range<usize>> {
    let (start, end) = (range.start.max(part.start), range.end.min(part.end));
    (start < end).then(|| start - part.start..end - part.start)
}

/// Whether `sym` with `mods` is Ctrl+Shift+C, copying the review: the
/// panel's key for it.
fn copy_key(mods: &ModifiersState, sym: Keysym) -> bool {
    key_table::is(key_name(ReposButton::CopyReview), mods, sym)
}

/// Whether `path` is in folder `dir`.
pub fn in_dir(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl DiffView {
    /// Over the diff: `All changes · 2 repositories · 5 files · +12 −3`.
    fn title(&self, ctx: &Ctx) -> String {
        if let Some(mode) = self.mode_title(ctx.permits.edit.is_ok()) {
            return mode;
        }
        let dirty: Vec<&Section> = ctx
            .sections
            .iter()
            .filter(|i| !i.changes.is_empty())
            .collect();
        if dirty.is_empty() {
            return ctx.lead.into();
        }
        let files: usize = dirty.iter().map(|i| i.changes.len()).sum();
        let (added, removed) = dirty
            .iter()
            .filter_map(|i| self.diffs.get(i.root))
            .flat_map(|(_, files)| files)
            .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let files = if files == 1 {
            "1 file".to_string()
        } else {
            format!("{files} files")
        };
        let lead = match ctx.count_sections {
            true => format!("{} · {}", ctx.lead, repos(dirty.len())),
            false => ctx.lead.to_owned(),
        };
        let findings = (self.review.comments.iter())
            .filter_map(|c| c.flag.as_ref())
            .filter(|flag| !flag.yours);
        let (found, open) = findings.fold((0, 0), |(n, open), f| {
            (n + 1, open + usize::from(f.state == FindingState::Open))
        });
        let found = match (found, open) {
            (0, _) => String::new(),
            (1, 0) => " · 1 finding".into(),
            (n, 0) => format!(" · {n} findings"),
            (1, _) => " · 1 finding, open".into(),
            (n, open) => format!(" · {n} findings, {open} open"),
        };
        format!("{lead} · {files} · +{added} −{removed}{found}")
    }

    /// Work the diff's rows out again for `items`, scrolled back to
    /// `anchor`: per repository with changes its header, then each file's
    /// header and, unless folded, its hunks (each after a line saying what
    /// it is in, but the first when git says nothing) and notes; under a
    /// line, the review comments on it, and the comment being written.
    /// Last, the comments whose lines are gone. The cursor stays on who it
    /// was on. A page (`plain`) has no headers, the comments on the whole
    /// file first, and every line, over as many rows as it takes.
    pub(crate) fn build_rows(&mut self, items: &[Section], anchor: Option<Anchor>) {
        let cols = if self.cols == 0 { 80 } else { self.cols };
        let comments = &self.review.comments;
        let nested = cols.saturating_sub(NOTE_COLS).max(1);
        // A decided finding or suggestion (and the comment on it) shows its
        // first line only, as its card on the stage's page folds: those still
        // to decide stand out, and the code isn't drowned under them.
        let decided = |c: &Comment| {
            (c.flag.as_ref()).is_some_and(|f| f.state != FindingState::Open && !f.unanswered)
        };
        self.comment_wraps = comments
            .iter()
            .map(|c| {
                let mut wrap = review::wrap(&c.text, if is_note(c) { nested } else { cols });
                if decided(c) {
                    wrap.truncate(1);
                }
                wrap
            })
            .collect();
        self.editor_wrap = self
            .editing
            .as_ref()
            .map(|e| match e.note_on {
                Some(_) => review::wrap(&e.field, nested),
                None => review::wrap(&e.field, cols),
            })
            .unwrap_or_default();
        // Shown under their lines, or waiting for their diffs.
        let mut placed: HashSet<usize> = HashSet::new();
        let mut noted = HashSet::new();
        let mut rows = Vec::new();
        let mut order: Vec<(usize, usize)> = Vec::new();
        let mut line_parts = HashMap::new();
        // Those on the change as a whole, above it: no line or file to go by.
        let general: Vec<usize> = (comments.iter().enumerate())
            .filter(|(_, c)| !self.plain && review::is_general(c))
            .map(|(c, _)| c)
            .collect();
        if !general.is_empty() {
            rows.push(DiffRow::General);
            for &c in &general {
                placed.insert(c);
                order.push((c, rows.len()));
                self.push_comment(&mut rows, None, c);
            }
        }
        // One less than fits: the caret past a line's end has room.
        let width = crate::chrome::diff_line_room(cols, self.plain_digits(), true)
            .saturating_sub(1)
            .max(8);
        for (k, item) in items.iter().enumerate() {
            if item.changes.is_empty() {
                continue;
            }
            if !self.plain {
                if !rows.is_empty() {
                    rows.push(DiffRow::Gap);
                }
                rows.push(DiffRow::Repo(k));
            }
            let Some((_, files)) = self.diffs.get(item.root) else {
                rows.push(DiffRow::Reading(k));
                let here = comments
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.root == item.root);
                placed.extend(here.map(|(c, _)| c));
                continue;
            };
            for (f, file) in files.iter().enumerate() {
                if !self.plain {
                    rows.push(DiffRow::File(k, f));
                }
                // The comments on the whole file, under its header, folded
                // or not; and one being written on it.
                let on_file = |root: &Path, path: &str| root == item.root && path == file.path;
                for (c, comment) in comments.iter().enumerate() {
                    if comment.lines.is_empty() && on_file(&comment.root, &comment.path) {
                        placed.insert(c);
                        order.push((c, rows.len()));
                        self.push_comment(&mut rows, Some((k, f)), c);
                    }
                }
                let new_on_file = self.editing.as_ref().is_some_and(|e| {
                    e.at.is_none() && e.lines.is_empty() && on_file(&e.root, &e.path)
                });
                if new_on_file {
                    self.push_editor(&mut rows, Some((k, f)));
                }
                // The file's comments, by the line they go under.
                let mut under: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
                for (c, comment) in comments.iter().enumerate() {
                    if comment.root != item.root || comment.path != file.path {
                        continue;
                    }
                    if let Some(at) = review::locate(file, comment) {
                        under.entry(at).or_default().push(c);
                        placed.insert(c);
                        let lines = comment.lines.iter().filter_map(|q| review::find(file, q));
                        noted.extend(lines.map(|(h, l)| (k, f, h, l)));
                    }
                }
                // A new comment Esc put away marks its lines as one saved does.
                for draft in self.drafts.iter().filter(|d| d.at.is_none()) {
                    if draft.root == item.root && draft.path == file.path {
                        let lines = draft.lines.iter().filter_map(|q| review::find(file, q));
                        noted.extend(lines.map(|(h, l)| (k, f, h, l)));
                    }
                }
                let new_at = self
                    .editing
                    .as_ref()
                    .filter(|e| e.at.is_none() && e.root == item.root && e.path == file.path)
                    .and_then(|e| review::find(file, e.lines.last()?));
                let key = (item.root.to_path_buf(), file.path.clone());
                if self.folded.contains(&key) {
                    order.extend(under.values().flatten().map(|&c| (c, rows.len())));
                    continue;
                }
                let at = Some((k, f));
                // A long file's first lines, till asked for them all.
                let whole = self.plain || self.whole.contains(&key);
                let total: usize = file.hunks.iter().map(|h| h.lines.len()).sum();
                let mut shown = 0;
                'hunks: for (h, hunk) in file.hunks.iter().enumerate() {
                    if !whole && shown >= FILE_LINES {
                        break;
                    }
                    if !self.plain {
                        rows.push(DiffRow::Hunk(k, f, h));
                    }
                    for l in 0..hunk.lines.len() {
                        if !whole && shown >= FILE_LINES {
                            break 'hunks;
                        }
                        shown += 1;
                        rows.push(DiffRow::Line(k, f, h, l));
                        if self.plain {
                            let parts = char_parts(&hunk.lines[l].text, width);
                            if parts.len() > 1 {
                                let more = 1..parts.len();
                                rows.extend(more.map(|part| DiffRow::Wrap(k, f, h, l, part)));
                                line_parts.insert((k, f, h, l), parts);
                            }
                        }
                        for &c in under.get(&(h, l)).into_iter().flatten() {
                            order.push((c, rows.len()));
                            self.push_comment(&mut rows, at, c);
                        }
                        if new_at == Some((h, l)) {
                            self.push_editor(&mut rows, at);
                        }
                    }
                }
                if !whole && total > FILE_LINES {
                    let past = (under.values().flatten())
                        .filter(|c| !order.iter().any(|(x, _)| x == *c))
                        .map(|&c| (c, rows.len()))
                        .collect::<Vec<_>>();
                    order.extend(past);
                    rows.push(DiffRow::More(k, f));
                }
                rows.extend((0..file.notes.len()).map(|n| DiffRow::Note(k, f, n)));
            }
        }
        // The comments whose lines are gone, and one being written on a
        // line gone meanwhile.
        let gone: Vec<usize> = (0..comments.len())
            .filter(|c| !placed.contains(c))
            .collect();
        let lost = self.editing.as_ref().is_some_and(|e| e.at.is_none())
            && !rows.iter().any(|r| matches!(r, DiffRow::Editor { .. }))
            && self.hidden != self.editing_side();
        if gone.iter().any(|&c| !self.is_hidden(c)) || lost {
            if !rows.is_empty() {
                rows.push(DiffRow::Gap);
            }
            rows.push(DiffRow::Outdated(None));
            for &c in gone.iter().filter(|&&c| !self.is_hidden(c)) {
                order.push((c, rows.len()));
                // A comment on a finding goes under the finding's place.
                if !comments.get(c).is_some_and(is_note) {
                    rows.push(DiffRow::Outdated(Some(c)));
                }
                self.push_comment(&mut rows, None, c);
            }
            if lost {
                self.push_editor(&mut rows, None);
            }
        }
        // Findings not on a line aren't the user's to drop.
        self.outdated = (gone.into_iter())
            .filter(|&c| comments.get(c).is_some_and(|c| c.flag.is_none()))
            .collect();
        self.noted = noted;
        self.line_parts = line_parts;
        self.rows = rows;
        // A comment on a finding is part of the finding: no stop of its own.
        order.retain(|&(c, _)| !comments.get(c).is_some_and(is_note));
        self.comment_order = order;
        self.roots = items.iter().map(|i| i.root.to_path_buf()).collect();
        self.find_hits(false);
        if let Some(anchor) = anchor {
            self.scroll_to(&anchor);
        }
        if let Some(cursor) = self.cursor.take() {
            let row = cursor.keys.0.as_ref().and_then(|k| self.find_row(k));
            let from = cursor.keys.1.as_ref().and_then(|k| self.find_row(k));
            if let Some(row) = row {
                self.set_cursor(row, Some(from.unwrap_or(row)));
                if let Some(c) = &mut self.cursor {
                    c.col = cursor.col;
                }
            }
        }
        self.find_visual();
    }

    /// Comment `c`'s rows, in file `at`; the editor's in its place while
    /// it is edited.
    fn push_comment(&self, rows: &mut Vec<DiffRow>, at: Option<(usize, usize)>, c: usize) {
        if self.is_hidden(c) {
            return;
        }
        self.push_comment_rows(rows, at, c);
    }

    /// `push_comment`, hidden or not.
    fn push_comment_rows(&self, rows: &mut Vec<DiffRow>, at: Option<(usize, usize)>, c: usize) {
        let edited = self.editing.as_ref().filter(|e| e.at == Some(c));
        // Under it: a finding's dismissal, or a first comment on a finding.
        let on_finding = (self.review.comments.get(c)).is_some_and(|c| !is_note(c));
        let under =
            edited.is_some_and(|e| e.dismiss.is_some() || (e.note_on.is_some() && on_finding));
        if edited.is_some() && !under {
            return self.push_editor(rows, at);
        }
        let n = self.comment_wraps.get(c).map_or(1, Vec::len);
        rows.push(DiffRow::CommentHead { at, c });
        rows.extend((0..n).map(|i| DiffRow::Comment { at, c, i }));
        if under {
            self.push_editor(rows, at);
        }
    }

    /// The editor's rows, in file `at`, and the line saying its keys.
    fn push_editor(&self, rows: &mut Vec<DiffRow>, at: Option<(usize, usize)>) {
        if self.hidden.is_some() && self.hidden == self.editing_side() {
            return;
        }
        self.push_editor_rows(rows, at);
    }

    /// `push_editor`, hidden or not.
    fn push_editor_rows(&self, rows: &mut Vec<DiffRow>, at: Option<(usize, usize)>) {
        rows.extend((0..self.editor_wrap.len().max(1)).map(|i| DiffRow::Editor { at, i }));
        rows.push(DiffRow::EditorHint { at });
    }

    /// The rows worked out again when the comments' rows hold another
    /// number of characters now. A page's lines wrap too: its top line
    /// stays at the top.
    pub(crate) fn rewrap(&mut self, ctx: &Ctx) {
        if ctx.cols == self.cols {
            return;
        }
        self.cols = ctx.cols;
        if self.plain {
            let top = self.top_line();
            self.build_rows(ctx.sections, None);
            if let Some(line) = top {
                self.stand_at_line(line, ctx);
            }
            return;
        }
        if !self.review.is_empty() || self.editing.is_some() {
            self.build_rows(ctx.sections, self.diff_anchor());
        }
    }

    /// Diff row `r` by who it is.
    fn row_key(&self, r: usize) -> Option<RowKey> {
        Some(match *self.rows.get(r)? {
            DiffRow::Repo(k) => RowKey::Repo(self.roots.get(k)?.clone()),
            DiffRow::File(..) => {
                let (root, path) = self.diff_path(r)?;
                RowKey::File(root, path)
            }
            DiffRow::Line(k, f, h, l) | DiffRow::Wrap(k, f, h, l, _) => {
                let (root, file) = self.diff_file(k, f)?;
                let line = file.hunks.get(h)?.lines.get(l)?;
                RowKey::Line(root.to_path_buf(), file.path.clone(), Quoted::of(line))
            }
            DiffRow::CommentHead { c, .. }
            | DiffRow::Comment { c, .. }
            | DiffRow::Outdated(Some(c)) => RowKey::Comment(c),
            // The editor in a comment's place stands for it.
            DiffRow::Editor { .. } | DiffRow::EditorHint { .. } => {
                match self.editing.as_ref().and_then(|e| e.at) {
                    Some(c) => RowKey::Comment(c),
                    None => RowKey::At(r),
                }
            }
            _ => RowKey::At(r),
        })
    }

    /// The row `key` is, or the nearest that is still there: a line's
    /// file, a file's repository.
    fn find_row(&self, key: &RowKey) -> Option<usize> {
        let last = self.rows.len().checked_sub(1)?;
        match key {
            RowKey::Repo(root) => self.header_row(root, None),
            RowKey::File(root, path) => self
                .header_row(root, Some(path))
                .or_else(|| self.header_row(root, None)),
            RowKey::Line(root, path, quoted) => {
                let head = self.header_row(root, Some(path));
                let line = head.and_then(|h| {
                    let (k, f) = self.rows[h].file()?;
                    let (hunk, l) = review::find(self.diff_file(k, f)?.1, quoted)?;
                    let n = self.rows[h..]
                        .iter()
                        .position(|r| *r == DiffRow::Line(k, f, hunk, l))?;
                    Some(h + n)
                });
                line.or(head).or_else(|| self.header_row(root, None))
            }
            RowKey::Comment(c) => (self.rows.iter())
                .position(|r| {
                    matches!(*r, DiffRow::CommentHead { c: x, .. } | DiffRow::Outdated(Some(x)) if x == *c)
                })
                // Being edited, it is the editor in its place: the cursor
                // stays on it, and is on it again once the editor closes.
                .or_else(|| {
                    (self.editing.as_ref()?.at == Some(*c))
                        .then(|| self.rows.iter().position(|r| matches!(r, DiffRow::Editor { .. })))?
                }),
            RowKey::At(r) => Some((*r).min(last)),
        }
    }

    /// Put the diff's cursor on row `row`, its range reaching back to
    /// `from` (none without).
    pub(crate) fn set_cursor(&mut self, row: usize, from: Option<usize>) {
        let row = self.owner(row);
        let from = from.map_or(row, |from| self.owner(from));
        let keys = (self.row_key(row), self.row_key(from));
        let col = self.cursor.as_ref().map_or(0, |c| c.col);
        self.cursor = Some(Cursor {
            row,
            from,
            col,
            keys,
        });
    }

    /// The row of the line whose later part diff row `r` is, else `r`.
    pub(crate) fn owner(&self, r: usize) -> usize {
        match self.rows.get(r) {
            Some(&DiffRow::Wrap(.., part)) => r - part,
            _ => r,
        }
    }

    /// The chars of each row of the line diff row `r` is part of, when it
    /// takes more than one.
    fn parts(&self, r: usize) -> Option<&Vec<Range<usize>>> {
        let (DiffRow::Line(k, f, h, l) | DiffRow::Wrap(k, f, h, l, _)) = *self.rows.get(r)? else {
            return None;
        };
        self.line_parts.get(&(k, f, h, l))
    }

    /// The chars of its line diff row `r` shows, when not all of them.
    fn part_of(&self, r: usize) -> Option<Range<usize>> {
        let parts = self.parts(r)?;
        match self.rows[r] {
            DiffRow::Wrap(.., part) => parts.get(part).cloned(),
            _ => parts.first().cloned(),
        }
    }

    /// How many rows the line diff row `r` is part of takes; 1 for any
    /// other row.
    fn part_count(&self, r: usize) -> usize {
        self.parts(r).map_or(1, Vec::len)
    }

    /// The row showing char `col` of the line diff row `r` is part of.
    pub(crate) fn part_row(&self, r: usize, col: usize) -> usize {
        let row = self.owner(r);
        let part = (self.parts(r)).and_then(|parts| parts.iter().rposition(|p| p.start <= col));
        row + part.unwrap_or(0)
    }

    /// The char of its line that char `col` of what diff row `r` shows is:
    /// past the row's end, its last.
    fn line_col(&self, r: usize, col: usize) -> usize {
        match self.part_of(r) {
            Some(part) => part.start + col.min(part.len().saturating_sub(1)),
            None => col,
        }
    }

    /// The digits of a page's line numbers: as its last line's, wherever
    /// it is scrolled, as its lines wrap by them.
    fn plain_digits(&self) -> usize {
        let last = (self.diffs.values())
            .flat_map(|(_, files)| files)
            .flat_map(|file| &file.hunks)
            .filter_map(|hunk| hunk.lines.last())
            .map(|line| line.number)
            .max()
            .unwrap_or(0);
        last.to_string().len().max(2)
    }

    /// The text of diff row `r`, while it is a line.
    pub(crate) fn line_text(&self, r: usize) -> Option<&str> {
        Some(&self.line_at(r)?.text)
    }

    /// The line at diff row `r`, while it is one.
    pub(super) fn line_at(&self, r: usize) -> Option<&crate::git::diff::Line> {
        let DiffRow::Line(k, f, h, l) = *self.rows.get(r)? else {
            return None;
        };
        let (_, file) = self.diff_file(k, f)?;
        file.hunks.get(h)?.lines.get(l)
    }

    /// The root and path of the file the cursor is in, if any: what `u`
    /// undoes the edits of.
    pub(crate) fn cursor_file(&self) -> Option<(PathBuf, String)> {
        self.diff_path(self.cursor.as_ref()?.row)
    }

    /// The diff row the caret is on and the char of its line: on the
    /// cursor, while that is on a line.
    pub(crate) fn caret(&self) -> Option<(usize, usize)> {
        let cursor = self.cursor.as_ref()?;
        let len = self.line_text(cursor.row)?.chars().count();
        Some((cursor.row, cursor.col.min(len.saturating_sub(1))))
    }

    /// The number of the line the cursor is on (`diff::Line::number`),
    /// while it is on a line that isn't removed.
    pub(crate) fn cursor_line(&self) -> Option<usize> {
        let DiffRow::Line(k, f, h, l) = *self.rows.get(self.cursor.as_ref()?.row)? else {
            return None;
        };
        let (_, file) = self.diff_file(k, f)?;
        let line = file.hunks.get(h)?.lines.get(l)?;
        (line.kind != LineKind::Removed).then_some(line.number)
    }

    /// The diff row of line `number` (`diff::Line::number`) that isn't
    /// removed: the first, of the first file that has one.
    pub(crate) fn row_of_line(&self, number: usize) -> Option<usize> {
        (self.rows.iter()).position(|&row| self.kept_line(row) == Some(number))
    }

    /// The diff row of the first line from `number` on that isn't
    /// removed, and that line's number.
    fn row_from_line(&self, number: usize) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for (r, &row) in self.rows.iter().enumerate() {
            let Some(n) = self.kept_line(row) else {
                continue;
            };
            if n == number {
                return Some((r, n));
            }
            if n > number && best.is_none_or(|(_, b)| n < b) {
                best = Some((r, n));
            }
        }
        best
    }

    /// The number of the line at `row` if it is one that isn't removed.
    fn kept_line(&self, row: DiffRow) -> Option<usize> {
        let DiffRow::Line(k, f, h, l) = row else {
            return None;
        };
        let (_, file) = self.diff_file(k, f)?;
        let line = file.hunks.get(h)?.lines.get(l)?;
        (line.kind != LineKind::Removed).then_some(line.number)
    }

    /// The first row that is a line that isn't removed, and its number.
    fn first_kept(&self) -> Option<(usize, usize)> {
        (self.rows.iter().enumerate()).find_map(|(r, &row)| Some((r, self.kept_line(row)?)))
    }

    /// The line of the file at the top of the diff as it stands, to the
    /// fraction: the number of the first line shown that isn't removed,
    /// less the rows above it, plus the part of the first row scrolled
    /// past. The rows above the first line stand for the line before it,
    /// from its start (`n - 1` with the diff at its top) to its end. None
    /// without such lines.
    pub(crate) fn top_line(&self) -> Option<f64> {
        let pos = self.scroll.pos().max(0.0);
        let (r1, n1) = self.first_kept()?;
        // (A page has no rows above its first line: at its very top, its
        // preview is at its own.)
        if pos <= 0.0 {
            return Some(n1 as f64 - 1.0);
        }
        if pos < r1 as f64 {
            return Some(n1 as f64 - 1.0 + pos / r1 as f64);
        }
        let first = self.scroll.first();
        // Inside a line on many rows, the rows divide it.
        let line = self.owner(first);
        let parts = self.part_count(line);
        if parts > 1
            && let Some(n) = self.rows.get(line).and_then(|&row| self.kept_line(row))
        {
            return Some(n as f64 + ((first - line) as f64 + self.scroll.part()) / parts as f64);
        }
        let (r, n) = (self.rows.iter().enumerate().skip(first))
            .find_map(|(r, &row)| Some((r, self.kept_line(row)?)))?;
        Some(n as f64 - (r - first) as f64 + self.scroll.part())
    }

    /// Stand with line `line` of the file at the top, to the fraction (see
    /// `top_line`).
    pub(crate) fn stand_at_line(&mut self, line: f64, ctx: &Ctx) {
        let Some((r1, n1)) = self.first_kept() else {
            return;
        };
        if line < n1 as f64 {
            let into = (line - (n1 as f64 - 1.0)).max(0.0);
            return self.stand_at(into * r1 as f64, ctx);
        }
        let whole = line.floor() as usize;
        let Some((row, number)) = self.row_from_line(whole) else {
            return;
        };
        let past = if number == whole {
            line - whole as f64
        } else {
            0.0
        };
        self.stand_at(row as f64 + past * self.part_count(row) as f64, ctx);
    }

    /// Each comment's text by the number of its last line as the file is
    /// now (none for one on the whole file, nor for one on lines gone),
    /// the user's only; of those written in pane `side` only, if one; and
    /// each new one's draft.
    pub(crate) fn comment_lines(&self, side: Option<review::MadeIn>) -> Vec<(usize, String)> {
        let mut lines: Vec<(usize, String)> = (self.review.comments.iter().enumerate())
            .filter(|(c, _)| !self.outdated.contains(c))
            .map(|(_, c)| c)
            .filter(|c| c.flag.is_none() && side.is_none_or(|s| c.made_in == s))
            .filter_map(|c| {
                Some((
                    self.line_now(&c.root, &c.path, c.lines.last()?),
                    c.text.clone(),
                ))
            })
            .collect();
        lines.extend(self.draft_lines());
        lines.sort();
        lines
    }

    /// Each new comment Esc put away, by the number of its last line as
    /// the file is now, saying it is a draft.
    pub(crate) fn draft_lines(&self) -> Vec<(usize, String)> {
        (self.drafts.iter().filter(|d| d.at.is_none()))
            .filter_map(|d| {
                let text = format!("Draft, not saved: {}", d.field.trim());
                Some((self.line_now(&d.root, &d.path, d.lines.last()?), text))
            })
            .collect()
    }

    /// The number line `q` of file `path` in `root` has now, found by what
    /// it says as the rows find it; the one it had while its diff is unread.
    fn line_now(&self, root: &Path, path: &str, q: &Quoted) -> usize {
        let file =
            (self.diffs.get(root)).and_then(|(_, files)| files.iter().find(|f| f.path == path));
        file.and_then(|file| {
            let (h, l) = review::find(file, q)?;
            Some(file.hunks.get(h)?.lines.get(l)?.number)
        })
        .unwrap_or(q.number)
    }

    /// Its comment cards for a file's page: each run of a card's rows (its
    /// heading, its text, the comment being written), drawn as the review
    /// draws them and marked as it marks them, with the number of the line
    /// they come after and the row they start on. None for those above or after every line: on the
    /// whole file, or on lines no longer in it.
    pub(crate) fn page_cards(&self, ctx: &Ctx) -> Vec<PageCardRows> {
        let mut cards: Vec<PageCardRows> = Vec::new();
        let mut line = None;
        let mut open = false;
        for (r, &row) in self.rows.iter().enumerate() {
            let on = match row {
                DiffRow::CommentHead { .. }
                | DiffRow::Comment { .. }
                | DiffRow::Editor { .. }
                | DiffRow::EditorHint { .. } => true,
                // Their group's heading: off any line.
                DiffRow::General | DiffRow::Outdated(_) => {
                    line = None;
                    true
                }
                _ => {
                    if let Some(n) = self.kept_line(row) {
                        line = Some(n);
                    }
                    false
                }
            };
            if !on {
                open = false;
                continue;
            }
            let drawn = (self.diff_row_view(r, false, ctx), self.row_mark(r));
            match (open, cards.last_mut()) {
                (true, Some((_, _, rows))) => rows.push(drawn),
                _ => cards.push((line, r, vec![drawn])),
            }
            open = true;
        }
        cards
    }

    /// The rows of its comments' headings.
    pub(crate) fn comment_heads(&self) -> Vec<usize> {
        (self.rows.iter().enumerate())
            .filter(|(_, row)| matches!(row, DiffRow::CommentHead { .. }))
            .map(|(r, _)| r)
            .collect()
    }

    /// The row the cursor is on.
    pub(crate) fn cursor_row(&self) -> Option<usize> {
        self.cursor.as_ref().map(|c| c.row)
    }

    /// The rows the cursor's range reaches, first and last.
    pub(crate) fn cursor_range(&self) -> Option<(usize, usize)> {
        let c = self.cursor.as_ref()?;
        Some((c.row.min(c.from), c.row.max(c.from)))
    }

    /// Whether comment `c` is the user's, written in the pane whose
    /// comments this one doesn't show.
    fn is_hidden(&self, c: usize) -> bool {
        (self.review.comments.get(c))
            .is_some_and(|x| x.flag.is_none() && self.hidden == Some(x.made_in))
    }

    /// The pane the comment being written is of: the comment's own when
    /// written before, else the pane it is written in now.
    fn editing_side(&self) -> Option<review::MadeIn> {
        let editing = self.editing.as_ref()?;
        let was = editing.at.and_then(|c| self.review.comments.get(c));
        Some(was.map_or(self.made_in, |c| c.made_in))
    }

    /// Show the user's comments written in pane `hidden` or not: the rows
    /// worked out again when that changes.
    pub(crate) fn set_hidden(&mut self, hidden: Option<review::MadeIn>, ctx: &Ctx) {
        if self.hidden != hidden {
            self.hidden = hidden;
            self.build_rows(ctx.sections, self.diff_anchor());
        }
    }

    /// The cards of the user's comments written in pane `side`, which the
    /// rows don't show, for the page that does: as `page_cards`, but by
    /// comment, with none for the comment being written new. Those on
    /// lines gone come last, off any line, the first under their group's
    /// heading: the last field says which.
    pub(crate) fn hidden_cards(&self, side: review::MadeIn, ctx: &Ctx) -> Vec<HiddenCard> {
        let draw = |rows: Vec<DiffRow>| -> Vec<(DetailRow, RowMark)> {
            (rows.into_iter())
                .map(|row| {
                    (
                        self.row_view(row, usize::MAX, false, ctx),
                        RowMark::default(),
                    )
                })
                .collect()
        };
        let mine = (self.review.comments.iter().enumerate())
            .filter(|(_, c)| c.flag.is_none() && c.made_in == side);
        let (gone, placed): (Vec<_>, Vec<_>) = mine.partition(|(c, _)| self.outdated.contains(c));
        // The one being written again is written where its card is: the
        // review, which hides it, draws no editor for it.
        let push = |rows: &mut Vec<DiffRow>, c: usize| match self
            .editing
            .as_ref()
            .is_some_and(|e| e.at == Some(c))
        {
            true => self.push_editor_rows(rows, None),
            false => self.push_comment_rows(rows, None, c),
        };
        let mut cards: Vec<HiddenCard> = (placed.into_iter())
            .map(|(c, comment)| {
                let mut rows = Vec::new();
                push(&mut rows, c);
                let line =
                    (comment.lines.last()).map(|q| self.line_now(&comment.root, &comment.path, q));
                (line, Some(c), draw(rows), false)
            })
            .collect();
        for (k, (c, comment)) in gone.into_iter().enumerate() {
            let mut rows = Vec::new();
            if k == 0 {
                rows.push(DiffRow::Outdated(None));
            }
            if !is_note(comment) {
                rows.push(DiffRow::Outdated(Some(c)));
            }
            push(&mut rows, c);
            cards.push((None, Some(c), draw(rows), k == 0));
        }
        let new = self.editing.as_ref().filter(|e| e.at.is_none());
        if let Some(editing) = new.filter(|_| self.editing_side() == Some(side)) {
            let mut rows = Vec::new();
            self.push_editor_rows(&mut rows, None);
            let line =
                (editing.lines.last()).map(|q| self.line_now(&editing.root, &editing.path, q));
            cards.push((line, None, draw(rows), false));
        }
        cards
    }

    /// Whether lines are being selected (vim's `V`).
    pub(crate) fn selecting_lines(&self) -> bool {
        matches!(self.visual, Some(vim::Visual::Lines))
    }

    /// Put the caret on char `col` of diff row `row`, the diff scrolled
    /// to show it and its file selected in the tree.
    pub(crate) fn caret_to(&mut self, row: usize, col: usize, ctx: &Ctx) {
        // Selecting by lines, the range reaches on.
        let from = match self.visual {
            Some(vim::Visual::Lines) => self.cursor.as_ref().map(|c| c.from),
            _ => None,
        };
        self.set_cursor(row, from);
        if let Some(cursor) = &mut self.cursor {
            cursor.col = col;
        }
        self.follow(self.part_row(row, col), ctx.page.max(1));
        self.select_diff_row(row, ctx);
    }

    /// A key that moves the caret along its line, as vim's do: `h` and
    /// `l` by a char, `w`, `b` and `e` by words (on to the lines after or
    /// before), `0`, `^` and `$` to the line's start, first char and end.
    /// The first puts the cursor on the first row in view. Left and Right
    /// go as `h` and `l` while the cursor is on a line, else they fold.
    /// Whether `sym` was one.
    fn caret_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym, ctx: &Ctx) -> bool {
        if mods.ctrl || mods.alt || mods.logo {
            return false;
        }
        let sym = match sym {
            Keysym::Left | Keysym::KP_Left if !mods.shift && self.caret().is_some() => Keysym::h,
            Keysym::Right | Keysym::KP_Right if !mods.shift && self.caret().is_some() => Keysym::l,
            sym => sym,
        };
        let letter = !mods.shift
            && matches!(
                sym,
                Keysym::h | Keysym::l | Keysym::w | Keysym::b | Keysym::e
            );
        let symbol = matches!(typed, Keysym::_0 | Keysym::asciicircum | Keysym::dollar);
        if !(letter || symbol) {
            return false;
        }
        if self.cursor.is_none() {
            self.move_cursor(1, false, ctx);
            return true;
        }
        let Some((row, col)) = self.caret() else {
            return true;
        };
        let (row, col) = self.caret_target((row, col), sym, typed);
        self.caret_to(row, col, ctx);
        true
    }

    /// Where the caret goes from char `col` of diff row `row` with a
    /// key `caret_key` takes.
    fn caret_target(
        &self,
        (row, col): (usize, usize),
        sym: Keysym,
        typed: Keysym,
    ) -> (usize, usize) {
        let text = self.line_text(row).unwrap_or_default().to_owned();
        let last = text.chars().count().saturating_sub(1);
        // The next line on (`by` 1) or before (-1), and its text.
        let line = |by: i64| {
            let mut r = row as i64 + by;
            while r >= 0 && (r as usize) < self.rows.len() {
                if let Some(text) = self.line_text(r as usize) {
                    return Some((r as usize, text.to_owned()));
                }
                r += by;
            }
            None
        };
        match (sym, typed) {
            (Keysym::h, _) => (row, col.saturating_sub(1)),
            (Keysym::l, _) => (row, (col + 1).min(last)),
            (_, Keysym::_0) => (row, 0),
            (_, Keysym::asciicircum) => (row, find::first_char(&text)),
            (_, Keysym::dollar) => (row, last),
            (Keysym::w, _) => match find::next_word(&text, col) {
                Some(col) => (row, col),
                None => match line(1) {
                    Some((r, text)) => (r, find::first_char(&text)),
                    None => (row, col),
                },
            },
            (Keysym::b, _) => match find::prev_word(&text, col) {
                Some(col) => (row, col),
                None => match line(-1) {
                    Some((r, text)) => (r, find::prev_word(&text, usize::MAX).unwrap_or(0)),
                    None => (row, col),
                },
            },
            _ => match find::word_end(&text, col + 1) {
                Some(col) => (row, col),
                None => match line(1).and_then(|(r, text)| Some((r, find::word_end(&text, 0)?))) {
                    Some(at) => at,
                    None => (row, col),
                },
            },
        }
    }

    /// The comment diff row `r` is of.
    #[cfg(test)]
    pub(crate) fn comment_of_row(&self, r: usize) -> Option<usize> {
        self.comment_at(r)
    }

    /// The comment diff row `r` is of.
    fn comment_at(&self, r: usize) -> Option<usize> {
        match *self.rows.get(r)? {
            DiffRow::CommentHead { c, .. }
            | DiffRow::Comment { c, .. }
            | DiffRow::Outdated(Some(c)) => Some(c),
            _ => None,
        }
    }

    /// Move the diff's cursor `by` rows (down positive), keeping its range
    /// when `extend`, the diff scrolled to show it and its file selected
    /// in the tree. The first move puts it on the first row in view.
    fn move_cursor(&mut self, by: i64, extend: bool, ctx: &Ctx) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        let page = ctx.page.max(1);
        let (row, from) = match &self.cursor {
            Some(c) => (c.row.min(n - 1), c.from.min(n - 1)),
            None => {
                let (sticky, range) = self.diff_window(page);
                let at = if range.is_empty() {
                    sticky.unwrap_or(0)
                } else {
                    range.start
                };
                let at = self.cursor_stop(at, 1);
                if by.abs() == 1 {
                    self.set_cursor(at, None);
                    self.follow(at, page);
                    self.select_diff_row(at, ctx);
                    return;
                }
                (at, at)
            }
        };
        let to = (row as i64).saturating_add(by).clamp(0, n as i64 - 1) as usize;
        let to = self.cursor_stop(to, by.signum());
        self.set_cursor(to, extend.then_some(from));
        self.follow(to, page);
        self.select_diff_row(to, ctx);
    }

    /// The row the cursor stops on going `dir` (1 down, -1 up) to row
    /// `r`: not room between repositories, the editor's rows, or a line's
    /// later parts, the cursor being on its first.
    fn cursor_stop(&self, r: usize, dir: i64) -> usize {
        let stops = |r: usize| {
            !matches!(
                self.rows[r],
                DiffRow::Gap
                    | DiffRow::Editor { .. }
                    | DiffRow::EditorHint { .. }
                    | DiffRow::Wrap(..)
            )
        };
        let n = self.rows.len();
        let ahead = |r: usize| {
            if dir < 0 {
                (0..=r).rev().find(|&r| stops(r))
            } else {
                (r..n).find(|&r| stops(r))
            }
        };
        let back = |r: usize| {
            if dir < 0 {
                (r..n).find(|&r| stops(r))
            } else {
                (0..=r).rev().find(|&r| stops(r))
            }
        };
        ahead(r).or_else(|| back(r)).unwrap_or(r)
    }

    /// Scroll the diff the least to show row `r` whole on a page of
    /// `page`: in a file, under its header pinned over the row above it; a
    /// line on many rows with all of them, when they fit.
    fn follow(&mut self, r: usize, page: usize) {
        let page = page.max(1);
        let line = self.owner(r);
        let parts = self.part_count(line);
        let (top, bottom) = match self.file_head(r) {
            _ if parts > 1 && parts <= page => (line, line + parts - 1),
            _ if parts > 1 => (r, r),
            Some(h) if h < r && page > 1 => (r - 1, r),
            _ => (r, r),
        };
        let last = self.diff_last(page) as f64;
        let to = showing(self.scroll.pos().min(last), (top, bottom), page);
        move_to(&mut self.scroll, to.min(last));
    }

    /// The root and path of the file the cursor is in, and the lines of it
    /// its range takes in.
    fn cursor_lines(&self) -> Option<(PathBuf, String, Vec<Quoted>)> {
        let cursor = self.cursor.as_ref()?;
        let (k, f) = self.rows.get(cursor.row)?.file()?;
        let (root, file) = self.diff_file(k, f)?;
        let (a, b) = (cursor.row.min(cursor.from), cursor.row.max(cursor.from));
        let lines = self.rows[a..=b.min(self.rows.len() - 1)]
            .iter()
            .filter_map(|row| match *row {
                DiffRow::Line(kk, ff, h, l) if (kk, ff) == (k, f) => {
                    file.hunks.get(h)?.lines.get(l).map(Quoted::of)
                }
                _ => None,
            })
            .collect();
        Some((root.to_path_buf(), file.path.clone(), lines))
    }

    /// Write a comment on the lines of the cursor's range (C), or on the
    /// whole file from its header (a page with no cursor: it has none),
    /// or edit the comment the cursor is on.
    fn comment_here(&mut self, ctx: &Ctx) {
        if let Some(c) = self
            .cursor
            .as_ref()
            .and_then(|cur| self.comment_at(cur.row))
        {
            return self.edit_comment(c, ctx);
        }
        if let Err(why) = ctx.permits.own_comment {
            self.signals.error = Some(Some(why.into()));
            return;
        }
        if self.plain && self.cursor.is_none() {
            return self.comment_file(ctx);
        }
        // On a file's header alone, a comment on the whole file.
        let on_header = self.cursor.as_ref().is_some_and(|cur| {
            cur.row == cur.from && matches!(self.rows.get(cur.row), Some(DiffRow::File(..)))
        });
        let Some((root, path, lines)) = self
            .cursor_lines()
            .filter(|(_, _, l)| !l.is_empty() || on_header)
        else {
            let why = match self.plain {
                true => "Move the cursor to a line to comment on it",
                false => "Move the diff's cursor to a line or a file's header to comment on it",
            };
            self.signals.error = Some(Some(why.into()));
            return;
        };
        self.signals.error = Some(None);
        self.open_editor(Editing {
            at: None,
            root,
            path,
            lines,
            field: TextField::multiline(""),
            dismiss: None,
            note_on: None,
        });
        self.build_rows(ctx.sections, self.diff_anchor());
        self.follow_editor(ctx);
    }

    /// Write a comment on the whole of the file a page shows, over its
    /// first line.
    fn comment_file(&mut self, ctx: &Ctx) {
        // Its header button reaches here past the keys' check.
        if let Err(why) = ctx.permits.comment.and(ctx.permits.own_comment) {
            self.signals.error = Some(Some(why.into()));
            return;
        }
        let file = self.roots.iter().find_map(|root| {
            let file = self.diffs.get(root)?.1.first()?;
            Some((root.clone(), file.path.clone()))
        });
        let Some((root, path)) = file else {
            return;
        };
        self.signals.error = Some(None);
        self.open_editor(Editing {
            at: None,
            root,
            path,
            lines: Vec::new(),
            field: TextField::multiline(""),
            dismiss: None,
            note_on: None,
        });
        self.build_rows(ctx.sections, self.diff_anchor());
        self.follow_editor(ctx);
    }

    /// Edit comment `c`, in its place.
    pub(crate) fn edit_comment(&mut self, c: usize, ctx: &Ctx) {
        let Some(comment) = self.review.comments.get(c) else {
            return;
        };
        if let Some(flag) = &comment.flag {
            if let Some(why) = flag.frozen {
                self.signals.error = Some(Some(why.into()));
                return;
            }
            if flag.sent {
                self.signals.error = Some(Some(SENT_COMMENT.into()));
                return;
            }
            // The user's own item is reworded where it was written.
            if flag.yours && !flag.note {
                self.signals.edit_finding = Some((flag.of, flag.id.clone()));
            } else {
                self.write_note(c, ctx);
            }
            return;
        }
        self.signals.error = Some(None);
        self.signals.focus = true;
        self.open_editor(Editing {
            at: Some(c),
            root: comment.root.clone(),
            path: comment.path.clone(),
            lines: comment.lines.clone(),
            field: TextField::multiline(&comment.text),
            dismiss: None,
            note_on: None,
        });
        self.build_rows(ctx.sections, self.diff_anchor());
        self.follow_editor(ctx);
    }

    /// Why the user's comment on item `flag` can't change now, if so: a
    /// frozen one says why first.
    fn note_refused(flag: &review::Flag, permits: &Permits) -> Option<String> {
        if let Some(why) = flag.frozen {
            return Some(why.into());
        }
        if let Err(why) = permits.notes {
            return Some(why.into());
        }
        review_items::note_editable(flag.of, &flag.id, flag.state).err()
    }

    /// Open the editor on the user's comment on the finding comment `c` is,
    /// or is the comment on: under the finding when there is none yet.
    fn write_note(&mut self, c: usize, ctx: &Ctx) {
        let comments = &self.review.comments;
        let Some(flag) = comments.get(c).and_then(|comment| comment.flag.clone()) else {
            return;
        };
        if let Some(why) = Self::note_refused(&flag, &ctx.permits) {
            self.signals.error = Some(Some(why));
            return;
        }
        let at = match flag.note || !self.has_note(c) {
            true => c,
            false => c + 1,
        };
        let comment = &comments[at];
        let text = if is_note(comment) {
            comment.text.as_str()
        } else {
            ""
        };
        self.signals.error = Some(None);
        self.signals.focus = true;
        self.open_editor(Editing {
            at: Some(at),
            root: comment.root.clone(),
            path: comment.path.clone(),
            lines: comment.lines.clone(),
            field: TextField::multiline(text),
            dismiss: None,
            note_on: Some(flag.id),
        });
        self.build_rows(ctx.sections, self.diff_anchor());
        self.follow_editor(ctx);
    }

    /// Whether the finding comment `c` is has the user's comment under it.
    fn has_note(&self, c: usize) -> bool {
        (self.review.comments.get(c + 1)).is_some_and(is_note)
    }

    /// Shift+E on a finding: ask for its fix. Whether the cursor is on one.
    fn edit_fix(&mut self, permits: &Permits) -> bool {
        let Some((_, flag)) = self.finding_here() else {
            return false;
        };
        let id = (flag.of, flag.id.clone());
        match Self::note_refused(flag, permits) {
            Some(why) => self.signals.error = Some(Some(why)),
            None => self.signals.edit_finding = Some(id),
        }
        true
    }

    /// Which kind of item the comment being written is on: a finding when
    /// it is on none.
    fn editing_of(&self) -> ItemOf {
        (self.editing.as_ref())
            .and_then(|e| self.review.comments.get(e.at?)?.flag.as_ref())
            .map_or(ItemOf::Finding, |f| f.of)
    }

    /// Whether a finding's dismissal is being written with no reason yet.
    fn reason_missing(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|e| e.dismiss.is_some() && e.field.trim().is_empty())
    }

    /// Start writing `editing`, going on with the draft Esc left on the
    /// same lines, if any.
    fn open_editor(&mut self, mut editing: Editing) {
        if let Some(i) = self.drafts.iter().position(|d| d.same_place(&editing)) {
            editing.field = self.drafts.remove(i).field;
        }
        // The lines it is on are taken: selecting them is done.
        self.visual = None;
        self.editing = Some(editing);
    }

    /// Esc in the editor: put what is written away unsaved, as a draft for
    /// the next comment on the same lines; nothing written, it just closes.
    pub(crate) fn park_comment(&mut self, ctx: &Ctx) {
        if let Some(editing) = self.editing.take() {
            self.drafts.retain(|d| !d.same_place(&editing));
            if !editing.field.trim().is_empty() {
                self.drafts.push(editing);
            }
        }
        self.build_rows(ctx.sections, self.diff_anchor());
    }

    /// Discard the comment being written, and its draft.
    fn discard_comment(&mut self, ctx: &Ctx) {
        if let Some(editing) = self.editing.take() {
            self.drafts.retain(|d| !d.same_place(&editing));
        }
        self.build_rows(ctx.sections, self.diff_anchor());
    }

    /// Enter, Save or Dismiss in the editor: keep what is written, as
    /// `save_comment` does; a dismissal with no reason stays open to be
    /// written, or what is typed next would go to the diff as keys.
    fn submit_comment(&mut self, ctx: &Ctx) {
        if self.reason_missing() {
            let of = self.editing_of();
            self.signals.error = Some(Some(no_reason(of).into()));
            return;
        }
        self.save_comment(ctx);
    }

    /// Keep the comment being written: a comment written before, emptied,
    /// is deleted.
    fn save_comment(&mut self, ctx: &Ctx) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let text = editing.field.trim().to_owned();
        let comment = editing.at.and_then(|c| self.review.comments.get(c));
        let of = (comment.and_then(|c| c.flag.as_ref())).map_or(ItemOf::Finding, |f| f.of);
        if let Some(id) = editing.note_on {
            // The record has it, and shows it again from there. Nothing
            // written where there was nothing: nothing to do.
            if comment.is_some_and(is_note) || !text.is_empty() {
                self.signals.noted = Some((of, id, text));
            }
            return self.build_rows(ctx.sections, self.diff_anchor());
        }
        if let Some(id) = editing.dismiss {
            // No reason, no dismissal.
            self.signals.error = Some(match text.is_empty() {
                true => Some(no_reason(of).into()),
                false => None,
            });
            if !text.is_empty() {
                self.signals.decided = Some((of, id, Decision::Dismiss(text)));
            }
            return self.build_rows(ctx.sections, self.diff_anchor());
        }
        match (editing.at, text.is_empty()) {
            (Some(c), true) if c < self.review.comments.len() => {
                self.review.comments.remove(c);
            }
            (Some(c), false) if c < self.review.comments.len() => {
                self.review.comments[c].text = text;
            }
            (None, false) => {
                // Before the findings: those are the host's, after the
                // user's.
                let comments = &self.review.comments;
                let at = (comments.iter().position(|c| c.flag.is_some())).unwrap_or(comments.len());
                self.shift_comment_keys(at, 1);
                let comment = Comment {
                    root: editing.root,
                    path: editing.path,
                    lines: editing.lines,
                    text,
                    made_in: self.made_in,
                    flag: None,
                };
                self.review.comments.insert(at, comment);
            }
            _ => {}
        }
        self.review_dirty = true;
        self.build_rows(ctx.sections, self.diff_anchor());
    }

    /// Delete the comment the cursor is on, the cursor going to the row
    /// over it: the first press arms it (and says so), the second, with
    /// the cursor still on it, deletes it.
    fn delete_comment(&mut self, ctx: &Ctx) {
        let Some(cursor) = &self.cursor else {
            return;
        };
        let Some(c) = self.comment_at(cursor.row) else {
            return;
        };
        if let Some(flag) = self.note_here().map(|(_, flag)| flag)
            && let Some(why) = Self::note_refused(flag, &ctx.permits)
        {
            self.signals.error = Some(Some(why));
            return;
        }
        if self.delete_armed != Some(c) {
            self.delete_armed = Some(c);
            let why = "Press Del again to delete the comment";
            self.signals.error = Some(Some(why.into()));
            return;
        }
        self.delete_armed = None;
        self.signals.error = Some(None);
        if self.delete_note() {
            return;
        }
        let Some(cursor) = &self.cursor else {
            return;
        };
        let first = self.find_row(&RowKey::Comment(c)).unwrap_or(cursor.row);
        let above = self.cursor_stop(first.saturating_sub(1), -1);
        self.set_cursor(above, None);
        // A comment after it is one up now.
        if let Some(Cursor { keys, .. }) = &mut self.cursor {
            for key in [&mut keys.0, &mut keys.1].into_iter().flatten() {
                if let RowKey::Comment(x) = key
                    && *x > c
                {
                    *x -= 1;
                }
            }
        }
        self.review.comments.remove(c);
        self.review_dirty = true;
        self.build_rows(ctx.sections, self.diff_anchor());
    }

    /// Delete the user's comment on a finding the cursor is on, the cursor
    /// going to the finding. Whether it was on one.
    fn delete_note(&mut self) -> bool {
        let Some((c, flag)) = self.note_here() else {
            return false;
        };
        let (of, id) = (flag.of, flag.id.clone());
        if let Some(first) = self.find_row(&RowKey::Comment(c - 1)) {
            self.set_cursor(first, None);
        }
        self.signals.noted = Some((of, id, String::new()));
        true
    }

    /// The cursor's keys on comments from `from` on moved `by` (one was
    /// put in or taken out before them).
    fn shift_comment_keys(&mut self, from: usize, by: isize) {
        if let Some(Cursor { keys, .. }) = &mut self.cursor {
            for key in [&mut keys.0, &mut keys.1].into_iter().flatten() {
                if let RowKey::Comment(x) = key
                    && *x >= from
                {
                    *x = x.saturating_add_signed(by);
                }
            }
        }
    }

    /// The commit the fix of the comment at the cursor was made in, to
    /// show; why not when it has none.
    fn fix_commit(&self) -> Outcome {
        let fixed = self.finding_here().and_then(|(c, flag)| {
            let oid = flag.fixed_in.clone()?;
            let root = self.review.comments.get(c)?.root.clone();
            Some(Outcome::ShowCommit { root, oid })
        });
        fixed.unwrap_or(Outcome::Notice(NO_FIX_COMMIT))
    }

    /// Whether the cursor is on an AI review finding.
    pub fn on_finding(&self) -> bool {
        self.finding_here().is_some()
    }

    /// The AI review finding the cursor is on, by index into
    /// `review.comments`, and where it stands.
    fn finding_here(&self) -> Option<(usize, &review::Flag)> {
        let c = self.comment_at(self.cursor.as_ref()?.row)?;
        let flag = self.review.comments.get(c)?.flag.as_ref()?;
        if flag.note {
            // On the comment on a finding, what is decided is the finding.
            let finding = c.checked_sub(1)?;
            return Some((finding, self.review.comments.get(finding)?.flag.as_ref()?));
        }
        Some((c, flag))
    }

    /// The user's comment on a finding the cursor is on, by index into
    /// `review.comments`, and where the finding stands.
    fn note_here(&self) -> Option<(usize, &review::Flag)> {
        let c = self.comment_at(self.cursor.as_ref()?.row)?;
        let flag = self.review.comments.get(c)?.flag.as_ref()?;
        flag.note.then_some((c, flag))
    }

    /// Whether the cursor is on a comment of the user's kept as a finding.
    pub fn on_yours(&self) -> bool {
        self.finding_here()
            .is_some_and(|(_, flag)| flag.yours && !flag.sent)
    }

    /// The next undecided finding after `id` in the diff's order, coming
    /// round past the last; `id` itself doesn't count.
    pub fn next_undecided(&self, id: &str) -> Option<String> {
        let flag = |c: usize| self.review.comments.get(c)?.flag.as_ref();
        let order = &self.comment_order;
        let from = order
            .iter()
            .position(|&(c, _)| flag(c).is_some_and(|f| f.id == id))
            .map_or(0, |at| at + 1);
        let rest = order[from..].iter().chain(&order[..from]);
        rest.filter_map(|&(c, _)| flag(c))
            .find(|f| f.state == FindingState::Open && f.id != id)
            .map(|f| f.id.clone())
    }

    /// `f` on a finding: to fix (from undecided or dismissed), or back to
    /// undecided (from to fix). Off one, it says where to go when there
    /// are findings; else it isn't the diff's key.
    fn fix_finding(&mut self) -> bool {
        let Some((_, flag)) = self.finding_here() else {
            let any = self.review.comments.iter().find_map(|c| c.flag.as_ref());
            if let Some(flag) = any {
                let why = review_items::words(flag.of).none_here;
                self.signals.error = Some(Some(why.into()));
            }
            return any.is_some();
        };
        if let Some(why) = flag.frozen {
            self.signals.error = Some(Some(why.into()));
            return true;
        }
        if flag.sent {
            self.signals.error = Some(Some(SENT_COMMENT.into()));
            return true;
        }
        if flag.yours {
            self.signals.error = Some(Some(yours_refused(flag.of).into()));
            return true;
        }
        // A question is accepted by answering it: f waits for the answer.
        if flag.unanswered && flag.state != FindingState::Fix {
            self.signals.error = Some(Some(UNANSWERED.into()));
            return true;
        }
        match review_items::want_key(flag.of, flag.state) {
            Ok(decision) => self.signals.decided = Some((flag.of, flag.id.clone(), decision)),
            Err(why) => self.signals.error = Some(Some(why.into())),
        }
        true
    }

    /// Del on a finding: dismissed, its reason asked first (from
    /// undecided or to fix), or back to undecided (from dismissed).
    /// Whether the cursor is on one.
    fn dismiss_finding(&mut self, ctx: &Ctx) -> bool {
        // Del on the user's comment on it deletes that.
        if self.note_here().is_some() {
            return false;
        }
        let Some((c, flag)) = self.finding_here() else {
            return false;
        };
        if let Some(why) = flag.frozen {
            self.signals.error = Some(Some(why.into()));
            return true;
        }
        if flag.sent {
            self.signals.error = Some(Some(SENT_COMMENT.into()));
            return true;
        }
        // The user's own: nothing to tell themselves, so it just goes.
        if flag.yours {
            self.signals.delete_own = Some((flag.of, flag.id.clone()));
            return true;
        }
        match review_items::refuse_key(flag.of, flag.state) {
            Ok(None) => {
                let (id, comment) = (flag.id.clone(), &self.review.comments[c]);
                self.signals.error = Some(None);
                self.signals.focus = true;
                self.open_editor(Editing {
                    at: Some(c),
                    root: comment.root.clone(),
                    path: comment.path.clone(),
                    lines: comment.lines.clone(),
                    field: TextField::multiline(""),
                    dismiss: Some(id),
                    note_on: None,
                });
                self.build_rows(ctx.sections, self.diff_anchor());
                self.follow_editor(ctx);
            }
            Ok(Some(decision)) => {
                self.signals.decided = Some((flag.of, flag.id.clone(), decision));
            }
            Err(why) => self.signals.error = Some(Some(why.into())),
        }
        true
    }

    /// Go to the next file (`by` 1) or the one before (-1) whose
    /// checkbox isn't checked, round past the end: its header at the top,
    /// the cursor on it. Whether there was one.
    pub fn jump_unchecked(&mut self, by: i64, ctx: &Ctx) -> bool {
        let Some(check) = ctx.check else {
            return false;
        };
        let n = self.rows.len();
        let from = match &self.cursor {
            Some(c) => c.row,
            None => self.diff_window(ctx.page).1.start,
        };
        let unchecked = |r: usize| {
            matches!(self.rows[r], DiffRow::File(..))
                && self
                    .diff_path(r)
                    .is_some_and(|(root, path)| check(&root, &path) != Check::On)
        };
        let order: Vec<usize> = match by > 0 {
            true => (from + 1..n)
                .chain(0..=from.min(n.saturating_sub(1)))
                .collect(),
            false => (0..from).rev().chain((from..n).rev()).collect(),
        };
        let Some(to) = order.into_iter().find(|&r| r < n && unchecked(r)) else {
            return false;
        };
        let last = self.diff_last(ctx.page);
        self.scroll.jump(to.min(last) as f64);
        self.set_cursor(to, None);
        self.select_diff_row(to, ctx);
        true
    }

    /// Check the file at the cursor (else at the top) or uncheck it, as
    /// Space does.
    pub fn toggle_current(&mut self, ctx: &Ctx) -> Option<Outcome> {
        let head = self.current_file(ctx.page)?;
        self.toggle_diff_file(head, ctx)
    }

    /// Put the cursor on comment `c` (by index into `review.comments`),
    /// the diff scrolled to show it, a third down the page when it was out
    /// of view: its file unfolded, and all of a long one. Whether it is
    /// shown.
    pub fn show_comment(&mut self, c: usize, ctx: &Ctx) -> bool {
        if self.find_row(&RowKey::Comment(c)).is_none()
            && let Some(comment) = self.review.comments.get(c)
        {
            let key = (comment.root.clone(), comment.path.clone());
            if self.folded.remove(&key) | self.whole.insert(key) {
                self.build_rows(ctx.sections, self.diff_anchor());
            }
        }
        let Some(r) = self.find_row(&RowKey::Comment(c)) else {
            return false;
        };
        self.set_cursor(r, None);
        let page = ctx.page.max(1);
        // Its whole card in view, or nothing moves.
        let end = (r..self.rows.len())
            .take_while(|&x| self.comment_at(x) == Some(c))
            .last()
            .unwrap_or(r);
        let room = (page / 4).min(3) as f64;
        let shown = |at: Option<f64>| at.is_some_and(|at| at >= 1.0 && at < page as f64 - room);
        if !(shown(self.shown_at(r, page)) && shown(self.shown_at(end, page))) {
            let last = self.diff_last(page) as f64;
            let to = (r as f64 - (page / 3) as f64).clamp(0.0, last);
            move_to(&mut self.scroll, to);
        }
        self.select_diff_row(r, ctx);
        true
    }

    /// Go to the next comment or finding (`by` 1), or the one before (-1),
    /// from the cursor, else from the top of the view; past the last, the
    /// first. Whether there was one.
    pub fn jump_comment(&mut self, by: i64, ctx: &Ctx) -> bool {
        let n = self.comment_order.len() as i64;
        if n == 0 {
            return false;
        }
        let cursor = self.cursor.as_ref().map(|c| c.row);
        let here = cursor.and_then(|r| self.comment_at(r)).and_then(|c| {
            let order = &self.comment_order;
            order.iter().position(|&(x, _)| x == c)
        });
        let order = &self.comment_order;
        let top = self.diff_window(ctx.page.max(1)).1.start;
        let to = match (here, cursor) {
            (Some(at), _) => at as i64 + by,
            // Those after a row aren't the ones it is on.
            (None, Some(row)) if by > 0 => order.partition_point(|&(_, r)| r <= row) as i64,
            (None, Some(row)) => order.partition_point(|&(_, r)| r < row) as i64 - 1,
            (None, None) if by > 0 => order.partition_point(|&(_, r)| r < top) as i64,
            (None, None) => order.partition_point(|&(_, r)| r < top) as i64 - 1,
        };
        // Those the other pane shows have no row here: past them.
        (0..n).any(|k| {
            let c = self.comment_order[(to + k * by.signum()).rem_euclid(n) as usize].0;
            !self.is_hidden(c) && self.show_comment(c, ctx)
        })
    }

    /// Where comment `c` is among those of its kind, findings or the
    /// user's own, in the diff's order: 1-based, and how many there are.
    fn comment_place(&self, c: usize) -> (usize, usize) {
        let finding = |c: usize| {
            (self.review.comments.get(c))
                .and_then(|c| c.flag.as_ref())
                .is_some_and(|flag| !flag.yours)
        };
        let kind = finding(c);
        // Those on lines gone the other pane shows, which the rows have no
        // place for, come after.
        let mut gone: Vec<usize> = (self.outdated.iter().copied())
            .filter(|&x| self.is_hidden(x))
            .collect();
        gone.sort();
        let like = self.comment_order.iter().map(|&(x, _)| x).chain(gone);
        let like: Vec<usize> = like.filter(|&x| finding(x) == kind).collect();
        let at = like.iter().position(|&x| x == c).map_or(0, |at| at + 1);
        (at, like.len())
    }

    /// Whether the card of comment `c`, a finding, goes on under its last
    /// row: with the user's comment on it, or one being written.
    fn card_goes_on(&self, c: usize) -> bool {
        let finding = self.review.comments.get(c).is_some_and(|c| !is_note(c));
        let writing = self
            .editing
            .as_ref()
            .is_some_and(|e| e.at == Some(c) && e.note_on.is_some());
        finding && (self.has_note(c) || writing)
    }

    /// What `]` and `[` go through: findings (or suggestions) when all
    /// are, else comments.
    fn comment_noun(&self) -> &'static str {
        let of = (self.review.comments.iter()).find_map(|c| c.flag.as_ref().map(|f| f.of));
        match self.review.own() == 0 {
            true => review_items::words(of.unwrap_or_default()).item,
            false => "comment",
        }
    }

    /// Whether there is a comment or finding to go to, and what they are.
    pub fn comments_to_visit(&self) -> Option<&'static str> {
        (!self.comment_order.is_empty()).then(|| self.comment_noun())
    }

    /// Where the comments are on the diff's scrollbar, as `search_ticks`
    /// has it, the one the cursor is on marked.
    fn comment_ticks(&self) -> Vec<(f64, bool)> {
        let total = self.rows.len().max(1) as f64;
        let here = (self.cursor.as_ref()).and_then(|cursor| self.comment_at(cursor.row));
        (self.comment_order.iter())
            .map(|&(c, r)| (r as f64 / total, here == Some(c)))
            .collect()
    }

    /// Scroll the diff to show the editor's caret, and the line under it
    /// if it fits.
    fn follow_editor(&mut self, ctx: &Ctx) {
        let Some(editing) = &self.editing else {
            return;
        };
        let i = caret_row(&self.editor_wrap, editing.field.line().caret);
        let page = ctx.page;
        let hint = self
            .rows
            .iter()
            .position(|r| matches!(r, DiffRow::EditorHint { .. }));
        let caret = self
            .rows
            .iter()
            .position(|r| matches!(*r, DiffRow::Editor { i: j, .. } if j == i));
        if let Some(hint) = hint {
            self.follow(hint, page);
        }
        if let Some(caret) = caret {
            self.follow(caret, page);
        }
    }

    /// A key while a comment is being written, which takes them all: Enter
    /// (or Ctrl+Enter) saves it; Esc never does, nor throws it away: it is
    /// kept as a draft (`park_comment`), and the Discard button or
    /// Ctrl+Shift+Del discards it. Shift+Enter breaks the line; Ctrl+Shift+C
    /// copies the review still.
    fn editor_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        ctx: &Ctx,
    ) -> Option<Outcome> {
        if copy_key(mods, sym) {
            return self.copy(ctx);
        }
        let key = key_table::press(EDITOR_KEYS, &(), mods, sym);
        match key {
            Some(DiffKey::Button(_)) => self.submit_comment(ctx),
            Some(DiffKey::Keep) => self.park_comment(ctx),
            Some(DiffKey::Discard) => self.discard_comment(ctx),
            _ => {}
        }
        if key.is_some_and(|key| key != DiffKey::NewLine) {
            return None;
        }
        let field = &mut self.editing.as_mut()?.field;
        let edit = match key {
            Some(_) => field.newline(),
            None => field.key(mods, sym, typed),
        };
        match edit {
            Edit::Changed => {
                self.build_rows(ctx.sections, self.diff_anchor());
                self.follow_editor(ctx);
            }
            Edit::Moved => self.follow_editor(ctx),
            Edit::Ignored => {}
        }
        None
    }

    /// Do `button` if it is one of the diff's comment buttons: write a
    /// comment on the cursor's lines, keep or drop the one being written,
    /// or delete it. Whether it was.
    pub fn comment_button(&mut self, button: ReposButton, ctx: &Ctx) -> bool {
        use ReposButton as B;
        match button {
            B::Comment => {
                self.signals.focus = true;
                self.comment_here(ctx);
            }
            B::CommentFile => {
                self.signals.focus = true;
                if self.editing.is_some() {
                    self.save_comment(ctx);
                }
                self.comment_file(ctx);
            }
            B::SaveComment => self.submit_comment(ctx),
            B::DiscardComment => self.discard_comment(ctx),
            B::DeleteComment => {
                if let Some(editing) = &mut self.editing {
                    editing.field = TextField::multiline("");
                    self.save_comment(ctx);
                } else if self.delete_note() {
                    self.signals.error = Some(None);
                }
            }
            B::EditFix => {
                self.edit_fix(&ctx.permits);
            }
            _ => return false,
        }
        true
    }

    /// A press on detail row `i`, if it is a row of the comment being
    /// written: its caret goes to the char pressed (`pointer_char`), the
    /// selection reaching there when `extend`; a second press in a row
    /// selects the word there, a third all of it. Whether it was on one.
    pub fn press_editor(&mut self, i: usize, extend: bool, count: u32, ctx: &Ctx) -> bool {
        self.rewrap(ctx);
        if self.editor_wrap_at(i, ctx).is_none() {
            return false;
        }
        self.signals.focus = true;
        let at = (self.pointer_char)
            .filter(|&(j, _)| j == i)
            .and_then(|(_, col)| self.editor_byte(i, col, ctx));
        if let (Some(at), Some(editing)) = (at, self.editing.as_mut()) {
            editing.field.click(at, extend, count);
        }
        true
    }

    /// A press on char `col` of row `w` of the comment being written (by
    /// index into its wrapped rows), wherever it is drawn (a file's page):
    /// as `press_editor`. False with none being written.
    pub fn press_editor_wrap(&mut self, w: usize, col: usize, extend: bool, count: u32) -> bool {
        let Some(at) = self.wrap_byte(w, col) else {
            return false;
        };
        self.signals.focus = true;
        if let Some(editing) = self.editing.as_mut() {
            editing.field.click(at, extend, count);
        }
        true
    }

    /// That press dragged to char `col` of its row `w`: as `drag_editor`.
    pub fn drag_editor_wrap(&mut self, w: usize, col: usize) {
        if let (Some(at), Some(editing)) = (self.wrap_byte(w, col), self.editing.as_mut()) {
            editing.field.drag_to(at);
        }
    }

    /// A click on a comment's card on a file's page, on its row `r`:
    /// the user's own comment there is written again; any other the
    /// caret goes to (a finding's buttons decide it), as does a frozen
    /// or sent one, which can't change.
    pub(crate) fn click_card(&mut self, r: usize, ctx: &Ctx) {
        self.caret_to(r, 0, ctx);
        let own = (self.comment_at(r))
            .filter(|&c| (self.review.comments.get(c)).is_some_and(|x| x.flag.is_none()));
        if let Some(c) = own {
            self.edit_comment(c, ctx);
        }
    }

    /// Keep the comment being written, if one is: a click off it.
    pub(crate) fn save_editing(&mut self, ctx: &Ctx) {
        if self.editing.is_some() {
            self.save_comment(ctx);
        }
    }

    /// A press on the comment being written dragged to char `col` of
    /// detail row `i`, one of its rows: the selection reaches there.
    pub fn drag_editor(&mut self, i: usize, col: usize, ctx: &Ctx) {
        self.rewrap(ctx);
        if let (Some(at), Some(editing)) = (self.editor_byte(i, col, ctx), self.editing.as_mut()) {
            editing.field.drag_to(at);
        }
    }

    /// A press on the comment being written held past the diff's rows,
    /// above them (`by` negative) or below: the selection reaches char
    /// `col` of the comment's `by`th row out of view that way (as far as
    /// there are), the diff scrolled to show it; with all of them in view
    /// that way, its first or last.
    pub fn drag_editor_past(&mut self, by: i64, col: usize, ctx: &Ctx) {
        self.rewrap(ctx);
        if self.editing.is_none() {
            return;
        }
        let rows = (self.rows.iter().enumerate()).filter_map(|(r, row)| match row {
            DiffRow::Editor { i: w, .. } => Some((r, *w)),
            _ => None,
        });
        let rows: Vec<(usize, usize)> = rows.collect();
        // The rows wholly in view: not one scrolled partly past the top or
        // the bottom, nor under the pinned file header.
        let page = ctx.page.max(1);
        let (sticky, shown, part) = self.diff_shown(page);
        let top = shown.start + usize::from(part > 0.0);
        let bottom = shown.start + page - usize::from(sticky.is_some());
        let n = (by.unsigned_abs() as usize).max(1);
        let to = match by < 0 {
            true => {
                let above = rows.iter().filter(|&&(r, _)| r < top).count();
                rows.get(above.saturating_sub(n)).filter(|_| above > 0)
            }
            false => {
                let below = rows.iter().position(|&(r, _)| r >= bottom);
                below.and_then(|k| rows.get((k + n - 1).min(rows.len() - 1)))
            }
        };
        let edge = match by < 0 {
            true => rows.first(),
            false => rows.last(),
        };
        let Some(&(r, w)) = to.or(edge) else {
            return;
        };
        self.follow(r, ctx.page);
        let at = self.wrap_byte(w, col);
        if let (Some(at), Some(editing)) = (at, self.editing.as_mut()) {
            editing.field.drag_to(at);
        }
    }

    /// The row of the comment being written that detail row `i` shows, by
    /// index into `editor_wrap`.
    fn editor_wrap_at(&self, i: usize, ctx: &Ctx) -> Option<usize> {
        self.editing.as_ref()?;
        match self.rows.get(self.detail_row_at(i, ctx)?)? {
            DiffRow::Editor { i: w, .. } => Some(*w),
            _ => None,
        }
    }

    /// The byte of the comment being written that char `col` of detail row
    /// `i`, one of its rows, starts at: past its end, the end. A row
    /// wrapped onto the next ends before its last char, since its end is
    /// the next row's start, where the caret shows.
    fn editor_byte(&self, i: usize, col: usize, ctx: &Ctx) -> Option<usize> {
        self.wrap_byte(self.editor_wrap_at(i, ctx)?, col)
    }

    /// The byte of the comment being written that char `col` of its row
    /// `w` (by index into `editor_wrap`) starts at: see `editor_byte`.
    fn wrap_byte(&self, w: usize, col: usize) -> Option<usize> {
        let line = self.editing.as_ref()?.field.line();
        let range = self.editor_wrap.get(w).cloned().unwrap_or(0..0);
        let row = &line.text[range.clone()];
        let mut at = (row.char_indices().nth(col)).map_or(range.end, |(b, _)| range.start + b);
        if (self.editor_wrap.get(w + 1)).is_some_and(|next| next.start == range.end) {
            let last = row.char_indices().last().map_or(0, |(b, _)| b);
            at = at.min(range.start + last);
        }
        Some(at)
    }

    /// Whether a press on the diff, held, drags the cursor's range on:
    /// the cursor is on a row and no comment is being written.
    pub fn drags_rows(&self, ctx: &Ctx) -> bool {
        ctx.keys == Keys::Diff && self.cursor.is_some() && self.editing.is_none()
    }

    /// The press held past the diff's rows: the cursor goes `by` rows on
    /// (up negative), its range kept, the diff scrolled along.
    pub fn drag_past_rows(&mut self, by: i64, ctx: &Ctx) {
        self.rewrap(ctx);
        if self.drags_rows(ctx) {
            self.move_cursor(by, true, ctx);
        }
    }

    /// Shift+click on row `i` of the detail pane: the cursor goes there,
    /// its range reaching back to where it was.
    pub fn extend_detail_row(&mut self, i: usize, ctx: &Ctx) {
        self.rewrap(ctx);
        if self.editing.is_some() {
            return;
        }
        let Some(r) = self.detail_row_at(i, ctx) else {
            return;
        };
        let from = self.cursor.as_ref().map_or(r, |c| c.from);
        self.signals.focus = true;
        self.set_cursor(r, Some(from));
    }

    /// The review as Markdown for an agent, to copy.
    pub fn copy(&mut self, ctx: &Ctx) -> Option<Outcome> {
        match self.copy_review(ctx) {
            Ok(outcome) => {
                self.signals.error = Some(None);
                Some(outcome)
            }
            Err(why) => {
                self.signals.error = Some(Some(why.into()));
                None
            }
        }
    }

    /// The review as Markdown for an agent, to copy, else why not.
    pub fn copy_review(&self, ctx: &Ctx) -> Result<Outcome, &'static str> {
        self.review_markdown(ctx, false)
    }

    /// The review as Markdown for a feature's Build agent, each comment with
    /// its id, else why not.
    pub fn send_review(&self, ctx: &Ctx) -> Result<Outcome, &'static str> {
        self.review_markdown(ctx, true)
    }

    fn review_markdown(&self, ctx: &Ctx, numbered: bool) -> Result<Outcome, &'static str> {
        if self.review.own() == 0 {
            return Err(match self.plain {
                true => "No review comments: press c on a line",
                false => NO_REVIEW,
            });
        }
        let order: Vec<PathBuf> = ctx.sections.iter().map(|i| i.root.to_path_buf()).collect();
        // Each repository with the branch and commit the review is of.
        let label = |root: &Path| {
            let label = label_of(root, ctx);
            let section = ctx.sections.iter().find(|s| s.root == root);
            let oid = section.and_then(|s| s.head).map(|o| &o[..o.len().min(7)]);
            match (section.and_then(|s| s.branch), oid) {
                (Some(branch), Some(oid)) => format!("{label} · {branch} at {oid}"),
                (Some(branch), None) => format!("{label} · {branch}"),
                (None, Some(oid)) => format!("{label} · detached at {oid}"),
                (None, None) => label,
            }
        };
        let comments = &self.review.comments;
        let outdated = |c: &Comment| {
            let at = comments.iter().position(|x| std::ptr::eq(x, c));
            at.is_some_and(|at| self.outdated.contains(&at))
        };
        let text = match numbered {
            true => review::numbered_markdown(&self.review, &order, label, outdated),
            false => review::markdown(&self.review, &order, label, outdated),
        };
        Ok(Outcome::Copy {
            text,
            count: self.review.own(),
        })
    }

    /// File `f` of the diff of repository `k` of `diff_roots`, with its
    /// root.
    fn diff_file(&self, k: usize, f: usize) -> Option<(&Path, &FileDiff)> {
        let root = self.roots.get(k)?;
        let file = self.diffs.get(root)?.1.get(f)?;
        Some((root, file))
    }

    /// The root and path of the file diff row `r` is, or is in.
    fn diff_path(&self, r: usize) -> Option<(PathBuf, String)> {
        let (k, f) = self.rows.get(r)?.file()?;
        let (root, file) = self.diff_file(k, f)?;
        Some((root.to_path_buf(), file.path.clone()))
    }

    /// Where the diff is scrolled to, by who it is.
    fn diff_anchor(&self) -> Option<Anchor> {
        let first = (self.scroll.first()).min(self.rows.len().checked_sub(1)?);
        // A page has no header: from its file's first row.
        if self.plain {
            let head = self.rows.iter().position(|r| r.file().is_some())?;
            let (root, path) = self.diff_path(head)?;
            return Some(Anchor {
                root,
                path: Some(path),
                offset: first.saturating_sub(head),
            });
        }
        let head = (0..=first).rev().find(|&r| self.rows[r].is_header())?;
        let (root, path) = match self.rows[head] {
            DiffRow::Repo(k) => (self.roots.get(k)?.clone(), None),
            row => {
                let (root, path) = self.diff_path(head).filter(|_| row.file().is_some())?;
                (root, Some(path))
            }
        };
        Some(Anchor {
            root,
            path,
            offset: first - head,
        })
    }

    /// The row of `root`'s header, or of its file `path`'s.
    pub(crate) fn header_row(&self, root: &Path, path: Option<&str>) -> Option<usize> {
        // A page has no headers: its file's first row stands for them.
        if self.plain {
            return self.rows.iter().position(|row| {
                (row.file())
                    .and_then(|(k, f)| self.diff_file(k, f))
                    .is_some_and(|(r, file)| r == root && path.is_none_or(|p| file.path == p))
            });
        }
        self.rows.iter().position(|&row| match (row, path) {
            (DiffRow::Repo(k), None) => self.roots.get(k).is_some_and(|r| r == root),
            (DiffRow::File(k, f), Some(path)) => self
                .diff_file(k, f)
                .is_some_and(|(r, file)| r == root && file.path == path),
            _ => false,
        })
    }

    /// Scroll the diff back to `anchor`, no further than its file's rows;
    /// to its repository's header when the file is gone. Standing at its
    /// row already, it keeps the part of it scrolled past and goes on
    /// moving (the rows read again while it glides, say).
    fn scroll_to(&mut self, anchor: &Anchor) {
        let (head, offset) = match self.header_row(&anchor.root, anchor.path.as_deref()) {
            Some(head) => (head, anchor.offset),
            None => match self.header_row(&anchor.root, None) {
                Some(head) => (head, 0),
                None => return,
            },
        };
        let end = self.rows[head + 1..]
            .iter()
            .position(|r| r.is_header() || *r == DiffRow::Gap)
            .map_or(self.rows.len(), |n| head + 1 + n);
        self.scroll.jump_row((head + offset).min(end - 1));
    }

    /// Scroll the diff to `place`.
    pub fn show(&mut self, place: Place) {
        if let Some(head) = self.head_of(place) {
            self.scroll.jump(head as f64);
        }
    }

    /// Go to `place` as `show` does, the cursor on its header: what the next
    /// key acts on is what shows.
    pub fn show_with_cursor(&mut self, place: Place) {
        if let Some(head) = self.head_of(place) {
            self.scroll.jump(head as f64);
            self.set_cursor(head, None);
        }
    }

    /// The row `place`'s header is on.
    fn head_of(&self, place: Place) -> Option<usize> {
        match place {
            Place::Section(root) => self.header_row(root, None),
            Place::File(root, path) => self
                .header_row(root, Some(path))
                .or_else(|| self.header_row(root, None)),
            // Its first file.
            Place::Dir(root, dir) => self
                .rows
                .iter()
                .position(|&row| match row {
                    DiffRow::File(k, f) => self
                        .diff_file(k, f)
                        .is_some_and(|(r, file)| r == root && in_dir(&file.path, dir)),
                    _ => false,
                })
                .or_else(|| self.header_row(root, None)),
        }
    }

    /// The furthest row the diff can be scrolled to on a page of `page`:
    /// its last row shows at the bottom, or as many rows further as there
    /// is slack.
    fn diff_last(&self, page: usize) -> usize {
        let last = self.diff_end(page) + self.slack;
        last.min(self.rows.len().saturating_sub(1))
    }

    /// The furthest row the diff can be scrolled to without slack.
    fn diff_end(&self, page: usize) -> usize {
        self.rows.len().saturating_sub(page.max(1))
    }

    /// Where the diff stands on a page of `page`, as far as it goes (its
    /// slack too): its first row in view and the part of it scrolled past.
    fn diff_standing(&self, page: usize) -> (usize, f64) {
        let last = self.diff_last(page) as f64;
        let pos = self.scroll.pos().clamp(0.0, last);
        (pos.floor() as usize, pos.fract())
    }

    /// The diff scrolled: the slack it is scrolled back from is gone.
    fn take_slack(&mut self, page: usize) {
        let past = self.scroll.pos() - self.diff_end(page) as f64;
        self.slack = self.slack.min(past.max(0.0).ceil() as usize);
    }

    /// Where in the pane diff row `r` shows on a page of `page`, in rows
    /// down from its top (to the fraction): 0 for the header pinned there.
    fn shown_at(&self, r: usize, page: usize) -> Option<f64> {
        let (sticky, range, part) = self.diff_shown(page);
        if sticky == Some(r) {
            return Some(0.0);
        }
        let at = r as f64 - (range.start as f64 + part);
        (at >= 0.0 && at < page.max(1) as f64).then_some(at)
    }

    /// Scroll the diff to show row `r` `at` rows down from the pane's
    /// top, past the end if need be.
    fn show_at(&mut self, r: usize, at: f64, page: usize) {
        let pos = (r as f64 - at).max(0.0);
        let past = pos - self.diff_end(page) as f64;
        self.slack = past.max(0.0).ceil() as usize;
        self.scroll.jump(pos);
    }

    /// The diff in view on a page of `page`: the header of the file its
    /// first row is in, pinned at the top over that row, and the rows
    /// shown whole under it.
    fn diff_window(&self, page: usize) -> (Option<usize>, Range<usize>) {
        let page = page.max(1);
        let (sticky, rows, _) = self.diff_shown(page);
        let first = rows.start;
        let start = match sticky {
            Some(h) if h < first => first + 1,
            _ => first,
        };
        let end = (first + page).min(self.rows.len());
        (sticky, start..end.max(start))
    }

    /// The diff's rows in view on a page of `page`, from the first, with
    /// one more under them when scrolled part of a row; the header of the
    /// file the first is in, pinned at the top over them (unless the page
    /// is a row); and the part of the first row scrolled past.
    fn diff_shown(&self, page: usize) -> (Option<usize>, Range<usize>, f64) {
        let page = page.max(1);
        let total = self.rows.len();
        let (first, part) = self.diff_standing(page);
        let end = (first + page + usize::from(part > 0.0)).min(total);
        let sticky = self.file_head(first).filter(|_| page > 1);
        (sticky, first..end, part)
    }

    /// Where the header `head` pinned at the top of the diff on a page of
    /// `page` is, logical pixels down from the top of its rows `line_h`
    /// high (as CSS's sticky has it): at the top, pushed up by the next header as it comes, down
    /// with the rows pulled past the start; and whether it is scrolled
    /// past its own place.
    fn diff_pin(&self, head: usize, page: usize, line_h: i32) -> (f64, bool) {
        let file = self.rows[head].file();
        let total = self.rows.len();
        let next = (head + 1..total)
            .find(|&r| self.rows[r].file() != file)
            .unwrap_or(total);
        let (first, part) = self.diff_standing(page);
        let pos = first as f64 + part;
        let over = self.scroll.overscroll();
        let line = line_h as f64;
        let place = (head as f64 - pos) * line + over;
        let pushed = (next as f64 - pos) * line + over - line;
        (place.max(0.0).min(pushed), place < 0.0)
    }

    /// The header row of the file diff row `r` is in.
    fn file_head(&self, r: usize) -> Option<usize> {
        let (k, f) = self.rows.get(r)?.file()?;
        (0..=r).rev().find(|&h| self.rows[h] == DiffRow::File(k, f))
    }

    /// The header of the file the diff's keys act on: the cursor's, else
    /// the one at its top, else the first in view.
    fn current_file(&self, page: usize) -> Option<usize> {
        if self.plain {
            return self.rows.iter().position(|r| r.file().is_some());
        }
        if let Some(head) = self.cursor.as_ref().and_then(|c| self.file_head(c.row)) {
            return Some(head);
        }
        let (_, range) = self.diff_window(page);
        let first = range.start;
        self.file_head(first).or_else(|| {
            range
                .clone()
                .find(|&r| matches!(self.rows[r], DiffRow::File(..)))
        })
    }

    /// Diff row `r` as the detail pane shows it; a file's header `pinned`
    /// at the top says its repository too.
    fn diff_row_view(&self, r: usize, pinned: bool, ctx: &Ctx) -> DetailRow {
        self.row_view(self.rows[r], r, pinned, ctx)
    }

    /// `row`, diff row `r` (a comment's row may have none), as the detail
    /// pane shows it.
    fn row_view(&self, row: DiffRow, r: usize, pinned: bool, ctx: &Ctx) -> DetailRow {
        let blank = || DetailRow::Text(detail_line("", DiffTone::Plain));
        let item = |k: usize| {
            ctx.sections
                .get(k)
                .filter(|i| self.roots.get(k).is_some_and(|r| r == i.root))
        };
        let file = row
            .file()
            .and_then(|(k, f)| Some((item(k)?, self.diff_file(k, f)?.1)));
        match (row, file) {
            (DiffRow::Repo(k), _) => {
                let Some(item) = item(k) else {
                    return blank();
                };
                let files = self.diffs.get(item.root).map(|(_, f)| f.as_slice());
                let files = files.unwrap_or_default();
                DetailRow::Repo(DiffRepo {
                    label: item.label.to_owned(),
                    branch: item.branch.map(str::to_owned),
                    files: item.changes.len(),
                    added: files.iter().map(|f| f.added).sum(),
                    removed: files.iter().map(|f| f.removed).sum(),
                })
            }
            (DiffRow::Reading(_), _) => DetailRow::Note("Reading…".into()),
            (DiffRow::File(..), Some((item, file))) => {
                let check = ctx.check.map(|check| check(item.root, &file.path));
                let note = ctx.note.and_then(|note| note(item.root, &file.path));
                let selected = ctx.selected == Some((item.root, file.path.as_str()));
                let key = (item.root.to_path_buf(), file.path.clone());
                DetailRow::File(DiffFile {
                    repo: pinned.then(|| item.label.to_owned()),
                    path: search::shown_path(file),
                    code: file.code,
                    check,
                    folded: self.folded.contains(&key),
                    added: file.added,
                    removed: file.removed,
                    selected,
                    note,
                })
            }
            (DiffRow::Hunk(_, _, h), Some((_, file))) => {
                let hunk = &file.hunks[h];
                DetailRow::Hunk {
                    context: hunk.context.clone(),
                    number: hunk.lines.first().map_or(0, |l| l.number),
                }
            }
            (DiffRow::Line(_, _, h, l), Some((_, file))) => {
                let line = &file.hunks[h].lines[l];
                DetailRow::Line(match self.part_of(r) {
                    Some(part) => clip_line(line, &part, true),
                    None => line.clone(),
                })
            }
            (DiffRow::Wrap(_, _, h, l, _), Some((_, file))) => match self.part_of(r) {
                Some(part) => DetailRow::Line(clip_line(&file.hunks[h].lines[l], &part, false)),
                None => blank(),
            },
            (DiffRow::Note(_, _, n), Some((_, file))) => DetailRow::Note(file.notes[n].clone()),
            (DiffRow::More(..), Some((_, file))) => {
                let total: usize = file.hunks.iter().map(|h| h.lines.len()).sum();
                let more = total.saturating_sub(FILE_LINES);
                DetailRow::Note(format!(
                    "… {more} more lines · Enter or a click shows them all"
                ))
            }
            (DiffRow::CommentHead { c, .. }, _) => {
                let Some(comment) = self.review.comments.get(c) else {
                    return blank();
                };
                let within = note_tone(comment);
                let (at, of) = self.comment_place(c);
                let reviewer = (comment.flag.as_ref()).filter(|flag| !flag.yours);
                let noun = match comment.flag.as_ref().map(|flag| (flag.of, flag.yours)) {
                    Some((ItemOf::Suggestion, true)) => "your suggestion",
                    Some((of, false)) => review_items::words(of).item,
                    _ => "comment",
                };
                let who = match comment.flag.as_ref() {
                    Some(flag) if !flag.yours => review_items::words(flag.of).by,
                    Some(flag) if !flag.note => review_items::words(flag.of).own_head,
                    // As the item's card on the page calls it.
                    Some(flag) if flag.question => review_items::words(flag.of).answer,
                    _ => "Your comment",
                };
                DetailRow::CommentHead {
                    who,
                    finding: reviewer.map(|flag| FindingHead {
                        severity: flag.severity.label().into(),
                        state: finding_state_word(flag).map(Into::into),
                        tone: finding_tone(flag),
                    }),
                    // Part of its finding: it has no place of its own.
                    // One that went to Build says so, by the id the agent has.
                    place: match (within, comment.flag.as_ref().filter(|flag| flag.sent)) {
                        (Some(_), _) => String::new(),
                        (None, Some(flag)) => {
                            let word = finding_state_word(flag).unwrap_or_default();
                            let word = match &flag.fixed_in {
                                Some(sha) => format!("{word} in {sha}"),
                                None => word.to_owned(),
                            };
                            format!("{} \u{b7} {word} \u{b7} {noun} {at} of {of}", flag.id)
                        }
                        // A finding or suggestion by its id, as its card on
                        // the stage's page says it.
                        (None, None) => match comment.flag.as_ref() {
                            Some(flag) if !flag.id.is_empty() => {
                                format!("{} \u{b7} {noun} {at} of {of}", flag.id)
                            }
                            _ => format!("{noun} {at} of {of}"),
                        },
                    },
                    within,
                }
            }
            (DiffRow::Comment { c, i, .. }, _) => {
                let (Some(comment), Some(wrap)) =
                    (self.review.comments.get(c), self.comment_wraps.get(c))
                else {
                    return blank();
                };
                let range = wrap.get(i).cloned().unwrap_or(0..0);
                DetailRow::Comment {
                    text: comment.text[range].to_owned(),
                    // Its heading rounds the card's top.
                    first: false,
                    // The finding's card goes on round the comment on it.
                    last: i + 1 >= wrap.len() && !self.card_goes_on(c),
                    tone: (comment.flag.as_ref())
                        .filter(|flag| !flag.yours)
                        .map(finding_tone),
                    within: note_tone(comment),
                }
            }
            (DiffRow::Editor { i, .. }, _) => {
                let Some(editing) = &self.editing else {
                    return blank();
                };
                let line = editing.field.line();
                let range = self.editor_wrap.get(i).cloned().unwrap_or(0..0);
                let sel = line.selection();
                let clip = |b: usize| b.clamp(range.start, range.end) - range.start;
                let on = caret_row(&self.editor_wrap, line.caret) == i;
                DetailRow::Editor {
                    text: line.text[range.clone()].to_owned(),
                    caret: on.then(|| clip(line.caret)),
                    selection: clip(sel.start)..clip(sel.end),
                    first: i == 0,
                    last: i + 1 >= self.editor_wrap.len(),
                    within: (editing.note_on.as_ref())
                        .and(editing.at)
                        .and_then(|c| self.review.comments.get(c)?.flag.as_ref())
                        .map(finding_tone),
                }
            }
            (DiffRow::EditorHint { .. }, _) => DetailRow::Note(
                match self.editing.as_ref().is_some_and(|e| e.dismiss.is_some()) {
                    true if self.editing_of() == ItemOf::Suggestion => {
                        "Why reject it? Enter rejects it · Esc leaves it as it was"
                    }
                    true => "Why dismiss it? Enter dismisses it · Esc leaves it as it was",
                    false => {
                        "Enter saves · Shift+Enter breaks the line · Esc keeps a draft · \
                         Ctrl+Shift+Del discards"
                    }
                }
                .into(),
            ),
            (DiffRow::General, _) => DetailRow::Hunk {
                context: "General comments".into(),
                number: 0,
            },
            (DiffRow::Outdated(None), _) => DetailRow::Hunk {
                context: match (self.outdated.is_empty(), self.plain) {
                    (true, _) => OFF_DIFF,
                    (false, true) => "Comments on lines no longer in the file",
                    (false, false) => "Comments on lines no longer in the diff",
                }
                .into(),
                number: 0,
            },
            (DiffRow::Outdated(Some(c)), _) => {
                let Some(comment) = self.review.comments.get(c) else {
                    return blank();
                };
                let repo = label_of(&comment.root, ctx);
                DetailRow::Note(format!("{repo} › {}", review::place(comment)))
            }
            _ => blank(),
        }
    }

    /// How diff row `r` is marked: the cursor on it or in its range, the
    /// range's first or last row (of those lit, not a header), a comment
    /// on it.
    fn row_mark(&self, r: usize) -> RowMark {
        let noted = match self.rows.get(r) {
            Some(&(DiffRow::Line(k, f, h, l) | DiffRow::Wrap(k, f, h, l, _))) => {
                self.noted.contains(&(k, f, h, l))
            }
            _ => false,
        };
        let Some(c) = &self.cursor else {
            return RowMark {
                noted,
                ..RowMark::default()
            };
        };
        // Down to the last row of the last line, on as many as it takes.
        let end = c.row.max(c.from);
        let range = c.row.min(c.from)..=end + self.part_count(end) - 1;
        let lit = |r: &usize| {
            !matches!(
                self.rows.get(*r),
                Some(DiffRow::Repo(_) | DiffRow::File(..)) | None
            )
        };
        RowMark {
            selected: range.contains(&r),
            top: range.clone().find(lit) == Some(r),
            bottom: range.rev().find(lit) == Some(r),
            noted,
        }
    }

    /// What can be decided of the finding the cursor is on, as its first
    /// row's buttons say it (the footer lists them too); none off one.
    pub fn finding_buttons(&self, permits: &Permits) -> Vec<Hint> {
        use ReposButton as B;
        let hint = |button: B| Hint {
            button,
            label: button.label().into(),
            key: key_name(button).into(),
            disabled: None,
            style: Default::default(),
        };
        // On the user's comment on one, what is done is to that comment.
        let Some((c, flag)) = self.finding_here().filter(|_| self.note_here().is_none()) else {
            return Vec::new();
        };
        let keyed = |button: B, key: &str| Hint {
            key: key.into(),
            label: decide_label(flag.of, flag.pr, button, flag.state),
            ..hint(button)
        };
        let words = review_items::words_in(flag.of, flag.pr);
        let choices = match flag.state {
            // Frozen, it is only read: nothing on it would be taken.
            _ if flag.frozen.is_some() => Vec::new(),
            FindingState::Fix if flag.yours => vec![
                Hint {
                    label: words.edit_own.into(),
                    ..keyed(B::Comment, chord(DiffKey::Button(B::Comment)))
                },
                Hint {
                    label: "Delete".into(),
                    ..keyed(B::DismissFinding, chord(DiffKey::Delete))
                },
            ],
            _ if flag.yours => Vec::new(),
            // A question is accepted by answering it.
            FindingState::Open if flag.unanswered => {
                vec![keyed(B::DismissFinding, chord(DiffKey::Delete))]
            }
            FindingState::Open => {
                vec![
                    keyed(B::FixFinding, chord(DiffKey::Fix)),
                    keyed(B::DismissFinding, chord(DiffKey::Delete)),
                ]
            }
            FindingState::Fix => {
                vec![
                    keyed(B::ReopenFinding, chord(DiffKey::Fix)),
                    keyed(B::DismissFinding, chord(DiffKey::Delete)),
                ]
            }
            FindingState::Dismissed => {
                vec![
                    keyed(B::FixFinding, chord(DiffKey::Fix)),
                    keyed(B::ReopenFinding, chord(DiffKey::Delete)),
                ]
            }
            // Kept by Build as it is: the user can send it again or let it go.
            FindingState::Kept => {
                vec![
                    keyed(B::FixFinding, chord(DiffKey::Fix)),
                    keyed(B::DismissFinding, chord(DiffKey::Delete)),
                ]
            }
            FindingState::Sent | FindingState::Fixed | FindingState::Posted => Vec::new(),
        };
        // What the user can say of a reviewer's finding.
        let say = (!flag.yours && Self::note_refused(flag, permits).is_none()).then(|| {
            // With a comment it edits that, in the same place.
            let comment = Some(Hint {
                label: match (self.has_note(c), flag.unanswered) {
                    (false, true) => "Answer".into(),
                    (false, false) => B::Comment.label().into(),
                    (true, true) => "Edit answer".into(),
                    (true, false) => "Edit comment".into(),
                },
                ..keyed(B::Comment, chord(DiffKey::Button(B::Comment)))
            });
            // A dismissed finding's fix waits for it to be reopened.
            let fix = review_items::editable(flag.of, &flag.id, flag.state)
                .is_ok()
                .then(|| Hint {
                    label: words.edit.into(),
                    ..keyed(B::EditFix, chord(DiffKey::Button(B::EditFix)))
                });
            comment.into_iter().chain(fix)
        });
        // In its card's order on the stage's page: the decision, what
        // the user says of it, then refusing it.
        let (refuse, mut want): (Vec<Hint>, Vec<Hint>) =
            choices.into_iter().partition(|h| h.key == "Del");
        // Where its fix was made, to see.
        if flag.fixed_in.is_some() {
            want.push(Hint {
                label: SHOW_FIX.into(),
                ..keyed(B::ShowCommit, chord(DiffKey::FixCommit))
            });
        }
        want.into_iter()
            .chain(say.into_iter().flatten())
            .chain(refuse)
            .collect()
    }

    /// The buttons on the diff rows in view, `shown` (by index among
    /// them): writing a comment on the cursor's lines, at the cursor; the
    /// comment being written kept, dropped or deleted, under it.
    fn row_buttons(&self, shown: &[usize], permits: &Permits) -> Vec<(usize, Hint)> {
        use ReposButton as B;
        let at = |r: usize| shown.iter().position(|&x| x == r);
        let hint = |button: B| Hint {
            button,
            label: button.label().into(),
            key: key_name(button).into(),
            disabled: None,
            style: Default::default(),
        };
        // Copying is all a read-only diff offers, on the cursor's line.
        if permits.comment.is_err() {
            let Some(cursor) = self
                .cursor
                .as_ref()
                .filter(|c| self.line_at(c.row).is_some())
            else {
                return Vec::new();
            };
            let last = cursor.row + self.part_count(cursor.row) - 1;
            return (at(last).or_else(|| at(cursor.row)).into_iter())
                .map(|i| (i, hint(B::CopyLines)))
                .collect();
        }
        if self.editing.is_some() {
            let Some(i) = self
                .rows
                .iter()
                .position(|r| matches!(r, DiffRow::EditorHint { .. }))
                .and_then(at)
            else {
                return Vec::new();
            };
            return self.editor_buttons().into_iter().map(|h| (i, h)).collect();
        }
        // Every hunk's header in view puts the hunk back: no key does
        // that, R putting back the change at the caret.
        let hunk = Hint {
            key: String::new(),
            ..hint(B::Restore)
        };
        let mut buttons: Vec<(usize, Hint)> = shown
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(self.rows.get(**r), Some(DiffRow::Hunk(..))))
            .map(|(i, _)| (i, hunk.clone()))
            .collect();
        let Some(cursor) = &self.cursor else {
            return buttons;
        };
        // On the user's comment on a finding, what can be done to it.
        if let Some((c, flag)) = self.note_here() {
            let first = self.find_row(&RowKey::Comment(c)).and_then(at);
            if let (Some(i), None) = (first, Self::note_refused(flag, permits)) {
                let edit = Hint {
                    label: "Edit".into(),
                    ..hint(B::Comment)
                };
                let delete = Hint {
                    key: "Del".into(),
                    ..hint(B::DeleteComment)
                };
                buttons.push((i, edit));
                buttons.push((i, delete));
            }
            return buttons;
        }
        // On a finding, what can be decided of it, on its first row.
        if let Some((c, _)) = self.finding_here() {
            if let Some(i) = self.find_row(&RowKey::Comment(c)).and_then(at) {
                buttons.extend(self.finding_buttons(permits).into_iter().map(|h| (i, h)));
            }
            return buttons;
        }
        // Under the line's last row: it covers text less there, and rows
        // of a line on many are what the chips would hide.
        let last = cursor.row + self.part_count(cursor.row) - 1;
        if let Some(i) = at(last).or_else(|| at(cursor.row)) {
            buttons.extend(self.cursor_buttons(permits).into_iter().map(|h| (i, h)));
        }
        buttons
    }

    /// The buttons of the comment being written, under it: keep it (or
    /// dismiss the finding it gives the reason for), drop it, delete it.
    pub(crate) fn editor_buttons(&self) -> Vec<Hint> {
        use ReposButton as B;
        let Some(editing) = &self.editing else {
            return Vec::new();
        };
        let hint = |button: B| Hint {
            button,
            label: button.label().into(),
            key: key_name(button).into(),
            disabled: None,
            style: Default::default(),
        };
        if editing.dismiss.is_some() {
            let dismiss = Hint {
                key: "Enter".into(),
                label: review_items::words(self.editing_of()).refuse_verb.into(),
                ..hint(B::DismissFinding)
            };
            return vec![dismiss, hint(B::DiscardComment)];
        }
        let mut buttons = vec![hint(B::SaveComment), hint(B::DiscardComment)];
        // A first comment on a finding has nothing to delete.
        let on = editing.at.and_then(|c| self.review.comments.get(c));
        let new_note = editing.note_on.is_some() && !on.is_some_and(is_note);
        if editing.at.is_some() && !new_note {
            buttons.push(hint(B::DeleteComment));
        }
        buttons
    }

    /// The buttons on a page card of the diff's `rows`, by index among
    /// them: those the review puts on the same rows.
    pub(crate) fn card_buttons(
        &self,
        rows: std::ops::Range<usize>,
        permits: &Permits,
    ) -> Vec<(usize, Hint)> {
        self.row_buttons(&rows.collect::<Vec<_>>(), permits)
    }

    /// What can be done to the lines at the cursor, picked and with no
    /// comment there: comment on them, copy them, put them back. A file's
    /// page shows them on its caret's block too.
    pub(crate) fn cursor_buttons(&self, permits: &Permits) -> Vec<Hint> {
        use ReposButton as B;
        let Some(cursor) = &self.cursor else {
            return Vec::new();
        };
        let picked = self.cursor_lines().map_or(0, |(_, _, l)| l.len());
        if picked == 0 || self.comment_at(cursor.row).is_some() {
            return Vec::new();
        }
        let hint = |button: B| Hint {
            button,
            label: button.label().into(),
            key: key_name(button).into(),
            disabled: None,
            style: Default::default(),
        };
        // Over several lines they say how many: what the frame round
        // them is for.
        let many = |button: B, what: &str| Hint {
            label: match picked {
                1 => button.label().into(),
                n => format!("{what} {n} lines"),
            },
            ..hint(button)
        };
        let mut buttons = Vec::new();
        if permits.own_comment.is_ok() {
            buttons.push(many(B::Comment, "Comment on"));
        }
        buttons.push(many(B::CopyLines, "Copy"));
        if self.changed_row(cursor.row) {
            buttons.push(hint(B::Restore));
        }
        buttons
    }

    /// Whether diff row `r` is an added or removed line.
    fn changed_row(&self, r: usize) -> bool {
        let Some(&DiffRow::Line(k, f, h, l)) = self.rows.get(r) else {
            return false;
        };
        self.diff_file(k, f)
            .is_some_and(|(_, file)| file.hunks[h].lines[l].kind != LineKind::Context)
    }

    /// The button dropping the comments on lines gone (after a commit,
    /// say) on their own, with the row heading them: none while there
    /// are none.
    pub(crate) fn outdated_button(&self) -> Option<(usize, Hint)> {
        if self.outdated.is_empty() {
            return None;
        }
        let row = (self.rows.iter()).position(|r| matches!(r, DiffRow::Outdated(None)))?;
        Some((row, self.drop_hint()))
    }

    /// The button dropping the comments on lines gone, wherever it goes.
    pub(crate) fn drop_hint(&self) -> Hint {
        Hint {
            button: ReposButton::DropOutdated,
            label: format!("Drop {} outdated", self.outdated.len()),
            key: String::new(),
            disabled: None,
            style: Default::default(),
        }
    }

    /// The title row's button copying the review, while there is one.
    fn title_buttons(&self) -> Vec<Hint> {
        let hint = |button: ReposButton, label: String| Hint {
            button,
            label,
            key: String::new(),
            disabled: None,
            style: Default::default(),
        };
        let mut buttons = Vec::new();
        // With one comment there is nowhere else to go: ] and [ still work.
        if let Some(noun) = self
            .comments_to_visit()
            .filter(|_| self.comment_order.len() > 1)
        {
            buttons.push(hint(ReposButton::PrevComment, format!("Previous {noun}")));
            buttons.push(hint(ReposButton::NextComment, format!("Next {noun}")));
        }
        let label = match self.review.own() {
            0 => return buttons,
            1 => "Copy 1 comment".to_owned(),
            n => format!("Copy {n} comments"),
        };
        buttons.push(hint(ReposButton::CopyReview, label));
        buttons.extend(self.outdated_button().map(|(_, b)| b));
        buttons.push(hint(
            ReposButton::ClearReview,
            ReposButton::ClearReview.label().into(),
        ));
        buttons
    }

    /// What the sheet asking whether to delete the review (only those on
    /// lines gone, when `outdated`) says: its title, and a line per file
    /// with comments.
    pub fn clear_sheet(&self, ctx: &Ctx, outdated: bool) -> (String, Vec<(String, String, Tone)>) {
        let mut files: BTreeMap<(String, &str), usize> = BTreeMap::new();
        let taken = (self.review.comments.iter().enumerate())
            .filter(|(_, c)| c.flag.is_none())
            .filter(|(c, _)| !outdated || self.outdated.contains(c));
        for (_, c) in taken {
            *files
                .entry((label_of(&c.root, ctx), c.path.as_str()))
                .or_default() += 1;
        }
        let lines = files
            .into_iter()
            .map(|((repo, path), n)| (repo, format!("{path}: {}", comments(n)), Tone::Warning))
            .collect();
        let title = match outdated {
            true => format!(
                "Delete the {} on lines no longer in the {}?",
                comments(self.outdated.len()),
                if self.plain { "file" } else { "diff" }
            ),
            false => {
                let n = self.review.own();
                format!("Delete the review's {} for good?", comments(n))
            }
        };
        (title, lines)
    }

    /// How many review comments are on lines no longer in the diff.
    pub fn outdated_count(&self) -> usize {
        self.outdated.len()
    }

    /// Delete the review comments on lines no longer in the diff (and the
    /// edit of one of them).
    pub fn drop_outdated(&mut self, sections: &[Section]) {
        let gone = std::mem::take(&mut self.outdated);
        if self
            .editing
            .as_ref()
            .is_some_and(|e| e.at.is_some_and(|c| gone.contains(&c)))
        {
            self.editing = None;
        }
        let mut c = 0;
        self.review.comments.retain(|_| {
            c += 1;
            !gone.contains(&(c - 1))
        });
        // The comment being edited is one up for each dropped before it.
        if let Some(Editing { at: Some(at), .. }) = &mut self.editing {
            *at -= gone.iter().filter(|&&g| g < *at).count();
        }
        self.review_dirty = true;
        self.cursor = None;
        self.rebuild(sections);
    }

    /// The diff row shown as row `i` of the detail pane.
    pub(crate) fn detail_row_at(&self, i: usize, ctx: &Ctx) -> Option<usize> {
        let (sticky, range, _) = self.diff_shown(ctx.page);
        let r = match sticky {
            Some(head) if i == 0 => head,
            Some(_) => range.start + i - 1,
            None => range.start + i,
        };
        (r < range.end || Some(r) == sticky).then_some(r)
    }

    /// Tell the host the cursor went to the checkout or file diff row
    /// `r` is in, for it to select it too, the diff staying where it is.
    pub(crate) fn select_diff_row(&mut self, r: usize, _ctx: &Ctx) {
        let moved = match self.rows.get(r) {
            Some(DiffRow::Repo(k) | DiffRow::Reading(k)) => match self.roots.get(*k) {
                Some(root) => Moved::Section(root.clone()),
                None => return,
            },
            _ => match self.diff_path(r) {
                Some((root, path)) => Moved::File(root, path),
                None => return,
            },
        };
        self.signals.moved = Some(moved);
    }

    /// Check the file diff row `r` is in, or uncheck it, as the host
    /// does.
    fn toggle_diff_file(&mut self, r: usize, ctx: &Ctx) -> Option<Outcome> {
        ctx.check?;
        let (root, path) = self.diff_path(r)?;
        Some(Outcome::Toggle { root, path })
    }

    /// Fold the file diff row `r` is in, or unfold it, its header staying
    /// where it shows (at the top when out of view): what is under the
    /// pointer then is still that header.
    fn fold_diff_file(&mut self, r: usize, fold: bool, ctx: &Ctx) {
        let Some((root, path)) = self.diff_path(r) else {
            return;
        };
        let page = ctx.page.max(1);
        let at = self
            .file_head(r)
            .and_then(|h| self.shown_at(h, page))
            .unwrap_or(0.0);
        let key = (root.clone(), path.clone());
        if fold {
            self.folded.insert(key);
        } else {
            self.folded.remove(&key);
        }
        self.build_rows(ctx.sections, None);
        if let Some(head) = self.header_row(&root, Some(&path)) {
            self.show_at(head, at, page);
        }
    }

    /// Show the long file whose last row shown is diff row `r` whole;
    /// whether it was that row.
    fn show_whole(&mut self, r: usize, ctx: &Ctx) -> bool {
        if !matches!(self.rows.get(r), Some(DiffRow::More(..))) {
            return false;
        }
        let Some(key) = self.diff_path(r) else {
            return false;
        };
        self.whole.insert(key);
        self.build_rows(ctx.sections, self.diff_anchor());
        true
    }

    /// Scroll the diff to the next file's header (`by` 1) or the one
    /// before (-1), selecting it in the tree.
    fn jump_file(&mut self, by: i64, ctx: &Ctx) {
        let (_, range) = self.diff_window(ctx.page);
        let first = range.start;
        let is_file = |r: &DiffRow| matches!(r, DiffRow::File(..));
        let to = if by > 0 {
            (first + 1..self.rows.len()).find(|&r| is_file(&self.rows[r]))
        } else {
            (0..first).rev().find(|&r| is_file(&self.rows[r]))
        };
        if let Some(to) = to {
            let last = self.diff_last(ctx.page);
            self.scroll.jump(to.min(last) as f64);
            self.set_cursor(to, None);
            self.select_diff_row(to, ctx);
        }
    }

    /// A double click on row `i` of the detail pane: on a comment or a
    /// finding, all its rows selected, for Ctrl+C or `y` to copy what it
    /// says; elsewhere the file there opened in Zed (`open_diff_row`).
    pub fn open_detail_row(&mut self, i: usize, ctx: &Ctx) -> Option<Outcome> {
        let r = self.detail_row_at(i, ctx)?;
        if let Some(c) = self.comment_at(r) {
            let rows = (0..self.rows.len()).filter(|&r| self.comment_at(r) == Some(c));
            let (first, last) = rows.fold((r, r), |(a, b), r| (a.min(r), b.max(r)));
            self.leave_visual();
            self.set_cursor(last, Some(first));
            return None;
        }
        self.open_diff_row(r)
    }

    /// Open the file diff row `r` is in in Zed: at a line's own (at the
    /// caret's char, the cursor on it), at the first of a hunk, at a
    /// comment's last; at none on its header, Zed putting it where it was.
    fn open_diff_row(&self, r: usize) -> Option<Outcome> {
        let r = self.owner(r);
        let row = *self.rows.get(r)?;
        let (k, f) = row.file()?;
        let (root, file) = self.diff_file(k, f)?;
        let at = match row {
            DiffRow::Line(_, _, h, l) => {
                let line = &file.hunks[h].lines[l];
                let col = (line.kind != LineKind::Removed)
                    .then(|| self.caret().filter(|&(row, _)| row == r))
                    .flatten()
                    .map(|(_, col)| col);
                Some(Position {
                    line: line.number,
                    col,
                })
            }
            DiffRow::CommentHead { c, .. } | DiffRow::Comment { c, .. } => {
                let comment = self.review.comments.get(c);
                let line = comment.and_then(|c| c.lines.last()).map(|q| q.number);
                line.map(|line| Position { line, col: None })
            }
            DiffRow::Hunk(_, _, h) => file.hunks[h].lines.first().map(|l| Position {
                line: l.number,
                col: None,
            }),
            _ => None,
        };
        Some(Outcome::OpenInZed {
            root: root.to_path_buf(),
            paths: vec![file.path.clone()],
            at: at.filter(|_| file.code != 'D'),
        })
    }

    /// The row Enter (and `g` Space) opens in Zed: the cursor's, else the
    /// first line in view of the file at the top, else its header.
    fn open_target(&self, page: usize) -> Option<usize> {
        if let Some(cursor) = &self.cursor {
            return Some(cursor.row);
        }
        let head = self.current_file(page)?;
        let (_, range) = self.diff_window(page);
        let file = self.rows[head].file();
        let line = range
            .clone()
            .find(|&r| matches!(self.rows[r], DiffRow::Line(..)) && self.rows[r].file() == file);
        Some(line.unwrap_or(head))
    }

    /// Ctrl+click on row `i` of the detail pane: the cursor there (the
    /// caret on the char pressed), and its code opened in Zed there; a
    /// file's header opens the file. A comment isn't edited.
    pub fn goto_detail_row(&mut self, i: usize, ctx: &Ctx) -> Option<Outcome> {
        self.rewrap(ctx);
        let shown = self.detail_row_at(i, ctx);
        let col = (self.pointer_char)
            .filter(|&(j, _)| j == i)
            .map(|(_, col)| shown.map_or(col, |r| self.line_col(r, col)));
        if self.editing.is_some() {
            let key = shown.and_then(|r| self.row_key(r));
            self.save_comment(ctx);
            let r = key.and_then(|k| self.find_row(&k))?;
            return self.goto_row(r, col, ctx);
        }
        self.goto_row(shown?, col, ctx)
    }

    /// The cursor on diff row `r`, the caret on char `col` of its line
    /// when pressed there; and its code opened in Zed.
    fn goto_row(&mut self, r: usize, col: Option<usize>, ctx: &Ctx) -> Option<Outcome> {
        self.signals.focus = true;
        self.leave_visual();
        self.set_cursor(r, None);
        if let (Some(col), Some(c)) = (col, &mut self.cursor) {
            c.col = col;
        }
        self.select_diff_row(r, ctx);
        self.open_diff_row(r)
    }

    /// A key while the diff has the keyboard; `None` when it isn't one of
    /// its own. The arrows, the pages, Home and End move its cursor (with
    /// Shift reaching its range further), Alt+Up/Down go to the file
    /// before or after, and for the
    /// cursor's file (else the one at the top) Space checks it, Left and
    /// Right fold and unfold it (off a line, where they move the caret),
    /// and Enter opens it in Zed at the cursor's
    /// line and caret (else the first line in view; `open_target`). C comments on the cursor's lines, or
    /// edits the comment it is on; Delete deletes that. `j` and `k` move
    /// the cursor as Down and Up do, and some letters its caret
    /// (`caret_key`).
    fn detail_press(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        ctx: &Ctx,
    ) -> Option<Option<Outcome>> {
        let page = ctx.page.max(1);
        let plain = !(mods.ctrl || mods.alt || mods.logo || mods.shift);
        let shift = mods.shift && !(mods.ctrl || mods.alt || mods.logo);
        let only_ctrl = mods.ctrl && !(mods.alt || mods.logo || mods.shift);
        // The cursor's moves, the keypad's too: F1 says them with its
        // host's (`repos::MOVES_F1`) and as `MORE_F1`.
        let by = match sym {
            // Ctrl+J and Ctrl+K move as Down and Up do, in every list.
            Keysym::j | Keysym::J if only_ctrl => 1,
            Keysym::k | Keysym::K if only_ctrl => -1,
            _ if !(plain || shift) => 0,
            Keysym::Down | Keysym::KP_Down => 1,
            Keysym::Up | Keysym::KP_Up => -1,
            Keysym::j if plain => 1,
            Keysym::k if plain => -1,
            Keysym::Page_Down | Keysym::KP_Page_Down => page as i64,
            Keysym::Page_Up | Keysym::KP_Page_Up => -(page as i64),
            Keysym::Home | Keysym::KP_Home => i64::MIN,
            Keysym::End | Keysym::KP_End => i64::MAX,
            _ => 0,
        };
        if by != 0 {
            let lines = self.visual == Some(vim::Visual::Lines);
            self.move_cursor(by, shift || lines, ctx);
            return Some(None);
        }
        if self.caret_key(mods, sym, typed, ctx) {
            return Some(None);
        }
        use ReposButton as B;
        let key = (key_table::press(DIFF_KEYS, &(), mods, unpad(sym)))
            .or_else(|| key_table::press(HOST_KEYS, &(), mods, sym));
        match key {
            Some(DiffKey::File(by)) => self.jump_file(by, ctx),
            Some(DiffKey::Check) => {
                let head = self.current_file(page);
                return Some(head.and_then(|head| self.toggle_diff_file(head, ctx)));
            }
            Some(DiffKey::Open) => {
                let r = self.open_target(page)?;
                if self.show_whole(r, ctx) {
                    return Some(None);
                }
                return Some(self.open_diff_row(r));
            }
            Some(DiffKey::Button(B::Comment)) if ctx.permits.comment.is_err() => {
                return Some(ctx.permits.comment.err().map(Outcome::Notice));
            }
            Some(DiffKey::Button(B::Comment)) => self.comment_here(ctx),
            // A whole file's comment is a page's.
            Some(DiffKey::Button(B::CommentFile)) if self.plain && ctx.permits.comment.is_err() => {
                return Some(ctx.permits.comment.err().map(Outcome::Notice));
            }
            Some(DiffKey::Button(B::CommentFile)) if self.plain => self.comment_file(ctx),
            Some(DiffKey::Delete) => {
                if !self.dismiss_finding(ctx) {
                    self.delete_comment(ctx);
                }
            }
            Some(DiffKey::Fix) if self.fix_finding() => {}
            Some(DiffKey::FixCommit) => return Some(Some(self.fix_commit())),
            Some(DiffKey::Button(B::EditFix)) if self.edit_fix(&ctx.permits) => {}
            // The arrows fold the file, off a line (`caret_key` moved on
            // one).
            None if plain && matches!(unpad(sym), Keysym::Left | Keysym::Right) => {
                // A page has no header to find it again by.
                if !self.plain
                    && let Some(head) = self.current_file(page)
                {
                    self.fold_diff_file(head, unpad(sym) == Keysym::Left, ctx);
                }
            }
            _ => return None,
        }
        Some(None)
    }

    /// The checkouts whose diff wants reading: those with changes not
    /// read yet, or read again since.
    pub fn diffs_wanted(&self, ctx: &Ctx) -> Vec<PathBuf> {
        ctx.sections
            .iter()
            .filter(|i| !i.changes.is_empty())
            .filter(|i| self.wanted.contains(i.root) || !self.diffs.contains_key(i.root))
            .map(|i| i.root.to_path_buf())
            .collect()
    }

    /// The read of the checkout at `root` is asked for (or will be, once
    /// the one under way is in): no longer wanted.
    pub fn asked(&mut self, root: &Path) {
        self.wanted.remove(root);
    }

    /// What the diff shown of the checkout at `root` was read from.
    pub fn seen(&self, root: &Path) -> Option<&Seen> {
        self.diffs.get(root)?.0.as_ref()
    }

    /// A file of the checkout at `root` was edited from the diff: its diff
    /// wants reading again now, the other checkouts' not, without waiting
    /// for Git status to be read again.
    pub fn reread(&mut self, root: &Path) {
        self.wanted.insert(root.to_path_buf());
    }

    /// A checkout's diff came back, its files in the order to show them,
    /// read from `seen`: kept unless the checkout is gone or clean; the
    /// diff stays on what it showed.
    pub fn set_diffs(
        &mut self,
        root: PathBuf,
        seen: Option<Seen>,
        files: Vec<FileDiff>,
        ctx: &Ctx,
    ) {
        let items = ctx.sections;
        let wanted = items
            .iter()
            .any(|i| i.root == root && !i.changes.is_empty());
        if !wanted {
            return;
        }
        let anchor = self.diff_anchor();
        self.wanted.remove(&root);
        self.diffs.insert(root.clone(), (seen, files));
        self.cols = ctx.cols;
        self.build_rows(items, anchor);
        self.caret_placed(&root, ctx);
    }

    /// The checkouts' changes were read again: diffs of those gone or
    /// clean are dropped, the others read again (still shown meanwhile),
    /// and the rows worked out again where they stood.
    pub fn refresh(&mut self, ctx: &Ctx) {
        self.cols = ctx.cols;
        let items = ctx.sections;
        let anchor = self.diff_anchor();
        let changed = |root: &Path, path: &str| {
            items
                .iter()
                .find(|i| i.root == root)
                .is_some_and(|i| i.changes.iter().any(|c| c.path == path))
        };
        let dirty = |root: &Path| {
            items
                .iter()
                .any(|i| i.root == root && !i.changes.is_empty())
        };
        self.diffs.retain(|root, _| dirty(root));
        self.folded.retain(|(root, path)| changed(root, path));
        self.whole.retain(|(root, path)| changed(root, path));
        self.forget_caret(|root| !dirty(root));
        self.wanted = (items.iter())
            .filter(|i| !i.changes.is_empty())
            .map(|i| i.root.to_path_buf())
            .collect();
        self.build_rows(items, anchor);
    }

    /// Work the rows out again where they stand, as what they show
    /// changed (the files read in another order, say).
    pub fn rebuild(&mut self, sections: &[Section]) {
        self.build_rows(sections, self.diff_anchor());
    }

    /// Put the files of the diff read of the checkout at `root` in the
    /// order `rank` gives them.
    pub fn order_files(&mut self, root: &Path, rank: impl Fn(&str) -> usize) {
        if let Some((_, files)) = self.diffs.get_mut(root) {
            files.sort_by_key(|f| rank(&f.path));
        }
    }

    /// Delete every review comment, and the one being written.
    pub fn clear_review(&mut self, sections: &[Section]) {
        // The findings aren't the user's: they stay.
        self.review.comments.retain(|c| c.flag.is_some());
        self.review_dirty = true;
        self.editing = None;
        self.cursor = None;
        self.rebuild(sections);
    }

    /// Where the cursor went since the host last asked, and whether the
    /// diff took the keyboard: for a host following only those, the rest of
    /// the signals left for `take_signals`.
    pub fn take_followed(&mut self) -> (Option<Moved>, bool) {
        let focus = std::mem::take(&mut self.signals.focus);
        (self.signals.moved.take(), focus)
    }

    /// What the host follows since it last took them.
    pub fn take_signals(&mut self) -> Signals {
        std::mem::take(&mut self.signals)
    }

    /// The diff, scrolled: of a long diff only the page is copied.
    pub fn view(&self, ctx: &Ctx) -> DetailView {
        let page = ctx.page.max(1);
        let (sticky, range, part) = self.diff_shown(page);
        let mut rows: Vec<DetailRow> = sticky
            .iter()
            .map(|&h| self.diff_row_view(h, true, ctx))
            .collect();
        rows.extend(range.clone().map(|r| self.diff_row_view(r, false, ctx)));
        let shown: Vec<usize> = sticky.into_iter().chain(range.clone()).collect();
        let mut marks: Vec<RowMark> = shown.iter().map(|&r| self.row_mark(r)).collect();
        // By the line's chars: what falls on each of its rows.
        let found_on = |r: usize| match self.part_of(r) {
            Some(part) => (self.found_on(self.owner(r)).into_iter())
                .filter_map(|(hit, gone_to)| Some((in_part(&hit, &part)?, gone_to)))
                .collect(),
            None => self.found_on(r),
        };
        let mut found: Vec<_> = shown.iter().map(|&r| found_on(r)).collect();
        let mut row_buttons = self.row_buttons(&shown, &ctx.permits);
        let line_h = crate::chrome::repos_detail_line(ctx.density);
        let pin = |h| self.diff_pin(h, page, line_h);
        let (pin, stuck) = sticky.map_or((0.0, false), pin);
        if self.rows.is_empty() && !ctx.sections.is_empty() {
            rows = vec![DetailRow::Text(detail_line(ctx.empty, DiffTone::Plain))];
            marks.clear();
            found.clear();
            row_buttons.clear();
        }
        let caret = self.caret().and_then(|(r, col)| {
            let row = self.part_row(r, col);
            let i = shown.iter().position(|&s| s == row)?;
            let col = col - self.part_of(row).map_or(0, |part| part.start);
            matches!(rows.get(i)?, DetailRow::Line(_)).then_some((i, col))
        });
        let mut word = caret.and_then(|(i, col)| {
            if let Some(part) = shown.get(i).and_then(|&r| self.part_of(r)) {
                let text = self.line_text(self.owner(shown[i]))?;
                let word = find::word_at(text, part.start + col)?;
                return Some((i, in_part(&word, &part)?));
            }
            match rows.get(i)? {
                DetailRow::Line(line) => Some((i, find::word_at(&line.text, col)?)),
                _ => None,
            }
        });
        // The line numbers, as wide as the widest in view.
        let widest = rows
            .iter()
            .filter_map(|row| match row {
                DetailRow::Line(line) => Some(line.number.max(line.old)),
                _ => None,
            })
            .max();
        let gutter = widest.map_or(0, |n| match self.plain {
            true => self.plain_digits(),
            false => n.to_string().len().max(2),
        });
        // The caret's line too long for the row: shown from a char on that
        // keeps the caret in view, a few chars from the edge.
        // (A page wraps its lines instead.)
        let owners: Vec<usize> = shown.iter().map(|&r| self.owner(r)).collect();
        let mut chosen: Vec<_> = (self.chosen(&owners).into_iter())
            .filter_map(|(i, chars)| match self.part_of(shown[i]) {
                Some(part) => Some((i, in_part(&chars, &part)?)),
                None => Some((i, chars)),
            })
            .collect();
        let mut caret = caret;
        let room = crate::chrome::diff_line_room(ctx.cols, gutter, self.plain);
        let skipped = caret.filter(|_| !self.plain).and_then(|(i, col)| {
            let skip = (col + CARET_ROOM).checked_sub(room).filter(|&n| n > 0)?;
            let DetailRow::Line(line) = &mut rows[i] else {
                return None;
            };
            skip_chars(line, skip);
            let shift = |r: &mut Range<usize>| {
                *r = r.start.saturating_sub(skip)..r.end.saturating_sub(skip);
            };
            found[i].iter_mut().for_each(|(r, _)| shift(r));
            chosen
                .iter_mut()
                .filter(|(j, _)| *j == i)
                .for_each(|(_, r)| shift(r));
            word.iter_mut()
                .filter(|(j, _)| *j == i)
                .for_each(|(_, r)| shift(r));
            caret = Some((i, col - skip));
            Some((i, skip))
        });
        DetailView {
            tab: DetailTab::Diff,
            title: self.title(ctx),
            search: self.search_bar(ctx),
            found,
            chosen,
            caret,
            word,
            gutter,
            plain: self.plain,
            skipped,
            ticks: match self.search.is_some() {
                true => self.search_ticks(),
                false => self.comment_ticks(),
            },
            rows,
            sticky: sticky.is_some(),
            marks,
            title_buttons: self.title_buttons(),
            row_buttons,
            part,
            over: self.scroll.overscroll(),
            pin,
            stuck,
            first: range.start,
            total: self.rows.len(),
            focused: ctx.keys == Keys::Diff,
        }
    }

    /// A key for the diff, in the order they are tried: the search's while
    /// it has the keyboard, Ctrl+Shift+F opening it from anywhere; with
    /// the diff's, the comment being written's, then (held while a cut
    /// waits for the diff to be read again) vim's; `n` and `N` going round
    /// what the search found; with the diff's, `/` opening the search;
    /// `*` and `#` searching the word at the caret; then the diff's own
    /// (`detail_press`). `None` when it isn't one of them: the host's.
    pub fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        ctx: &Ctx,
    ) -> Option<Option<Outcome>> {
        let outcome = self.any_key(mods, sym, typed, ctx);
        match outcome {
            Some(Some(o)) => Some(Some(match ctx.permits.refuses(&o) {
                Some(why) => Outcome::Notice(why),
                None => o,
            })),
            outcome => outcome,
        }
    }

    /// `key`, read-only or not.
    fn any_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        ctx: &Ctx,
    ) -> Option<Option<Outcome>> {
        if sym.is_modifier_key() {
            return None;
        }
        self.rewrap(ctx);
        // Any key but Del lets an armed comment be.
        if !matches!(sym, Keysym::Delete | Keysym::KP_Delete) {
            self.delete_armed = None;
        }
        if self.search_has_keys(ctx) {
            return Some(self.search_key(mods, sym, typed, ctx));
        }
        // Ctrl+Shift+F from anywhere; Ctrl+F with the diff's keys.
        let in_diff = ctx.keys == Keys::Diff;
        if let Some(from) = key_table::press(FIND_KEYS, &(), mods, sym)
            && (from == Find::Anywhere || in_diff)
        {
            self.open_search(ctx);
            return Some(None);
        }
        if self.editing.is_some() && in_diff {
            return Some(self.editor_key(mods, sym, typed, ctx));
        }
        if copy_key(mods, sym) {
            return Some(self.copy(ctx));
        }
        if in_diff && self.hold_key((*mods, sym, typed)) {
            return Some(None);
        }
        if in_diff && let Some(outcome) = self.vim_key(mods, sym, typed, ctx) {
            return Some(outcome);
        }
        if self.search_open_key(mods, sym, ctx) {
            return Some(None);
        }
        let plain = !(mods.ctrl || mods.alt || mods.logo);
        if in_diff && plain && typed == Keysym::slash {
            self.open_search(ctx);
            return Some(None);
        }
        // `*` (`#` back): the word at the caret, as a whole word, with
        // either focus but a field's.
        let star = match typed {
            Keysym::asterisk | Keysym::KP_Multiply => Some(false),
            Keysym::numbersign => Some(true),
            _ => None,
        };
        if ctx.keys != Keys::Field
            && plain
            && let Some(back) = star
        {
            let at = self.caret();
            let found = at.is_some_and(|(row, col)| self.star_search(row, col, back, ctx));
            return Some((!found).then_some(Outcome::Notice("No word at the caret")));
        }
        if in_diff {
            return self.detail_press(mods, sym, typed, ctx);
        }
        None
    }

    /// A click somewhere in the host: on the diff's search, rows or
    /// buttons it acts on them (`None` back for none of those); elsewhere
    /// the search gives the keyboard back and the comment being written
    /// is kept.
    pub fn click(&mut self, hit: ReposHit, ctx: &Ctx) -> Option<Option<Outcome>> {
        self.rewrap(ctx);
        // The search's parts act on it; a click elsewhere gives the
        // keyboard back from it.
        if let ReposHit::Search(part) = hit {
            self.search_click(part, ctx);
            return Some(None);
        }
        if let Some(search) = &mut self.search {
            search.focused = false;
        }
        if hit == ReposHit::Button(ReposButton::CopyReview) {
            return Some(self.copy(ctx));
        }
        if hit == ReposHit::Button(ReposButton::CopyLines) {
            return Some(Some(self.copy_here()));
        }
        if hit == ReposHit::Button(ReposButton::ClearReview) {
            return Some(Some(Outcome::Clear));
        }
        if hit == ReposHit::Button(ReposButton::DropOutdated) {
            return Some(Some(Outcome::ClearOutdated));
        }
        // A hunk's header puts the hunk back; the cursor's row, the change
        // there or the lines selected.
        if let ReposHit::DiffRestore(i) = hit {
            if let Err(why) = ctx.permits.restore {
                return Some(Some(Outcome::Notice(why)));
            }
            let r = self.detail_row_at(i, ctx);
            return Some(match r.map(|r| self.rows[r]) {
                Some(DiffRow::Hunk(..)) => r.and_then(|r| self.restore_hunk(r)),
                _ => self.restore_here(),
            });
        }
        // A click elsewhere than on the comment being written saves it;
        // the diff row clicked found again among the rows without it.
        let diff_row = match hit {
            ReposHit::DiffRow(i) | ReposHit::DiffCheck(i) | ReposHit::DiffFold(i) => {
                self.detail_row_at(i, ctx)
            }
            _ => None,
        };
        let on_editor = diff_row.is_some_and(|r| {
            matches!(
                self.rows[r],
                DiffRow::Editor { .. } | DiffRow::EditorHint { .. }
            )
        });
        if on_editor {
            self.signals.focus = true;
            return Some(None);
        }
        // Going to a comment keeps the one being written, as any click off
        // it does.
        if let ReposHit::Button(button @ (ReposButton::NextComment | ReposButton::PrevComment)) =
            hit
        {
            if self.editing.is_some() {
                self.save_comment(ctx);
            }
            self.signals.focus = true;
            self.leave_visual();
            let by = if button == ReposButton::NextComment {
                1
            } else {
                -1
            };
            self.jump_comment(by, ctx);
            return Some(None);
        }
        // A finding's buttons decide the one the cursor is on; the
        // dismissal's reason is kept by its Dismiss.
        if let ReposHit::Button(button @ (ReposButton::FixFinding | ReposButton::ReopenFinding)) =
            hit
        {
            let dismissed =
                self.finding_here().map(|(_, f)| f.state) == Some(FindingState::Dismissed);
            match (button, dismissed) {
                (ReposButton::ReopenFinding, true) => {
                    self.dismiss_finding(ctx);
                }
                _ => {
                    self.fix_finding();
                }
            }
            return Some(None);
        }
        if hit == ReposHit::Button(ReposButton::ShowCommit) {
            return Some(Some(self.fix_commit()));
        }
        if hit == ReposHit::Button(ReposButton::DismissFinding) {
            self.signals.focus = true;
            match self.editing.as_ref().is_some_and(|e| e.dismiss.is_some()) {
                true => self.submit_comment(ctx),
                false => {
                    self.dismiss_finding(ctx);
                }
            }
            return Some(None);
        }
        // The editor's own buttons act on what it holds.
        if let ReposHit::Button(
            button @ (ReposButton::Comment
            | ReposButton::CommentFile
            | ReposButton::SaveComment
            | ReposButton::DiscardComment
            | ReposButton::DeleteComment
            | ReposButton::EditFix),
        ) = hit
        {
            self.signals.focus = true;
            self.comment_button(button, ctx);
            return Some(None);
        }
        // The char pressed, of the line: its row is gone once rows change.
        let pressed = (self.pointer_char)
            .map(|(j, col)| (j, diff_row.map_or(col, |r| self.line_col(r, col))));
        let key = diff_row.and_then(|r| self.row_key(r));
        if self.editing.is_some() {
            self.save_comment(ctx);
        }
        let diff_row = key.and_then(|k| self.find_row(&k));
        match hit {
            ReposHit::DiffRow(i) => {
                self.signals.focus = true;
                if let Some(r) = diff_row {
                    self.set_cursor(r, None);
                    // On a line, the caret goes to the char pressed.
                    if let (Some((j, col)), Some(c)) = (pressed, &mut self.cursor)
                        && j == i
                    {
                        c.col = col;
                    }
                    self.select_diff_row(r, ctx);
                    // On a comment, it is edited; on a long file's last
                    // row shown, the rest show.
                    if let Some(c) = self.comment_at(r)
                        && (self.review.comments.get(c)).is_some_and(|comment| {
                            match comment.flag.as_ref() {
                                None => true,
                                Some(flag) => {
                                    flag.note && Self::note_refused(flag, &ctx.permits).is_none()
                                }
                            }
                        })
                    {
                        self.edit_comment(c, ctx);
                    }
                    self.show_whole(r, ctx);
                }
                Some(None)
            }
            ReposHit::DiffCheck(_) => {
                let r = diff_row?;
                self.select_diff_row(r, ctx);
                Some(self.toggle_diff_file(r, ctx))
            }
            ReposHit::DiffFold(_) => {
                let r = diff_row?;
                let (root, path) = self.diff_path(r)?;
                let folded = self.folded.contains(&(root, path));
                self.fold_diff_file(r, !folded, ctx);
                Some(None)
            }
            _ => None,
        }
    }

    /// Scroll by `whole` rows (down positive), as far as there are rows.
    pub fn scroll_by(&mut self, whole: i64, ctx: &Ctx) {
        let last = self.diff_last(ctx.page);
        let first = self.scroll.first().min(last);
        let to = (first as i64).saturating_add(whole).clamp(0, last as i64) as usize;
        self.scroll.jump(to as f64);
        self.take_slack(ctx.page);
    }

    /// The rows as a list scrolled.
    pub fn scroll_bounds(&self, ctx: &Ctx) -> Bounds {
        let unit = crate::chrome::repos_detail_line(ctx.density);
        bounds(self.diff_last(ctx.page) + ctx.page.max(1), ctx.page, unit)
    }

    /// Moved by `motion` at `now`.
    pub fn scroll(
        &mut self,
        motion: crate::ui::scroll::Motion,
        now: std::time::Instant,
        ctx: &Ctx,
    ) {
        let b = self.scroll_bounds(ctx);
        self.scroll.apply(motion, now, b);
        self.take_slack(ctx.page);
    }

    /// Moved on to `now` while it moves on its own; whether it still does.
    pub fn scroll_tick(&mut self, now: std::time::Instant, ctx: &Ctx) -> bool {
        if !self.scroll.moving(now) {
            return false;
        }
        let b = self.scroll_bounds(ctx);
        let moving = self.scroll.tick(now, b);
        self.take_slack(ctx.page);
        moving
    }

    /// Stand at row `pos`, to the fraction, as the scrollbar's thumb held
    /// there puts it.
    pub fn stand_at(&mut self, pos: f64, ctx: &Ctx) {
        let b = self.scroll_bounds(ctx);
        self.scroll.jump(pos.clamp(0.0, b.max.max(0.0)));
        self.take_slack(ctx.page);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn its_key_tables_hold_together() {
        key_table::check(DIFF_KEYS, &[()]);
        key_table::check(HOST_KEYS, &[()]);
        key_table::check(EDITOR_KEYS, &[()]);
        key_table::check(FIND_KEYS, &[()]);
        key_table::check(vim::VIM_KEYS, &[()]);
        // The keys a finding's buttons show are the rows'.
        assert_eq!(chord(DiffKey::Fix), "f");
        assert_eq!(chord(DiffKey::Delete), "Del");
        assert_eq!(chord(DiffKey::FixCommit), "Shift+O");
    }

    use crate::git::diff::{Hunk, Line};
    use review::Flag;

    pub(crate) const ROOT: &str = "/w/api";

    fn line(kind: LineKind, number: usize, text: &str) -> Line {
        Line {
            kind,
            text: text.into(),
            raw: None,
            number,
            old: 0,
            words: Vec::new(),
            syntax: Vec::new(),
        }
    }

    /// `a.rs`: `a`, `b` made `c`, `d`.
    fn file() -> FileDiff {
        FileDiff {
            path: "a.rs".into(),
            hunks: vec![Hunk {
                lines: vec![
                    line(LineKind::Context, 1, "a"),
                    line(LineKind::Removed, 2, "b"),
                    line(LineKind::Added, 2, "c"),
                    line(LineKind::Context, 3, "d"),
                ],
                ..Hunk::default()
            }],
            ..FileDiff::default()
        }
    }

    /// A comment on `a.rs`, on the line saying `on` (none: the whole file).
    pub(crate) fn comment(
        on: Option<(LineKind, usize, &str)>,
        text: &str,
        flag: Option<Flag>,
    ) -> Comment {
        Comment {
            root: ROOT.into(),
            path: "a.rs".into(),
            lines: (on.into_iter())
                .map(|(kind, number, text)| Quoted {
                    kind,
                    number,
                    text: text.into(),
                })
                .collect(),
            text: text.into(),
            made_in: Default::default(),
            flag,
        }
    }

    fn flag(id: &str, of: ItemOf, state: FindingState) -> Option<Flag> {
        Some(Flag {
            id: id.into(),
            of,
            state,
            ..Flag::default()
        })
    }

    pub(crate) fn sections(changes: &[Change]) -> [Section<'_>; 1] {
        [Section {
            root: Path::new(ROOT),
            label: "api",
            branch: None,
            head: None,
            changes,
        }]
    }

    pub(crate) fn ctx<'a>(sections: &'a [Section<'a>]) -> Ctx<'a> {
        Ctx {
            sections,
            page: 40,
            cols: 60,
            density: Density::Comfortable,
            keys: Keys::Diff,
            lead: "",
            empty: "",
            count_sections: false,
            check: None,
            note: None,
            selected: None,
            permits: Permits::ALL,
        }
    }

    /// A diff of `a.rs` with `comments`, its rows worked out.
    pub(crate) fn view(comments: Vec<Comment>, changes: &[Change]) -> DiffView {
        let mut diff = DiffView::default();
        diff.diffs.insert(ROOT.into(), (None, vec![file()]));
        diff.review.comments = comments;
        diff.build_rows(&sections(changes), None);
        diff
    }

    pub(crate) fn changes() -> Vec<Change> {
        vec![Change {
            path: "a.rs".into(),
            orig: None,
            code: 'M',
        }]
    }

    /// The row comment `c`'s heading comes after.
    fn under(diff: &DiffView, c: usize) -> DiffRow {
        let head = (diff.rows.iter())
            .position(|r| matches!(r, DiffRow::CommentHead { c: x, .. } if *x == c))
            .unwrap_or_else(|| panic!("comment {c} not shown"));
        diff.rows[head - 1]
    }

    #[test]
    fn a_page_gets_each_card_with_the_line_it_comes_after() {
        let changes = changes();
        let diff = view(
            vec![
                comment(Some((LineKind::Context, 3, "d")), "on d", None),
                comment(None, "on the file", None),
            ],
            &changes,
        );
        let sections = sections(&changes);
        let cards = diff.page_cards(&ctx(&sections));
        let on: Vec<Option<usize>> = cards.iter().map(|(line, ..)| *line).collect();
        assert!(on.contains(&Some(3)), "{on:?}");
        // The whole file's is on no line.
        assert!(on.contains(&None), "{on:?}");
        for (_, row, rows) in &cards {
            assert!(!rows.is_empty());
            assert!(!matches!(diff.rows[*row], DiffRow::Line(..)));
        }
        assert_eq!(diff.comment_heads().len(), 2);
    }

    #[test]
    fn a_pane_hides_the_comments_written_in_the_other_and_the_page_gets_them() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let mut on_page = comment(Some((LineKind::Context, 3, "d")), "page's", None);
        on_page.made_in = review::MadeIn::Preview;
        let mut diff = view(
            vec![
                comment(Some((LineKind::Context, 1, "a")), "review's", None),
                on_page,
            ],
            &changes,
        );
        assert_eq!(diff.comment_heads().len(), 2);
        diff.set_hidden(Some(review::MadeIn::Preview), &ctx);
        assert_eq!(diff.comment_heads().len(), 1);
        // Its line still says a comment is on it.
        let d = diff.row_of_line(3).unwrap();
        assert!(diff.row_mark(d).noted);
        let cards = diff.hidden_cards(review::MadeIn::Preview, &ctx);
        assert_eq!(cards.len(), 1);
        assert_eq!((cards[0].0, cards[0].1), (Some(3), Some(1)));
        // Written on the page again, the new comment's editor goes there.
        diff.made_in = review::MadeIn::Preview;
        diff.caret_to(diff.row_of_line(1).unwrap(), 0, &ctx);
        diff.comment_here(&ctx);
        assert!(
            !diff
                .rows
                .iter()
                .any(|r| matches!(r, DiffRow::Editor { .. }))
        );
        let cards = diff.hidden_cards(review::MadeIn::Preview, &ctx);
        assert_eq!((cards.len(), cards[1].1), (2, None));
        // The page's own written again: its editor on its card, there.
        diff.save_editing(&ctx);
        diff.edit_comment(1, &ctx);
        assert!(
            !diff
                .rows
                .iter()
                .any(|r| matches!(r, DiffRow::Editor { .. }))
        );
        let cards = diff.hidden_cards(review::MadeIn::Preview, &ctx);
        let page = cards.iter().find(|c| c.1 == Some(1)).unwrap();
        assert!(
            page.2
                .iter()
                .any(|(r, _)| matches!(r, DetailRow::Editor { .. }))
        );
        diff.save_editing(&ctx);
        diff.set_hidden(None, &ctx);
        assert_eq!(diff.comment_heads().len(), 2);
    }

    #[test]
    fn the_pages_comments_on_lines_gone_go_in_their_group_with_its_button() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let on_page = |at, text| {
            let mut c = comment(Some(at), text, None);
            c.made_in = review::MadeIn::Preview;
            c
        };
        let mut diff = view(
            vec![
                on_page((LineKind::Context, 3, "d"), "kept"),
                on_page((LineKind::Added, 7, "gone"), "old"),
                on_page((LineKind::Added, 8, "gone too"), "older"),
            ],
            &changes,
        );
        diff.set_hidden(Some(review::MadeIn::Preview), &ctx);
        // The review shows none of them, so has no group of its own.
        assert!(diff.outdated_button().is_none());
        assert_eq!(diff.drop_hint().label, "Drop 2 outdated");
        let cards = diff.hidden_cards(review::MadeIn::Preview, &ctx);
        let at: Vec<_> = cards.iter().map(|c| (c.0, c.1, c.3)).collect();
        assert_eq!(
            at,
            [
                (Some(3), Some(0), false),
                (None, Some(1), true),
                (None, Some(2), false)
            ]
        );
        assert!(matches!(&cards[1].2[0].0, DetailRow::Hunk { context, .. }
            if context == "Comments on lines no longer in the diff"));
        // Numbered among all the comments, as in Preview.
        assert_eq!(diff.comment_place(2), (3, 3));
        // Only the comment still on its line marks the page.
        assert_eq!(diff.comment_lines(None), [(3, "kept".to_owned())]);
    }

    #[test]
    fn next_comment_goes_through_all_with_some_on_lines_gone() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let mut on_page = comment(Some((LineKind::Added, 8, "gone too")), "old page", None);
        on_page.made_in = review::MadeIn::Preview;
        let mut kept_page = comment(Some((LineKind::Context, 3, "d")), "kept page", None);
        kept_page.made_in = review::MadeIn::Preview;
        let mut diff = view(
            vec![
                comment(Some((LineKind::Context, 1, "a")), "kept", None),
                kept_page,
                comment(Some((LineKind::Added, 7, "gone")), "old", None),
                on_page,
            ],
            &changes,
        );
        for hidden in [None, Some(review::MadeIn::Preview)] {
            diff.set_hidden(hidden, &ctx);
            let mut seen = Vec::new();
            for _ in 0..6 {
                assert!(diff.jump_comment(1, &ctx), "{hidden:?} {seen:?}");
                seen.push(diff.cursor_row().unwrap());
            }
            let mut back = Vec::new();
            for _ in 0..6 {
                assert!(diff.jump_comment(-1, &ctx), "{hidden:?} {back:?}");
                back.push(diff.cursor_row().unwrap());
            }
            // Each shown comment once, round; back the same way.
            let shown = if hidden.is_some() { 2 } else { 4 };
            assert_eq!(
                seen.iter().collect::<HashSet<_>>().len(),
                shown,
                "{hidden:?} {seen:?}"
            );
            assert_eq!(seen[shown], seen[0], "{hidden:?} {seen:?}");
            assert_eq!(
                back.iter().collect::<HashSet<_>>().len(),
                shown,
                "{hidden:?} {back:?}"
            );
            // From any row, the next goes on to another comment.
            for r in 0..diff.rows.len() {
                diff.set_cursor(r, None);
                let was = diff.comment_at(r);
                assert!(diff.jump_comment(1, &ctx), "{hidden:?} from {r}");
                let now = diff.comment_at(diff.cursor_row().unwrap());
                assert!(
                    now.is_some() && now != was,
                    "{hidden:?} from {r}: {was:?} {now:?}"
                );
            }
        }
    }

    #[test]
    fn a_comment_written_on_the_page_says_so() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let mut diff = view(Vec::new(), &changes);
        diff.made_in = review::MadeIn::Preview;
        let row = diff.row_of_line(3).unwrap();
        diff.caret_to(row, 0, &ctx);
        diff.comment_here(&ctx);
        diff.editing.as_mut().unwrap().field = TextField::multiline("why d");
        diff.submit_comment(&ctx);
        let made: Vec<_> = diff.review.comments.iter().map(|c| c.made_in).collect();
        assert_eq!(made, [review::MadeIn::Preview]);
    }

    #[test]
    fn a_comment_marks_the_line_it_is_on_now_not_the_one_it_was_on() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        // Written when "d" was line 9: the file moved it to 3 since.
        let mut moved = comment(Some((LineKind::Context, 9, "d")), "on d", None);
        moved.made_in = review::MadeIn::Preview;
        let mut diff = view(vec![moved], &changes);
        assert_eq!(diff.comment_lines(None), [(3, "on d".to_owned())]);
        diff.set_hidden(Some(review::MadeIn::Preview), &ctx);
        assert_eq!(
            diff.hidden_cards(review::MadeIn::Preview, &ctx)[0].0,
            Some(3)
        );
    }

    #[test]
    fn a_draft_esc_put_away_marks_its_line_and_the_page() {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let mut diff = view(Vec::new(), &changes);
        let row = diff.row_of_line(3).unwrap();
        diff.caret_to(row, 0, &ctx);
        diff.comment_here(&ctx);
        diff.editing.as_mut().unwrap().field = TextField::multiline("half");
        diff.park_comment(&ctx);
        assert!(diff.editing.is_none());
        let row = diff.row_of_line(3).unwrap();
        assert!(diff.row_mark(row).noted);
        assert_eq!(
            diff.comment_lines(None),
            [(3, "Draft, not saved: half".to_owned())]
        );
        assert_eq!(
            diff.draft_lines(),
            [(3, "Draft, not saved: half".to_owned())]
        );
        // Saved, it marks as a comment, its draft gone.
        diff.caret_to(row, 0, &ctx);
        diff.comment_here(&ctx);
        diff.submit_comment(&ctx);
        assert_eq!(diff.comment_lines(None), [(3, "half".to_owned())]);
    }

    #[test]
    fn marks_go_under_their_lines_else_their_file_else_with_those_gone() {
        use ItemOf::{Finding, Suggestion};
        let open = FindingState::Open;
        let changes = changes();
        let diff = view(
            vec![
                comment(
                    Some((LineKind::Added, 2, "c")),
                    "Leaks",
                    flag("r1", Finding, open),
                ),
                comment(Some((LineKind::Added, 2, "c")), "Mine", {
                    let mut f = flag("r1", Finding, open);
                    f.as_mut().unwrap().note = true;
                    f
                }),
                comment(
                    Some((LineKind::Context, 3, "d")),
                    "Say d",
                    flag("s1", Suggestion, open),
                ),
                comment(None, "On the file", flag("r2", Finding, open)),
                Comment {
                    root: PathBuf::new(),
                    path: String::new(),
                    ..comment(None, "On it all", None)
                },
                comment(Some((LineKind::Added, 7, "gone")), "Old", None),
                comment(
                    Some((LineKind::Added, 8, "gone too")),
                    "Lost",
                    flag("r3", Finding, open),
                ),
            ],
            &changes,
        );
        assert_eq!(under(&diff, 0), DiffRow::Line(0, 0, 0, 2));
        // The user's comment on a finding sits in its card: no stop of its own.
        assert_eq!(
            under(&diff, 1),
            DiffRow::Comment {
                at: Some((0, 0)),
                c: 0,
                i: 0
            }
        );
        assert!(!diff.comment_order.iter().any(|&(c, _)| c == 1));
        assert_eq!(under(&diff, 2), DiffRow::Line(0, 0, 0, 3));
        assert_eq!(under(&diff, 3), DiffRow::File(0, 0));
        assert_eq!(under(&diff, 4), DiffRow::General);
        assert_eq!(under(&diff, 5), DiffRow::Outdated(Some(5)));
        assert_eq!(under(&diff, 6), DiffRow::Outdated(Some(6)));
        // Only the user's own gone comment is theirs to drop.
        assert_eq!(diff.outdated, HashSet::from([5]));
        assert_eq!(diff.outdated_count(), 1);
        // Its button goes on the heading of those gone.
        let (row, hint) = diff.outdated_button().unwrap();
        assert_eq!(diff.rows[row], DiffRow::Outdated(None));
        assert_eq!(hint.label, "Drop 1 outdated");
        // Its diff not read: its comments wait with it, none gone.
        let mut reading = DiffView::default();
        reading.review.comments = diff.review.comments.clone();
        reading.build_rows(&sections(&changes), None);
        assert!(reading.rows.contains(&DiffRow::Reading(0)));
        assert!(
            !reading
                .rows
                .iter()
                .any(|r| matches!(r, DiffRow::Outdated(Some(_))))
        );
    }

    #[test]
    fn a_decided_card_folds_to_its_first_line() {
        let changes = changes();
        let on = Some((LineKind::Added, 2, "c"));
        let card = |state, unanswered| {
            let mut f = flag("r1", ItemOf::Finding, state);
            f.as_mut().unwrap().unanswered = unanswered;
            comment(on, "Leaks\nIt leaks.", f)
        };
        let rows = |c: Comment| view(vec![c], &changes).comment_wraps[0].len();
        assert_eq!(rows(card(FindingState::Open, false)), 2);
        assert_eq!(rows(card(FindingState::Fix, false)), 1);
        assert_eq!(rows(card(FindingState::Dismissed, false)), 1);
        // A question still to answer stays open.
        assert_eq!(rows(card(FindingState::Fix, true)), 2);
        assert_eq!(rows(comment(on, "Leaks\nIt leaks.", None)), 2);
    }

    #[test]
    fn f_and_del_decide_the_finding_under_the_cursor() {
        use FindingState::{Dismissed, Open};
        let changes = changes();
        let on = Some((LineKind::Added, 2, "c"));
        let press = |state, frozen, sym| {
            let mut f = flag("r1", ItemOf::Finding, state);
            f.as_mut().unwrap().frozen = frozen;
            let mut diff = view(vec![comment(on, "Leaks", f)], &changes);
            let head = (diff.rows.iter())
                .position(|r| matches!(r, DiffRow::CommentHead { .. }))
                .unwrap();
            diff.set_cursor(head, None);
            let secs = sections(&changes);
            diff.key(&ModifiersState::default(), sym, sym, &ctx(&secs));
            let signals = diff.take_signals();
            (diff, signals)
        };
        let decided = |d| Some((ItemOf::Finding, "r1".to_string(), d));
        assert_eq!(
            press(Open, None, Keysym::f).1.decided,
            decided(Decision::Fix)
        );
        assert_eq!(
            press(FindingState::Fix, None, Keysym::f).1.decided,
            decided(Decision::Reopen)
        );
        assert_eq!(
            press(Dismissed, None, Keysym::Delete).1.decided,
            decided(Decision::Reopen)
        );
        // Del on an undecided one asks why first.
        let (diff, signals) = press(Open, None, Keysym::Delete);
        assert_eq!(signals.decided, None);
        assert_eq!(diff.editing.and_then(|e| e.dismiss).as_deref(), Some("r1"));
        // Frozen, it says why and decides nothing.
        let (_, signals) = press(Open, Some("Done"), Keysym::f);
        assert_eq!(signals.decided, None);
        assert_eq!(signals.error, Some(Some("Done".into())));
    }

    #[test]
    fn the_next_undecided_finding_comes_round_past_the_last() {
        let changes = changes();
        let at = |n, text| Some((LineKind::Context, n, text));
        let diff = view(
            vec![
                comment(
                    at(1, "a"),
                    "One",
                    flag("r1", ItemOf::Finding, FindingState::Open),
                ),
                comment(
                    at(3, "d"),
                    "Two",
                    flag("r2", ItemOf::Finding, FindingState::Fix),
                ),
                comment(
                    None,
                    "Three",
                    flag("r3", ItemOf::Finding, FindingState::Open),
                ),
            ],
            &changes,
        );
        // On the file, under its header, r3 comes first.
        assert_eq!(diff.next_undecided("r3").as_deref(), Some("r1"));
        assert_eq!(diff.next_undecided("r1").as_deref(), Some("r3"));
        assert_eq!(diff.next_undecided("r2").as_deref(), Some("r3"));
        let one = view(
            vec![comment(
                at(1, "a"),
                "One",
                flag("r1", ItemOf::Finding, FindingState::Open),
            )],
            &changes,
        );
        assert_eq!(one.next_undecided("r1"), None);
    }

    #[test]
    fn a_copied_review_leaves_the_findings_out() {
        let changes = changes();
        let secs = sections(&changes);
        let finding = comment(
            None,
            "Leaks",
            flag("r1", ItemOf::Finding, FindingState::Open),
        );
        let only = view(vec![finding.clone()], &changes);
        assert_eq!(only.copy_review(&ctx(&secs)), Err(NO_REVIEW));
        let mine = comment(Some((LineKind::Context, 3, "d")), "Rename d", None);
        let both = view(vec![finding, mine], &changes);
        let Ok(Outcome::Copy { text, count }) = both.copy_review(&ctx(&secs)) else {
            panic!("nothing copied");
        };
        assert_eq!(count, 1);
        assert!(
            text.contains("Rename d") && !text.contains("Leaks"),
            "{text}"
        );
    }
}
