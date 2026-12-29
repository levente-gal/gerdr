//! The features' surfaces (see `crate::features`): the new feature dialog
//! over everything, the feature tab (the full-size first tab of a
//! feature's workspace: a header, the stages' rail, the repositories' strip
//! that unfolds into rows, and the stage page's and activity's columns,
//! each scrolled on its own), and
//! the stage marks the sidebar's feature rows show.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

use super::Standing;
use super::{
    BUTTON_PADDING, ButtonStyle, DOT, Dot, FieldSpot, Palette, QUIT_BUTTON_GAP, Rect, Rgb, band,
    checkbox_row, detail_font_size, field_text, font_size, label_font_size, line, mix, physical,
    quit_title, small_font_size, title_font_size,
};
use crate::github::ci::CiState;
use crate::ui::text_field::Line;
use crate::{
    agents::icons::AgentIcon,
    feature::{Stage, page::Stat},
    geometry::{Logical, Point, Rectangle, Size},
    text::markdown::{DocBlock, Inline, spans},
};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The gap between rows, and the room between the last and the buttons.
const ROW_GAP: i32 = 4;
const ROWS_END: i32 = 16;
/// How far a row's contents sit in from its edges.
const ROW_INSET: i32 = 6;
/// The gap between a row's name and what follows it.
const PLACE_GAP: i32 = 12;
/// The room kept above and below a dialog or panel on a short output.
const MARGIN: i32 = 40;
/// The new feature dialog's buttons.
pub const NEW_FEATURE_BUTTONS: [&str; 2] = ["Cancel", "Create"];
/// What the new feature dialog's field says while empty.
pub const TITLE_HINT: &str = "What it does, in a few words";
/// The review dialog's Create button while it changes an open review's
/// pull requests.
pub const SAVE_PULLS: &str = "Save";
/// The review dialog's title field while empty, changing an open review.
pub const RETITLE_HINT: &str = "A new title, or empty to keep it";
/// The review dialog's title field while empty.
pub const REVIEW_TITLE_HINT: &str = "Its title; empty takes the first pull request's";
/// The label in front of the review dialog's agent chips.
const REVIEWER_LABEL: &str = "Reviewer";
/// How wide a repository row's base branch button is: the same on all, so
/// they line up, whatever the branch.
const BASE_BUTTON_W: i32 = 168;
/// How far a long branch name stays from that button's ends.
const BASE_BUTTON_INSET: i32 = 8;
/// The Create button, after Cancel: the dialog's default.
pub const CREATE: usize = 1;
/// The new feature dialog's Projects row button: the project picker,
/// and back from it.
pub const LINK_BUTTON: [&str; 2] = ["Link project\u{2026}", "Done"];
/// How high a button on a repository row or an agent card is.
fn row_button() -> i32 {
    line(font_size(), 9)
}
/// How wide the previous and next feature buttons are.
const SWITCH_W: i32 = 28;
/// How many lines a list on a stage's page shows at most (the Ship
/// check, Verify's failures): past it, the last says how many more. The
/// Ship check's line of checks passed comes on top, never folded away.
pub const MAX_CHECK_LINES: usize = 4;
/// The rows of the feature tab's `⋯` menu that act on the feature as a whole,
/// before the one removing worktrees.
pub const FEATURE_BUTTONS: [&str; 4] = ["Open tab", "Copy path", "Stats", "New feature\u{2026}"];
/// The tooltip of the feature tab's `⋯` button: the menu of rare actions.
pub const MORE_ACTIONS: &str = "More actions";

/// Where a stage stands in a feature, for its mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StageMark {
    Done,
    /// The first not done: the one being worked on.
    Current,
    Later,
}

/// Signed distance to a stage's mark `d` across, centred on the origin: a
/// dot for done and current, a ring for a later one.
pub(super) fn stage_dot(mark: StageMark, x: f32, y: f32, d: f32) -> f32 {
    let r = d / 2.0;
    match mark {
        StageMark::Later => (x.hypot(y) - 0.75 * r).abs() - 0.25 * r,
        _ => x.hypot(y) - r,
    }
}

// ---------------------------------------------------------------- dialog

/// A row the new feature dialog offers: a repository, or a project in
/// its project picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFeatureRepo {
    pub name: String,
    /// What follows the name: what the feature does with it, or why a
    /// project can't be linked.
    pub place: String,
    /// Whether the feature changes it (a project: links it).
    pub touched: bool,
    /// It can't be ticked or left out: the only repository, a project
    /// linked already or not found.
    pub fixed: bool,
    /// The label of its base branch button, a repository's only.
    pub base: Option<String>,
    /// How the checks of its pull request stand, a review's only: their
    /// mark goes before its name.
    pub ci: Option<CiState>,
}

/// What the new feature dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFeatureView {
    /// Its heading: "New feature in “Shop”".
    pub heading: String,
    /// Its field's text: the title, or what filters the branches.
    pub title: Line,
    /// What its field says while empty.
    pub hint: &'static str,
    /// Its field has the keys.
    pub field_focus: bool,
    /// The row with the keyboard; `None`: the title field.
    pub focus: Option<usize>,
    /// The row slots it makes room for (see `new_feature_layout`).
    pub slots: usize,
    /// The line about where the feature goes: the root, or that it is
    /// being found, or why there is none.
    pub root: String,
    pub root_failed: bool,
    /// The Projects row: the home project and those linked.
    pub projects: String,
    /// The label of the Projects row's button (`LINK_BUTTON`).
    pub link: &'static str,
    /// The rows: the repositories, or the projects to link.
    pub repos: Vec<NewFeatureRepo>,
    /// The first repository shown, when not all fit.
    pub top: usize,
    /// What is wrong with the form, as a sentence.
    pub error: Option<String>,
    pub hover: Option<NewFeatureHit>,
    /// The keys besides the buttons, said left of them.
    pub keys: Vec<(&'static str, &'static str)>,
    /// Its Create button's label (`NEW_FEATURE_BUTTONS`, `SAVE_PULLS`).
    pub create: &'static str,
    /// A picker over the form: a repository's base branch or pull request,
    /// one of the rows (radio, not tick boxes), the form's buttons off.
    pub choosing: bool,
    /// The agents a new review's AI review may start with, the one it will
    /// lit; none, no Reviewer row.
    pub reviewers: Vec<AgentChip>,
    /// The Reviewer row has the keyboard.
    pub reviewer_focus: bool,
}

/// What the pointer is over in the new feature dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewFeatureHit {
    Field,
    /// Index as in `NewFeatureView::repos`.
    Repo(usize),
    /// That row's base branch button.
    Base(usize),
    /// The Projects row's button.
    Link,
    /// 0 Cancel, 1 Create.
    Button(usize),
    /// Chip `i` of the Reviewer row.
    Reviewer(usize),
}

/// Where the new feature dialog's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFeatureLayout {
    pub panel: Rect,
    pub title: Rect,
    pub field: Rect,
    pub error: Option<Rect>,
    pub root: Rect,
    /// The Projects row, and its button at its end.
    pub projects: Rect,
    pub link: Rect,
    /// One per repository that fits: the slots the ones from
    /// `NewFeatureView::top` are shown in.
    pub rows: Vec<Rect>,
    /// Where each of those has its base branch button.
    pub bases: Vec<Rect>,
    /// Cancel, Create.
    pub buttons: [Rect; 2],
    /// The Reviewer row, its chips' outline and each chip, under the rows.
    pub reviewer: Option<(Rect, Rect, Vec<Rect>)>,
}

impl NewFeatureLayout {
    /// What `pos` is over, the repositories shown from `top`.
    pub fn hit(&self, top: usize, pos: Point<f64, Logical>) -> Option<NewFeatureHit> {
        let on = |r: &Rect| r.to_f64().contains(pos);
        if let Some(button) = self.buttons.iter().position(on) {
            return Some(NewFeatureHit::Button(button));
        }
        if on(&self.field) {
            return Some(NewFeatureHit::Field);
        }
        if on(&self.link) {
            return Some(NewFeatureHit::Link);
        }
        if let Some(slot) = self.bases.iter().position(on) {
            return Some(NewFeatureHit::Base(top + slot));
        }
        let chips = self.reviewer.iter().flat_map(|(_, _, chips)| chips);
        if let Some(i) = chips.into_iter().position(on) {
            return Some(NewFeatureHit::Reviewer(i));
        }
        self.rows
            .iter()
            .position(on)
            .map(|slot| NewFeatureHit::Repo(top + slot))
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        (self.rows.iter().chain(&self.buttons))
            .chain(std::iter::once(&self.link))
            .chain(self.reviewer.iter().flat_map(|(_, _, chips)| chips))
            .copied()
            .collect()
    }
}

/// How far one repository row of the new feature dialog is below the one
/// before it: a wheel's row.
pub fn new_feature_row_pitch() -> f64 {
    (checkbox_row() + ROW_GAP) as f64
}

/// The new feature dialog's title field, laid out as `layout`, as the
/// caret and the pointer care.
pub fn new_feature_field(
    view: &NewFeatureView,
    layout: &NewFeatureLayout,
    scale: f64,
) -> FieldSpot {
    let area = layout.field;
    FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line: view.title.clone(),
    }
}

// ----------------------------------------------------------------- panel

/// What a repository is to the feature, by its dot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RepoKind {
    /// On the feature's branch.
    Active,
    /// Agents read it, and the feature doesn't change it.
    Context,
    /// Not in the feature: taken out, or never added.
    #[default]
    Other,
}

impl RepoKind {
    /// Its dot's colour. Other sits between border and muted, so it stays
    /// quieter than the rest and still shows on a selected row's fill.
    fn color(self, p: &Palette) -> Rgb {
        match self {
            RepoKind::Active => p.success,
            RepoKind::Context => p.muted,
            RepoKind::Other => mix(p.border, p.muted, 0.85),
        }
    }
}

/// What the unfolded rows say about a group they couldn't list yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoNote {
    pub caption: String,
    pub text: String,
    pub error: bool,
}

/// A repository of the feature panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRepoRow {
    pub name: String,
    /// Its branch, or the base it is at as context.
    pub line: String,
    pub kind: RepoKind,
    /// The heading of the group it starts, on the unfolded rows.
    pub group: Option<String>,
    /// Being touched now.
    pub busy: bool,
    /// The labels of its buttons: what else it can be, Open PR for one
    /// with a pull request.
    pub buttons: Vec<&'static str>,
    /// Whether it shows the button taking it out of the feature.
    pub remove: bool,
    /// Files changed and lines added and removed since its base,
    /// uncommitted changes included, once read (`page::stat`).
    pub stat: Option<Stat>,
}

/// How a line of the Ship check reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckTone {
    /// The user's turn: something to review, decide or act on. In the
    /// warning colour (`Standing::Yours`).
    Blocker,
    /// Done, passed, it can ship: in the success colour.
    Ready,
    /// Worth knowing, or still being checked: muted.
    Note,
    /// It failed, or something blocks it: in the error colour.
    Failed,
}

impl CheckTone {
    pub(super) fn color(self, p: &Palette) -> Rgb {
        match self {
            Self::Blocker => Standing::Yours.color(p),
            Self::Ready => Standing::Done.color(p),
            Self::Note => p.muted,
            Self::Failed => Standing::Failed.color(p),
        }
    }
}

/// A line of the Ship check, under the Ship row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckLine {
    pub text: String,
    pub tone: CheckTone,
}

/// A tick box on the Ship page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShipStepRow {
    /// Its place among the page's rows (`Gerdr`'s `ship_rows`).
    pub row: usize,
    pub label: String,
    /// What goes under it: why it can't run, or what it means.
    pub detail: Option<CheckLine>,
    pub ticked: bool,
    /// It can't run as things are: dim. It can still be ticked or unticked.
    pub off: bool,
    /// It ran: a done dot in place of its tick box, `detail` saying when.
    /// No key or click reaches it, and `row` means nothing.
    pub done: bool,
    /// No tick box: a row only for its button, as Close is.
    pub bare: bool,
    /// The index in `StagePage::buttons` of the button at its end: Undo.
    pub button: Option<usize>,
}

impl ShipGroup {
    /// The page's buttons it holds: its card's, then its rows'.
    pub fn buttons(&self) -> Vec<usize> {
        let card = self.card.iter().flat_map(|c| c.buttons.iter().copied());
        card.chain(self.steps.iter().filter_map(|s| s.button))
            .collect()
    }
}

/// A repository's choice of way on the Ship page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShipRouteRow {
    /// Its place among the page's rows.
    pub row: usize,
    /// The segment that is on, of `SHIP_ROUTES`.
    pub on: usize,
}

/// A repository on the Ship page, or what follows shipping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShipGroup {
    pub head: String,
    /// `head` reads as a caption over its rows, not a line of its own.
    pub caption: bool,
    /// It is a repository's card: framed, `head` in bold after its dot.
    pub card: Option<ShipCard>,
    pub route: Option<ShipRouteRow>,
    pub note: Option<String>,
    pub steps: Vec<ShipStepRow>,
    /// The row under the keyboard's cursor, of all the page's.
    pub selected: Option<usize>,
}

/// What happened while a feature was made, as Ship's page sums it up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecapCard {
    /// What an agent wrote of it, as paragraphs; empty without one.
    pub summary: Vec<String>,
    /// Under the summary, muted: where it comes from, or why there is none.
    pub summary_note: Option<String>,
    /// The big numbers, each a value over its caption: ("2d 4h", "made in").
    pub figures: Vec<(String, String)>,
    /// A line per stage: its name, then who did it and how it went.
    pub stages: Vec<(String, String)>,
    /// How each gate went, in its tone: "AI review: 9 findings, 7 fixed".
    pub lines: Vec<CheckLine>,
    /// The indices in `StagePage::buttons` of the buttons it holds, at its
    /// caption's right.
    pub buttons: Vec<usize>,
}

/// What a repository's card on the Ship page says besides its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShipCard {
    /// How it stands: done once all it was to do ran.
    pub dot: Dot,
    /// After its name, in its tone: "merged into main", "ready".
    pub state: CheckLine,
    /// Under its name, muted: "12 commits · +420 −80 · into main".
    pub meta: String,
    /// How its branch stands against its base, in its tone, under `meta`.
    pub base: Option<CheckLine>,
    /// The checks failing on its pull request, by name, under `base`.
    pub ci: Option<CheckLine>,
    /// The indices in `StagePage::buttons` of the buttons it holds, at its
    /// end: its pull request's.
    pub buttons: Vec<usize>,
}

/// Where the Ship page's rows go, unscrolled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShipSpots {
    /// Each choice: its row, its outline, and its segments.
    pub routes: Vec<(usize, Rect, [Rect; 3])>,
    /// Each row, the choices too, in the page's order.
    pub rows: Vec<(usize, Rect)>,
}

/// How a stage's node on the feature tab's rail reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeMark {
    /// Done: a success ring with a tick.
    Done,
    /// The stage the feature is at: filled in the accent, pulsing.
    Current,
    /// Still to come: a border ring.
    Later,
    /// Done, but the code changed since: a warning ring.
    Stale,
    /// The current stage, with a gate waiting for the user (a file to
    /// review, a stop to go on from): a warning dot. Or a done stage whose
    /// agent waits with work sent back to it.
    Waiting,
    /// Done, its agent running again on work sent back to it: filled in the
    /// accent and pulsing, over the current stage, where nothing runs then.
    Fixing,
    /// Done once and not standing now: its mark went when the code changed
    /// or it was reopened, or the flow is back at Build (`RailBack`) and it's
    /// Build or after. A grey ring with a tick.
    Ran,
    /// The stage last worked on: the current one with the flow back at Build
    /// on its account and the next move not its own, or the one the flow has
    /// since gone back from. An accent ring round its number.
    Paused,
    /// The current stage, failed or blocked: Verify's checks failed, setup
    /// failed, Build blocked, a fix plan stalled, Ship blocked. A red dot.
    Failed,
}

impl NodeMark {
    /// The colour of its dot on a sidebar card, the one of its node on the
    /// rail; still to come in the placeholder's (dim, but readable as a
    /// mark: 3:1 at least).
    pub(super) fn dot_color(self, p: &Palette) -> Rgb {
        match self {
            Self::Done => Standing::Done.color(p),
            Self::Current | Self::Fixing | Self::Paused => Standing::Working.color(p),
            Self::Stale | Self::Waiting => Standing::Yours.color(p),
            Self::Failed => Standing::Failed.color(p),
            Self::Ran => p.muted,
            Self::Later => p.placeholder,
        }
    }

    /// The shape of its dot on a sidebar card: a ring for what isn't
    /// behind the flow or at work, as on the rail.
    fn dot_shape(self) -> StageMark {
        match self {
            Self::Later | Self::Paused => StageMark::Later,
            _ => StageMark::Done,
        }
    }

    /// How a stage's tooltip says it stands.
    pub fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Current => "current",
            Self::Later => "later",
            Self::Stale => "code changed",
            Self::Waiting => Standing::Yours.word(),
            Self::Failed => Standing::Failed.word(),
            Self::Fixing => "working again",
            Self::Ran => "ran once",
            Self::Paused => "last worked on",
        }
    }
}

/// The flow turned back: the line on the feature tab's rail, from the stage
/// that sent work back to the one it went back to (Build, or Verify for
/// Manual test's fixes). Indices into the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RailBack {
    pub from: usize,
    pub to: usize,
}

/// A stage's node on the feature tab's rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailNode {
    pub label: String,
    /// One short line under the label ("2h ago", "working 14m", "ready
    /// for review", "failed"), or empty.
    pub line: String,
    pub mark: NodeMark,
    /// Its page is the one shown.
    pub selected: bool,
    /// What a done stage's agent ran as: its logo, and its model, else its
    /// name. Under `line`, as the slot is too narrow for both on one row.
    pub agent: Option<(AgentIcon, String)>,
}

/// The feature tab's areas the keyboard moves between, with Tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabArea {
    /// The rail: the keys pick a stage's page.
    #[default]
    Stages,
    /// The repositories' strip or rows: the keys pick a repository.
    Repos,
    /// AI review's finding cards: the keys pick and decide one.
    Findings,
}

/// The feature tab's columns, each scrolled on its own: the index into
/// `FeatureTabView::scroll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabColumn {
    Repos = 0,
    Page = 1,
    Activity = 2,
}

impl TabColumn {
    pub const ALL: [Self; 3] = [Self::Repos, Self::Page, Self::Activity];
}

/// A button on a stage's page. What it does is for `crate::features` to
/// know, by its index in `StagePage::buttons`. Its key is left to the footer's
/// hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageButton {
    pub label: String,
    /// `Primary` for the one to press next, which Enter presses, `Quiet`
    /// for one to have at hand that nothing asks for.
    pub style: ButtonStyle,
}

/// An agent to pick on a stage's page: the one its next start runs is lit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentChip {
    pub icon: AgentIcon,
    /// Beside its logo, where the row has room; else its tooltip says it.
    pub name: String,
    pub lit: bool,
    /// It can't be picked: it built the code this stage reviews.
    pub off: bool,
}

/// What Code review's page shows under the rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewView {
    /// The diff, its file list and the comments being written.
    #[default]
    Code,
    /// The fixes the comments asked for: the plan and the comments as cards.
    Fixes,
}

/// A feature's code review's files, as `ReviewSwitch` counts them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewFiles {
    pub viewed: usize,
    pub total: usize,
    /// Viewed, then changed since.
    pub changed: usize,
}

impl ReviewFiles {
    /// What is left to read in a few words, and whether that is all of them
    /// read: "5 of 8 files left · 1 changed since viewed", "All 8 files viewed".
    fn left(self) -> (String, bool) {
        let left = self.total.saturating_sub(self.viewed);
        let files = match self.total {
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        if left == 0 {
            return (format!("All {files} viewed"), true);
        }
        let text = match self.changed {
            0 => format!("{left} of {files} left"),
            n => format!("{left} of {files} left \u{b7} {n} changed since viewed"),
        };
        (text, false)
    }
}

/// The line under Code review's rail: the two views to go between, with how far
/// each has come, the files left to review or what to do next, and the
/// stage's actions at its right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSwitch {
    pub view: ReviewView,
    /// None until they can be counted.
    pub files: Option<ReviewFiles>,
    /// How the fixes stand: "2 of 3 made", "planning fixes".
    pub fixes: String,
    /// What to do next, and whether it reads well: all done but Approve, or
    /// approved; none says only how many files are left.
    pub next: Option<(String, bool)>,
    /// The review's actions, from the left: on the code's view alone.
    pub buttons: Vec<ReviewButton>,
    /// The chips picking the agent fixes go to, and what its model's
    /// button says, left of `buttons`: on the code's view, where the fixes'
    /// card doesn't show.
    pub picks: Vec<AgentChip>,
    pub model: Option<String>,
    /// What its effort's button says, right of the model's.
    pub effort: Option<String>,
}

/// An action on Code review's line: what the review's own title row has in
/// its popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewButton {
    pub button: super::ReposButton,
    pub label: String,
    /// `Primary` for the one to press next, `Off` while it can't be pressed.
    pub style: ButtonStyle,
    /// Its key, for its tooltip: the footer lists it too.
    pub key: String,
    /// Why it can't be pressed now.
    pub disabled: Option<String>,
}

impl ReviewSwitch {
    /// What the line says after the bar, and whether that is the good news.
    fn said(&self) -> Option<(String, bool)> {
        match &self.next {
            Some(next) => Some(next.clone()),
            None => (self.files.filter(|f| f.total > 0)).map(ReviewFiles::left),
        }
    }

    /// What each segment says.
    fn labels(&self) -> [String; 2] {
        let code = match self.files {
            Some(files) => format!(
                "Code review \u{b7} {} of {} files",
                files.viewed, files.total
            ),
            None => "Code review".to_owned(),
        };
        [code, format!("Fixes \u{b7} {}", self.fixes)]
    }
}

/// The line under Manual test's rail: how far trying its criteria came, in a
/// bar and in words, as Code review's switch says how far its review did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestStrip {
    pub passed: usize,
    pub failed: usize,
    pub untested: usize,
    /// "3 passed · 1 failed · 2 untested".
    pub text: String,
}

impl TestStrip {
    fn total(&self) -> usize {
        self.passed + self.failed + self.untested
    }

    /// Whether every criterion passed: the good news.
    fn good(&self) -> bool {
        self.total() > 0 && self.passed == self.total()
    }
}

/// Where `TestStrip`'s parts go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestStripSpots {
    /// The bar, while there is room.
    pub bar: Option<Rect>,
    /// The words.
    pub text: Rect,
}

/// Where `strip` goes in the row at `(x, y)`, `width` wide: the bar, then its
/// words.
fn test_strip_spots(x: i32, y: i32, width: i32) -> TestStripSpots {
    let h = review_switch_h();
    let has_bar = width >= REVIEW_BAR_W + COLUMN_GAP + REVIEW_LEFT_MIN;
    let bar = has_bar.then(|| {
        Rectangle::new(
            (x, y + (h - REVIEW_BAR_H) / 2).into(),
            (REVIEW_BAR_W, REVIEW_BAR_H).into(),
        )
    });
    let text_x = bar.map_or(x, |bar| bar.loc.x + bar.size.w + COLUMN_GAP);
    let text = Rectangle::new((text_x, y).into(), ((x + width - text_x).max(0), h).into());
    TestStripSpots { bar, text }
}

/// What the choice of one agent or a fresh one each is for: Build's
/// milestones, or the fix groups a fix page sends. Its words are every
/// client's, option 0 the one agent, option 1 a fresh one each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceOf {
    Milestones,
    Fixes,
}

impl ChoiceOf {
    /// What the choice is called, before its options.
    pub fn name(self) -> &'static str {
        match self {
            ChoiceOf::Milestones => "Agents",
            ChoiceOf::Fixes => "Fixes",
        }
    }

    /// What its two options are called.
    pub fn labels(self) -> [&'static str; 2] {
        match self {
            ChoiceOf::Milestones => ["One agent", "Agent per milestone"],
            ChoiceOf::Fixes => ["One agent", "Agent per group"],
        }
    }

    /// What picking an option does: a fresh agent each (`fresh`), or one.
    pub fn says(self, fresh: bool) -> &'static str {
        match (self, fresh) {
            (ChoiceOf::Milestones, false) => "One agent keeps its chat through all milestones",
            (ChoiceOf::Milestones, true) => {
                "A fresh agent builds each milestone, reading the build log and plan"
            }
            (ChoiceOf::Fixes, false) => {
                "One agent makes every fix group: the Build agent open, its chat kept; a fresh one if its tab is closed or another agent is picked"
            }
            (ChoiceOf::Fixes, true) => {
                "A fresh Build agent makes each fix group; asked first when the one there is small enough to keep"
            }
        }
    }
}

/// How a card came to ask for nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    /// A criterion that passed.
    Passed,
    /// The user's comment on Manual test, marked done.
    Done,
    /// A check that isn't run.
    Skipped,
    /// A review item fixed, dismissed or rejected, or one of an earlier review.
    Decided,
}

impl Settled {
    pub fn word(self) -> &'static str {
        match self {
            Settled::Passed => "Passed",
            Settled::Done => "Done",
            Settled::Skipped => "Skipped",
            Settled::Decided => "Decided",
        }
    }
}

/// A part of a stage's page, under its title and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageSection {
    /// A section folded away under the row that shows it, as an earlier
    /// review run's findings: not drawn, but page search finds in it, and
    /// shows it when the match gone to is in it.
    Folded(Box<PageSection>),
    /// A stage's agent: its logo and name, its dot, where it runs, and
    /// the last lines of its pane (empty until Inc 2 reads them).
    Agent {
        /// Which research run it is, a research agent's.
        research: Option<u32>,
        /// Whose agent: the page's own, or Build's for its fixes.
        stage: Stage,
        icon: AgentIcon,
        name: String,
        dot: Dot,
        /// "working · tab 2", or why it isn't running. With no run (no
        /// `name`), the label before its chips, "Agent" when empty.
        status: String,
        tail: Vec<String>,
        /// The indices in `StagePage::buttons` of what acts on the agent
        /// (Show agent, Restart), drawn left of `picks`, which they go by.
        buttons: Vec<usize>,
        /// The agents to pick for the stage's next start, if it offers any.
        picks: Vec<AgentChip>,
        /// What the button picking its model says, after `picks`, where
        /// gerdr can start that agent on a model.
        model: Option<String>,
        /// What the button picking its effort says, right of the model's,
        /// where gerdr can start that agent on one.
        effort: Option<String>,
        /// Whether the agent waits on the user (asked something, its prompt
        /// to send): the card stands out in the warning colour.
        waits: bool,
    },
    /// A stage's file (`brief.md`, `plan.md`): its name, how it stands,
    /// and the indices in `StagePage::buttons` of the buttons it holds
    /// (Review or Open, plain or primary), drawn at the card's right.
    File {
        name: String,
        state: CheckLine,
        buttons: Vec<usize>,
    },
    /// An AI review finding, with what can be done of it.
    Finding(FindingCard),
    /// A fix round of the stage, with what can be done of it.
    Round(RoundCard),
    /// Words, each with the indices in `StagePage::buttons` of the buttons
    /// after it, in a row at the right of the caption before it if they fit,
    /// else on a line of their own: Manual test's "Collapse" and "Expand".
    Toolbar { groups: Vec<(String, Vec<usize>)> },
    /// A labelled list of lines in their tones: the checks, findings,
    /// criteria, the Ship check, a done stage's note.
    Lines {
        label: String,
        lines: Vec<CheckLine>,
    },
    /// The file named `name` to read, as its blocks, in the page's place
    /// for it: after all else, however long it is.
    Doc {
        name: String,
        blocks: Arc<Vec<DocBlock>>,
        /// Drawn where it stands among the sections, not last: Plan
        /// review's final plan, above the suggestions it came from.
        here: bool,
    },
    /// The caption over a stage's earlier fix rounds and reviews.
    History,
    /// Whether one agent does all `of` says, or a fresh one each (`fresh`).
    AgentChoice { of: ChoiceOf, fresh: bool },
    /// Ship's choice and tick boxes for a repository, or what follows.
    ShipGroup(ShipGroup),
    /// What happened while the feature was made, on Ship's page.
    Recap(RecapCard),
    /// A group of Build's list, its `label` ("Build", "Review 1") with "done
    /// of total" and a bar, how it stands if it says (`state`), and each by
    /// name when known (`true` = done; empty until the build log is read).
    /// Those in `running` blink: an agent is at work on them.
    Milestones {
        label: String,
        state: Option<CheckLine>,
        done: usize,
        total: usize,
        items: Vec<(bool, String)>,
        running: Vec<usize>,
        /// The page's buttons it holds, at its caption's right.
        buttons: Vec<usize>,
    },
    /// How a review's items stand, over their cards.
    Review(ReviewSummary),
    /// The caption over a review's cards of one tag: "high · 2". The cards
    /// go right under it.
    Heading(String),
}

/// How AI review's findings or Plan review's suggestions stand, over their
/// cards: their name with the page's buttons for all of them at its right,
/// a pill for each severity that has any (a press goes to its first card),
/// a bar of how many are decided, then in words, and why they can't be
/// decided now if they can't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSummary {
    /// "Findings".
    pub label: String,
    /// How many cards of each tag, those with any, in the cards' order.
    pub counts: Vec<(FindingTag, usize)>,
    /// How many of `counts`' cards are still to decide, tag by tag: its
    /// pill says that many, and fades once none is.
    pub open: Vec<usize>,
    /// How many items are decided, of how many; `refused` of the decided
    /// were refused (dismissed, rejected), which the bar shows apart.
    pub decided: usize,
    pub refused: usize,
    pub total: usize,
    /// "4 to decide · 1 to fix".
    pub words: String,
    pub notes: Vec<CheckLine>,
    /// The indices in `StagePage::buttons` of the buttons it holds.
    pub buttons: Vec<usize>,
}

/// What a round card is a round of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundOf {
    /// Fixes a stage asked for.
    Fixes,
    /// A draft of a stage's file.
    Draft,
}

impl RoundOf {
    /// The caption over what it was asked.
    pub fn asked(self) -> &'static str {
        match self {
            RoundOf::Fixes => "Asked to fix",
            RoundOf::Draft => "Comments sent back",
        }
    }

    /// What those before the newest fold under.
    pub fn earlier(self) -> &'static str {
        match self {
            RoundOf::Fixes => "Earlier fix rounds",
            RoundOf::Draft => "Earlier drafts",
        }
    }
}

/// A fix round as the page of the stage that asked lists it: how it stands,
/// who made its fixes and when, what it was asked, its fixes ticked as they
/// are made, and what they changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundCard {
    pub of: RoundOf,
    /// What it is called: "Fix round 2".
    pub label: String,
    /// How it stands, as a check's dot says it: blinking while its fixes are
    /// being made.
    pub dot: Dot,
    /// How it stands, in words and their tone: "fixes made".
    pub state: CheckLine,
    /// Who made the fixes and when, muted: "Claude Code · opus · sent 2h ago".
    pub meta: String,
    /// What it was asked to fix, each with how it stands now, under
    /// `of`'s caption.
    pub asked: Vec<RoundAsked>,
    /// Its fixes as the build log ticks them (`true` = made).
    pub fixes: Vec<(bool, String)>,
    /// Those an agent is at work on: they blink.
    pub running: Vec<usize>,
    /// What its fixes changed, a line per repository: "api · 3 files · +40
    /// −12".
    pub changed: Vec<String>,
    /// Its fix groups, a line each with what each cost its agent: none
    /// with one group.
    pub groups: Vec<String>,
    /// It shows all of that; folded, only its head and its buttons.
    pub open: bool,
    /// It goes in under the earlier review that asked it.
    pub nested: bool,
    /// The indices in `StagePage::buttons` of the buttons it holds.
    pub buttons: Vec<usize>,
}

/// One thing a fix round was asked to fix, on its card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoundAsked {
    /// "AC-2".
    pub id: String,
    pub title: String,
    /// What went wrong, as the user said it then.
    pub note: String,
    /// How it stands now: "passed since", "fix made: try again".
    pub now: Option<CheckLine>,
}

/// What a finding's card says it is, by its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingTag {
    High,
    Medium,
    Low,
    /// The user added it.
    Yours,
    /// Verify's check, by how it stands.
    Passed,
    Failed,
    Running,
    /// Its turn in its folder hasn't come.
    Queued,
    Stopped,
    NotRun,
    Skipped,
}

impl FindingTag {
    /// The dot that says how a check stands, in place of a word. A finding
    /// has none: it has its word.
    pub fn dot(self) -> Option<Dot> {
        match self {
            Self::High | Self::Medium | Self::Low | Self::Yours => None,
            Self::Passed => Some(Dot::Done),
            Self::Failed => Some(Dot::Failed),
            Self::Running => Some(Dot::Working),
            Self::Stopped => Some(Dot::Blocked),
            Self::Queued | Self::NotRun => Some(Dot::Idle),
            Self::Skipped => Some(Dot::Unknown),
        }
    }
}

impl FindingTag {
    /// The word on its pill: a finding's severity, or the user's own. A
    /// check has its dot instead.
    pub fn word(self) -> Option<&'static str> {
        match self {
            Self::High => Some("high"),
            Self::Medium => Some("medium"),
            Self::Low => Some("low"),
            Self::Yours => Some("yours"),
            _ => None,
        }
    }

    /// Whether its pill has a mark left of its word: a severity's, so it
    /// doesn't go by colour alone.
    fn marked(self) -> bool {
        matches!(self, Self::High | Self::Medium | Self::Low)
    }
}

/// The room inside a tag pill either side of what it says.
const PILL_PAD: i32 = 7;
/// How wide a pill's mark is, and the room between it and the word.
const PILL_MARK: i32 = 9;
const PILL_MARK_GAP: i32 = 4;
/// The room between a pill and the text right of it.
const PILL_GAP: i32 = 8;

/// The ground and the ink of `tag`'s pill: high and medium filled with
/// their colour, low on the element colour, the user's own tinted with the
/// accent; any of them `faded` muted on the element colour.
pub(super) fn pill_inks(tag: FindingTag, faded: bool, p: &Palette) -> (Rgb, Rgb) {
    if faded {
        return (p.element, p.muted);
    }
    match tag {
        FindingTag::High => (p.error, super::sidebar::ink_on(p.error, p)),
        FindingTag::Medium => (p.medium, super::sidebar::ink_on(p.medium, p)),
        FindingTag::Yours => (mix(p.background, p.accent, PILL_TINT), p.text),
        _ => (p.element, p.text),
    }
}

/// How much of the accent tints the pill of an item of the user's own.
const PILL_TINT: f32 = 0.22;

/// How a review item is marked on its card: left to decide, or decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStripe {
    /// Not decided yet: the user's turn, in its colour.
    ToDecide,
    /// It goes to Build with the next fixes.
    ToFix,
    /// It went to Build.
    Sent,
    /// Dismissed, or a suggestion rejected: it asks for nothing.
    Dismissed,
}

/// An AI review finding, a Verify check or a Manual test criterion, as its
/// stage's page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingCard {
    pub tag: FindingTag,
    pub title: String,
    /// Where it stands, once decided: "to fix".
    pub state: String,
    /// How long a running check has run, "12s": before `state`, drawn
    /// apart from the card so its ticking doesn't draw the card again.
    pub clock: String,
    /// The id of the review item it shows; none for a check, a criterion
    /// or a comment of the diff.
    pub item: Option<String>,
    /// Its id, and where in the code it is.
    pub place: String,
    pub body: String,
    /// The lines of output it shows, a check's.
    pub preview: Vec<String>,
    /// The fix to make, labelled: the reviewer's or the user's.
    pub fix: String,
    /// A note on it, labelled: what went wrong, a criterion's.
    pub note: String,
    /// The user's comment on a finding, in a card of its own inside this one.
    pub comment: String,
    /// The indices in `StagePage::buttons` of the buttons that comment holds.
    pub comment_buttons: Vec<usize>,
    /// How many of `buttons`, from the first, go at the right of its title
    /// row: a review item's decision and refusal while undecided.
    pub head: usize,
    /// A finding whose fix the Build agent made: a dot says so, as a check's.
    pub made: bool,
    /// It no longer asks for anything, and why: it is drawn faded.
    pub settled: Option<Settled>,
    /// It shows as one line, until selected: what it says and its first button.
    pub collapsed: bool,
    /// It has a chevron at its left that folds it to its line and opens it
    /// again: a review card.
    pub folds: bool,
    /// The mark down its left edge: what it has been decided to be.
    pub stripe: Option<CardStripe>,
    /// The note or comment being written on it.
    pub field: Option<Line>,
    /// What its field shows while empty.
    pub field_hint: &'static str,
    /// It has the keyboard.
    pub selected: bool,
    /// The indices in `StagePage::buttons` of the buttons it holds.
    pub buttons: Vec<usize>,
    /// A Manual test criterion's: drawn as a row of a sheet of text, not
    /// a card, `collapsed` folding it to its line.
    pub sheet: Option<Box<SheetRow>>,
}

/// What a criterion's row on Manual test's sheet has more than a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetRow {
    /// It is open to its steps, as the user left it: its chevron says so.
    /// Page search may show it open without.
    pub open: bool,
    /// Its Given, When and Then, each word with its part; one part with no
    /// word when the criterion doesn't split.
    pub steps: Vec<(&'static str, String)>,
    /// The screenshots of what went wrong, under its note while open.
    pub shots: Vec<SheetShot>,
}

/// A screenshot on a criterion's row, small: a press shows it full screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetShot {
    pub path: std::path::PathBuf,
    /// Its width and height in pixels; `None` when its file can't be read.
    pub size: Option<(u32, u32)>,
}

/// A place in the text of the feature tab's page: which of its lines
/// (`FeatureTabLayout::texts`), and the char in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextSpot {
    pub line: usize,
    pub ch: usize,
}

/// Text of the page selected with the pointer: from where the press was
/// to where it went, and what those two lines said then, so a page that
/// changed under it drops it rather than mark other text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextPick {
    pub anchor: TextSpot,
    pub cursor: TextSpot,
    pub said: [String; 2],
}

impl TextPick {
    /// Its ends, first to last.
    pub fn ends(&self) -> (TextSpot, TextSpot) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }
}

/// What marks the page's text: what page search looks for (see
/// `crate::text::find`; empty for nothing), whether only as a word of its
/// own (vim's `*`), its match gone to, and the text selected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PageMarks {
    pub needle: String,
    pub whole: bool,
    pub found_at: Option<MatchKey>,
    pub pick: Option<TextPick>,
}

/// A place page search found, as folding cards leaves it: the card that
/// folds it is in (a finding's or a fix round's, by its index in
/// `StagePage::sections`; none off them), and which of the places in that
/// card (or off them) it is. The same with every card open and with only
/// its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MatchKey {
    pub card: Option<usize>,
    pub nth: usize,
}

/// The key of each of `matches` (see `MatchKey`), in their order.
pub fn match_keys(matches: &[PageMatch]) -> Vec<MatchKey> {
    let mut seen: std::collections::HashMap<Option<usize>, usize> = Default::default();
    (matches.iter())
        .map(|m| {
            let nth = seen.entry(m.card).or_default();
            *nth += 1;
            MatchKey {
                card: m.card,
                nth: *nth - 1,
            }
        })
        .collect()
}

/// A line of text on the page: its piece in the page's, the criterion's
/// card it is in (as `FeatureTabHit::Finding` counts them), and whether it
/// goes on the line before it, wrapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageText {
    pub piece: usize,
    pub card: Option<usize>,
    pub joins: bool,
}

/// A place page search found on the page: its line, the card that folds
/// it (as `MatchKey` has it) and its chars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageMatch {
    pub line: usize,
    pub card: Option<usize>,
    pub range: std::ops::Range<usize>,
}

/// The selected stage's page, in the feature tab's middle column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StagePage {
    pub title: String,
    /// What the stage is for.
    pub about: String,
    /// Where it stands now, as the old panel's row detail said it.
    pub status: Option<CheckLine>,
    pub buttons: Vec<PageButton>,
    pub sections: Vec<PageSection>,
    /// The page's one primary button, by its index in `buttons`: drawn at
    /// the right end of the page's bar, whatever card it acts on, so the next
    /// step is always in one place. A card holding it shows it too, plain.
    pub primary: Option<usize>,
    /// The indices in `buttons` of the rare ones ("Start over…", "Set up
    /// again", "Commands…"): rows of the header's `⋯` menu, not on the page.
    pub menu: Vec<usize>,
}

/// A line of the feature tab's activity: one of the feature's history,
/// newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRow {
    pub what: String,
    /// "14m ago".
    pub ago: String,
    /// Its dot's colour: `Ready` for a tick, `Blocker` for a send-back or
    /// a failure, `Note` else.
    pub tone: CheckTone,
}

/// Work running on the feature off the thread, a row of the strip under
/// the tab's header: its spinner, what it is and does, how far it got
/// and how long it has run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningRow {
    /// "setting up", "checks": inline, lowercase.
    pub word: &'static str,
    /// What it does now: "api: npm ci".
    pub what: String,
    /// How many of its steps it is at, of how many, when it counts them.
    pub steps: Option<(u32, u32)>,
    /// How long it has run: "0:41".
    pub took: String,
    /// Its buttons' labels: "Log", "Stop".
    pub buttons: Vec<&'static str>,
    /// The rail's node of the stage whose page it shows on: a click goes
    /// there.
    pub node: Option<usize>,
}

/// What the feature tab shows: the whole tab area, not a centred card.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureTabView {
    pub title: String,
    /// Its slug, folder and age.
    pub sub: String,
    /// Which of how many features it is, when there are several.
    pub which: Option<(usize, usize)>,
    /// The label of the `⋯` menu's last row, removing its worktrees
    /// (Abandon…, Remove worktrees…), after `FEATURE_BUTTONS`. Empty: the menu
    /// has neither, as on a feature another machine writes.
    pub remove: &'static str,
    /// The nine stages, in order.
    pub rail: Vec<RailNode>,
    /// The line back to Build, while work sent back to it is under way.
    pub back: Option<RailBack>,
    /// The strip's chips, or with `expanded` the rows, all it could hold.
    pub repos: Vec<FeatureRepoRow>,
    /// Why the repositories couldn't be read, shown over them.
    pub repos_error: Option<String>,
    /// The repository with the keyboard while `focus` is `Repos`.
    pub repo: usize,
    pub focus: TabArea,
    /// The repositories show as rows in a card, not chips on the strip.
    pub expanded: bool,
    /// How many repositories the rows offer beyond the strip's chips.
    pub more: usize,
    /// The button the keyboard picked on the selected row.
    pub picked: Option<usize>,
    /// Groups of rows not read yet, or that couldn't be: `expanded` only.
    pub repo_notes: Vec<RepoNote>,
    pub page: StagePage,
    /// A feature's code review takes the tab under the rail: no strip,
    /// columns or footer of its own.
    pub review_page: bool,
    /// Code review's page goes between that review and its fixes.
    pub review_switch: Option<ReviewSwitch>,
    /// Manual test's page counts its criteria.
    pub test_strip: Option<TestStrip>,
    /// That review has the keys: the rail shows no focus.
    pub review_keys: bool,
    pub activity: Vec<ActivityRow>,
    /// What runs on the feature now, in the strip under the header.
    pub running: Vec<RunningRow>,
    /// How many more run than `running` shows.
    pub running_more: usize,
    /// How far each column is scrolled down, in logical pixels, indexed
    /// by `TabColumn`.
    pub scroll: [f64; 3],
    pub hover: Option<FeatureTabHit>,
    pub hints: Vec<(String, String)>,
    /// What page search looks for, its match gone to, and the text
    /// selected on the page.
    pub marks: PageMarks,
    /// The page can be searched: its bar has the button opening page search.
    pub searchable: bool,
    /// Page search, open: its bar over the page's column.
    pub search: Option<super::SearchBar>,
}

impl FeatureTabView {
    /// The `i`th chip on the card of `stage`'s agent.
    pub fn agent_chip(&self, stage: Stage, i: usize) -> Option<&AgentChip> {
        self.page.sections.iter().find_map(|s| match s {
            PageSection::Agent {
                stage: s, picks, ..
            } if *s == stage => picks.get(i),
            _ => None,
        })
    }
}

/// What the pointer is over on the feature tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureTabHit {
    /// The tab, but nothing on it that acts.
    Tab,
    /// Over a column, but nothing in it that acts: where the wheel goes.
    Column(TabColumn),
    Prev,
    Next,
    /// The header's `⋯` button, opening the menu of rare actions.
    Button(usize),
    /// A stage's node or label on the rail, by index into `rail`.
    Node(usize),
    /// Index as in `FeatureTabView::repos`.
    Repo(usize),
    /// A row's button: the row, then which of its `buttons`.
    RepoButton(usize, usize),
    /// The chevron at the strip's end, folding and unfolding the rows.
    ToggleRepos,
    /// The × on a repository's row, as in `FeatureTabView::repos`.
    RepoRemove(usize),
    /// The narrow tab's "+N" / "N+" chip at an end of the repositories'
    /// strip, standing for the ones that don't fit: the repository a click
    /// selects (the first hidden one that way), as in `repos`.
    MoreRepos(usize),
    /// Index as in `StagePage::buttons`.
    PageButton(usize),
    /// An agent's chip on the card of a stage's agent, as its `picks` has
    /// them.
    AgentPick(Stage, usize),
    /// One of those that can't be picked: it only says why.
    AgentPickOff(Stage, usize),
    /// The button picking the stage's agent's model.
    AgentModel(Stage),
    /// The button picking the stage's agent's effort.
    AgentEffort(Stage),
    /// A segment of Build's milestone choice: 0 one agent, 1 one per
    /// milestone.
    AgentChoice(ChoiceOf, usize),
    /// A segment of Code review's switch: 0 its code, 1 its fixes.
    ReviewView(usize),
    /// A button at the right of Code review's line, by its index in
    /// `ReviewSwitch::buttons`.
    ReviewButton(usize),
    /// A segment of a repository's way on the Ship page: its row, then 0
    /// pull request, 1 merge only, 2 nothing.
    ShipRoute(usize, usize),
    /// A row of the Ship page.
    ShipRow(usize),
    /// A finding's card, as `FeatureTabLayout::finding_cards` has them.
    Finding(usize),
    /// The chevron of a criterion's row, indexed as `Finding`.
    Fold(usize),
    /// A screenshot on a criterion's row: the row, indexed as `Finding`,
    /// then which of its `SheetRow::shots`.
    Shot(usize, usize),
    /// The × in a screenshot's corner deleting it, indexed as `Shot`.
    ShotDelete(usize, usize),
    /// A review summary's pill: go to the first card with its tag.
    Jump(FindingTag),
    /// "Copy" on the head of a code block in a file on the page, by the
    /// head's place among the page's pieces: copies the block's lines.
    CopyCode(usize),
    /// A part of page search: the button on the page's bar opening it, or
    /// one of its bar over the page's column.
    Search(super::SearchPart),
    /// A row of the strip of work running, as `FeatureTabView::running`.
    Running(usize),
    /// A button on such a row: the row, then which of its `buttons`.
    RunningButton(usize, usize),
    Hint(usize),
}

// ------------------------------------------------------------ feature tab

/// The room between the tab's edges and what is on it.
const TAB_PAD: i32 = 16;
/// How wide the feature tab's contents are at most: past it, the rest is
/// margin either side.
const TAB_MAX: i32 = 1760;
/// How high the header's title and sub lines are.
fn tab_title() -> i32 {
    quit_title() + 4
}
fn tab_sub() -> i32 {
    line(detail_font_size(), 8)
}
/// How high the header's buttons and the page's buttons are.
fn tab_button() -> i32 {
    line(font_size(), 15)
}
/// The header's buttons show only their icons on a tab narrower than
/// this, each `tab_button()` square.
pub const COMPACT_BUTTONS_BELOW: i32 = 1000;
/// The gap between the header and the rail, and under the rail.
const RAIL_GAP: i32 = 14;
/// A rail node's diameter, the gap under it, and the heights of the
/// stage's label and short line under that.
const NODE: i32 = 24;
const NODE_GAP: i32 = 6;
fn node_label() -> i32 {
    line(small_font_size(), 5)
}
fn node_line() -> i32 {
    line(detail_font_size(), 4)
}
/// How far a label's second line sits under its first, when it is too
/// wide for its slot and takes the short line's place.
fn rail_label_step() -> i32 {
    line(small_font_size(), 3)
}
/// The room between a done stage's agent logo and its model on the rail.
const RAIL_AGENT_GAP: i32 = 4;
/// The room left between a node and the line joining it to the next.
const CONNECTOR_GAP: i32 = 6;
/// The room kept over the rail for the line back to Build, there or not, so
/// the columns stay put when it comes.
const RAIL_BACK: i32 = 8;
/// How far over its nodes that line runs, how far from them it stops, the
/// radius of its corners and the size of its arrowhead.
const RAIL_BACK_RISE: i32 = 15;
const RAIL_BACK_CLEAR: i32 = 5;
const RAIL_BACK_CORNER: i32 = 5;
const RAIL_BACK_ARROW: i32 = 4;
/// How wide the activity's column is: the page takes the rest.
pub const ACTIVITY_W: i32 = 240;
/// Narrower than this, the activity has no column: its rows go at the
/// end of the page.
pub const ACTIVITY_BELOW: i32 = 1180;
/// The gap between the columns' cards, the room inside them, and their
/// corners.
const COLUMN_GAP: i32 = 12;
/// The height of the switch on Code review's page, and the gaps round it.
fn review_switch_h() -> i32 {
    line(font_size(), 15)
}
const REVIEW_SWITCH_GAP: i32 = 8;
/// The size of its bar of files viewed, and the least room left for its words.
const REVIEW_BAR_W: i32 = 120;
const REVIEW_BAR_H: i32 = 8;
const REVIEW_LEFT_MIN: i32 = 60;
const CARD_PAD: i32 = 12;
/// The corner of the tab's column cards.
const COLUMN_RADIUS: f32 = 8.0;
/// How far in from a card's top and bottom its scrollbar runs.
const BAR_INSET: i32 = 6;
/// The card of work running under the header: a row's height, the room
/// above and below the rows and at their ends, the gap between its parts,
/// the spinner and the gap after it, the bar of steps and the gap before
/// its count, and the gap under the card.
fn run_row() -> i32 {
    line(small_font_size(), 15)
}
const RUN_PAD: i32 = 4;
const RUN_INSET: i32 = 12;
const RUN_GAP: i32 = 10;
pub(super) const RUN_SPIN: i32 = 14;
const RUN_SPIN_GAP: i32 = 10;
const RUN_BAR_W: i32 = 72;
const RUN_BAR_H: i32 = 6;
const RUN_BAR_GAP: i32 = 8;
const RUN_BELOW: i32 = 4;
/// The line sweeping along the card's top: its height and how long one
/// sweep takes, and its share of the card's width.
pub(super) const SWEEP_H: i32 = 2;
pub(super) const SWEEP_PERIOD: std::time::Duration = std::time::Duration::from_millis(1600);
const SWEEP_SHARE: f64 = 0.3;

/// How wide the sweep moving along `track` is.
pub(super) fn sweep_width(track: Rect) -> i32 {
    (f64::from(track.size.w) * SWEEP_SHARE).round() as i32
}
/// The row of repository chips on a narrow tab, and a chip's height,
/// inner room and the gap between two.
fn chip_row() -> i32 {
    line(small_font_size(), 15)
}
const CHIP_PAD: i32 = 10;
const CHIP_GAP: i32 = 6;
/// A column's uppercase caption.
fn caption_px() -> i32 {
    line(detail_font_size(), 10)
}
/// A repository's row on the unfolded card, and the gap between two.
fn repo_row() -> i32 {
    line(font_size(), 13)
}
const REPO_GAP: i32 = 4;
/// The room above a group of rows' heading, past the first.
const REPO_GROUP_GAP: i32 = 6;
/// The room after the strip's label.
const REPOS_LABEL_GAP: i32 = 10;
/// What the strip's label says.
const REPOS_LABEL: &str = "Repos";
/// What the repositories show when the feature has none.
const NO_REPOS: &str = "No repositories";
/// What the activity column shows before anything ran.
const NO_ACTIVITY: &str = "Nothing yet";
/// How wide the chevron is on the strip's toggle, beside its text.
const TOGGLE_ICON: i32 = 22;
/// At least this many rows show when unfolded, however short the tab,
/// else the card takes at most `REPOS_CARD_SHARE` percent of the body.
const REPOS_CARD_ROWS: i32 = 3;
const REPOS_CARD_SHARE: i32 = 40;
/// A row's second part shows only with this much room.
const REPO_LINE_MIN: i32 = 40;
/// Room for a dot left of a row's text.
const DOT_ROOM: i32 = 18;
/// The room a line of the page's text has over its font's size, and the
/// tighter room of a card's tail line: the lines grow with the text.
const LINE_LEAD: i32 = 7;
const TAIL_LEAD: i32 = 5;
/// A line of small text, of body text, and of an agent's pane.
pub(super) fn small_line() -> i32 {
    Font::Small.size() as i32 + LINE_LEAD
}
pub(crate) fn body_line() -> i32 {
    Font::Body.size() as i32 + LINE_LEAD
}
/// How high a stage page's title is.
fn title_line() -> i32 {
    body_line() + 6
}
/// How high the page's bar is: its title's line.
fn page_bar_px() -> i32 {
    title_line()
}
fn tail_line_px() -> i32 {
    Font::Small.size() as i32 + TAIL_LEAD
}
/// The gap between the parts of a page.
const PAGE_GAP: i32 = 16;
/// The gap between a review's heading and the card under it.
const HEADING_GAP: i32 = 2;
/// An agent card's inner room and its header's height.
const AGENT_PAD: i32 = 10;
/// The room between the parts of a finding's card.
const FINDING_GAP: i32 = 6;
/// The room inside the card of the user's comment on a finding.
const COMMENT_PAD: i32 = 8;
/// How far a check card's text stands right of its dot's left edge.
const CHECK_DOT_ROOM: i32 = DOT + 8;
/// How far a round card's lines under one thing it was asked go in.
const ROUND_INDENT: i32 = 12;
/// The room after each thing a round card says it was asked.
const ROUND_ITEM_GAP: i32 = 4;
/// A sheet row's room above and below its text, its chevron's width, the
/// least its title gets beside its buttons, and the gap after the words of
/// its steps.
const SHEET_PAD: i32 = 6;
const SHEET_FOLD: i32 = 18;
const SHEET_TITLE_MIN: i32 = 120;
const SHEET_WORD_GAP: i32 = 10;
/// A small screenshot's most height and width on a criterion's row, and the
/// room between two.
const SHOT_HEIGHT: i32 = 72;
const SHOT_MAX_WIDTH: i32 = 160;
const SHOT_GAP: i32 = 8;
/// The × deleting a screenshot, in its top right corner, so far in.
const SHOT_DELETE: i32 = 18;
const SHOT_DELETE_INSET: i32 = 4;
/// Between a toolbar's buttons, and before its next word.
const SHEET_BUTTON_GAP: i32 = 2;
const TOOLBAR_GAP: i32 = 14;
const TOOLBAR_PADDING: i32 = 10;
/// How much of the accent the ground of selected text on the page has,
/// as the scrollback viewer's selection.
const PICKED_TINT: f32 = 0.35;
/// An agent or file card's head: as high as a title line, its name being
/// body text in bold.
fn agent_head() -> i32 {
    title_line()
}
/// Where an agent card's name starts, past its logo and dot.
const AGENT_TEXT_AT: i32 = 36;
/// The room an agent card keeps for its status beside its buttons.
const AGENT_STATUS_MIN: i32 = 96;
/// Between an agent card's head and the rows of buttons that left it.
const AGENT_ROWS_GAP: i32 = 4;
/// An agent card's chips: the outline's height, as its button's, the room
/// between it and its chips, a chip's width, a logo's size, and the label
/// in front of them on a card with no head.
fn pick_track() -> i32 {
    row_button()
}
const PICK_TRACK_PAD: i32 = 2;
const PICK_CHIP: i32 = 28;
const PICK_ICON: i32 = 14;
/// How far a chip that can't be picked is from the outline's ground to
/// `placeholder`: a logo plainly dimmer than one that can be.
const PICK_OFF: f32 = 0.5;
const PICK_LABEL: i32 = 48;
/// The room after a label longer than `PICK_LABEL` holds.
const PICK_LABEL_GAP: i32 = 8;
/// The room after a chip's name.
const PICK_NAME_PAD: i32 = 8;
/// How far a chip's name starts back inside its logo's room, close to it.
const PICK_NAME_IN: i32 = 4;
/// The widest the button picking an agent's model gets.
const AGENT_MODEL_MAX: i32 = 220;
/// The ways a repository can go on the Ship page, in `Route::ALL`'s order.
pub const SHIP_ROUTES: [&str; 3] = ["Pull request", "Merge only", "Nothing"];
/// How far a Ship page tick box sits in from its row's left edge.
const SHIP_STEP_INSET: i32 = 4;
/// The room between the recap's figure tiles.
const RECAP_TILE_GAP: i32 = 28;
/// A milestone's row, and the progress bar's height.
fn milestone_row() -> i32 {
    body_line()
}
const PROGRESS: i32 = 6;
/// The most lines a wrapped text takes; the last ends in "…".
const MAX_WRAP: usize = 4;

/// What a feature tab's text is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Font {
    Heading,
    /// A file's second level heading: between `Heading` and `Body`.
    Subheading,
    Body,
    Small,
    Detail,
}

impl Font {
    /// Its size: the one the page's text is measured and painted at, and
    /// its lines (`body_line()`, `small_line()`, `tail_line_px()`) grow from. A step
    /// over the chrome's own, as the page is read, not glanced at.
    pub(super) fn size(self) -> f32 {
        match self {
            Self::Heading => title_font_size(),
            Self::Subheading => (title_font_size() + label_font_size()) / 2.0,
            Self::Body => label_font_size(),
            Self::Small => font_size(),
            Self::Detail => detail_font_size(),
        }
    }
}

/// What colour a piece of text is, from the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ink {
    Text,
    Muted,
    Error,
    /// What an agent card waits for, in the colour of its frame.
    Warning,
    Tone(CheckTone),
}

impl Ink {
    pub(super) fn color(self, p: &Palette) -> Rgb {
        match self {
            Self::Text => p.text,
            // The page's secondary text, a step nearer the text than the
            // chrome's: it is read, not only glanced at.
            Self::Muted => mix(p.muted, p.text, 0.3),
            Self::Error => p.error,
            Self::Warning => p.warning,
            Self::Tone(tone) => tone.color(p),
        }
    }
}

/// `text`'s words, a group in brackets ("(run / 21)") kept as one, so a
/// line doesn't break inside it.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut depth = 0i32;
    for word in text.split_whitespace() {
        match words.last_mut() {
            Some(last) if depth > 0 => {
                last.push(' ');
                last.push_str(word);
            }
            _ => words.push(word.to_owned()),
        }
        depth += word.matches(['(', '[']).count() as i32;
        depth -= word.matches([')', ']']).count() as i32;
        depth = depth.max(0);
    }
    words
}

thread_local! {
    /// What `wrapped` measured, by a hash of what it was asked: the tab is
    /// laid out every frame, and a page of findings has many long texts.
    static WRAP_MEMO: RefCell<HashMap<u64, Rc<Vec<String>>>> = RefCell::new(HashMap::new());
}

/// How many texts `WRAP_MEMO` holds before it starts again.
const WRAP_MEMOS: usize = 2048;

/// `text` cut to fit `width` at `size`, with an ellipsis if it had to be.
/// A card's state split into what was decided and why: "dismissed: not
/// reachable" into "dismissed" and "not reachable"; "fixed" has no why.
fn decision(state: &str) -> (&str, &str) {
    state.split_once(": ").unwrap_or((state, ""))
}

/// What `wrap_to` gave lately, by its text, size, width and line limit.
type WrapKey = (String, u32, i32, usize);

/// How many wraps `WRAPS` keeps before it starts over: a tab's worth, many
/// times over.
const WRAPS_MAX: usize = 8192;

thread_local! {
    /// The tab is laid out every frame and for every pointer move, and
    /// measuring a line word by word is most of that: a feature's long
    /// activity took 8 ms a layout, and the pointer lagged seconds behind.
    static WRAPS: RefCell<HashMap<WrapKey, Vec<String>>> = RefCell::new(HashMap::new());
}

/// The room left between a repository row's name and its stat, between
/// the stat's counts, and the least of the name the stat leaves showing.
const STAT_GAP: i32 = 8;
const STAT_SPACE: i32 = 5;
const STAT_NAME_MIN: i32 = 40;

/// The most lines an activity row takes; the last ends in "…".
const ACTIVITY_LINES: usize = 2;

/// How far the ground of a check's output goes from the card's towards its
/// text.
const OUTPUT_GROUND: f32 = 0.06;

/// A repository's `stat` as words: its files, the lines added, the lines
/// removed, each left out when 0.
fn stat_parts(stat: Stat) -> [Option<String>; 3] {
    let files = match stat.files {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    };
    [
        (stat.files > 0).then_some(files),
        (stat.added > 0).then(|| format!("+{}", stat.added)),
        (stat.removed > 0).then(|| format!("\u{2212}{}", stat.removed)),
    ]
}

/// What the strip's toggle says beside its chevron.
fn repos_toggle_label(view: &FeatureTabView) -> Option<String> {
    (!view.expanded && view.more > 0).then(|| format!("{} more", view.more))
}

/// How wide things `widths` wide are on one row, with their gaps.
fn row_width(widths: &[i32]) -> i32 {
    widths.iter().sum::<i32>() + QUIT_BUTTON_GAP * (widths.len() as i32 - 1).max(0)
}

/// Where things `widths` wide go, in their order, between `left` and
/// `right`: each its `x` and row, as many to a row as fit, the rows ending
/// at `right`.
fn rows_from_right(widths: &[i32], left: i32, right: i32) -> Vec<(i32, i32)> {
    let mut rows: Vec<Vec<i32>> = Vec::new();
    for &w in widths {
        match rows.last_mut() {
            Some(row) if row_width(row) + QUIT_BUTTON_GAP + w <= right - left => row.push(w),
            _ => rows.push(vec![w]),
        }
    }
    let mut placed = Vec::with_capacity(widths.len());
    for (r, row) in rows.iter().enumerate() {
        let mut x = right - row_width(row);
        for w in row {
            placed.push((x, r as i32));
            x += w + QUIT_BUTTON_GAP;
        }
    }
    placed
}

/// How high the rows of `rows_from_right` are, none for nothing placed.
fn rows_height(placed: &[(i32, i32)]) -> i32 {
    placed.last().map_or(0, |(_, row)| {
        (row + 1) * row_button() + row * QUIT_BUTTON_GAP
    })
}

/// The page's column: the selected stage's title, about, status, buttons
/// and sections, then the activity if it has no column.
/// The word before an agent card's chips while no agent has run: what it
/// is for (`status`), else "Agent".
fn pick_word(status: &str) -> &str {
    if status.is_empty() { "Agent" } else { status }
}

/// Where the agent cards' choices go, each by its stage: its chips (their
/// outline, then each) and the button picking its model.
#[derive(Default)]
struct AgentChoiceSpots {
    picks: Vec<(Stage, Rect, Vec<Rect>)>,
    model: Vec<(Stage, Rect)>,
    effort: Vec<(Stage, Rect)>,
}

/// The buttons of `page` that act on the stage as a whole: those no card
/// holds, its primary and its `⋯` rows apart. A filled one goes last.
fn free_buttons(page: &StagePage) -> Vec<usize> {
    let held: Vec<usize> = page
        .sections
        .iter()
        .flat_map(|sec| match sec {
            PageSection::Agent { buttons, .. } => buttons.clone(),
            PageSection::File { buttons, .. } | PageSection::Milestones { buttons, .. } => {
                buttons.clone()
            }
            PageSection::Toolbar { groups } => groups.iter().flat_map(|(_, b)| b.clone()).collect(),
            PageSection::Finding(card) => (card.buttons.iter().chain(&card.comment_buttons))
                .copied()
                .collect(),
            PageSection::Round(card) => card.buttons.clone(),
            PageSection::ShipGroup(group) => group.buttons(),
            PageSection::Recap(card) => card.buttons.clone(),
            PageSection::Review(summary) => summary.buttons.clone(),
            _ => Vec::new(),
        })
        .collect();
    let mut free: Vec<usize> = (0..page.buttons.len())
        .filter(|i| !held.contains(i) && page.primary != Some(*i) && !page.menu.contains(i))
        .collect();
    free.sort_by_key(|&i| page.buttons[i].style == ButtonStyle::Primary);
    free
}

/// Where `ReviewSwitch`'s parts go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSwitchSpots {
    pub track: Rect,
    pub segments: [Rect; 2],
    /// How many files are viewed, drawn as a bar, while there is room.
    pub bar: Option<Rect>,
    /// What is left, in words.
    pub left: Rect,
    /// The segments say their figures: there is room.
    pub full: bool,
    /// Where each of `ReviewSwitch::buttons` goes; none for one the row has
    /// no room for, the leftmost going first.
    pub buttons: Vec<Option<Rect>>,
    /// `ReviewSwitch::picks`' outline and chips, and its model's button,
    /// left of the buttons while there is room.
    pub picks: Option<(Rect, Vec<Rect>)>,
    pub model: Option<Rect>,
    pub effort: Option<Rect>,
}

/// How many layouts `TAB_LAYOUTS` keeps: the frame's, and the slices' laid
/// out at their own origins.
const TAB_LAYOUTS_MAX: usize = 4;

/// Whether the header has a `⋯` menu: the feature's own rows, or the page's
/// rare buttons.
pub fn has_menu(view: &FeatureTabView) -> bool {
    !view.remove.is_empty() || !view.page.menu.is_empty()
}

/// The ground of the card of work running: the columns' cards' with a
/// touch of the accent, so it stands out as live.
fn running_ground(p: &Palette) -> Rgb {
    mix(p.panel, p.accent, 0.06)
}

/// The edge of that card.
fn running_edge(p: &Palette) -> Rgb {
    mix(p.border, p.accent, 0.45)
}

/// Where a row of work running goes (see `RunningRow`), and its parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunningSpots {
    pub row: Rect,
    pub spinner: Rect,
    pub word: Rect,
    pub what: Rect,
    /// The bar of steps and its count, when it counts them.
    pub bar: Option<(Rect, Rect)>,
    pub took: Rect,
    pub buttons: Vec<Rect>,
}

/// A line's runs, as `markdown::Styled` has them.
pub(super) type Runs = [(std::ops::Range<usize>, Inline)];

/// A line of text: what it says, its font, whether bold, its runs and
/// whether a code block's line.
pub(super) type LineText<'a> = (&'a str, Font, bool, &'a Runs, bool);

/// What the strip's chip standing for `n` hidden repositories says: "+N"
/// for those after the chips, "N+" for those before.
fn more_label(n: usize, after: bool) -> String {
    match after {
        true => format!("+{n}"),
        false => format!("{n}+"),
    }
}

/// A rail node's circle in its `slot`: at the slot's top middle.
fn node_circle(slot: Rect) -> Rect {
    Rectangle::new(
        (slot.loc.x + (slot.size.w - NODE) / 2, slot.loc.y).into(),
        (NODE, NODE).into(),
    )
}

/// An agent card's head row at `card`, inside its padding.
fn agent_card_head(card: Rect) -> Rect {
    Rectangle::new(
        (card.loc.x + AGENT_PAD, card.loc.y + AGENT_PAD).into(),
        (card.size.w - 2 * AGENT_PAD, agent_head()).into(),
    )
}

/// Where the status dot of the agent card at `card` goes.
fn agent_card_dot(card: Rect) -> Rect {
    Rectangle::new(
        (
            card.loc.x + AGENT_PAD + 22,
            card.loc.y + AGENT_PAD + (agent_head() - DOT) / 2,
        )
            .into(),
        (DOT, DOT).into(),
    )
}

/// How wide a repository's dot is, on its row or chip.
const REPO_DOT: i32 = 8;

/// Where the dot of a repository's row at `row` goes, left of its name.
fn repo_row_dot(row: Rect) -> Rect {
    Rectangle::new(
        (row.loc.x + 6, row.loc.y + (row.size.h - REPO_DOT) / 2).into(),
        (REPO_DOT, REPO_DOT).into(),
    )
}

/// Where the dot of a repository's chip at `chip` goes.
fn repo_chip_dot(chip: Rect) -> Rect {
    Rectangle::new(
        (
            chip.loc.x + CHIP_PAD,
            chip.loc.y + (chip.size.h - REPO_DOT) / 2,
        )
            .into(),
        (REPO_DOT, REPO_DOT).into(),
    )
}

/// Where a milestone row's mark goes.
fn milestone_mark(row: Rect) -> Rect {
    Rectangle::new(
        (row.loc.x, row.loc.y + (row.size.h - 14) / 2).into(),
        (14, 14).into(),
    )
}

/// The blinking dot (`DOT` across) over a repository's still dot's
/// `spot`.
fn repo_blinker(spot: Rect) -> Rect {
    Rectangle::new(spot.loc, (DOT, DOT).into())
}

/// The colour of the line back follows who has the next move: the Build
/// agent while it runs, else the user if something waits for them.
fn rail_back_color(view: &FeatureTabView, back: RailBack, p: &Palette) -> Rgb {
    let mark = |i: usize| view.rail.get(i).map(|n| n.mark);
    if mark(back.to) == Some(NodeMark::Fixing) {
        p.accent
    } else if [back.to, back.from]
        .iter()
        .any(|i| mark(*i) == Some(NodeMark::Waiting))
    {
        p.warning
    } else {
        p.accent
    }
}

/// How far the glow round the current stage's node reaches past it.
const PULSE_HALO: i32 = 7;
/// How opaque the glow is at the top of its pulse.
const PULSE_PEAK: f32 = 0.7;

/// How opaque the current node's glow is drawn when the pulse stands at
/// `pulse` (0 to 1, see `anim::pulse`).
pub fn rail_pulse_alpha(pulse: f32) -> f32 {
    PULSE_PEAK * pulse.clamp(0.0, 1.0)
}

/// A part of the feature tab drawn in a buffer of its own, over the
/// ground and cards of `Painter::feature_tab_back`, so a change to one
/// (a hover, a key move, a column scrolled) draws only that one again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TabSlice {
    /// The header, the rail and its rule, and a narrow tab's strip of
    /// repository chips: from the tab's top to the columns.
    Head,
    /// The page's bar: its title and its buttons, over its columns.
    Bar,
    /// A column's contents, unscrolled: scrolling it moves its buffer. A
    /// very long column's buffer holds only what shows (see `TALL_COLUMN`).
    Column(TabColumn),
    Hints,
}

/// Physical pixels a column's buffer may be high: one taller holds only
/// what shows of it, and is drawn again as it scrolls.
const TALL_COLUMN: f64 = 8192.0;

/// Whether button `i` of `page` may show on its bar: its primary, or one no
/// card holds.
fn on_bar(page: &StagePage, i: usize) -> bool {
    page.primary == Some(i) || free_buttons(page).contains(&i)
}

/// `view` with only what `slice` draws from it kept (and the rest
/// emptied): what its buffer is cached by, with where it goes.
fn slice_view(view: &FeatureTabView, slice: TabSlice) -> FeatureTabView {
    let mut v = FeatureTabView {
        title: String::new(),
        sub: String::new(),
        which: None,
        remove: "",
        rail: Vec::new(),
        back: None,
        repos: Vec::new(),
        repos_error: None,
        repo: 0,
        focus: TabArea::Stages,
        review_page: view.review_page,
        review_switch: None,
        test_strip: None,
        review_keys: view.review_keys,
        expanded: view.expanded,
        more: 0,
        picked: None,
        repo_notes: Vec::new(),
        page: StagePage {
            primary: None,
            menu: Vec::new(),
            title: String::new(),
            about: String::new(),
            status: None,
            buttons: Vec::new(),
            sections: Vec::new(),
        },
        activity: Vec::new(),
        running: Vec::new(),
        running_more: 0,
        scroll: [0.0; 3],
        hover: None,
        hints: Vec::new(),
        marks: PageMarks::default(),
        // Where it goes moves the columns: every slice lays it out.
        searchable: view.searchable,
        search: (view.search.as_ref()).map(|_| super::SearchBar::default()),
    };
    use FeatureTabHit as H;
    let strip = !view.expanded;
    let repos = |v: &mut FeatureTabView| {
        v.repos = view.repos.clone();
        v.repos_error = view.repos_error.clone();
        v.repo = view.repo;
        v.focus = view.focus;
    };
    v.hover = view.hover.filter(|hit| match slice {
        TabSlice::Head => {
            matches!(
                hit,
                H::Prev
                    | H::Next
                    | H::Button(_)
                    | H::Node(_)
                    | H::ToggleRepos
                    | H::ReviewView(_)
                    | H::ReviewButton(_)
                    | H::Running(_)
                    | H::RunningButton(..)
            ) || strip && matches!(hit, H::Repo(_) | H::MoreRepos(_))
        }
        TabSlice::Bar => match hit {
            H::PageButton(i) => on_bar(&view.page, *i),
            H::ReviewButton(_)
            | H::AgentPick(Stage::Build, _)
            | H::AgentPickOff(Stage::Build, _)
            | H::AgentModel(Stage::Build)
            | H::AgentEffort(Stage::Build) => view.review_page,
            H::Search(_) => true,
            _ => false,
        },
        TabSlice::Column(TabColumn::Repos) => {
            matches!(hit, H::Repo(_) | H::RepoButton(..) | H::RepoRemove(_))
        }
        TabSlice::Column(TabColumn::Page) => {
            matches!(
                hit,
                H::PageButton(_)
                    | H::AgentPick(..)
                    | H::AgentModel(_)
                    | H::AgentEffort(_)
                    | H::AgentChoice(..)
                    | H::ShipRoute(..)
                    | H::ShipRow(_)
            )
        }
        TabSlice::Column(TabColumn::Activity) => false,
        TabSlice::Hints => matches!(hit, H::Hint(_)),
    });
    match slice {
        TabSlice::Head => {
            v.title = view.title.clone();
            v.sub = view.sub.clone();
            v.which = view.which;
            v.remove = view.remove;
            v.rail = view.rail.clone();
            v.back = view.back;
            v.focus = view.focus;
            v.more = view.more;
            v.review_switch = view.review_switch.clone();
            v.test_strip = view.test_strip.clone();
            // Their clocks go over it (see `FeatureTabLayers::parts`).
            v.running = (view.running.iter())
                .map(|row| RunningRow {
                    took: String::new(),
                    ..row.clone()
                })
                .collect();
            v.running_more = view.running_more;
            v.page.menu = view.page.menu.clone();
            if strip {
                repos(&mut v);
            }
        }
        TabSlice::Bar => {
            v.page.title = view.page.title.clone();
            v.page.primary = view.page.primary;
            // Only what may show on it: a card's own buttons don't draw it
            // again.
            v.page.buttons = (view.page.buttons.iter().enumerate())
                .map(|(i, b)| match on_bar(&view.page, i) {
                    true => b.clone(),
                    false => PageButton {
                        label: String::new(),
                        style: ButtonStyle::Plain,
                    },
                })
                .collect();
            if view.review_page {
                v.review_switch = view.review_switch.clone();
            }
            v.search = view.search.clone();
        }
        TabSlice::Column(TabColumn::Repos) => {
            repos(&mut v);
            v.picked = view.picked;
            v.repo_notes = view.repo_notes.clone();
        }
        TabSlice::Column(TabColumn::Page) => {
            v.page = view.page.clone();
            v.page.sections.iter_mut().for_each(still_clock);
            v.activity = view.activity.clone();
            v.marks = view.marks.clone();
        }
        TabSlice::Column(TabColumn::Activity) => v.activity = view.activity.clone(),
        TabSlice::Hints => v.hints = view.hints.clone(),
    }
    v
}

/// A run of the page column's pieces drawn in a buffer of its own: a card,
/// a row or a line, and what of its neighbours reaches into it. A hover or
/// a selection then draws again only the bands it changes, not the whole
/// column (a long Manual test sheet took a tenth of a second each).
pub(super) struct PageBand {
    /// Where it goes, unscrolled, in output coordinates: across the column,
    /// its edges on whole physical pixels.
    pub(super) rect: Rect,
    /// Its pieces, as `FeatureTabLayout::pieces` has them, in their order.
    pub(super) pieces: Vec<usize>,
}

/// How big screenshot `shot` shows in `room` wide: at most `SHOT_HEIGHT`
/// tall and `SHOT_MAX_WIDTH` wide. One whose file can't be read is a 16:9
/// box.
fn shot_box(shot: &SheetShot, room: i32) -> (i32, i32) {
    let (w, h) = (shot.size)
        .filter(|(w, h)| *w > 0 && *h > 0)
        .map_or((16.0, 9.0), |(w, h)| (w as f64, h as f64));
    let room = room.max(1) as f64;
    let width = (SHOT_HEIGHT as f64 * w / h)
        .min(SHOT_MAX_WIDTH as f64)
        .min(room)
        .max(1.0);
    (
        width.round() as i32,
        (width * h / w).round().max(1.0) as i32,
    )
}

/// The page section piece `piece` paints from, if one.
/// `clock` with every digit its widest: what its place is laid out for.
fn widest(clock: &str) -> String {
    (clock.chars())
        .map(|ch| if ch.is_ascii_digit() { '8' } else { ch })
        .collect()
}

/// `section` as a cache key has it: a card's clock goes over it (see
/// `Piece::Clock`), so only its place counts, not the time it tells.
fn still_clock(section: &mut PageSection) {
    if let PageSection::Finding(card) = section {
        card.clock = widest(&card.clock);
    }
}

/// What a feature tab's ground is drawn from: the tab's size, its
/// columns' places, the theme and the scale.
type BackKey = (Size<i32, Logical>, [Option<Rect>; 3], super::Theme, f64);
/// What a slice is drawn from: what it shows of the view, where it goes
/// (in the tab), the tab's size, the theme and the scale.
type SliceKey = (FeatureTabView, Rect, Size<i32, Logical>, super::Theme, f64);

/// What a column's thumb is drawn from: its size, the theme and the
/// scale.
type ThumbKey = (Size<i32, Logical>, super::Theme, f64);
/// What page search's ticks are drawn from: where they go down the track,
/// the track's size, the theme and the scale.
type TicksKey = (Vec<(f64, bool)>, Size<i32, Logical>, super::Theme, f64);

/// The feature tab as the chrome shows it, fading in and out (see
/// `Overlay`): its ground and cards, then a buffer per slice (see
/// `TabSlice`) and a thumb per column that scrolls, each drawn again
/// only when what it shows changes.
/// A clock's buffer's key: its text, its place's size, and its font's
/// size and colour.
#[derive(Clone, PartialEq)]
pub(super) struct ClockKey {
    text: String,
    size: Size<i32, Logical>,
    font: u32,
    color: Rgb,
    scale: f64,
}

impl ClockKey {
    pub(super) fn new(
        text: &str,
        size: Size<i32, Logical>,
        font: f32,
        color: Rgb,
        scale: f64,
    ) -> Self {
        Self {
            text: text.to_owned(),
            size,
            font: font.to_bits(),
            color,
            scale,
        }
    }
}

/// How a feature's current stage stands, for its card's mark and line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CardTone {
    /// Nothing runs and nothing waits.
    #[default]
    Idle,
    /// An agent or a job of it runs.
    Working,
    /// It waits for the user.
    Waits,
    /// It failed or is blocked.
    Failed,
}

impl CardTone {
    /// The colour of the card's stage mark.
    pub(super) fn mark_color(self, p: &Palette) -> Rgb {
        match self {
            Self::Idle => p.placeholder,
            Self::Working => Standing::Working.color(p),
            Self::Waits => Standing::Yours.color(p),
            Self::Failed => Standing::Failed.color(p),
        }
    }

    /// The colour of the card's line.
    pub(super) fn text_color(self, p: &Palette) -> Rgb {
        match self {
            Self::Idle | Self::Working => p.muted,
            Self::Waits => p.warning,
            // The error colour alone is short of 4.5:1 on a hovered row.
            Self::Failed => mix(p.error, p.text, 0.3),
        }
    }
}

/// What a feature's card says of it, on its row in the Features section or
/// on the header of its own workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FeatureCard {
    /// Each stage as the rail of its feature tab reads it.
    pub marks: Vec<NodeMark>,
    /// The stage it is at; none once every stage is done.
    pub stage: Option<Stage>,
    /// How that stage stands, in words: "Build · milestone 2/5".
    pub line: String,
    pub tone: CardTone,
    /// Whether a gate holds it for the user, as the inbox counts them.
    pub gate: bool,
    /// How many repositories it holds.
    pub repos: usize,
}

impl FeatureCard {
    /// Which stage dot has `mark`, the first if several do.
    fn dot_marked(&self, mark: NodeMark) -> Option<usize> {
        self.marks.iter().position(|m| *m == mark)
    }

    /// The stage dot that is big: the stage its icon and line are about,
    /// unless the flow went back from it: then the one the rail pulses.
    pub(crate) fn big_dot(&self) -> Option<usize> {
        let stage = (self.stage).and_then(|s| Stage::ALL.iter().position(|a| *a == s));
        let left =
            stage.filter(|k| matches!(self.marks.get(*k), Some(NodeMark::Ran | NodeMark::Paused)));
        self.dot_marked(NodeMark::Fixing)
            .or_else(|| left.and_then(|_| self.dot_marked(NodeMark::Current)))
            .or(stage)
    }

    /// The stage dot that blinks: the big one, while it runs.
    pub(crate) fn running_dot(&self) -> Option<usize> {
        self.big_dot().filter(|k| {
            self.tone == CardTone::Working || self.marks.get(*k) == Some(&NodeMark::Fixing)
        })
    }

    /// Whether it shows how many repositories it holds: only with several.
    pub(super) fn shows_repos(&self) -> bool {
        self.repos > 1
    }
}

/// A sidebar row for an open feature that has no workspace.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FeatureRowView {
    pub title: String,
    pub card: FeatureCard,
}

/// How big a stage dot of a sidebar row is, and the gap between two.
pub(super) const STAGE_DOT: i32 = 8;
pub(super) const STAGE_DOT_GAP: i32 = 2;
/// How big the dot of the stage a feature is at is: it is the one to click.
pub(super) const STAGE_DOT_BIG: i32 = 14;

/// Where stage dot `k` of the dots starting at `dots` goes, with dot `big`
/// the big one.
pub(super) fn stage_dot_rect(dots: Rect, big: Option<usize>, k: usize) -> Rect {
    let across = |i: usize| {
        if big == Some(i) {
            STAGE_DOT_BIG
        } else {
            STAGE_DOT
        }
    };
    let x = (0..k).map(|i| across(i) + STAGE_DOT_GAP).sum::<i32>();
    let d = across(k);
    Rectangle::new(
        (dots.loc.x + x, dots.loc.y + (dots.size.h - d) / 2).into(),
        (d, d).into(),
    )
}

/// How far across a stage dot is drawn in its `spot`, in pixels: a pixel
/// short of it, so its edge stays smooth.
fn stage_dot_across(spot: Rect, scale: f64) -> f32 {
    (spot.size.w - 1) as f32 * scale as f32
}

/// Which of the stage dots starting at `dots`, with dot `big` the big one,
/// is at `x`: the nearest, as the gaps between them belong to them.
pub(super) fn stage_dot_at(dots: Rect, big: Option<usize>, x: f64) -> usize {
    (0..Stage::ALL.len() - 1)
        .find(|k| {
            let r = stage_dot_rect(dots, big, *k);
            x < (r.loc.x + r.size.w) as f64 + STAGE_DOT_GAP as f64 / 2.0
        })
        .unwrap_or(Stage::ALL.len() - 1)
}

/// How wide `marks` stage dots are in a sidebar row, one of them big.
pub(super) fn stage_marks_width(marks: usize) -> i32 {
    if marks == 0 {
        return 0;
    }
    marks as i32 * (STAGE_DOT + STAGE_DOT_GAP) - STAGE_DOT_GAP + STAGE_DOT_BIG - STAGE_DOT
}
