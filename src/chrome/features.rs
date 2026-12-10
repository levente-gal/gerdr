//! The features' surfaces (see `crate::features`): the new feature dialog
//! over everything, the feature tab (the full-size first tab of a
//! feature's workspace: a header, the stages' rail, the repositories' strip
//! that unfolds into rows, and the stage page's and activity's columns,
//! each scrolled on its own), and
//! the stage marks the sidebar's feature rows show.

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

use super::{
    AGENT_ICON, BUTTON_PADDING, ButtonStyle, CARD_RADIUS, CHECKBOX_GAP, CHECKBOX_SIZE, Canvas,
    Check, DIALOG_WIDTH, DOT, Dot, FieldSpot, ListBar, POPUP_RADIUS, Painter, Palette,
    QUIT_BUTTON_GAP, QUIT_LINE_GAP, QUIT_PADDING, Rect, Rgb, SHADOW, STATUS_WIDTH, Thumb,
    agent_icon, band, button_width, check, checkbox_row, chevron_down, chevron_side, ci_mark,
    coverage, cross, detail_font_size, dialog_buttons, field_text, focus_ring, font_size,
    footer_hint_spots, gutter_track, hint_strs, icon_sdf, label_font_size, line, measure,
    measure_bold, measured_footer_height, mix, phys, physical, quit_body, quit_button, quit_title,
    rect_px, segment, segment_tint, small_font_size, status_dot, title_font_size,
    wrap_field_height,
};
use super::{
    Standing, cards, code_mark,
    doc_layout::{self, DOC_CODE_PAD, DocPiece},
    ellipsis, eye, flask, glyphs, magnifier, plan_review_mark,
    repos::draw_counted,
    ship_arrow, sparkle, text_lines,
};
use crate::github::ci::CiState;
use crate::ui::text_field::Line;
use crate::{
    agents::icons::AgentIcon,
    feature::{Stage, page::Stat},
    geometry::{Logical, Point, Rectangle, Size},
    text::markdown::{DocBlock, Inline, spans},
};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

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

/// Where the new feature dialog's parts go with `repos` repositories, an
/// error line if `error`, a Reviewer row if there are `reviewers`, centred
/// on an output of `size`: as many repositories as fit.
pub fn new_feature_layout(
    size: Size<i32, Logical>,
    repos: usize,
    error: bool,
    reviewers: &[AgentChip],
) -> NewFeatureLayout {
    // Its line has room kept, so the dialog doesn't grow when one shows.
    let error_h = quit_body() + QUIT_LINE_GAP;
    let reviewer_h = match reviewers.is_empty() {
        true => 0,
        false => pick_track() + ROWS_END,
    };
    let fixed = 2 * QUIT_PADDING
        + quit_title()
        + QUIT_LINE_GAP
        + quit_button()
        + QUIT_LINE_GAP
        + error_h
        + quit_body()
        + QUIT_LINE_GAP
        + quit_button()
        + QUIT_LINE_GAP
        + ROWS_END
        - ROW_GAP
        + quit_button()
        + reviewer_h;
    let fit = ((size.h - 2 * MARGIN - fixed) / (checkbox_row() + ROW_GAP)).max(1) as usize;
    let shown = repos.min(fit);
    let height = fixed + shown as i32 * (checkbox_row() + ROW_GAP);
    let width = DIALOG_WIDTH.min(size.w);
    let panel = Rectangle::new(
        (
            ((size.w - width) / 2).max(0),
            ((size.h - height) / 2).max(0),
        )
            .into(),
        (width, height).into(),
    );
    let (x, mut y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let inner = width - 2 * QUIT_PADDING;
    let mut next = |h: i32| {
        let rect = Rectangle::new((x, y).into(), (inner, h).into());
        y += h + QUIT_LINE_GAP;
        rect
    };
    let title = next(quit_title());
    let field = next(quit_button());
    let error_line = next(quit_body());
    let error = error.then_some(error_line);
    let root = next(quit_body());
    let projects = next(quit_button());
    let link_w = button_width(LINK_BUTTON[0]).max(button_width(LINK_BUTTON[1]));
    let link = Rectangle::new(
        (projects.loc.x + projects.size.w - link_w, projects.loc.y).into(),
        (link_w, quit_button()).into(),
    );
    let rows: Vec<Rect> = (0..shown as i32)
        .map(|i| {
            let y = y + i * (checkbox_row() + ROW_GAP);
            Rectangle::new((x, y).into(), (inner, checkbox_row()).into())
        })
        .collect();
    let bases = (rows.iter())
        .map(|row| {
            let x = row.loc.x + row.size.w - ROW_INSET - BASE_BUTTON_W;
            Rectangle::new((x, row.loc.y).into(), (BASE_BUTTON_W, row.size.h).into())
        })
        .collect();
    let buttons = dialog_buttons(panel, &NEW_FEATURE_BUTTONS);
    let reviewer = (!reviewers.is_empty()).then(|| {
        let y = y + shown as i32 * (checkbox_row() + ROW_GAP) - ROW_GAP + ROWS_END;
        let row = Rectangle::new((x, y).into(), (inner, pick_track()).into());
        let label = ROW_INSET + width_of(REVIEWER_LABEL, font_size()).ceil() as i32 + PLACE_GAP;
        let names: Vec<&str> = reviewers.iter().map(|c| c.name.as_str()).collect();
        let (track, chips) = agent_pick_rects(&names, x + label, y, inner - label);
        (row, track, chips)
    });
    NewFeatureLayout {
        panel,
        title,
        field,
        error,
        root,
        projects,
        link,
        rows,
        bases,
        buttons: [buttons[0], buttons[1]],
        reviewer,
    }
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

/// A bar counting `total` things in `bar`: each of `parts` fills its share in
/// its colour, from the left, one after the other; the rest is the track.
fn count_bar(
    c: &mut Canvas,
    bar: Rect,
    parts: &[(usize, Rgb)],
    total: usize,
    scale: f64,
    p: &Palette,
) {
    let (x, y, w, h) = rect_px(bar, scale);
    c.rounded(x, y, w, h, h / 2.0, p.border);
    if total == 0 {
        return;
    }
    // From the whole share down, each over the last: rounded ends overlap.
    let mut upto: usize = parts.iter().map(|(n, _)| n).sum::<usize>().min(total);
    for (n, tone) in parts.iter().rev() {
        if upto > 0 && *n > 0 {
            let f = upto as f32 / total as f32;
            c.rounded(x, y, (w * f).max(h), h, h / 2.0, *tone);
        }
        upto = upto.saturating_sub(*n);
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
    /// Build's choice: one agent through all milestones, or a fresh one
    /// per milestone (`fresh`). With `fixes`, a fix page's: the next fixes
    /// go to the Build agent open, or to a fresh one.
    MilestoneMode { fresh: bool, fixes: bool },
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

/// A fix round as the page of the stage that asked lists it: how it stands,
/// who made its fixes and when, what it was asked, its fixes ticked as they
/// are made, and what they changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundCard {
    /// What it is called: "Manual test 2".
    pub label: String,
    /// How it stands, as a check's dot says it: blinking while its fixes are
    /// being made.
    pub dot: Dot,
    /// How it stands, in words and their tone: "fixes made".
    pub state: CheckLine,
    /// Who made the fixes and when, muted: "Claude Code · opus · sent 2h ago".
    pub meta: String,
    /// What it was asked to fix, each with how it stands now, under
    /// `asked_caption`: "Asked to fix", a review run's "Suggestions".
    pub asked: Vec<RoundAsked>,
    pub asked_caption: &'static str,
    /// Its fixes as the build log ticks them (`true` = made).
    pub fixes: Vec<(bool, String)>,
    /// Those an agent is at work on: they blink.
    pub running: Vec<usize>,
    /// What its fixes changed, a line per repository: "api · 3 files · +40
    /// −12".
    pub changed: Vec<String>,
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

/// How wide the pill of `tag` saying `text` is.
pub(super) fn pill_width(tag: FindingTag, text: &str) -> i32 {
    let size = Font::Small.size();
    let word = measure_bold(text, size).unwrap_or_else(|| width_of(text, size) * 9.0 / 8.0);
    let mark = if tag.marked() {
        PILL_MARK + PILL_MARK_GAP
    } else {
        0
    };
    2 * PILL_PAD + mark + word.ceil() as i32
}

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

/// Signed distance to the mark on `tag`'s pill, centred on the origin, `s`
/// pixels per logical pixel: a triangle for high, a diamond for medium, a
/// ring for low.
fn pill_mark(tag: FindingTag, x: f32, y: f32, s: f32) -> f32 {
    match tag {
        FindingTag::High => super::shapes::triangle_up(x, y + 0.5 * s, 4.0 * s),
        FindingTag::Medium => super::shapes::diamond(x, y, 4.2 * s),
        _ => super::shapes::ring(x, y, 3.2 * s, 1.5 * s),
    }
}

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
    /// It no longer asks for anything: fixed or dismissed.
    pub faded: bool,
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
    MilestoneMode(usize),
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

/// Where the feature tab's parts go, in output coordinates. What sits in
/// a column (`repos`, `page_buttons`, `pieces`) is placed as if it were
/// not scrolled: `FeatureTabView::scroll` moves it up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureTabLayout {
    /// With `FeatureTabView::review_page`: all under the rail's rule and the
    /// switch.
    pub review: Option<Rect>,
    /// With `FeatureTabView::review_switch`.
    pub review_switch: Option<ReviewSwitchSpots>,
    /// With `FeatureTabView::test_strip`, when there is no switch.
    pub test_strip: Option<TestStripSpots>,
    pub frame: Rect,
    pub title: Rect,
    pub sub: Rect,
    /// "2 of 3", and the buttons to the previous and next feature.
    pub switch: Option<(Rect, Rect, Rect)>,
    /// The header's `⋯` button, when it has a menu to open.
    pub buttons: Vec<Rect>,
    /// The page's bar over its columns (over the review, with
    /// `FeatureTabView::review_page`): its title, and its buttons at the
    /// right. Not scrolled.
    pub page_bar: Rect,
    /// The page's title, on its bar.
    pub bar_title: Rect,
    /// The page's buttons on its bar, each with its index in
    /// `StagePage::buttons`: those no card holds, then its primary
    /// (`StagePage::primary`) rightmost.
    pub bar_buttons: Vec<(usize, Rect)>,
    /// The header's buttons show only their icons: the tab is narrow.
    pub compact: bool,
    /// Each stage's node, with its label and line under it: what a click
    /// picks.
    pub nodes: Vec<Rect>,
    /// Each column's place (its card), indexed by `TabColumn`: Activity
    /// has none when the tab is narrower than `ACTIVITY_BELOW` (its rows
    /// go at the end of the page), and Repos none until the rows unfold,
    /// when it goes across the tab over the others.
    pub columns: [Option<Rect>; 3],
    /// How tall each column's contents are, indexed by `TabColumn`: how
    /// far it may scroll is this less its place's height.
    pub content: [i32; 3],
    /// The line of the repositories under the rail.
    pub strip: Rect,
    /// The card of work running, under the header: none while nothing
    /// runs.
    pub running_card: Option<Rect>,
    /// Its rows' parts, as `FeatureTabView::running`.
    pub running: Vec<RunningSpots>,
    /// The line counting the rows it has no room for.
    pub running_more: Option<Rect>,
    /// Its label, naming the repositories.
    pub repos_label: Rect,
    /// The chevron at its end, with what is left to see before it.
    pub repos_toggle: Rect,
    /// Each repository's row (or chip, in `strip`, not scrolled), indexed
    /// as `FeatureTabView::repos`.
    pub repos: Vec<Rect>,
    /// Each row's buttons, as its `buttons` has them; empty for one with
    /// no room, for a chip.
    pub repo_buttons: Vec<Vec<Rect>>,
    /// Each repository's × (`FeatureRepoRow::remove`), as in `repos`.
    pub repo_removes: Vec<Option<Rect>>,
    /// On the strip, the chips standing for the repositories that don't
    /// fit, before the shown ones and after them: each chip, the
    /// repository a click selects (the nearest hidden one), and its label.
    pub more_repos: Vec<(Rect, usize, String)>,
    /// Each page button's place, indexed as `StagePage::buttons`.
    pub page_buttons: Vec<Option<Rect>>,
    /// Each agent card's chips: its stage, their outline, and each chip as
    /// its `picks` has them.
    pub agent_picks: Vec<(Stage, Rect, Vec<Rect>)>,
    /// Each agent card's button picking its model, by its stage.
    pub agent_model: Vec<(Stage, Rect)>,
    /// Each agent card's button picking its effort, by its stage.
    pub agent_effort: Vec<(Stage, Rect)>,
    /// Build's milestone choice: its outline and two segments, unscrolled.
    pub milestone_mode: Option<(Rect, [Rect; 2])>,
    /// The Ship page's rows.
    pub ship: ShipSpots,
    /// Each finding's card, in the page's order; the Ship page's rows too,
    /// which the keyboard goes through the same way.
    pub finding_cards: Vec<Rect>,
    /// The footer, and where each hint goes in it.
    pub hints: Rect,
    pub hint_spots: Vec<(usize, Rect)>,
    /// What each column paints, indexed by `TabColumn`.
    pub(super) pieces: [Vec<(Rect, Piece)>; 3],
    /// The page's lines of text, top to bottom: what can be selected.
    pub texts: Vec<PageText>,
    /// The places page search found on the page, top to bottom.
    pub matches: Vec<PageMatch>,
    /// The one of `matches` gone to (`PageMarks::found_at`).
    pub found_at: Option<usize>,
    /// The button on the page's bar opening page search, at its right end.
    pub search_button: Option<Rect>,
    /// Page search's bar over the page's column, while open: its parts and
    /// where its count goes (see `search_spots`). Not scrolled.
    pub search: Option<(Vec<(super::SearchPart, Rect)>, Rect)>,
}

/// The note being written on a card of the tab laid out as `layout`,
/// where it shows, as the pointer and the selection care: `None` while it
/// is scrolled away.
pub fn feature_tab_field(
    view: &FeatureTabView,
    layout: &FeatureTabLayout,
    scale: f64,
) -> Option<FieldSpot> {
    // Page search's field, while it has the keys.
    if let Some(bar) = view.search.as_ref().filter(|b| b.focused) {
        let area = layout.search_part(super::SearchPart::Field)?;
        return Some(FieldSpot {
            area,
            text: super::search_field_text(area, scale),
            size: font_size(),
            line: bar.query.clone(),
        });
    }
    let col = TabColumn::Page as usize;
    let (rect, k) = layout.pieces[col]
        .iter()
        .find_map(|(rect, piece)| match piece {
            Piece::CardField(k) => Some((*rect, *k)),
            _ => None,
        })?;
    let Some(PageSection::Finding(FindingCard {
        field: Some(line), ..
    })) = view.page.sections.get(k)
    else {
        return None;
    };
    let down = view.scroll[col].round() as i32;
    let area = Rectangle::new((rect.loc.x, rect.loc.y - down).into(), rect.size);
    let place = layout.columns[col]?;
    if area.loc.y < place.loc.y || area.loc.y + area.size.h > place.loc.y + place.size.h {
        return None;
    }
    Some(FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line: line.clone(),
    })
}

impl FeatureTabLayout {
    /// What is at `pos` on the tab showing `view`, scrolled as it is.
    pub fn hit(&self, view: &FeatureTabView, pos: Point<i32, Logical>) -> Option<FeatureTabHit> {
        if !self.frame.contains(pos) {
            return None;
        }
        let on = |r: &Rect| r.contains(pos);
        if let Some((i, _)) = self.hint_spots.iter().find(|(_, r)| on(r)) {
            return Some(FeatureTabHit::Hint(*i));
        }
        if let Some((_, prev, next)) = &self.switch {
            if on(prev) {
                return Some(FeatureTabHit::Prev);
            }
            if on(next) {
                return Some(FeatureTabHit::Next);
            }
        }
        if let Some(b) = self.buttons.iter().position(on) {
            return Some(FeatureTabHit::Button(b));
        }
        if let Some((i, _)) = self.bar_buttons.iter().find(|(_, r)| on(r)) {
            return Some(FeatureTabHit::PageButton(*i));
        }
        if let Some((part, _)) = self.search_parts().find(|(_, r)| on(r)) {
            return Some(FeatureTabHit::Search(part));
        }
        for (i, spots) in self.running.iter().enumerate() {
            if let Some(b) = spots.buttons.iter().position(on) {
                return Some(FeatureTabHit::RunningButton(i, b));
            }
            // A row goes to its stage's page, when it shows on one.
            if on(&spots.row) {
                let goes = view.running.get(i).is_some_and(|r| r.node.is_some());
                return Some(match goes {
                    true => FeatureTabHit::Running(i),
                    false => FeatureTabHit::Tab,
                });
            }
        }
        if self.running_card.as_ref().is_some_and(on) {
            return Some(FeatureTabHit::Tab);
        }
        if let Some(n) = self.nodes.iter().position(on) {
            return Some(FeatureTabHit::Node(n));
        }
        if let Some(spots) = &self.review_switch {
            if let Some(i) = spots.segments.iter().position(on) {
                return Some(FeatureTabHit::ReviewView(i));
            }
            if let Some(i) = (spots.buttons.iter()).position(|b| b.as_ref().is_some_and(on)) {
                return Some(FeatureTabHit::ReviewButton(i));
            }
            // The fixes' agent, as its card on the fixes' view has it.
            let chips = spots
                .picks
                .as_ref()
                .map_or(&[][..], |(_, chips)| chips.as_slice());
            if let Some(i) = chips.iter().position(on) {
                let off = (view.review_switch.as_ref())
                    .is_some_and(|s| s.picks.get(i).is_some_and(|c| c.off));
                return Some(match off {
                    true => FeatureTabHit::AgentPickOff(Stage::Build, i),
                    false => FeatureTabHit::AgentPick(Stage::Build, i),
                });
            }
            if spots.model.as_ref().is_some_and(on) {
                return Some(FeatureTabHit::AgentModel(Stage::Build));
            }
            if spots.effort.as_ref().is_some_and(on) {
                return Some(FeatureTabHit::AgentEffort(Stage::Build));
            }
        }
        if on(&self.repos_toggle) {
            return Some(FeatureTabHit::ToggleRepos);
        }
        if on(&self.strip) {
            if let Some((_, i, _)) = self.more_repos.iter().find(|(r, ..)| on(r)) {
                return Some(FeatureTabHit::MoreRepos(*i));
            }
            let chip = (!view.expanded).then(|| self.repo_at(pos));
            return chip.flatten().or(Some(FeatureTabHit::Tab));
        }
        for column in TabColumn::ALL {
            let Some(place) = self.columns[column as usize] else {
                continue;
            };
            if !place.contains(pos) {
                continue;
            }
            let down = view.scroll[column as usize].round() as i32;
            let at = Point::from((pos.x, pos.y + down));
            let found = match column {
                TabColumn::Repos => self.repo_at(at),
                TabColumn::Page => (self.page_buttons.iter())
                    .position(|b| b.is_some_and(|b| b.contains(at)))
                    .map(FeatureTabHit::PageButton)
                    .or_else(|| self.agent_pick_at(view, at))
                    .or_else(|| {
                        let (stage, _) = self.agent_model.iter().find(|(_, r)| r.contains(at))?;
                        Some(FeatureTabHit::AgentModel(*stage))
                    })
                    .or_else(|| {
                        let (stage, _) = self.agent_effort.iter().find(|(_, r)| r.contains(at))?;
                        Some(FeatureTabHit::AgentEffort(*stage))
                    })
                    .or_else(|| {
                        let (_, segments) = self.milestone_mode.as_ref()?;
                        let i = segments.iter().position(|r| r.contains(at))?;
                        Some(FeatureTabHit::MilestoneMode(i))
                    })
                    .or_else(|| {
                        (self.ship.routes.iter()).find_map(|(row, _, segments)| {
                            let i = segments.iter().position(|r| r.contains(at))?;
                            Some(FeatureTabHit::ShipRoute(*row, i))
                        })
                    })
                    .or_else(|| {
                        let on = (self.ship.rows.iter()).find(|(_, r)| r.contains(at))?;
                        Some(FeatureTabHit::ShipRow(on.0))
                    })
                    .or_else(|| {
                        (self.pieces[TabColumn::Page as usize].iter()).find_map(|(r, piece)| {
                            match piece {
                                Piece::TagPill {
                                    tag, jump: true, ..
                                } if r.contains(at) => Some(FeatureTabHit::Jump(*tag)),
                                _ => None,
                            }
                        })
                    })
                    .or_else(|| {
                        (self.pieces[TabColumn::Page as usize].iter())
                            .position(|(r, piece)| {
                                matches!(piece, Piece::Doc(DocPiece::CodeHead { .. }))
                                    && doc_layout::copy_spot(*r).contains(at)
                            })
                            .map(FeatureTabHit::CopyCode)
                    })
                    .or_else(|| {
                        // The × over a screenshot before the screenshot.
                        let (k, n, delete) = self.pieces[TabColumn::Page as usize]
                            .iter()
                            .rev()
                            .find_map(|(r, piece)| match piece {
                                Piece::ShotDelete(k, n) if r.contains(at) => Some((*k, *n, true)),
                                Piece::Shot(k, n) if r.contains(at) => Some((*k, *n, false)),
                                _ => None,
                            })?;
                        let card = (view.page.sections[..k].iter())
                            .filter(|s| matches!(s, PageSection::Finding(_)))
                            .count();
                        Some(match delete {
                            true => FeatureTabHit::ShotDelete(card, n),
                            false => FeatureTabHit::Shot(card, n),
                        })
                    })
                    .or_else(|| {
                        let k = self.pieces[TabColumn::Page as usize].iter().find_map(
                            |(r, piece)| match piece {
                                Piece::Fold(k) if r.contains(at) => Some(*k),
                                _ => None,
                            },
                        )?;
                        let card = (view.page.sections[..k].iter())
                            .filter(|s| matches!(s, PageSection::Finding(_)))
                            .count();
                        Some(FeatureTabHit::Fold(card))
                    })
                    .or_else(|| {
                        let on = |r: &Rect| r.contains(at);
                        self.finding_cards
                            .iter()
                            .position(on)
                            .map(FeatureTabHit::Finding)
                    }),
                TabColumn::Activity => None,
            };
            return found.or(Some(FeatureTabHit::Column(column)));
        }
        Some(FeatureTabHit::Tab)
    }

    /// What the pointer is a hand over on the tab showing `view`
    /// (`hit` less the tab, a column, an agent that is off and a finding's
    /// card), for the debug outlines: scrolled as `view` is, as far as the
    /// columns show it.
    pub fn controls(&self, view: &FeatureTabView) -> Vec<Rect> {
        let mut out: Vec<Rect> = self.hint_spots.iter().map(|(_, r)| *r).collect();
        if let Some((_, prev, next)) = &self.switch {
            out.extend([*prev, *next]);
        }
        out.extend(self.buttons.iter().copied());
        out.extend(self.bar_buttons.iter().map(|(_, r)| *r));
        out.extend(self.search_parts().map(|(_, r)| r));
        for (i, spots) in self.running.iter().enumerate() {
            out.extend(spots.buttons.iter().copied());
            if view.running.get(i).is_some_and(|r| r.node.is_some()) {
                out.push(spots.row);
            }
        }
        out.extend(self.nodes.iter().copied());
        if let Some(spots) = &self.review_switch {
            out.extend(spots.segments);
            out.extend(spots.buttons.iter().flatten().copied());
            let picks = view
                .review_switch
                .as_ref()
                .map_or(&[][..], |s| s.picks.as_slice());
            if let Some((_, chips)) = &spots.picks {
                let on = chips
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !picks.get(*i).is_some_and(|c| c.off));
                out.extend(on.map(|(_, r)| *r));
            }
            out.extend(spots.model.into_iter().chain(spots.effort));
        }
        out.push(self.repos_toggle);
        out.extend(self.more_repos.iter().map(|(r, ..)| *r));
        let repos = || {
            (self.repos.iter().copied())
                .chain(self.repo_buttons.iter().flatten().copied())
                .chain(self.repo_removes.iter().flatten().copied())
        };
        if !view.expanded {
            out.extend(repos().filter_map(|r| r.intersection(self.strip)));
        }
        for column in [TabColumn::Repos, TabColumn::Page] {
            let Some(place) = self.columns[column as usize] else {
                continue;
            };
            let down = view.scroll[column as usize].round() as i32;
            let mut here: Vec<Rect> = Vec::new();
            match column {
                TabColumn::Repos => here.extend(repos()),
                _ => {
                    here.extend(self.page_buttons.iter().flatten().copied());
                    for (stage, _, chips) in &self.agent_picks {
                        let on = chips.iter().enumerate();
                        let on =
                            on.filter(|(i, _)| !view.agent_chip(*stage, *i).is_some_and(|c| c.off));
                        here.extend(on.map(|(_, r)| *r));
                    }
                    here.extend(
                        self.agent_model
                            .iter()
                            .chain(&self.agent_effort)
                            .map(|(_, r)| *r),
                    );
                    here.extend(
                        self.milestone_mode
                            .iter()
                            .flat_map(|(_, segments)| *segments),
                    );
                    here.extend(
                        self.ship
                            .routes
                            .iter()
                            .flat_map(|(_, _, segments)| *segments),
                    );
                    here.extend(self.ship.rows.iter().map(|(_, r)| *r));
                    for (r, piece) in &self.pieces[TabColumn::Page as usize] {
                        match piece {
                            Piece::TagPill { jump: true, .. }
                            | Piece::Shot(..)
                            | Piece::ShotDelete(..)
                            | Piece::Fold(_) => here.push(*r),
                            Piece::Doc(DocPiece::CodeHead { .. }) => {
                                here.push(doc_layout::copy_spot(*r))
                            }
                            _ => {}
                        }
                    }
                }
            }
            let shown = |r: Rect| {
                Rectangle::new(r.loc - Point::from((0, down)), r.size).intersection(place)
            };
            out.extend(here.into_iter().filter_map(shown));
        }
        out
    }

    /// The agent's chip at `at` (unscrolled).
    fn agent_pick_at(
        &self,
        view: &FeatureTabView,
        at: Point<i32, Logical>,
    ) -> Option<FeatureTabHit> {
        let (stage, i) = self.agent_picks.iter().find_map(|(stage, _, chips)| {
            Some((*stage, chips.iter().position(|c| c.contains(at))?))
        })?;
        Some(match view.agent_chip(stage, i).is_some_and(|c| c.off) {
            true => FeatureTabHit::AgentPickOff(stage, i),
            false => FeatureTabHit::AgentPick(stage, i),
        })
    }

    /// The repository row, chip or button at `at` (unscrolled).
    fn repo_at(&self, at: Point<i32, Logical>) -> Option<FeatureTabHit> {
        for (i, row) in self.repos.iter().enumerate() {
            if (self.repo_removes.get(i).copied().flatten()).is_some_and(|b| b.contains(at)) {
                return Some(FeatureTabHit::RepoRemove(i));
            }
            let buttons = self.repo_buttons.get(i).map_or(&[][..], Vec::as_slice);
            if let Some(b) = buttons.iter().position(|b| b.contains(at)) {
                return Some(FeatureTabHit::RepoButton(i, b));
            }
            if row.contains(at) {
                return Some(FeatureTabHit::Repo(i));
            }
        }
        None
    }

    /// How far `column` may scroll down, in logical pixels.
    pub fn scroll_room(&self, column: TabColumn) -> i32 {
        let i = column as usize;
        let shown = self.columns[i].map_or(0, |r| r.size.h);
        (self.content[i] - shown).max(0)
    }

    /// Where the repositories' column should stand, scrolled `down` now,
    /// to show repository `i`'s row whole: `down` when it shows already,
    /// else the nearest that does (the column's top for the first, so its
    /// caption shows too, and its end for the last). `None` while folded:
    /// the strip of chips shows the selected one by itself.
    pub fn reveal_repo(&self, i: usize, down: f64) -> Option<f64> {
        let place = self.columns[TabColumn::Repos as usize]?;
        let row = self.repos.get(i)?;
        let top = f64::from(row.loc.y - place.loc.y);
        let bottom = top + f64::from(row.size.h);
        let view = f64::from(place.size.h);
        let room = f64::from(self.scroll_room(TabColumn::Repos));
        let to = if i == 0 {
            0.0
        } else if i + 1 == self.repos.len() && bottom > down + view {
            room
        } else if top - f64::from(CARD_PAD) < down {
            top - f64::from(CARD_PAD)
        } else if bottom + f64::from(CARD_PAD) > down + view {
            bottom + f64::from(CARD_PAD) - view
        } else {
            return Some(down);
        };
        Some(to.clamp(0.0, room))
    }

    /// The line of text on the page at `pos`, and the char in it nearest
    /// the pointer: on the line under it, nearest it across. With `near`,
    /// also off the text or the page: the line nearest, as a drag goes on
    /// past the page's edge.
    pub fn text_at(
        &self,
        view: &FeatureTabView,
        pos: Point<i32, Logical>,
        near: bool,
    ) -> Option<TextSpot> {
        let col = TabColumn::Page as usize;
        let place = self.columns[col]?;
        if !near && !place.contains(pos) {
            return None;
        }
        let down = view.scroll[col].round() as i32;
        let at: Point<i32, Logical> = Point::from((pos.x, pos.y + down));
        let pieces = &self.pieces[col];
        let rect = |t: &PageText| pieces[t.piece].0;
        let apart = |t: &PageText| {
            let r = rect(t);
            let dy = (r.loc.y - at.y).max(at.y - (r.loc.y + r.size.h - 1)).max(0);
            let (text, font, bold, runs, code) =
                piece_text(&pieces[t.piece].1).unwrap_or(("", Font::Body, false, &[], false));
            // A code block's room before its text is on the line, as its ground is.
            let end =
                r.loc.x + inset(code) + text_width_of(text, font, bold, runs, code).ceil() as i32;
            let dx = (r.loc.x - at.x).max(at.x - end).max(0);
            (dy, dx)
        };
        let (line, t) = (self.texts.iter().enumerate()).min_by_key(|(_, t)| apart(t))?;
        if !near && apart(t) != (0, 0) {
            return None;
        }
        let (r, (text, font, bold, runs, code)) = (rect(t), piece_text(&pieces[t.piece].1)?);
        let x = (at.x - r.loc.x - inset(code)) as f32;
        let ch = char_at_x(text, font, bold, runs, code, x);
        Some(TextSpot { line, ch })
    }

    /// What line `line` of the page's text says.
    pub fn line_text(&self, line: usize) -> Option<&str> {
        let t = self.texts.get(line)?;
        piece_text(&self.pieces[TabColumn::Page as usize].get(t.piece)?.1).map(|(text, ..)| text)
    }

    /// What "Copy" on the code block head at page piece `k` copies
    /// (`FeatureTabHit::CopyCode`).
    pub fn code_text(&self, k: usize) -> Option<&str> {
        match self.pieces[TabColumn::Page as usize].get(k)? {
            (_, Piece::Doc(DocPiece::CodeHead { text, .. })) => Some(text),
            _ => None,
        }
    }

    /// The web link a file's text on the page has at `pos`, if any.
    pub fn link_at(&self, view: &FeatureTabView, pos: Point<i32, Logical>) -> Option<&str> {
        let t = self.texts.get(self.text_at(view, pos, false)?.line)?;
        let (rect, piece) = self.pieces[TabColumn::Page as usize].get(t.piece)?;
        let Piece::Doc(DocPiece::Text {
            text,
            runs,
            font,
            bold,
            ..
        }) = piece
        else {
            return None;
        };
        doc_layout::link_at(text, runs, *font, *bold, (pos.x - rect.loc.x) as f32)
    }

    /// The text `view` has selected, as it goes on the clipboard: lines
    /// side by side or wrapped joined by a space, others by a new line.
    /// `None` with none, or once the page changed under it.
    pub fn picked_text(&self, view: &FeatureTabView) -> Option<String> {
        let pick = view.marks.pick.as_ref()?;
        let says = |spot: TextSpot, text: &str| self.line_text(spot.line) == Some(text);
        if !says(pick.anchor, &pick.said[0]) || !says(pick.cursor, &pick.said[1]) {
            return None;
        }
        let (from, to) = pick.ends();
        let pieces = &self.pieces[TabColumn::Page as usize];
        let mut out = String::new();
        for line in from.line..=to.line {
            let text = self.line_text(line)?;
            let n = text.chars().count();
            let (start, end) = match (line == from.line, line == to.line) {
                (true, true) => (from.ch, to.ch),
                (true, false) => (from.ch, n),
                (false, true) => (0, to.ch),
                (false, false) => (0, n),
            };
            if line > from.line {
                let (before, now) = (&self.texts[line - 1], &self.texts[line]);
                let beside = pieces[before.piece].0.loc.y == pieces[now.piece].0.loc.y;
                out.push(if beside || now.joins { ' ' } else { '\n' });
            }
            out.extend(text.chars().skip(start).take(end.saturating_sub(start)));
        }
        (!out.is_empty()).then_some(out)
    }

    /// How far down the page to scroll, from `down`, to show line `line`
    /// of its text.
    pub fn reveal_line(&self, line: usize, down: f64) -> Option<f64> {
        let t = self.texts.get(line)?;
        let r = self.pieces[TabColumn::Page as usize].get(t.piece)?.0;
        self.reveal_rect(r, down)
    }

    /// Where page search found on the page, down it from 0 to 1, each with
    /// whether it is the one gone to: for ticks on its scrollbar. `None`
    /// with none.
    pub(super) fn search_ticks(&self) -> Option<Vec<(f64, bool)>> {
        let page = TabColumn::Page as usize;
        let (place, h) = (self.columns[page]?, self.content[page]);
        let pieces = &self.pieces[page];
        let ticks: Vec<(f64, bool)> = (self.matches.iter().enumerate())
            .filter_map(|(i, m)| {
                let r = pieces.get(self.texts.get(m.line)?.piece)?.0;
                let at = f64::from(r.loc.y - place.loc.y) / f64::from(h.max(1));
                Some((at.clamp(0.0, 1.0), self.found_at == Some(i)))
            })
            .collect();
        (!ticks.is_empty()).then_some(ticks)
    }

    /// Page search's parts as they show: the button opening it on the
    /// page's bar, and its bar's while open. Not scrolled.
    pub fn search_parts(&self) -> impl Iterator<Item = (super::SearchPart, Rect)> + '_ {
        let open = self
            .search
            .iter()
            .flat_map(|(parts, _)| parts.iter().copied());
        (self
            .search_button
            .map(|r| (super::SearchPart::Open, r))
            .into_iter())
        .chain(open)
    }

    /// Where part `part` of page search shows on the tab, if it does.
    pub fn search_part(&self, part: super::SearchPart) -> Option<Rect> {
        self.search_parts()
            .find(|(p, _)| *p == part)
            .map(|(_, r)| r)
    }

    /// How far down the page to scroll, from `down`, to show `r` (as the
    /// page lays it out, unscrolled).
    fn reveal_rect(&self, r: Rect, down: f64) -> Option<f64> {
        let place = self.columns[TabColumn::Page as usize]?;
        let top = f64::from(r.loc.y - place.loc.y) - f64::from(CARD_PAD);
        let bottom = f64::from(r.loc.y - place.loc.y + r.size.h) + f64::from(CARD_PAD);
        let view = f64::from(place.size.h);
        let room = f64::from(self.scroll_room(TabColumn::Page));
        let to = if top < down {
            top
        } else if bottom > down + view {
            bottom - view
        } else {
            return Some(down);
        };
        Some(to.clamp(0.0, room))
    }

    /// How far down the page to scroll, from `down`, to show finding `i`:
    /// its top first when it is taller than the page shows.
    pub fn reveal_finding(&self, i: usize, down: f64) -> Option<f64> {
        let place = self.columns[TabColumn::Page as usize]?;
        let card = self.finding_cards.get(i)?;
        let top = f64::from(card.loc.y - place.loc.y) - f64::from(CARD_PAD);
        let bottom = f64::from(card.loc.y - place.loc.y + card.size.h) + f64::from(CARD_PAD);
        let view = f64::from(place.size.h);
        let room = f64::from(self.scroll_room(TabColumn::Page));
        let to = if top < down || bottom - top > view {
            top
        } else if bottom > down + view {
            bottom - view
        } else {
            return Some(down);
        };
        Some(to.clamp(0.0, room))
    }

    /// The column whose place holds `pos`: where the wheel goes.
    pub fn column_at(&self, pos: Point<i32, Logical>) -> Option<TabColumn> {
        TabColumn::ALL
            .into_iter()
            .find(|c| self.columns[*c as usize].is_some_and(|r| r.contains(pos)))
    }

    /// The scrollbar of `column` scrolled `down`, while its contents
    /// don't all show: to paint it and to hold its thumb.
    pub fn thumb(&self, column: TabColumn, down: f64) -> Option<Thumb> {
        let place = self.columns[column as usize]?;
        let list = Rectangle::new(
            (place.loc.x, place.loc.y + BAR_INSET).into(),
            (place.size.w, place.size.h - 2 * BAR_INSET).into(),
        );
        let track = gutter_track(place.loc.x + place.size.w - BAR_INSET - 5, list);
        Thumb::of(
            track,
            place.size.h as f64,
            ListBar {
                down,
                total: self.content[column as usize] as f64,
            },
        )
    }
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

/// The sweep `buffer`, `sweep_width(track)` wide, where it stands along
/// `track` at `now`: from before its left end past its right one, still at
/// the left unless the chrome moves fully (L4).
pub(super) fn sweep_part(
    buffer: &MemoryRenderBuffer,
    track: Rect,
    epoch: std::time::Instant,
    now: std::time::Instant,
) -> super::layers::Part {
    let w = sweep_width(track);
    let travel = f64::from(track.size.w + w);
    let dx = match crate::ui::anim::motion() == crate::ui::anim::Motion::Full {
        true => f64::from(crate::ui::anim::phase(epoch, SWEEP_PERIOD, now)) * travel - f64::from(w),
        false => 0.0,
    };
    let loc = track.loc.to_f64() + Point::from((dx, 0.0));
    let size = Size::from((w, SWEEP_H));
    super::layers::Part::new(buffer, track.loc, size, 1.0)
        .at(loc)
        .clipped(track)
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

/// How wide toolbar `groups` run: their words and buttons, as `Stack::toolbar`
/// lays them.
fn toolbar_width(groups: &[(String, Vec<usize>)], page: &StagePage) -> i32 {
    let mut w = 0;
    for (word, held) in groups {
        w += width_of(word, Font::Small.size()).ceil() as i32 + 1 + TOOLBAR_GAP;
        for &b in held.iter().filter(|b| **b < page.buttons.len()) {
            w += toolbar_button_width(&page.buttons[b].label) + SHEET_BUTTON_GAP;
        }
    }
    w
}

/// A toolbar button's width: its label and a little room, not a full
/// button's least width, so a row of them stays short.
fn toolbar_button_width(label: &str) -> i32 {
    width_of(label, font_size()).ceil() as i32 + 2 * TOOLBAR_PADDING
}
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
/// Build's milestone choice: its segments' words.
const MODE_SEGMENTS: [&str; 2] = ["One agent", "Agent per milestone"];
/// The fix pages' agent choice: the Build agent open, or a fresh one.
const FIX_MODE_SEGMENTS: [&str; 2] = ["Same agent", "Fresh agent"];

/// The agent choice's segments: a fix page's (`fixes`), else Build's.
fn mode_segments(fixes: bool) -> [&'static str; 2] {
    match fixes {
        true => FIX_MODE_SEGMENTS,
        false => MODE_SEGMENTS,
    }
}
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

/// A thing a feature tab's column paints, in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Piece {
    /// A section's uppercase label.
    Caption(String),
    /// The ground under the fix a finding's card asks for.
    FixGround,
    /// A finding's severity, or the user's own, as a pill: `text` says it.
    TagPill {
        tag: FindingTag,
        faded: bool,
        text: String,
        /// A review summary's: a press goes to the first card with its tag.
        jump: bool,
    },
    /// A list of milestones' or fixes' uppercase label, with the buttons of
    /// its section `k` at its right.
    GroupCaption(usize, String),
    Text {
        text: String,
        font: Font,
        ink: Ink,
        bold: bool,
    },
    /// The milestones' progress.
    Bar { done: usize, total: usize },
    /// How many of a review's items are decided: those wanted, then those
    /// refused, each its own colour.
    ReviewBar {
        wanted: usize,
        refused: usize,
        total: usize,
    },
    /// A milestone: done, the next one, or one still to come. One `running`
    /// blinks (see `feature_tab_blinkers`).
    Milestone {
        done: bool,
        next: bool,
        running: bool,
        /// It is where the work failed: a cross in the error colour.
        failed: bool,
    },
    /// The agent card of `StagePage::sections[i]`.
    Agent(usize),
    /// Build's milestone choice or a fix page's, its label at the row's left.
    MilestoneMode { fresh: bool, fixes: bool },
    /// The choice of the Ship group of `StagePage::sections[i]`.
    ShipRoute(usize),
    /// Tick box `.1` of the Ship group of `StagePage::sections[.0]`.
    ShipStep(usize, usize),
    /// The file card of `StagePage::sections[i]`.
    File(usize),
    /// The frame of the finding card of `StagePage::sections[i]`, with its
    /// buttons; its text goes in pieces of its own. A sheet's row has no
    /// frame: its ground when selected or hovered, and a rule under it.
    FindingCard(usize),
    /// The frame of the fix round card of `StagePage::sections[i]`, with
    /// its buttons; its text goes in pieces of its own.
    RoundCard(usize),
    /// The frame of the Ship card of `StagePage::sections[i]`, with its
    /// buttons; its text and rows go in pieces of their own.
    ShipCard(usize),
    /// The frame of the recap card of `StagePage::sections[i]`, with its
    /// buttons; its text goes in pieces of its own.
    RecapCard(usize),
    /// The chevron folding or opening the sheet row of
    /// `StagePage::sections[i]`.
    Fold(usize),
    /// Screenshot `.1` of the sheet row of `StagePage::sections[.0]`.
    Shot(usize, usize),
    /// The × in its corner deleting it (painted over it).
    ShotDelete(usize, usize),
    /// The ground of a place page search found, the chars `range` of the
    /// line of text after it, as `Picked`'s; `current`, the match gone to,
    /// tinted more.
    Found {
        text: String,
        font: Font,
        bold: bool,
        runs: Vec<(std::ops::Range<usize>, Inline)>,
        range: std::ops::Range<usize>,
        code: bool,
        current: bool,
    },
    /// The ground of the chars `range` of the line of text after it,
    /// selected: `text` in `font`, bold or not, with `runs`, as that line
    /// has it (a code block's line, `code`, in mono past its block's room).
    Picked {
        text: String,
        font: Font,
        bold: bool,
        runs: Vec<(std::ops::Range<usize>, Inline)>,
        range: std::ops::Range<usize>,
        code: bool,
    },
    /// The card of the user's comment on a finding, behind its text.
    YourComment,
    /// The note being written on the card of `StagePage::sections[i]`.
    CardField(usize),
    /// How a check stands, on its card. It blinks when at work: see
    /// `feature_tab_blinkers`.
    CheckDot(Dot),
    /// The clock of the running check of `StagePage::sections[i]`
    /// (`FindingCard::clock`): composed over its card, which doesn't draw
    /// it, so its ticking draws only itself.
    Clock(usize),
    /// `FeatureTabView::repos[i]`.
    Repo(usize),
    /// `StagePage::buttons[i]`, one acting on the stage as a whole.
    Button(usize),
    /// `FeatureTabView::activity[row]`: its dot and how long ago; its
    /// `what` goes in lines of text of their own, to select and search.
    Activity { row: usize },
    /// The ground of a line of a check's output on its card, before it.
    OutputGround,
    /// A line of a check's output on its card: a code block's, on a ground
    /// that shows on the card in either theme.
    OutputLine(String),
    /// A piece of a file's blocks (see `doc_layout`).
    Doc(DocPiece),
}

/// How wide `text` is at `size`, in logical pixels, guessed when there is
/// no font.
pub(super) fn width_of(text: &str, size: f32) -> f32 {
    measure(text, size).unwrap_or(text.chars().count() as f32 * size * 0.55)
}

/// `text` broken into lines no wider than `width` at `size`: at most
/// `MAX_WRAP`, the last taking the rest (cut short when painted).
fn wrap(text: &str, size: f32, width: i32) -> Vec<String> {
    wrap_to(text, size, width, MAX_WRAP)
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

/// `wrap_all` of `text`, kept: a page of findings has many long texts.
fn wrapped(text: &str, size: f32, width: i32) -> Rc<Vec<String>> {
    let mut hasher = DefaultHasher::new();
    (text, size.to_bits(), width).hash(&mut hasher);
    let key = hasher.finish();
    WRAP_MEMO.with_borrow_mut(|memo| {
        if let Some(lines) = memo.get(&key) {
            return lines.clone();
        }
        if memo.len() >= WRAP_MEMOS {
            memo.clear();
        }
        let lines = Rc::new(wrap_all(text, size, width));
        memo.insert(key, lines.clone());
        lines
    })
}

/// `text` cut to fit `width` at `size`, with an ellipsis if it had to be.
/// A card's state split into what was decided and why: "dismissed: not
/// reachable" into "dismissed" and "not reachable"; "fixed" has no why.
fn decision(state: &str) -> (&str, &str) {
    state.split_once(": ").unwrap_or((state, ""))
}

fn cut_to_width(text: &str, size: f32, width: i32) -> String {
    let width = width as f32;
    if width_of(text, size) <= width {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() {
        cut.pop();
        let trimmed = cut.trim_end();
        if width_of(&format!("{trimmed}\u{2026}"), size) <= width {
            return format!("{trimmed}\u{2026}");
        }
    }
    "\u{2026}".to_owned()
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

/// `wrap` to at most `max` lines.
fn wrap_to(text: &str, size: f32, width: i32, max: usize) -> Vec<String> {
    let key = (text.to_owned(), size.to_bits(), width, max);
    if let Some(lines) = WRAPS.with_borrow(|w| w.get(&key).cloned()) {
        return lines;
    }
    let lines = wrap_measured(text, size, width, max);
    WRAPS.with_borrow_mut(|w| {
        if w.len() >= WRAPS_MAX {
            w.clear();
        }
        w.insert(key, lines.clone());
    });
    lines
}

/// `wrap_to`, measuring.
fn wrap_measured(text: &str, size: f32, width: i32, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in words(text) {
        let longer = if line.is_empty() {
            word.clone()
        } else {
            format!("{line} {word}")
        };
        if line.is_empty() || lines.len() + 1 >= max || width_of(&longer, size) <= width as f32 {
            line = longer;
        } else {
            lines.push(std::mem::replace(&mut line, word));
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// `text` in full, in lines no wider than `width` at `size`: its own line
/// breaks kept, and what is too long for a line (a long word, a bracket
/// group that never closes) broken where it must be, so that no part of it
/// is cut when painted.
pub(super) fn wrap_all(text: &str, size: f32, width: i32) -> Vec<String> {
    (text.lines())
        .filter(|para| !para.trim().is_empty())
        .flat_map(|para| wrap_to(para, size, width, usize::MAX))
        .flat_map(|line| break_long(line, size, width))
        .collect()
}

/// `line` broken to fit `width` at `size`: at its last space that fits,
/// else inside its word.
fn break_long(line: String, size: f32, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    if width_of(&line, size) <= width as f32 {
        lines.push(line);
        return lines;
    }
    let mut now = String::new();
    for ch in line.chars() {
        now.push(ch);
        if now.chars().count() > 1 && width_of(&now, size) > width as f32 {
            let at = now.trim_end().rfind(' ').filter(|at| *at > 0);
            let cut = at.unwrap_or(now.len() - ch.len_utf8());
            let rest = now.split_off(cut);
            lines.push(std::mem::replace(&mut now, rest.trim_start().to_owned()));
        }
    }
    if !now.trim().is_empty() {
        lines.push(now);
    }
    lines
}

/// The room left between a repository row's name and its stat, between
/// the stat's counts, and the least of the name the stat leaves showing.
const STAT_GAP: i32 = 8;
const STAT_SPACE: i32 = 5;
const STAT_NAME_MIN: i32 = 40;

/// An activity row's dot in `spot`, by its `tone`: a tick in the success
/// colour for what went through, a filled dot in the warning colour for
/// what was sent back, a cross in the error colour for what failed, and a ring in the muted colour for the
/// rest. Told apart by their shapes too, not by colour alone.
fn activity_dot(c: &mut Canvas, spot: Rect, tone: CheckTone, scale: f64, p: &Palette) {
    let s = scale as f32;
    let d = spot.size.w as f32 * s;
    let color = tone.color(p);
    match tone {
        CheckTone::Ready => icon_sdf(c, spot, scale, color, |x, y| check(x, y, s * 0.95)),
        CheckTone::Blocker => icon_sdf(c, spot, scale, color, |x, y| x.hypot(y) - d / 2.0),
        CheckTone::Failed => icon_sdf(c, spot, scale, color, |x, y| cross(x, y, s * 0.8)),
        CheckTone::Note => icon_sdf(c, spot, scale, color, |x, y| {
            stage_dot(StageMark::Later, x, y, d)
        }),
    }
}

/// The most lines an activity row takes; the last ends in "…".
const ACTIVITY_LINES: usize = 2;

/// How far the ground of a check's output goes from the card's towards its
/// text.
const OUTPUT_GROUND: f32 = 0.06;

/// A column's contents, stacked from its top.
struct Stack {
    x: i32,
    w: i32,
    y: i32,
    pieces: Vec<(Rect, Piece)>,
    /// The pieces that are lines going on the line of text before them,
    /// wrapped: copied, a space joins them, not a new line.
    joins: Vec<usize>,
}

impl Stack {
    /// Note the next piece as going on the line before it.
    fn join_next(&mut self, first: bool) {
        if !first {
            self.joins.push(self.pieces.len());
        }
    }

    fn put(&mut self, h: i32, piece: Piece) -> Rect {
        let rect = Rectangle::new((self.x, self.y).into(), (self.w, h).into());
        self.pieces.push((rect, piece));
        self.y += h;
        rect
    }

    fn caption(&mut self, text: &str) {
        self.put(caption_px(), Piece::Caption(text.to_uppercase()));
    }

    /// `text` wrapped to the column, a line `h` high each.
    fn text(&mut self, text: &str, font: Font, ink: Ink, h: i32) {
        for (i, line) in wrap(text, font.size(), self.w).into_iter().enumerate() {
            self.join_next(i == 0);
            self.put(
                h,
                Piece::Text {
                    text: line,
                    font,
                    ink,
                    bold: false,
                },
            );
        }
    }

    /// `lines` in their tones; one saying "key\twhat" (the keys list) has
    /// its key bold in a column as wide as the widest, what it does beside.
    fn keyed_lines(&mut self, lines: &[CheckLine]) {
        let size = Font::Body.size();
        let key_w = (lines.iter())
            .filter_map(|l| l.text.split_once('\t'))
            .map(|(key, _)| (width_of(key, size).ceil() as i32 + 1) * 9 / 8)
            .max()
            .unwrap_or(0)
            .min(self.w / 3);
        let (x, w) = (self.x, self.w);
        for line in lines {
            let Some((key, what)) = line.text.split_once('\t') else {
                self.text(&line.text, Font::Body, Ink::Tone(line.tone), body_line());
                continue;
            };
            self.pieces.push((
                Rectangle::new((x, self.y).into(), (key_w, body_line()).into()),
                Piece::Text {
                    text: key.to_owned(),
                    font: Font::Body,
                    ink: Ink::Text,
                    bold: true,
                },
            ));
            let what_x = x + key_w + PAGE_GAP / 2;
            (self.x, self.w) = (what_x, (x + w - what_x).max(1));
            self.join_next(false);
            let start = self.y;
            // All of it: the sheet scrolls, a cut key loses what it does.
            self.all_text(what, Font::Body, Ink::Tone(line.tone), false, body_line());
            self.y = self.y.max(start + body_line());
            (self.x, self.w) = (x, w);
        }
    }

    /// A milestone's row, or a fix's: its mark, then `text` as text to
    /// select and search, muted while still to come.
    fn milestone(&mut self, done: bool, next: bool, running: bool, text: &str) {
        self.milestone_of(done, next, running, false, text);
    }

    /// `milestone`, `failed` marking the one the work failed at.
    fn milestone_of(&mut self, done: bool, next: bool, running: bool, failed: bool, text: &str) {
        let row = self.put(
            milestone_row(),
            Piece::Milestone {
                done,
                next: next && !failed,
                running,
                failed,
            },
        );
        let at = DOT_ROOM + 4;
        let spot = Rectangle::new(
            (row.loc.x + at, row.loc.y).into(),
            ((row.size.w - at).max(1), row.size.h).into(),
        );
        let ink = match done || next || running || failed {
            true => Ink::Text,
            false => Ink::Tone(CheckTone::Note),
        };
        let text = Piece::Text {
            text: text.to_owned(),
            font: Font::Small,
            ink,
            bold: false,
        };
        self.pieces.push((spot, text));
    }

    /// A card head's words on its row `head`, from `at` right of its left
    /// to `end_x` (else its end): `name` in bold, `name_w` wide, then its
    /// status, in `ink`, bold or not, cut where it runs out of room.
    fn head_text(
        &mut self,
        head: Rect,
        at: i32,
        end_x: Option<i32>,
        (name, name_w): (&str, i32),
        (status, ink, bold): (&str, Ink, bool),
    ) {
        let x = head.loc.x + at;
        let end = end_x.unwrap_or(head.loc.x + head.size.w);
        let status_x = x + name_w + 8;
        let spot = |x: i32, end: i32| {
            Rectangle::new(
                (x, head.loc.y).into(),
                ((end - x).max(1), head.size.h).into(),
            )
        };
        let text = |text: &str, font, ink, bold| Piece::Text {
            text: text.to_owned(),
            font,
            ink,
            bold,
        };
        let name_spot = spot(x, end.min(status_x));
        self.pieces
            .push((name_spot, text(name, Font::Body, Ink::Text, true)));
        if status.is_empty() || status_x >= end {
            return;
        }
        self.join_next(false);
        self.pieces
            .push((spot(status_x, end), text(status, Font::Small, ink, bold)));
    }

    /// `text` wrapped to the column, all of it, a line `h` high each.
    fn all_text(&mut self, text: &str, font: Font, ink: Ink, bold: bool, h: i32) {
        // Bold runs wider than `wrapped` measures.
        let w = if bold { self.w - self.w / 16 } else { self.w };
        for (i, line) in wrapped(text, font.size(), w).iter().enumerate() {
            self.join_next(i == 0);
            self.put(
                h,
                Piece::Text {
                    text: line.clone(),
                    font,
                    ink,
                    bold,
                },
            );
        }
    }

    /// Review summary `k`: its caption with its buttons at the right, a
    /// pill per tag in rows, the bar of how many are decided, its words and
    /// its notes.
    fn review_summary(
        &mut self,
        k: usize,
        summary: &ReviewSummary,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) {
        let caption = self.put(
            caption_px(),
            Piece::GroupCaption(k, summary.label.to_uppercase()),
        );
        let mut bx = caption.loc.x + caption.size.w;
        let by = caption.loc.y + (caption_px() - row_button()) / 2;
        for &b in summary
            .buttons
            .iter()
            .rev()
            .filter(|b| **b < page.buttons.len())
        {
            let w = button_width(&page.buttons[b].label);
            bx -= w;
            buttons[b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
            bx -= QUIT_BUTTON_GAP;
        }
        self.y = self.y.max(by + row_button()) + FINDING_GAP;
        // The pills in rows, as wide as their words.
        let (left, right) = (self.x, self.x + self.w);
        let mut x = left;
        for (i, (tag, n)) in summary.counts.iter().enumerate() {
            let Some(word) = tag.word() else {
                continue;
            };
            // What is left to decide of it; all decided, its pill fades.
            let open = summary.open.get(i).copied().unwrap_or(*n);
            let text = match open {
                0 => format!("{word} \u{2713}"),
                open => format!("{open} {word}"),
            };
            let w = pill_width(*tag, &text);
            if x > left && x + w > right {
                (x, self.y) = (left, self.y + tail_line_px() + FINDING_GAP);
            }
            self.pieces.push((
                Rectangle::new((x, self.y).into(), (w, tail_line_px()).into()),
                Piece::TagPill {
                    tag: *tag,
                    faded: open == 0,
                    text,
                    jump: true,
                },
            ));
            x += w + PILL_GAP;
        }
        if !summary.counts.is_empty() {
            self.y += tail_line_px() + FINDING_GAP;
        }
        if summary.total > 0 {
            self.put(
                PROGRESS,
                Piece::ReviewBar {
                    wanted: summary.decided.saturating_sub(summary.refused),
                    refused: summary.refused,
                    total: summary.total,
                },
            );
            self.y += FINDING_GAP;
        }
        if !summary.words.is_empty() {
            self.text(&summary.words, Font::Small, Ink::Muted, small_line());
        }
        for line in &summary.notes {
            self.text(&line.text, Font::Body, Ink::Tone(line.tone), body_line());
        }
    }

    /// The fix a card asks for, "Fix: …", on a ground of its own: its
    /// label small over what it says.
    fn fix_block(&mut self, fix: &str, ink: Ink) {
        let at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += COMMENT_PAD;
        self.w = (w - 2 * COMMENT_PAD).max(1);
        self.y += COMMENT_PAD / 2;
        let (label, text) = match fix.split_once(": ") {
            Some((label, text)) if !label.is_empty() && label.len() <= 16 => (Some(label), text),
            _ => (None, fix),
        };
        if let Some(label) = label {
            self.text(label, Font::Small, Ink::Muted, tail_line_px());
        }
        self.all_text(text, Font::Body, ink, false, body_line());
        self.y += COMMENT_PAD / 2;
        (self.x, self.w) = (x, w);
        let ground = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(at, (ground, Piece::FixGround));
    }

    /// Finding card `k`: its frame, its text, and `buttons`' places in it.
    fn finding(
        &mut self,
        k: usize,
        card: &FindingCard,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) -> Rect {
        if let Some(sheet) = &card.sheet {
            return self.sheet_row(k, card, sheet, page, buttons);
        }
        let frame_at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += AGENT_PAD;
        self.w = (w - 2 * AGENT_PAD).max(1);
        self.y += AGENT_PAD;
        // A review card's chevron, lined up with its first line.
        if card.folds {
            let first = card
                .buttons
                .first()
                .is_some_and(|b| *b < page.buttons.len());
            let h = match card.collapsed && first {
                true => row_button(),
                false => body_line(),
            };
            self.pieces.push((
                Rectangle::new((self.x, self.y).into(), (SHEET_FOLD, h).into()),
                Piece::Fold(k),
            ));
            self.x += SHEET_FOLD;
            self.w = (self.w - SHEET_FOLD).max(1);
        }
        if card.collapsed {
            self.collapsed_card(card, page, buttons);
            self.y += AGENT_PAD;
            (self.x, self.w) = (x, w);
            let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
            self.pieces.insert(frame_at, (frame, Piece::FindingCard(k)));
            return frame;
        }
        let body = if card.faded { Ink::Muted } else { Ink::Text };
        let (left, width) = (self.x, self.w);
        // A check's dot says how it stands; its text goes right of it.
        if let Some(dot) = card.tag.dot().or(card.made.then_some(Dot::Done)) {
            self.pieces.push((
                Rectangle::new(
                    (self.x, self.y + (body_line() - DOT) / 2).into(),
                    (DOT, DOT).into(),
                ),
                Piece::CheckDot(dot),
            ));
            self.x = left + CHECK_DOT_ROOM;
            self.w = (width - CHECK_DOT_ROOM).max(1);
        }
        // Its decision and refusal at the right of its title row, the title
        // wrapping short of them.
        let head: Vec<usize> = (card.buttons.iter().take(card.head).copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        let mut head_bottom = self.y;
        if !head.is_empty() {
            let by = self.y + (body_line() - row_button()) / 2;
            let mut bx = self.x + self.w;
            for b in head.iter().rev() {
                let w = button_width(&page.buttons[*b].label);
                bx -= w;
                buttons[*b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
                bx -= QUIT_BUTTON_GAP;
            }
            self.w = (bx - PILL_GAP - self.x).max(1);
            head_bottom = by + row_button();
        }
        // A finding's severity as a pill, its title right of it.
        let (title_x, title_w) = (self.x, self.w);
        if let Some(word) = card.tag.word() {
            let pw = pill_width(card.tag, word);
            self.pieces.push((
                Rectangle::new(
                    (self.x, self.y + (body_line() - tail_line_px()) / 2).into(),
                    (pw, tail_line_px()).into(),
                ),
                Piece::TagPill {
                    tag: card.tag,
                    faded: card.faded,
                    text: word.to_owned(),
                    jump: false,
                },
            ));
            self.x += pw + PILL_GAP;
            self.w = (self.w - pw - PILL_GAP).max(1);
        }
        self.all_text(&card.title, Font::Body, body, true, body_line());
        self.y = self.y.max(head_bottom);
        (self.x, self.w) = (title_x, title_w);
        if !head.is_empty() {
            self.w = (left + width - self.x).max(1);
        }
        // What the user decided stands out from the rest of the line, muted;
        // why, on a line of its own, reads as plainly as the title.
        // A check's state is no decision: it goes muted before its place.
        let decided = card.folds || card.stripe == Some(CardStripe::ToFix);
        let (word, why) = match decided {
            true => decision(&card.state),
            false => ("", ""),
        };
        let mut rest = match decided || card.state.is_empty() {
            true => card.place.clone(),
            false => format!("{} \u{b7} {}", card.state, card.place),
        };
        // A running check's clock, in a place of its own composed over the
        // card: as wide as its widest digits, so it moves the line on only
        // when it gets a digit more.
        if !card.clock.is_empty() {
            let w = width_of(&format!("{} ", widest(&card.clock)), Font::Small.size()).ceil()
                as i32
                + 1;
            self.pieces.push((
                Rectangle::new((self.x, self.y).into(), (w, tail_line_px()).into()),
                Piece::Clock(k),
            ));
            self.x += w;
            self.w = (self.w - w).max(1);
            rest = format!("\u{b7} {rest}");
        }
        if !word.is_empty() {
            let w = self.decision_word(word, card.stripe, self.x, self.y);
            self.x += w;
            self.w = (self.w - w).max(1);
            rest = format!("\u{b7} {rest}");
        }
        self.all_text(&rest, Font::Small, Ink::Muted, false, tail_line_px());
        (self.x, self.w) = (left, width);
        // Why, in a box of its own, as plain as the comment's: the box under it
        // has the comment, so the folded line's mark of it goes.
        if !why.is_empty() {
            let why = match card.comment.is_empty() {
                true => why,
                false => why.rsplit_once(" \u{b7} ").map_or(why, |(why, _)| why),
            };
            self.y += FINDING_GAP;
            self.quote_block(&format!("Why {word}"), why, &[], buttons);
        }
        if !card.preview.is_empty() {
            self.y += FINDING_GAP;
            let line = |s: &mut Self, h: i32, text: &str| {
                let rect = Rectangle::new((s.x, s.y).into(), (s.w, h).into());
                s.pieces.push((rect, Piece::OutputGround));
                s.pieces.push((rect, Piece::OutputLine(text.to_owned())));
                s.y += h;
            };
            line(self, DOC_CODE_PAD / 2, "");
            for text in &card.preview {
                line(self, tail_line_px(), text);
            }
            line(self, DOC_CODE_PAD / 2, "");
        }
        if !card.body.is_empty() {
            self.y += FINDING_GAP;
            self.all_text(&card.body, Font::Body, body, false, body_line());
        }
        if !card.fix.is_empty() {
            self.y += FINDING_GAP;
            self.fix_block(&card.fix, body);
        }
        if !card.note.is_empty() {
            self.y += FINDING_GAP;
            self.all_text(&card.note, Font::Body, body, false, body_line());
        }
        if !card.comment.is_empty() {
            self.y += FINDING_GAP;
            self.your_comment(card, page, buttons);
        }
        if let Some(field) = &card.field {
            self.y += FINDING_GAP;
            let h = wrap_field_height(field, self.w);
            let rect = Rectangle::new((self.x, self.y).into(), (self.w, h).into());
            self.pieces.push((rect, Piece::CardField(k)));
            self.y += h;
        }
        let held: Vec<usize> = (card.buttons.iter().skip(card.head).copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        if !held.is_empty() {
            self.y += FINDING_GAP;
            let widths: Vec<i32> = (held.iter())
                .map(|b| button_width(&page.buttons[*b].label))
                .collect();
            let placed = rows_from_right(&widths, self.x, self.x + self.w);
            for (b, (bx, row)) in held.iter().zip(&placed) {
                let by = self.y + row * (row_button() + QUIT_BUTTON_GAP);
                let w = button_width(&page.buttons[*b].label);
                buttons[*b] = Some(Rectangle::new((*bx, by).into(), (w, row_button()).into()));
            }
            self.y += rows_height(&placed);
        }
        self.y += AGENT_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(frame_at, (frame, Piece::FindingCard(k)));
        frame
    }

    /// Fix round card `k`: its frame, its text, and `buttons`' places in it.
    /// Its head says which round it is and how it stands, then who made the
    /// fixes and when; open, what it was asked, its fixes with a bar, and what
    /// they changed; its buttons last, from the right.
    /// Recap card `k`: its caption and buttons, the summary, the figures in
    /// tiles that wrap, a line per stage, then how the gates went.
    fn recap(
        &mut self,
        k: usize,
        card: &RecapCard,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) -> Rect {
        let frame_at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += AGENT_PAD;
        self.w = (w - 2 * AGENT_PAD).max(1);
        self.y += AGENT_PAD;
        let (left, width) = (self.x, self.w);
        let caption = self.put(caption_px(), Piece::Caption("RECAP".into()));
        let held: Vec<usize> = (card.buttons.iter().copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        let widths: Vec<i32> = (held.iter())
            .map(|b| toolbar_button_width(&page.buttons[*b].label))
            .collect();
        let by = caption.loc.y + (caption_px() - row_button()) / 2;
        for (b, (bx, _)) in held
            .iter()
            .zip(rows_from_right(&widths, left, left + width))
        {
            let w = toolbar_button_width(&page.buttons[*b].label);
            buttons[*b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
        }
        self.y = self.y.max(by + row_button()) + 4;
        for para in &card.summary {
            self.all_text(para, Font::Body, Ink::Text, false, body_line());
            self.y += 4;
        }
        if let Some(note) = &card.summary_note {
            self.text(note, Font::Small, Ink::Muted, small_line());
        }
        if !card.figures.is_empty() {
            self.y += FINDING_GAP;
            // Tiles in rows, as wide as their words.
            let tile = |(value, label): &(String, String)| {
                let v = measure_bold(value, Font::Heading.size())
                    .unwrap_or_else(|| width_of(value, Font::Heading.size()))
                    .ceil() as i32;
                let l = width_of(label, Font::Small.size()).ceil() as i32;
                v.max(l) + RECAP_TILE_GAP
            };
            let (mut tx, mut row_top) = (left, self.y);
            for figure in &card.figures {
                let tw = tile(figure);
                if tx > left && tx + tw > left + width {
                    tx = left;
                    row_top += title_line() + small_line() + 6;
                }
                let tw_in = (tw - RECAP_TILE_GAP).min(left + width - tx).max(1);
                self.pieces.push((
                    Rectangle::new((tx, row_top).into(), (tw_in, title_line()).into()),
                    Piece::Text {
                        text: figure.0.clone(),
                        font: Font::Heading,
                        ink: Ink::Text,
                        bold: true,
                    },
                ));
                self.pieces.push((
                    Rectangle::new(
                        (tx, row_top + title_line()).into(),
                        (tw_in, small_line()).into(),
                    ),
                    Piece::Text {
                        text: figure.1.clone(),
                        font: Font::Small,
                        ink: Ink::Muted,
                        bold: false,
                    },
                ));
                tx += tw;
            }
            self.y = row_top + title_line() + small_line();
        }
        if !card.stages.is_empty() {
            self.y += FINDING_GAP;
            // The stages' names in a column as wide as the widest.
            let name_w = (card.stages.iter())
                .map(|(name, _)| (width_of(name, Font::Body.size()).ceil() as i32 + 1) * 9 / 8)
                .max()
                .unwrap_or(0)
                .min(width / 3);
            for (name, said) in &card.stages {
                self.pieces.push((
                    Rectangle::new((left, self.y).into(), (name_w, body_line()).into()),
                    Piece::Text {
                        text: name.clone(),
                        font: Font::Body,
                        ink: Ink::Text,
                        bold: true,
                    },
                ));
                let said_x = left + name_w + PAGE_GAP / 2;
                (self.x, self.w) = (said_x, (left + width - said_x).max(1));
                self.join_next(false);
                let start = self.y;
                self.text(said, Font::Body, Ink::Muted, body_line());
                self.y = self.y.max(start + body_line());
                (self.x, self.w) = (left, width);
            }
        }
        if !card.lines.is_empty() {
            self.y += FINDING_GAP;
            for line in &card.lines {
                self.text(&line.text, Font::Body, Ink::Tone(line.tone), body_line());
            }
        }
        self.y += AGENT_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(frame_at, (frame, Piece::RecapCard(k)));
        frame
    }

    /// The tick boxes of Ship group `k`, and the done steps among them.
    fn ship_steps(
        &mut self,
        k: usize,
        group: &ShipGroup,
        (page, buttons): (&StagePage, &mut [Option<Rect>]),
        ship: &mut ShipSpots,
        finding_cards: &mut Vec<Rect>,
    ) {
        for (j, step) in group.steps.iter().enumerate() {
            let detail = step.detail.as_ref().map_or(0, |_| small_line());
            let row = self.put(checkbox_row() + detail, Piece::ShipStep(k, j));
            if !step.done && !step.bare {
                ship.rows.push((step.row, row));
                finding_cards.push(row);
            }
            // Its button at its end, on its first line.
            if let Some(b) = step.button.filter(|b| *b < page.buttons.len()) {
                let w = toolbar_button_width(&page.buttons[b].label);
                let x = row.loc.x + row.size.w - w - SHIP_STEP_INSET;
                let y = row.loc.y + (checkbox_row() - row_button()) / 2;
                buttons[b] = Some(Rectangle::new((x, y).into(), (w, row_button()).into()));
            }
        }
    }

    /// Ship group `k` as a repository's card: its dot, its name in bold and
    /// how it stands, what it holds muted, then its choice of way, its note,
    /// its steps, and its buttons at its end.
    fn ship_card(
        &mut self,
        k: usize,
        group: &ShipGroup,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
        ship: &mut ShipSpots,
        finding_cards: &mut Vec<Rect>,
    ) -> Rect {
        let Some(card) = &group.card else {
            return Rectangle::new((self.x, self.y).into(), (self.w, 0).into());
        };
        let frame_at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += AGENT_PAD;
        self.w = (w - 2 * AGENT_PAD).max(1);
        self.y += AGENT_PAD;
        let (left, width) = (self.x, self.w);
        let held: Vec<usize> = (card.buttons.iter().copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        let widths: Vec<i32> = (held.iter())
            .map(|b| button_width(&page.buttons[*b].label))
            .collect();
        // Its buttons at the head's end, when they leave its name room.
        let name_w = (width_of(&group.head, Font::Body.size()).ceil() as i32 + 1) * 9 / 8;
        let beside = row_width(&widths) <= width - CHECK_DOT_ROOM - name_w - PAGE_GAP;
        let head_end = match beside && !held.is_empty() {
            true => left + width - row_width(&widths) - PAGE_GAP / 2,
            false => left + width,
        };
        self.pieces.push((
            Rectangle::new(
                (left, self.y + (body_line() - DOT) / 2).into(),
                (DOT, DOT).into(),
            ),
            Piece::CheckDot(card.dot),
        ));
        let name_x = left + CHECK_DOT_ROOM;
        let name_w = name_w.min((head_end - name_x).max(1));
        self.pieces.push((
            Rectangle::new((name_x, self.y).into(), (name_w, body_line()).into()),
            Piece::Text {
                text: group.head.clone(),
                font: Font::Body,
                ink: Ink::Text,
                bold: true,
            },
        ));
        let state_x = name_x + name_w + PAGE_GAP / 2;
        if state_x < head_end && !card.state.text.is_empty() {
            self.join_next(false);
            self.pieces.push((
                Rectangle::new(
                    (state_x, self.y).into(),
                    (head_end - state_x, body_line()).into(),
                ),
                Piece::Text {
                    text: card.state.text.clone(),
                    font: Font::Body,
                    ink: Ink::Tone(card.state.tone),
                    bold: false,
                },
            ));
        }
        if beside {
            let by = self.y + (body_line() - row_button()) / 2;
            for (b, (bx, _)) in held
                .iter()
                .zip(rows_from_right(&widths, left, left + width))
            {
                let w = button_width(&page.buttons[*b].label);
                buttons[*b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
            }
        }
        self.y += body_line();
        if !card.meta.is_empty() {
            (self.x, self.w) = (name_x, (left + width - name_x).max(1));
            self.text(&card.meta, Font::Small, Ink::Muted, tail_line_px());
            (self.x, self.w) = (left, width);
        }
        for under in card.base.iter().chain(&card.ci) {
            (self.x, self.w) = (name_x, (left + width - name_x).max(1));
            self.text(
                &under.text,
                Font::Small,
                Ink::Tone(under.tone),
                tail_line_px(),
            );
            (self.x, self.w) = (left, width);
        }
        if let Some(route) = &group.route {
            self.y += FINDING_GAP;
            let row = self.put(pick_track(), Piece::ShipRoute(k));
            let (track, segments) = ship_route_rects(row);
            ship.routes.push((route.row, track, segments));
            ship.rows.push((route.row, row));
            finding_cards.push(row);
        }
        if let Some(note) = &group.note {
            self.y += 4;
            self.text(note, Font::Small, Ink::Muted, small_line());
        }
        if !group.steps.is_empty() {
            self.y += FINDING_GAP;
            self.ship_steps(k, group, (page, buttons), ship, finding_cards);
        }
        if !beside && !held.is_empty() {
            self.y += FINDING_GAP;
            let placed = rows_from_right(&widths, left, left + width);
            for (b, (bx, row)) in held.iter().zip(&placed) {
                let by = self.y + row * (row_button() + QUIT_BUTTON_GAP);
                let w = button_width(&page.buttons[*b].label);
                buttons[*b] = Some(Rectangle::new((*bx, by).into(), (w, row_button()).into()));
            }
            self.y += rows_height(&placed);
        }
        self.y += AGENT_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(frame_at, (frame, Piece::ShipCard(k)));
        frame
    }

    fn round(
        &mut self,
        k: usize,
        card: &RoundCard,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) -> Rect {
        let frame_at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += AGENT_PAD;
        self.w = (w - 2 * AGENT_PAD).max(1);
        self.y += AGENT_PAD;
        let (left, width) = (self.x, self.w);
        // Its dot, then its name in bold, then how it stands in its tone.
        self.pieces.push((
            Rectangle::new(
                (self.x, self.y + (body_line() - DOT) / 2).into(),
                (DOT, DOT).into(),
            ),
            Piece::CheckDot(card.dot),
        ));
        let name_x = left + CHECK_DOT_ROOM;
        // Bold runs wider than it measures.
        let name_w = (width_of(&card.label, Font::Body.size()).ceil() as i32 + 1) * 9 / 8;
        let name_w = name_w.min((left + width - name_x).max(1));
        self.pieces.push((
            Rectangle::new((name_x, self.y).into(), (name_w, body_line()).into()),
            Piece::Text {
                text: card.label.clone(),
                font: Font::Body,
                ink: Ink::Text,
                bold: true,
            },
        ));
        let state_x = name_x + name_w + PAGE_GAP / 2;
        if state_x < left + width && !card.state.text.is_empty() {
            self.join_next(false);
            self.pieces.push((
                Rectangle::new(
                    (state_x, self.y).into(),
                    (left + width - state_x, body_line()).into(),
                ),
                Piece::Text {
                    text: card.state.text.clone(),
                    font: Font::Body,
                    ink: Ink::Tone(card.state.tone),
                    bold: false,
                },
            ));
        }
        self.y += body_line();
        if !card.meta.is_empty() {
            (self.x, self.w) = (name_x, (left + width - name_x).max(1));
            self.text(&card.meta, Font::Small, Ink::Muted, tail_line_px());
            (self.x, self.w) = (left, width);
        }
        if card.open {
            if !card.asked.is_empty() {
                self.y += FINDING_GAP;
                self.caption(card.asked_caption);
                for asked in &card.asked {
                    let head = match (asked.id.is_empty(), asked.title.is_empty()) {
                        (_, true) => asked.id.clone(),
                        (true, false) => asked.title.clone(),
                        (false, false) => format!("{} \u{b7} {}", asked.id, asked.title),
                    };
                    self.all_text(&head, Font::Body, Ink::Text, false, body_line());
                    (self.x, self.w) = (left + ROUND_INDENT, (width - ROUND_INDENT).max(1));
                    if !asked.note.is_empty() {
                        let note = format!("\u{201c}{}\u{201d}", asked.note);
                        self.all_text(&note, Font::Small, Ink::Muted, false, tail_line_px());
                    }
                    if let Some(now) = &asked.now {
                        self.text(&now.text, Font::Small, Ink::Tone(now.tone), tail_line_px());
                    }
                    (self.x, self.w) = (left, width);
                    self.y += ROUND_ITEM_GAP;
                }
            }
            if !card.fixes.is_empty() {
                self.y += FINDING_GAP;
                let done = card.fixes.iter().filter(|(d, _)| *d).count();
                let total = card.fixes.len();
                self.caption(&format!("Fixes \u{b7} {done} of {total} made"));
                self.y += 2;
                self.put(PROGRESS, Piece::Bar { done, total });
                self.y += 8;
                // The next one is marked only while its round is at work: a
                // plan waiting has nothing going.
                let next = (card.fixes.iter())
                    .position(|(d, _)| !d)
                    .filter(|_| card.running.is_empty() && card.dot == Dot::Working);
                for (i, (done, text)) in card.fixes.iter().enumerate() {
                    let running = card.running.contains(&i);
                    self.milestone(*done, next == Some(i), running, text);
                }
            }
            if !card.changed.is_empty() {
                self.y += FINDING_GAP;
                self.caption("Changed");
                for line in &card.changed {
                    self.text(line, Font::Small, Ink::Text, tail_line_px());
                }
            }
        }
        let held: Vec<usize> = (card.buttons.iter().copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        if !held.is_empty() {
            self.y += FINDING_GAP;
            let widths: Vec<i32> = (held.iter())
                .map(|b| button_width(&page.buttons[*b].label))
                .collect();
            let placed = rows_from_right(&widths, self.x, self.x + self.w);
            for (b, (bx, row)) in held.iter().zip(&placed) {
                let by = self.y + row * (row_button() + QUIT_BUTTON_GAP);
                let w = button_width(&page.buttons[*b].label);
                buttons[*b] = Some(Rectangle::new((*bx, by).into(), (w, row_button()).into()));
            }
            self.y += rows_height(&placed);
        }
        self.y += AGENT_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(frame_at, (frame, Piece::RoundCard(k)));
        frame
    }

    /// `groups` of a toolbar in `row`, from its right: each word, muted,
    /// then its buttons.
    fn toolbar(
        &mut self,
        groups: &[(String, Vec<usize>)],
        page: &StagePage,
        buttons: &mut [Option<Rect>],
        row: Rect,
    ) {
        let mut x = row.loc.x + row.size.w;
        for (word, held) in groups.iter().rev() {
            for &b in held.iter().rev().filter(|b| **b < page.buttons.len()) {
                let w = toolbar_button_width(&page.buttons[b].label);
                x -= w;
                let rect = Rectangle::new((x, row.loc.y).into(), (w, row_button()).into());
                buttons[b] = Some(rect);
                self.pieces.push((rect, Piece::Button(b)));
                x -= SHEET_BUTTON_GAP;
            }
            let w = width_of(word, Font::Small.size()).ceil() as i32 + 1;
            x -= w;
            let y = row.loc.y + (row_button() - tail_line_px()) / 2;
            self.pieces.push((
                Rectangle::new((x, y).into(), (w, tail_line_px()).into()),
                Piece::Text {
                    text: word.clone(),
                    font: Font::Small,
                    ink: Ink::Muted,
                    bold: false,
                },
            ));
            x -= TOOLBAR_GAP;
        }
    }

    /// Criterion card `k` as a row of Manual test's sheet: its chevron, dot
    /// and title, its buttons at the right; open, its steps under them,
    /// each word in a column of its own, and what went wrong. A rule ends
    /// it.
    fn sheet_row(
        &mut self,
        k: usize,
        card: &FindingCard,
        sheet: &SheetRow,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) -> Rect {
        let (x, w, top) = (self.x, self.w, self.y);
        let frame_at = self.pieces.len();
        let ink = if card.faded { Ink::Muted } else { Ink::Text };
        self.y += SHEET_PAD;
        // Its buttons at the right of its first line, both always there.
        let held: Vec<usize> = (card.buttons.iter().copied())
            .filter(|b| *b < page.buttons.len())
            .collect();
        let widths: Vec<i32> = (held.iter())
            .map(|b| button_width(&page.buttons[*b].label))
            .collect();
        let text_x = x + SHEET_FOLD + CHECK_DOT_ROOM;
        let right = x + w - SHEET_PAD;
        let placed = rows_from_right(&widths, text_x + SHEET_TITLE_MIN, right);
        for (b, ((bx, row), bw)) in held.iter().zip(placed.iter().zip(&widths)) {
            let by = self.y + row * (row_button() + QUIT_BUTTON_GAP);
            buttons[*b] = Some(Rectangle::new((*bx, by).into(), (*bw, row_button()).into()));
        }
        let buttons_left = placed.iter().map(|(bx, _)| *bx).min().unwrap_or(right);
        let buttons_h = rows_height(&placed).max(row_button());
        let head = self.y;
        // Its chevron, then its dot, lined up with the first line's text.
        let line_y = head + (row_button() - body_line()) / 2;
        self.pieces.push((
            Rectangle::new((x, head).into(), (SHEET_FOLD, row_button()).into()),
            Piece::Fold(k),
        ));
        if let Some(dot) = card.tag.dot().or(card.made.then_some(Dot::Done)) {
            self.pieces.push((
                Rectangle::new(
                    (x + SHEET_FOLD, line_y + (body_line() - DOT) / 2).into(),
                    (DOT, DOT).into(),
                ),
                Piece::CheckDot(dot),
            ));
        }
        let room = (buttons_left - QUIT_BUTTON_GAP - text_x).max(1);
        let tail = match card.state.is_empty() {
            true => card.place.clone(),
            false => format!("{} \u{b7} {}", card.place, card.state),
        };
        if card.collapsed {
            // One line: the title cut to fit, then its id and how it stands.
            let tail_w = (width_of(&tail, Font::Small.size()).ceil() as i32 + 1).min(room / 2);
            let title_room = (room - tail_w - QUIT_BUTTON_GAP).max(1);
            let title = cut_to_width(&card.title, Font::Body.size(), title_room * 8 / 9);
            let title_w =
                (width_of(&title, Font::Body.size()).ceil() as i32 * 9 / 8 + 1).min(title_room);
            let piece = |text, font, ink, bold| Piece::Text {
                text,
                font,
                ink,
                bold,
            };
            self.pieces.push((
                Rectangle::new((text_x, line_y).into(), (title_w, body_line()).into()),
                piece(title, Font::Body, ink, true),
            ));
            let tail_x = text_x + title_w + QUIT_BUTTON_GAP;
            let tail_room = (buttons_left - QUIT_BUTTON_GAP - tail_x).max(1);
            self.pieces.push((
                Rectangle::new(
                    (tail_x, head + (row_button() - tail_line_px()) / 2).into(),
                    (tail_room, tail_line_px()).into(),
                ),
                piece(
                    cut_to_width(&tail, Font::Small.size(), tail_room),
                    Font::Small,
                    Ink::Muted,
                    false,
                ),
            ));
            self.y = head + buttons_h;
        } else {
            // The title whole, beside the buttons, and its id under it.
            (self.x, self.w) = (text_x, room);
            self.y = line_y;
            self.all_text(&card.title, Font::Body, ink, true, body_line());
            self.all_text(&tail, Font::Small, Ink::Muted, false, tail_line_px());
            self.y = self.y.max(head + buttons_h);
            // Its steps, under all that, across the row.
            let word_w = (sheet.steps.iter())
                .map(|(word, _)| width_of(word, Font::Body.size()).ceil() as i32)
                .max()
                .unwrap_or(0);
            let word_room = match word_w {
                0 => 0,
                w => w + SHEET_WORD_GAP,
            };
            if !sheet.steps.is_empty() {
                self.y += FINDING_GAP;
            }
            for (word, text) in &sheet.steps {
                let at = self.y;
                if !word.is_empty() {
                    self.pieces.push((
                        Rectangle::new((text_x, at).into(), (word_w + 1, body_line()).into()),
                        Piece::Text {
                            text: (*word).to_owned(),
                            font: Font::Body,
                            ink: Ink::Muted,
                            bold: false,
                        },
                    ));
                }
                (self.x, self.w) = (text_x + word_room, (right - text_x - word_room).max(1));
                self.all_text(text, Font::Body, ink, false, body_line());
            }
            (self.x, self.w) = (text_x, (right - text_x).max(1));
            if !card.body.is_empty() {
                self.y += FINDING_GAP;
                self.all_text(&card.body, Font::Small, Ink::Muted, false, tail_line_px());
            }
            if !card.note.is_empty() {
                self.y += FINDING_GAP;
                self.all_text(&card.note, Font::Body, Ink::Error, false, body_line());
            }
            if !sheet.shots.is_empty() {
                self.y += FINDING_GAP;
                self.sheet_shots(k, &sheet.shots, text_x, right);
            }
            // As tall as its rows wrapped, up to five, as on a card.
            if let Some(field) = &card.field {
                self.y += FINDING_GAP;
                let h = wrap_field_height(field, self.w);
                let rect = Rectangle::new((self.x, self.y).into(), (self.w, h).into());
                self.pieces.push((rect, Piece::CardField(k)));
                self.y += h;
            }
        }
        self.y += SHEET_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(frame_at, (frame, Piece::FindingCard(k)));
        frame
    }

    /// The screenshots of sheet row `k` from `x` to `right`, side by side,
    /// wrapping.
    fn sheet_shots(&mut self, k: usize, shots: &[SheetShot], x: i32, right: i32) {
        let room = (right - x).max(1);
        let (mut at, mut line) = (x, 0);
        for (n, shot) in shots.iter().enumerate() {
            let (w, h) = shot_box(shot, room);
            if at > x && at + w > right {
                self.y += line + SHOT_GAP;
                (at, line) = (x, 0);
            }
            let rect = Rectangle::new((at, self.y).into(), (w, h).into());
            self.pieces.push((rect, Piece::Shot(k, n)));
            if shot.size.is_none() {
                let text = "file gone";
                let tw = (width_of(text, Font::Small.size()).ceil() as i32 + 1).min(w);
                self.pieces.push((
                    Rectangle::new(
                        (at + (w - tw) / 2, self.y + (h - tail_line_px()) / 2).into(),
                        (tw, tail_line_px()).into(),
                    ),
                    Piece::Text {
                        text: text.to_owned(),
                        font: Font::Small,
                        ink: Ink::Muted,
                        bold: false,
                    },
                ));
            }
            let d = SHOT_DELETE.min(w).min(h);
            let inset = SHOT_DELETE_INSET.min(w - d).min(h - d).max(0);
            self.pieces.push((
                Rectangle::new((at + w - d - inset, self.y + inset).into(), (d, d).into()),
                Piece::ShotDelete(k, n),
            ));
            line = line.max(h);
            at += w + SHOT_GAP;
        }
        self.y += line;
    }

    /// A collapsed card's one line: tag, title and where it stands cut to fit,
    /// its first button at the right.
    /// `text`, what a card was decided to be, bold at `x`, `y`: in the done colour while to fix. How wide it ran.
    fn decision_word(&mut self, text: &str, stripe: Option<CardStripe>, x: i32, y: i32) -> i32 {
        // Bold runs wider than it measures.
        let w = (width_of(text, Font::Small.size()).ceil() as i32 + 1) * 9 / 8;
        self.pieces.push((
            Rectangle::new((x, y).into(), (w, tail_line_px()).into()),
            Piece::Text {
                text: text.to_owned(),
                font: Font::Small,
                // Decided: the done colour, apart from the selection's accent.
                ink: match stripe {
                    Some(CardStripe::ToFix) => Ink::Tone(CheckTone::Ready),
                    Some(CardStripe::Dismissed) => Ink::Muted,
                    Some(CardStripe::ToDecide) => Ink::Tone(CheckTone::Blocker),
                    _ => Ink::Text,
                },
                bold: true,
            },
        ));
        w
    }

    fn collapsed_card(
        &mut self,
        card: &FindingCard,
        page: &StagePage,
        buttons: &mut [Option<Rect>],
    ) {
        let first = card
            .buttons
            .first()
            .copied()
            .filter(|b| *b < page.buttons.len());
        let line = if first.is_some() {
            row_button()
        } else {
            body_line()
        };
        let (mut left, mut right) = (self.x, self.x + self.w);
        if let Some(b) = first {
            let w = button_width(&page.buttons[b].label);
            right -= w;
            buttons[b] = Some(Rectangle::new(
                (right, self.y).into(),
                (w, row_button()).into(),
            ));
            right -= QUIT_BUTTON_GAP;
        }
        let text_y = self.y + (line - tail_line_px()) / 2;
        if let Some(word) = card.tag.word() {
            let w = pill_width(card.tag, word);
            self.pieces.push((
                Rectangle::new((left, text_y).into(), (w, tail_line_px()).into()),
                Piece::TagPill {
                    tag: card.tag,
                    faded: card.faded,
                    text: word.to_owned(),
                    jump: false,
                },
            ));
            left += w + PILL_GAP;
        }
        // What the user decided, bold before the title; why keeps up to
        // half the line after it, so a long title can't hide it.
        let (word, why) = match card.folds {
            true => decision(&card.state),
            false => ("", card.state.as_str()),
        };
        let size = Font::Small.size();
        // Why it was decided reads first, plain, so it is found at a glance;
        // the title keeps up to half the line after it.
        if !word.is_empty() && !why.is_empty() {
            left += self.decision_word(&format!("{word}:"), card.stripe, left, text_y) + PILL_GAP;
            let room = (right - left).max(1);
            let title = format!(" \u{b7} {}", card.title);
            let title_w = (width_of(&title, size).ceil() as i32 + 1).min(room / 2);
            let why = cut_to_width(why, size, (room - title_w).max(1));
            let why_w = (width_of(&why, size).ceil() as i32 + 1).min(room);
            let text = |text, ink| Piece::Text {
                text,
                font: Font::Small,
                ink,
                bold: false,
            };
            self.pieces.push((
                Rectangle::new((left, text_y).into(), (why_w, tail_line_px()).into()),
                text(why, Ink::Text),
            ));
            let rest = (room - why_w).max(1);
            self.pieces.push((
                Rectangle::new((left + why_w, text_y).into(), (rest, tail_line_px()).into()),
                text(cut_to_width(&title, size, rest), Ink::Muted),
            ));
            self.y += line;
            return;
        }
        if !word.is_empty() {
            left += self.decision_word(word, card.stripe, left, text_y) + PILL_GAP;
        }
        let room = (right - left).max(1);
        let state = match why.is_empty() {
            true => String::new(),
            false => format!(" \u{b7} {why}"),
        };
        let state_w = (width_of(&state, size).ceil() as i32 + 1).min(room / 2);
        let mut text = cut_to_width(&card.title, size, (room - state_w).max(1));
        let title_w = width_of(&text, size).ceil() as i32 + 1;
        text.push_str(&cut_to_width(&state, size, (room - title_w).max(1)));
        self.pieces.push((
            Rectangle::new((left, text_y).into(), (room, tail_line_px()).into()),
            Piece::Text {
                text,
                font: Font::Small,
                ink: Ink::Muted,
                bold: false,
            },
        ));
        self.y += line;
    }

    /// The user's comment on a finding or suggestion, a card of its own
    /// inside the item's: its word (`field_hint`, "Your comment" or a
    /// question's "Your answer") and its buttons, then what it says.
    fn your_comment(&mut self, card: &FindingCard, page: &StagePage, buttons: &mut [Option<Rect>]) {
        let held: Vec<(usize, i32)> = (card.comment_buttons.iter().copied())
            .filter(|b| *b < page.buttons.len())
            .map(|b| (b, button_width(&page.buttons[b].label)))
            .collect();
        // A question's is its answer.
        let word = match card.field_hint {
            "" => "Your comment",
            hint => hint,
        };
        self.quote_block(word, &card.comment, &held, buttons);
    }

    /// `text` in a card of its own inside a card's, `word` bold over it and
    /// the buttons `held` (each with its width) at its right.
    fn quote_block(
        &mut self,
        word: &str,
        text: &str,
        held: &[(usize, i32)],
        buttons: &mut [Option<Rect>],
    ) {
        let at = self.pieces.len();
        let (x, w, top) = (self.x, self.w, self.y);
        self.x += COMMENT_PAD;
        self.w = (w - 2 * COMMENT_PAD).max(1);
        self.y += COMMENT_PAD;
        let widths: Vec<i32> = held.iter().map(|(_, w)| *w).collect();
        // Bold runs wider than it measures.
        let word_w = width_of(word, Font::Small.size()).ceil() as i32 * 9 / 8;
        let placed = rows_from_right(&widths, self.x + word_w + QUIT_BUTTON_GAP, self.x + self.w);
        let line = rows_height(&placed).max(tail_line_px());
        self.pieces.push((
            Rectangle::new(
                (self.x, self.y).into(),
                (word_w, row_button().min(line)).into(),
            ),
            Piece::Text {
                text: word.to_owned(),
                font: Font::Small,
                ink: Ink::Text,
                bold: true,
            },
        ));
        for ((b, bw), (bx, row)) in held.iter().zip(&placed) {
            let by = self.y + row * (row_button() + QUIT_BUTTON_GAP);
            let rect = Rectangle::new((*bx, by).into(), (*bw, row_button()).into());
            buttons[*b] = Some(rect);
            self.pieces.push((rect, Piece::Button(*b)));
        }
        self.y += line + FINDING_GAP / 2;
        self.all_text(text, Font::Body, Ink::Text, false, body_line());
        self.y += COMMENT_PAD;
        (self.x, self.w) = (x, w);
        let frame = Rectangle::new((x, top).into(), (w, self.y - top).into());
        self.pieces.insert(at, (frame, Piece::YourComment));
    }

    /// The activity's rows, newest first.
    fn activity(&mut self, rows: &[ActivityRow]) {
        for (row, a) in rows.iter().enumerate() {
            let ago = width_of(&a.ago, Font::Detail.size()).ceil() as i32 + 8;
            let lines = wrap_to(
                &a.what,
                Font::Small.size(),
                self.w - DOT_ROOM - ago,
                ACTIVITY_LINES,
            );
            let h = lines.len() as i32 * tail_line_px() + 6;
            let (x, y) = (self.x, self.y);
            self.put(h, Piece::Activity { row });
            let w = (self.w - DOT_ROOM - ago).max(1);
            for (j, text) in lines.into_iter().enumerate() {
                let top = y + j as i32 * tail_line_px();
                let rect = Rectangle::new((x + DOT_ROOM, top).into(), (w, tail_line_px()).into());
                self.join_next(j == 0);
                let (font, ink, bold) = (Font::Small, Ink::Text, false);
                (self.pieces).push((
                    rect,
                    Piece::Text {
                        text,
                        font,
                        ink,
                        bold,
                    },
                ));
            }
        }
    }

    /// A file's blocks, from here down.
    fn doc(&mut self, blocks: &Arc<Vec<DocBlock>>) {
        let (laid, h) = doc_layout::laid_out(blocks, self.w);
        let (x, y) = (self.x, self.y);
        self.pieces.extend(laid.iter().map(|(rect, piece)| {
            let at = Rectangle::new((rect.loc.x + x, rect.loc.y + y).into(), rect.size);
            (at, Piece::Doc(piece.clone()))
        }));
        self.y += h;
    }
}

/// The repositories' unfolded rows, by group.
fn repo_stack(
    view: &FeatureTabView,
    s: &mut Stack,
    repos: &mut Vec<Rect>,
    buttons: &mut Vec<Vec<Rect>>,
    removes: &mut Vec<Option<Rect>>,
) {
    if let Some(why) = &view.repos_error {
        s.text(
            &format!("couldn't read: {why}"),
            Font::Small,
            Ink::Error,
            small_line(),
        );
    }
    for (i, repo) in view.repos.iter().enumerate() {
        if let Some(group) = &repo.group {
            if i > 0 {
                s.y += REPO_GROUP_GAP;
            }
            s.caption(group);
        }
        let row = s.put(repo_row(), Piece::Repo(i));
        s.y += REPO_GAP;
        let y = row.loc.y + (repo_row() - row_button()) / 2;
        // The × keeps its slot on every row, so the buttons line up.
        let slot = row.loc.x + row.size.w - row_button() - 4;
        removes.push(
            (repo.remove && !repo.busy)
                .then(|| Rectangle::new((slot, y).into(), (row_button(), row_button()).into())),
        );
        // From the right. One with no room left has none: the keys reach it.
        let mut rects = vec![Rect::default(); repo.buttons.len()];
        let mut end = slot - 2;
        let left = row.loc.x + DOT_ROOM + 4 + STAT_NAME_MIN;
        for (b, label) in repo.buttons.iter().enumerate().rev() {
            let w = button_width(label);
            if repo.busy || end - w < left {
                break;
            }
            rects[b] = Rectangle::new((end - w, y).into(), (w, row_button()).into());
            end -= w + QUIT_BUTTON_GAP;
        }
        buttons.push(rects);
        repos.push(row);
    }
    for (i, note) in view.repo_notes.iter().enumerate() {
        if i > 0 || !view.repos.is_empty() {
            s.y += REPO_GROUP_GAP;
        }
        s.caption(&note.caption);
        let ink = if note.error { Ink::Error } else { Ink::Muted };
        s.text(&note.text, Font::Small, ink, small_line());
    }
    if view.repos.is_empty() && view.repo_notes.is_empty() && view.repos_error.is_none() {
        s.text(NO_REPOS, Font::Small, Ink::Muted, small_line());
    }
}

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

/// How wide a repository's stat is, or nothing for none.
fn stat_width(stat: Option<Stat>) -> i32 {
    let Some(stat) = stat else {
        return 0;
    };
    let parts = stat_parts(stat);
    let widths = (parts.iter().flatten()).map(|t| width_of(t, detail_font_size()).ceil() as i32);
    let widths: Vec<i32> = widths.collect();
    widths.iter().sum::<i32>() + STAT_SPACE * (widths.len() as i32 - 1).max(0)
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

/// How wide the label `word` before chips is: `PICK_LABEL`, or as wide as
/// the word needs, as "Summary" does.
fn pick_label_width(word: &str) -> i32 {
    PICK_LABEL.max(width_of(word, small_font_size()).ceil() as i32 + PICK_LABEL_GAP)
}

/// How wide an agent's chip is: its logo, then its name, so two agents of
/// one logo are told apart without a tooltip.
fn pick_chip_width(name: &str) -> i32 {
    PICK_CHIP + width_of(name, small_font_size()).ceil() as i32 + PICK_NAME_PAD
}

/// How wide the chips of agents `names` are together, with the room.
fn agent_picks_width(names: &[&str]) -> i32 {
    names.iter().map(|n| pick_chip_width(n)).sum::<i32>() + 2 * PICK_TRACK_PAD
}

/// How wide the button picking an agent's model is, its label ending in an
/// ellipsis past that: a model's id can be long.
fn agent_model_width(label: &str) -> i32 {
    button_width(label).min(AGENT_MODEL_MAX)
}

/// How wide the buttons picking an agent's model and effort are together.
fn agent_picks_pair_width(model: &str, effort: Option<&str>) -> i32 {
    agent_model_width(model) + effort.map_or(0, |e| QUIT_BUTTON_GAP + button_width(e))
}

/// The model's button and the effort's at its right, in `rect`, the room
/// `agent_picks_pair_width` asked: the model's gives way first, and the
/// effort's goes where the model's would be left none.
fn split_pair(rect: Rect, effort: Option<&str>) -> (Rect, Option<Rect>) {
    let Some(w) = effort.map(button_width) else {
        return (rect, None);
    };
    let model_w = rect.size.w - w - QUIT_BUTTON_GAP;
    if model_w < 2 * BUTTON_PADDING {
        return (rect, None);
    }
    let model = Rectangle::new(rect.loc, (model_w, rect.size.h).into());
    let x = rect.loc.x + model_w + QUIT_BUTTON_GAP;
    (
        model,
        Some(Rectangle::new(
            (x, rect.loc.y).into(),
            (w, rect.size.h).into(),
        )),
    )
}

/// Where the chips of agents `names` go on a row at `(x, y)`, `room` wide:
/// their outline and each chip, each with its name; logos alone, narrower
/// alike, when they don't fit.
fn agent_pick_rects(names: &[&str], x: i32, y: i32, room: i32) -> (Rect, Vec<Rect>) {
    let n = names.len();
    let inner = (room - 2 * PICK_TRACK_PAD).max(1);
    let named: Vec<i32> = names.iter().map(|n| pick_chip_width(n)).collect();
    let widths = match named.iter().sum::<i32>() <= inner {
        true => named,
        false => vec![PICK_CHIP.min(inner / n.max(1) as i32); n],
    };
    let mut at = x + PICK_TRACK_PAD;
    let chips: Vec<Rect> = (widths.iter())
        .map(|w| {
            let chip = Rectangle::new(
                (at, y + PICK_TRACK_PAD).into(),
                (*w, pick_track() - 2 * PICK_TRACK_PAD).into(),
            );
            at += w;
            chip
        })
        .collect();
    let track = Rectangle::new(
        (x, y).into(),
        (at - x + PICK_TRACK_PAD, pick_track()).into(),
    );
    (track, chips)
}

/// The agent choice in `row` (a fix page's with `fixes`): after its label,
/// each segment as wide as its words, the two squeezed alike on a narrow
/// column.
fn milestone_mode_rects(row: Rect, fixes: bool) -> (Rect, [Rect; 2]) {
    let x = row.loc.x + PICK_LABEL;
    let room = (row.size.w - PICK_LABEL - 2 * PICK_TRACK_PAD).max(2);
    let [one, each] = mode_segments(fixes).map(button_width);
    let scaled = |w: i32| match one + each > room {
        true => w * room / (one + each),
        false => w,
    };
    let (one, each) = (scaled(one), scaled(each));
    let y = row.loc.y + PICK_TRACK_PAD;
    let h = pick_track() - 2 * PICK_TRACK_PAD;
    let left = Rectangle::new((x + PICK_TRACK_PAD, y).into(), (one, h).into());
    let right = Rectangle::new((x + PICK_TRACK_PAD + one, y).into(), (each, h).into());
    let track = Rectangle::new(
        (x, row.loc.y).into(),
        (one + each + 2 * PICK_TRACK_PAD, pick_track()).into(),
    );
    (track, [left, right])
}

/// Where a Ship group's choice goes in `row`: its outline and segments.
fn ship_route_rects(row: Rect) -> (Rect, [Rect; 3]) {
    let room = (row.size.w - 2 * PICK_TRACK_PAD).max(3);
    let widths = SHIP_ROUTES.map(button_width);
    let all: i32 = widths.iter().sum();
    let scaled = widths.map(|w| match all > room {
        true => w * room / all,
        false => w,
    });
    let y = row.loc.y + PICK_TRACK_PAD;
    let h = pick_track() - 2 * PICK_TRACK_PAD;
    let mut x = row.loc.x + PICK_TRACK_PAD;
    let segments = scaled.map(|w| {
        let segment = Rectangle::new((x, y).into(), (w, h).into());
        x += w;
        segment
    });
    let track = Rectangle::new(
        row.loc,
        (
            scaled.iter().sum::<i32>() + 2 * PICK_TRACK_PAD,
            pick_track(),
        )
            .into(),
    );
    (track, segments)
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

/// How wide the title of `page` is on its bar.
fn bar_title_width(page: &StagePage) -> i32 {
    measure_bold(&page.title, Font::Heading.size())
        .unwrap_or_else(|| width_of(&page.title, Font::Heading.size()))
        .ceil() as i32
}

/// The buttons of the page on its bar `width` wide, left to right: the free
/// ones (`free_buttons`) if they all fit beside the title, then its primary,
/// which always shows. And whether the free ones are there: else they go in
/// rows in the page's column. None on Code review's page under the rail,
/// whose bar has the review's own.
fn bar_row(view: &FeatureTabView, width: i32) -> (Vec<usize>, bool) {
    if view.review_page {
        return (Vec::new(), true);
    }
    let page = &view.page;
    let primary = page.primary.filter(|i| *i < page.buttons.len());
    let mut row = free_buttons(page);
    row.extend(primary);
    let widths: Vec<i32> = (row.iter())
        .map(|i| button_width(&page.buttons[*i].label))
        .collect();
    match row_width(&widths) <= width - bar_title_width(page) - PAGE_GAP {
        true => (row, true),
        false => (primary.into_iter().collect(), false),
    }
}

#[allow(clippy::too_many_arguments)]
fn page_stack(
    view: &FeatureTabView,
    s: &mut Stack,
    buttons: &mut [Option<Rect>],
    choices: &mut AgentChoiceSpots,
    milestone_mode: &mut Option<(Rect, [Rect; 2])>,
    ship: &mut ShipSpots,
    finding_cards: &mut Vec<Rect>,
    activity: bool,
    free_on_bar: bool,
) {
    let page = &view.page;
    // The title is on the page's bar, with what acts on the stage as a
    // whole; what of that the bar has no room for, in rows of its own here.
    s.text(&page.about, Font::Small, Ink::Muted, small_line());
    if let Some(status) = &page.status {
        s.y += 4;
        s.text(
            &status.text,
            Font::Body,
            Ink::Tone(status.tone),
            body_line(),
        );
    }
    if !free_on_bar {
        let free = free_buttons(page);
        let widths: Vec<i32> = (free.iter())
            .map(|i| button_width(&page.buttons[*i].label))
            .collect();
        s.y += 10;
        let placed = rows_from_right(&widths, s.x, s.x + s.w);
        for (i, (x, row)) in free.iter().zip(&placed) {
            let w = button_width(&page.buttons[*i].label);
            let y = s.y + row * (row_button() + QUIT_BUTTON_GAP);
            let rect = Rectangle::new((*x, y).into(), (w, row_button()).into());
            buttons[*i] = Some(rect);
            s.pieces.push((rect, Piece::Button(*i)));
        }
        s.y += rows_height(&placed);
    }
    // The toolbar went at the right of the caption before it.
    let mut beside = None;
    let sheet = |k: usize| matches!(page.sections.get(k), Some(PageSection::Finding(c)) if c.sheet.is_some());
    for (k, section) in page.sections.iter().enumerate() {
        let hidden = matches!(
            section,
            PageSection::Doc { here: false, .. } | PageSection::Folded(_)
        );
        if hidden || beside == Some(k) {
            continue;
        }
        // A sheet's rows go one under the other, a rule between them; a
        // heading's cards go right under it.
        let under_heading = k > 0
            && matches!(section, PageSection::Finding(_))
            && matches!(page.sections.get(k - 1), Some(PageSection::Heading(_)));
        if under_heading {
            s.y += HEADING_GAP;
        } else if !(sheet(k) && k > 0 && (sheet(k - 1) || beside == Some(k - 1))) {
            s.y += PAGE_GAP;
        }
        match section {
            // Not drawn: skipped above.
            PageSection::Folded(_) => {}
            PageSection::Doc { blocks, .. } => s.doc(blocks),
            PageSection::Toolbar { groups } => {
                let row = s.put(row_button(), Piece::Caption(String::new()));
                s.toolbar(groups, page, buttons, row);
            }
            PageSection::Agent {
                stage,
                name,
                status,
                tail,
                buttons: held,
                picks,
                model,
                effort,
                waits,
                ..
            } => {
                let stage = *stage;
                let effort = effort.as_deref();
                let model_w = (model.as_deref()).map(|m| agent_picks_pair_width(m, effort));
                let mut push = |rect: Rect| {
                    let (model, effort) = split_pair(rect, effort);
                    choices.model.push((stage, model));
                    choices.effort.extend(effort.map(|r| (stage, r)));
                };
                let held: Vec<usize> = (held.iter().copied())
                    .filter(|b| *b < page.buttons.len())
                    .collect();
                let tail_h = match tail.len() {
                    0 => 0,
                    n => n as i32 * tail_line_px() + 4,
                };
                let inner = (s.w - 2 * AGENT_PAD).max(1);
                let inner_x = s.x + AGENT_PAD;
                let inner_right = inner_x + inner;
                let widths = (held.iter()).map(|b| button_width(&page.buttons[*b].label));
                if name.is_empty() {
                    // No run yet: its chips after their label, its buttons
                    // at the card's end.
                    let widths: Vec<i32> = widths.collect();
                    let card = s.put(AGENT_PAD * 2 + agent_head(), Piece::Agent(k));
                    let row = card.loc.y + AGENT_PAD + (agent_head() - row_button()) / 2;
                    let placed = rows_from_right(&widths, inner_x, inner_right);
                    for (b, ((x, _), w)) in held.iter().zip(placed.iter().zip(&widths)) {
                        buttons[*b] =
                            Some(Rectangle::new((*x, row).into(), (*w, row_button()).into()));
                    }
                    if !picks.is_empty() {
                        let from = inner_x + pick_label_width(pick_word(status));
                        let end = placed
                            .first()
                            .map_or(inner_right, |(x, _)| x - QUIT_BUTTON_GAP);
                        // The model after the chips, who give way to it.
                        let taken = model_w.map_or(0, |w| w + QUIT_BUTTON_GAP);
                        let room = (end - from - taken).max(1);
                        let names: Vec<&str> = picks.iter().map(|c| c.name.as_str()).collect();
                        let (track, chips) = agent_pick_rects(&names, from, row, room);
                        if let Some(w) = model_w {
                            let x = track.loc.x + track.size.w + QUIT_BUTTON_GAP;
                            let w = w.min((end - x).max(1));
                            let rect = Rectangle::new((x, row).into(), (w, row_button()).into());
                            push(rect);
                        }
                        choices.picks.push((stage, track, chips));
                    }
                    continue;
                }
                // A run: buttons, chips, then its model, at the head's end
                // while its name and some of its status keep room, else in
                // rows below.
                let names: Vec<&str> = picks.iter().map(|c| c.name.as_str()).collect();
                let chips = (!picks.is_empty()).then(|| agent_picks_width(&names));
                let widths: Vec<i32> = widths.chain(chips).chain(model_w).collect();
                let name_w = measure_bold(name, Font::Body.size())
                    .unwrap_or_else(|| width_of(name, Font::Body.size()))
                    .ceil() as i32;
                let fits = row_width(&widths) <= inner - AGENT_TEXT_AT - name_w - AGENT_STATUS_MIN;
                let placed = rows_from_right(&widths, inner_x, inner_right);
                let below = match fits {
                    true => 0,
                    false => rows_height(&placed) + AGENT_ROWS_GAP,
                };
                let card = s.put(
                    AGENT_PAD * 2 + agent_head() + below + tail_h,
                    Piece::Agent(k),
                );
                let head_y = card.loc.y + AGENT_PAD + (agent_head() - row_button()) / 2;
                let rows_y = card.loc.y + AGENT_PAD + agent_head() + AGENT_ROWS_GAP;
                let spot = |(x, row): &(i32, i32)| match fits {
                    true => (*x, head_y),
                    false => (*x, rows_y + row * (row_button() + QUIT_BUTTON_GAP)),
                };
                for ((b, place), w) in held.iter().zip(&placed).zip(&widths) {
                    buttons[*b] = Some(Rectangle::new(
                        spot(place).into(),
                        (*w, row_button()).into(),
                    ));
                }
                if let (Some(w), Some(place)) = (chips, placed.get(held.len())) {
                    let (x, y) = spot(place);
                    let (track, chips) = agent_pick_rects(&names, x, y, w);
                    choices.picks.push((stage, track, chips));
                }
                if let (Some(w), Some(place)) = (model_w, placed.last()) {
                    let rect = Rectangle::new(spot(place).into(), (w, row_button()).into());
                    push(rect);
                }
                // Its name and status, as text to select and search, up to
                // what shares the head's row.
                let end_x = match fits {
                    true => placed.iter().map(|(x, _)| x - QUIT_BUTTON_GAP).min(),
                    false => None,
                };
                let status_ink = if *waits {
                    Ink::Warning
                } else {
                    Ink::Tone(CheckTone::Note)
                };
                s.head_text(
                    agent_card_head(card),
                    AGENT_TEXT_AT,
                    end_x,
                    (name, name_w),
                    (status, status_ink, *waits),
                );
            }
            PageSection::MilestoneMode { fresh, fixes } => {
                let piece = Piece::MilestoneMode {
                    fresh: *fresh,
                    fixes: *fixes,
                };
                let row = s.put(pick_track(), piece);
                *milestone_mode = Some(milestone_mode_rects(row, *fixes));
            }
            PageSection::ShipGroup(group) if group.card.is_some() => {
                s.ship_card(k, group, page, buttons, ship, finding_cards);
            }
            PageSection::Recap(card) => {
                s.recap(k, card, page, buttons);
            }
            PageSection::ShipGroup(group) => {
                if group.caption {
                    s.caption(&group.head);
                } else {
                    s.text(&group.head, Font::Body, Ink::Text, body_line());
                    s.y += 4;
                }
                if let Some(route) = &group.route {
                    let row = s.put(pick_track(), Piece::ShipRoute(k));
                    let (track, segments) = ship_route_rects(row);
                    ship.routes.push((route.row, track, segments));
                    ship.rows.push((route.row, row));
                    finding_cards.push(row);
                    s.y += 4;
                }
                if let Some(note) = &group.note {
                    s.text(note, Font::Small, Ink::Muted, small_line());
                }
                s.ship_steps(k, group, (page, buttons), ship, finding_cards);
            }
            PageSection::File {
                name,
                state,
                buttons: held,
            } => {
                let card = s.put(AGENT_PAD * 2 + agent_head(), Piece::File(k));
                // Its buttons from the card's right, in their order.
                let mut bx = card.loc.x + card.size.w - AGENT_PAD;
                let by = card.loc.y + AGENT_PAD + (agent_head() - row_button()) / 2;
                let mut first = None;
                for &b in held.iter().rev().filter(|b| **b < page.buttons.len()) {
                    let w = button_width(&page.buttons[b].label);
                    bx -= w;
                    buttons[b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
                    first = Some(bx - QUIT_BUTTON_GAP);
                    bx -= QUIT_BUTTON_GAP;
                }
                let name_w = measure_bold(name, Font::Body.size())
                    .unwrap_or_else(|| width_of(name, Font::Body.size()))
                    .ceil() as i32;
                s.head_text(
                    agent_card_head(card),
                    0,
                    first,
                    (name, name_w),
                    (&state.text, Ink::Tone(state.tone), false),
                );
            }
            PageSection::Finding(card) => {
                let frame = s.finding(k, card, page, buttons);
                finding_cards.push(frame);
            }
            PageSection::Round(card) => {
                let (x, w) = (s.x, s.w);
                if card.nested {
                    (s.x, s.w) = (x + ROUND_INDENT, (w - ROUND_INDENT).max(1));
                }
                s.round(k, card, page, buttons);
                (s.x, s.w) = (x, w);
            }
            PageSection::Lines { label, lines } => {
                if !label.is_empty() {
                    let caption = s.put(caption_px(), Piece::Caption(label.to_uppercase()));
                    if let Some(PageSection::Toolbar { groups }) = page.sections.get(k + 1) {
                        let room = caption.size.w
                            - width_of(&label.to_uppercase(), detail_font_size()).ceil() as i32
                            - PAGE_GAP;
                        if toolbar_width(groups, page) <= room {
                            let row = Rectangle::new(
                                (
                                    caption.loc.x,
                                    caption.loc.y + (caption_px() - row_button()) / 2,
                                )
                                    .into(),
                                (caption.size.w, row_button()).into(),
                            );
                            s.toolbar(groups, page, buttons, row);
                            s.y = s.y.max(row.loc.y + row_button()) + 2;
                            beside = Some(k + 1);
                        }
                    }
                }
                s.keyed_lines(lines);
            }
            PageSection::Review(summary) => s.review_summary(k, summary, page, buttons),
            PageSection::Heading(label) => {
                s.put(caption_px(), Piece::Caption(label.to_uppercase()));
            }
            PageSection::Milestones {
                label,
                state,
                done,
                total,
                items,
                running,
                buttons: held,
            } => {
                let said = format!("{label} \u{b7} {done} of {total}").to_uppercase();
                let caption = s.put(caption_px(), Piece::GroupCaption(k, said));
                // Its buttons from the caption's right, in their order.
                let mut bx = caption.loc.x + caption.size.w;
                let by = caption.loc.y + (caption_px() - row_button()) / 2;
                for &b in held.iter().rev().filter(|b| **b < page.buttons.len()) {
                    let w = button_width(&page.buttons[b].label);
                    bx -= w;
                    buttons[b] = Some(Rectangle::new((bx, by).into(), (w, row_button()).into()));
                    bx -= QUIT_BUTTON_GAP;
                }
                s.y += 2;
                s.put(
                    PROGRESS,
                    Piece::Bar {
                        done: *done,
                        total: *total,
                    },
                );
                s.y += 8;
                if let Some(state) = state {
                    s.text(&state.text, Font::Body, Ink::Tone(state.tone), body_line());
                }
                // What runs says where the work is; else what comes next,
                // or where it failed when its state says it did.
                let next = items
                    .iter()
                    .position(|(d, _)| !d)
                    .filter(|_| running.is_empty());
                let failed = state.as_ref().is_some_and(|l| l.tone == CheckTone::Failed);
                for (i, (done, text)) in items.iter().enumerate() {
                    let at = next == Some(i);
                    s.milestone_of(*done, at, running.contains(&i), at && failed, text);
                }
            }
        }
    }
    let inline = activity && !view.activity.is_empty();
    if inline {
        s.y += PAGE_GAP;
        s.caption("Activity");
        s.activity(&view.activity);
    }
    // Last: however long it is, what else the page says stays near its top.
    for section in &page.sections {
        if let PageSection::Doc {
            name,
            blocks,
            here: false,
        } = section
        {
            s.y += PAGE_GAP;
            // Away from its file's card, it says what it is.
            if inline {
                s.caption(name);
            }
            s.doc(blocks);
        }
    }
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

/// Where `switch` goes in the row at `(x, y)`, `width` wide: the choice at its
/// left, its figures cut if they wouldn't fit, then the bar and what is left,
/// the buttons at the right.
fn review_switch_spots(
    switch: &ReviewSwitch,
    x: i32,
    y: i32,
    width: i32,
    bar: Option<Rect>,
) -> ReviewSwitchSpots {
    let measure = |label: &str| width_of(label, small_font_size()).ceil() as i32 + 2 * CHIP_PAD;
    let [code, fixes] = switch.labels();
    let widths = [measure(&code), measure(&fixes)];
    let h = review_switch_h();
    // The buttons first: the least of the switch and its words is all they
    // leave. The rightmost, the one to press next, stays longest.
    // On the page's bar (`bar`, what its title leaves of it), all of it is
    // theirs.
    let least = match bar {
        Some(_) => 0,
        None => measure("Code review") + measure("Fixes") + 2 * PICK_TRACK_PAD + COLUMN_GAP,
    };
    let row = bar.unwrap_or_else(|| Rectangle::new((x, y).into(), (width, h).into()));
    let room = row.size.w;
    let mut sizes: Vec<i32> = (switch.buttons.iter())
        .map(|b| button_width(&b.label))
        .collect();
    let mut dropped = 0;
    let left_min = if bar.is_some() { 0 } else { REVIEW_LEFT_MIN };
    while sizes.len() > 1 && row_width(&sizes) > room - least - left_min {
        sizes.remove(0);
        dropped += 1;
    }
    let fits = !sizes.is_empty() && row_width(&sizes) <= room - least;
    let end = x + width;
    let mut buttons = vec![None; switch.buttons.len()];
    let by = row.loc.y + (row.size.h - row_button()) / 2;
    if fits {
        let placed = rows_from_right(&sizes, row.loc.x, row.loc.x + row.size.w);
        for (i, (bx, _)) in placed.into_iter().enumerate() {
            let rect = Rectangle::new((bx, by).into(), (sizes[i], row_button()).into());
            buttons[dropped + i] = Some(rect);
        }
    }
    // The fixes' agent before them, its model's button nearest: logos alone
    // where names don't fit, none where those don't either.
    let (mut picks, mut model, mut effort) = (None, None, None);
    if let (Some(first), false) = (buttons.iter().flatten().next(), switch.picks.is_empty()) {
        let from = row.loc.x + if bar.is_some() { 0 } else { least + left_min };
        let mut to = first.loc.x - COLUMN_GAP;
        let said = switch.effort.as_deref();
        let model_w = (switch.model.as_deref()).map(|m| agent_picks_pair_width(m, said));
        if let Some(w) = model_w.filter(|w| to - w - COLUMN_GAP >= from) {
            let rect = Rectangle::new((to - w, by).into(), (w, row_button()).into());
            let (m, e) = split_pair(rect, said);
            (model, effort) = (Some(m), e);
            to = rect.loc.x - COLUMN_GAP;
        }
        let names: Vec<&str> = switch.picks.iter().map(|c| c.name.as_str()).collect();
        let want = agent_picks_width(&names).min(to - from);
        if want >= PICK_CHIP * names.len() as i32 + 2 * PICK_TRACK_PAD {
            let ty = row.loc.y + (row.size.h - pick_track()) / 2;
            picks = Some(agent_pick_rects(&names, to - want, ty, want));
        } else {
            (model, effort) = (None, None);
        }
    }
    let end = match buttons.iter().flatten().next().filter(|_| bar.is_none()) {
        Some(first) => {
            let left = picks.as_ref().map(|(track, _)| track.loc.x);
            left.unwrap_or(first.loc.x) - COLUMN_GAP
        }
        None => end,
    };
    let width = end - x;
    let room = width - 2 * PICK_TRACK_PAD;
    let full = widths[0] + widths[1] <= room;
    let widths = match full {
        true => widths,
        false => [measure("Code review"), measure("Fixes")],
    };
    let inner = h - 2 * PICK_TRACK_PAD;
    let first = Rectangle::new(
        (x + PICK_TRACK_PAD, y + PICK_TRACK_PAD).into(),
        (widths[0], inner).into(),
    );
    let second = Rectangle::new(
        (first.loc.x + widths[0], y + PICK_TRACK_PAD).into(),
        (widths[1], inner).into(),
    );
    let track_w = widths[0] + widths[1] + 2 * PICK_TRACK_PAD;
    let track = Rectangle::new((x, y).into(), (track_w, h).into());
    let from = x + track_w + COLUMN_GAP;
    let has_bar =
        switch.files.is_some() && end - from >= REVIEW_BAR_W + 2 * COLUMN_GAP + REVIEW_LEFT_MIN;
    let bar = has_bar.then(|| {
        Rectangle::new(
            (from, y + (h - REVIEW_BAR_H) / 2).into(),
            (REVIEW_BAR_W, REVIEW_BAR_H).into(),
        )
    });
    let left_x = bar.map_or(from, |bar| bar.loc.x + bar.size.w + COLUMN_GAP);
    let left = Rectangle::new((left_x, y).into(), ((end - left_x).max(0), h).into());
    ReviewSwitchSpots {
        track,
        segments: [first, second],
        bar,
        left,
        full,
        buttons,
        picks,
        model,
        effort,
    }
}

/// Where the feature tab's parts go in `frame`, its tab's area: a header,
/// the stages' rail, then the repositories', page's and activity's
/// columns, and the hints at the foot.
pub fn feature_tab_layout(view: &FeatureTabView, frame: Rect) -> FeatureTabLayout {
    // A pointer move hit-tests the tab several times over the same view,
    // and the frame lays it out again: the last few layouts are kept.
    let found = TAB_LAYOUTS.with_borrow_mut(|memo| {
        (super::sized(memo).iter())
            .find(|(v, f, _)| *f == frame && v == view)
            .map(|(.., l)| l.clone())
    });
    if let Some(l) = found {
        return l;
    }
    let l = lay_out_tab(view, frame);
    TAB_LAYOUTS.with_borrow_mut(|memo| {
        let memo = super::sized(memo);
        memo.insert(0, (view.clone(), frame, l.clone()));
        memo.truncate(TAB_LAYOUTS_MAX);
    });
    l
}

/// How many layouts `TAB_LAYOUTS` keeps: the frame's, and the slices' laid
/// out at their own origins.
const TAB_LAYOUTS_MAX: usize = 4;

/// Tab layouts laid out, each with its view and rect.
type TabLayouts = Vec<(FeatureTabView, Rect, FeatureTabLayout)>;

thread_local! {
    static TAB_LAYOUTS: RefCell<(u32, TabLayouts)> = const { RefCell::new((0, Vec::new())) };
}

/// `feature_tab_layout`, laying out.
/// What the toasts stack up above on the feature tab in `frame`: its footer,
/// or the selected card when it sits where they would cover it (at the
/// bottom right) and there is room above it for a few of them.
pub fn feature_toast_floor(view: &FeatureTabView, frame: Rect) -> Rect {
    use super::{TOAST_GAP, TOAST_MARGIN, TOAST_WIDTH, toast_tall};
    let l = feature_tab_layout(view, frame);
    let cards = (view.page.sections.iter()).filter_map(|s| match s {
        PageSection::Finding(card) => Some(card.selected),
        _ => None,
    });
    let selected = cards.zip(&l.finding_cards).find(|(on, _)| *on);
    let Some((_, card)) = selected else {
        return l.hints;
    };
    let mut card = *card;
    card.loc.y -= view.scroll[TabColumn::Page as usize].round() as i32;
    let stack = 2 * (toast_tall() + TOAST_GAP) + TOAST_MARGIN;
    let toasts_left = frame.loc.x + frame.size.w - TOAST_MARGIN - TOAST_WIDTH;
    let under = card.loc.x + card.size.w > toasts_left
        && card.loc.y + card.size.h > l.hints.loc.y - stack
        && card.loc.y < l.hints.loc.y;
    let room = card.loc.y - frame.loc.y >= stack;
    match under && room {
        true => card,
        false => l.hints,
    }
}

/// Whether the header has a `⋯` menu: the feature's own rows, or the page's
/// rare buttons.
pub fn has_menu(view: &FeatureTabView) -> bool {
    !view.remove.is_empty() || !view.page.menu.is_empty()
}

fn lay_out_tab(view: &FeatureTabView, frame: Rect) -> FeatureTabLayout {
    let width = frame.size.w;
    // On a wide output the tab's contents keep to `TAB_MAX`, centred: a
    // card's buttons and a line's actions stay near its text.
    let inner = (width - 2 * TAB_PAD).clamp(1, TAB_MAX);
    let x = frame.loc.x + ((width - inner) / 2).max(TAB_PAD);
    let right = x + inner;
    let top = frame.loc.y + TAB_PAD;
    let header_h = tab_title() + tab_sub();

    // The header's buttons from the right: the `⋯` menu, then the switch
    // left of it. The page's primary is on the page's bar.
    let compact = width < COMPACT_BUTTONS_BELOW;
    let by = top + (header_h - tab_button()) / 2;
    let mut bx = right;
    let mut buttons = Vec::new();
    if has_menu(view) {
        bx -= tab_button();
        buttons.push(Rectangle::new(
            (bx, by).into(),
            (tab_button(), tab_button()).into(),
        ));
        bx -= QUIT_BUTTON_GAP;
    }
    let switch = view.which.filter(|(_, n)| *n > 1).map(|(i, n)| {
        let count_w = width_of(&format!("{} of {n}", i + 1), font_size()).ceil() as i32 + 12;
        let next = Rectangle::new(
            (bx - 8 - SWITCH_W, by).into(),
            (SWITCH_W, tab_button()).into(),
        );
        let count = Rectangle::new(
            (next.loc.x - count_w, by).into(),
            (count_w, tab_button()).into(),
        );
        let prev = Rectangle::new(
            (count.loc.x - SWITCH_W, by).into(),
            (SWITCH_W, tab_button()).into(),
        );
        bx = prev.loc.x - 8;
        (count, prev, next)
    });
    let text_w = (bx - PLACE_GAP - x).max(1);
    let title = Rectangle::new((x, top).into(), (text_w, tab_title()).into());
    let sub = Rectangle::new((x, top + tab_title()).into(), (text_w, tab_sub()).into());

    // The rail under the header: a slot per stage, its node at the slot's
    // top middle. It stays put whatever runs: the card of work running goes
    // under it.
    let rail_top = top + header_h + RAIL_GAP + RAIL_BACK;
    let n = view.rail.len().max(1) as i32;
    let slot = |i: i32| (x + inner * i / n, x + inner * (i + 1) / n);
    // A label on two lines puts its node's short line under them: the
    // rail is a line taller for it.
    let wraps = (0..view.rail.len() as i32)
        .zip(&view.rail)
        .any(|(i, node)| {
            let (left, next) = slot(i);
            rail_label(&node.label, next - left - 4).len() > 1
        });
    // The line saying what ran a done stage has its room from the start, so
    // the page doesn't drop once the first stage is done.
    let rail_h = NODE
        + NODE_GAP
        + node_label()
        + node_line()
        + if wraps { rail_label_step() } else { 0 }
        + node_line();
    let nodes = (0..view.rail.len() as i32)
        .map(|i| {
            let (left, next) = slot(i);
            Rectangle::new((left, rail_top).into(), (next - left, rail_h).into())
        })
        .collect();
    // Under the rail's rule, the work running, the repositories, Code
    // review's switch or Manual test's strip, then the columns; or across
    // the rest, the review.
    let rule_end = rail_top + rail_h + RAIL_GAP + 1;
    let (running_card, running, running_more) = running_spots(view, x, rule_end + RUN_BELOW, inner);
    let rule_end = rule_end + running_card.map_or(0, |c| c.size.h + 2 * RUN_BELOW);
    let strip = Rectangle::new(
        (x, rule_end + COLUMN_GAP).into(),
        (inner, chip_row()).into(),
    );
    let row_top = strip.loc.y + chip_row();
    let rows_end = match view.review_switch.is_some() || view.test_strip.is_some() {
        true => row_top + 2 * REVIEW_SWITCH_GAP + review_switch_h(),
        false => row_top,
    };
    // The review's bar keeps close to its switch: it has the switch's
    // buttons.
    let mut body_top = rows_end + if view.review_page { 0 } else { COLUMN_GAP };

    let hints_h = measured_footer_height(&hint_strs(&view.hints), width);
    let hints = Rectangle::new(
        (frame.loc.x, frame.loc.y + frame.size.h - hints_h).into(),
        (width, hints_h).into(),
    );
    let hint_spots = footer_hint_spots(&hint_strs(&view.hints), hints);

    let mut repos = Vec::new();
    let mut repo_buttons = Vec::new();
    let mut repo_removes = Vec::new();
    let mut more_repos = Vec::new();
    let chip_y = strip.loc.y + (chip_row() - row_button()) / 2;
    let label_w = width_of(REPOS_LABEL, small_font_size()).ceil() as i32;
    let repos_label = Rectangle::new((x, strip.loc.y).into(), (label_w, chip_row()).into());
    let toggle_w = repos_toggle_label(view).map_or(row_button(), |label| {
        CHIP_PAD + width_of(&label, small_font_size()).ceil() as i32 + TOGGLE_ICON
    });
    let repos_toggle = Rectangle::new(
        (right - toggle_w, chip_y).into(),
        (toggle_w, row_button()).into(),
    );
    if !view.expanded && view.repos_error.is_none() {
        // The chips that fit, from the selected one if it would be past
        // them.
        let start = x + label_w + REPOS_LABEL_GAP;
        let end = repos_toggle.loc.x - QUIT_BUTTON_GAP;
        let chip_w = |r: &FeatureRepoRow| {
            let stat = match stat_width(r.stat) {
                0 => 0,
                w => w + STAT_GAP,
            };
            width_of(&r.name, small_font_size()).ceil() as i32 + stat + DOT_ROOM + 2 * CHIP_PAD
        };
        let n = view.repos.len();
        let more_w = |label: &str| width_of(label, small_font_size()).ceil() as i32 + 2 * CHIP_PAD;
        // How many chips fit from `from` after a chip `lead` wide, with
        // room kept for the "+N" chip when some are left over.
        let fits = |from: usize, lead: i32| {
            let mut cx = start + lead;
            let mut k = 0;
            for (j, r) in view.repos[from..].iter().enumerate() {
                let left = n - from - j - 1;
                let tail = match left {
                    0 => 0,
                    left => CHIP_GAP + more_w(&more_label(left, true)),
                };
                if cx + chip_w(r) + tail > end {
                    break;
                }
                cx += chip_w(r) + CHIP_GAP;
                k += 1;
            }
            k
        };
        let first = if view.repo < n && view.repo >= fits(0, 0) {
            view.repo
        } else {
            0
        };
        let lead = match first {
            0 => 0,
            first => more_w(&more_label(first, false)) + CHIP_GAP,
        };
        let shown = first..first + fits(first, lead);
        if first > 0 {
            let w = more_w(&more_label(first, false));
            let chip = Rectangle::new((start, chip_y).into(), (w, row_button()).into());
            more_repos.push((chip, first - 1, more_label(first, false)));
        }
        let mut cx = start + lead;
        for (i, repo) in view.repos.iter().enumerate() {
            if !shown.contains(&i) {
                repos.push(Rect::default());
                continue;
            }
            let w = chip_w(repo);
            let chip = Rectangle::new((cx, chip_y).into(), (w, row_button()).into());
            cx += w + CHIP_GAP;
            repos.push(chip);
        }
        if shown.end < n {
            let label = more_label(n - shown.end, true);
            let w = more_w(&label);
            let chip = Rectangle::new((cx, chip_y).into(), (w, row_button()).into());
            more_repos.push((chip, shown.end, label));
        }
        repo_buttons = vec![Vec::new(); repos.len()];
        repo_removes = vec![None; repos.len()];
    }

    let bottom = hints.loc.y - 4;
    // Unfolded, the rows' card goes across the tab, as tall as they need
    // up to its share of the body, pushing the other columns down.
    let repos_card = view.expanded.then(|| {
        let mut dry = Stack {
            x: 0,
            w: (inner - 2 * CARD_PAD).max(1),
            y: 0,
            pieces: Vec::new(),
            joins: Vec::new(),
        };
        repo_stack(
            view,
            &mut dry,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        let body = (bottom - body_top).max(0);
        let least = REPOS_CARD_ROWS * (repo_row() + REPO_GAP) + caption_px() + 2 * CARD_PAD;
        let cap = (body * REPOS_CARD_SHARE / 100).max(least).min(body);
        let h = (dry.y + 2 * CARD_PAD).min(cap);
        let card = Rectangle::new((x, body_top).into(), (inner, h).into());
        body_top += h + COLUMN_GAP;
        card
    });
    // The page's bar: its title, then its buttons from the right, the one
    // to press next last. Close over its page: it is the page's. On Code
    // review's page under the rail it has the switch's buttons.
    let title_w = bar_title_width(&view.page).min(inner);
    let page_bar = Rectangle::new((x, body_top).into(), (inner, page_bar_px()).into());
    body_top += page_bar_px() + REVIEW_SWITCH_GAP;
    let review_switch = view.review_switch.as_ref().map(|switch| {
        let buttons = view.review_page.then(|| {
            let from = (x + title_w + PAGE_GAP).min(right);
            Rectangle::new(
                (from, page_bar.loc.y).into(),
                (right - from, page_bar_px()).into(),
            )
        });
        review_switch_spots(switch, x, row_top + REVIEW_SWITCH_GAP, inner, buttons)
    });
    let test_strip = (view.test_strip.as_ref())
        .filter(|_| review_switch.is_none())
        .map(|_| test_strip_spots(x, row_top + REVIEW_SWITCH_GAP, inner));
    let review = view.review_page.then(|| {
        Rectangle::new(
            (frame.loc.x, body_top).into(),
            (width, (frame.loc.y + frame.size.h - body_top).max(0)).into(),
        )
    });
    // Page search's button at the bar's right end, where it always is.
    let searchable = view.searchable && !view.review_page;
    let search_w = if searchable {
        row_button() + QUIT_BUTTON_GAP
    } else {
        0
    };
    let (bar_row, free_on_bar) = bar_row(view, inner - search_w);
    let widths: Vec<i32> = (bar_row.iter())
        .map(|i| button_width(&view.page.buttons[*i].label))
        .collect();
    let bar_y = page_bar.loc.y + (page_bar_px() - row_button()) / 2;
    let search_button = searchable.then(|| {
        Rectangle::new(
            (right - row_button(), bar_y).into(),
            (row_button(), row_button()).into(),
        )
    });
    let bar_buttons = (bar_row.iter().zip(&widths))
        .zip(rows_from_right(&widths, x, right - search_w))
        .map(|((i, w), (bx, _))| {
            (
                *i,
                Rectangle::new((bx, bar_y).into(), (*w, row_button()).into()),
            )
        })
        .collect::<Vec<(usize, Rect)>>();
    // The title ends before the first button: cut short, never under it.
    let first = (bar_buttons.first().map(|(_, r)| r.loc.x))
        .or_else(|| {
            let spots = review_switch.as_ref().filter(|_| view.review_page)?;
            spots.buttons.iter().flatten().next().map(|r| r.loc.x)
        })
        .or(search_button.map(|r| r.loc.x));
    let title_room = first.map_or(inner, |bx| bx - PAGE_GAP - x).max(1);
    let bar_title = Rectangle::new(
        page_bar.loc,
        (title_w.min(title_room), page_bar_px()).into(),
    );
    let page_x = x;
    let beside = !view.review_page && width >= ACTIVITY_BELOW;
    let page_w = match beside {
        true => inner - ACTIVITY_W - COLUMN_GAP,
        false => inner,
    };
    // Page search's bar, open, over the page's column: the columns go under it.
    let search = (view.search.as_ref()).filter(|_| searchable).map(|_| {
        let h = row_button();
        let spots = super::search::search_spots(page_x, page_x + page_w.max(1), body_top, h);
        body_top += h + REVIEW_SWITCH_GAP;
        spots
    });
    let col_h = (bottom - body_top).max(0);
    let card = |cx: i32, w: i32| Rectangle::new((cx, body_top).into(), (w, col_h).into());
    let mut columns = [None; 3];
    columns[TabColumn::Repos as usize] = repos_card;
    if !view.review_page {
        if beside {
            columns[TabColumn::Activity as usize] = Some(card(right - ACTIVITY_W, ACTIVITY_W));
        }
        columns[TabColumn::Page as usize] = Some(card(page_x, page_w.max(1)));
    }

    let mut pieces: [Vec<(Rect, Piece)>; 3] = Default::default();
    let mut content = [0; 3];
    let mut page_buttons = vec![None; view.page.buttons.len()];
    let mut choices = AgentChoiceSpots::default();
    let mut milestone_mode = None;
    let mut ship = ShipSpots::default();
    let mut finding_cards = Vec::new();
    let (mut texts, mut matches) = (Vec::new(), Vec::new());
    for column in TabColumn::ALL {
        let Some(place) = columns[column as usize] else {
            continue;
        };
        let mut s = Stack {
            x: place.loc.x + CARD_PAD,
            w: (place.size.w - 2 * CARD_PAD).max(1),
            y: place.loc.y + CARD_PAD,
            pieces: Vec::new(),
            joins: Vec::new(),
        };
        match column {
            TabColumn::Repos => repo_stack(
                view,
                &mut s,
                &mut repos,
                &mut repo_buttons,
                &mut repo_removes,
            ),
            TabColumn::Page => page_stack(
                view,
                &mut s,
                &mut page_buttons,
                &mut choices,
                &mut milestone_mode,
                &mut ship,
                &mut finding_cards,
                columns[TabColumn::Activity as usize].is_none(),
                free_on_bar,
            ),
            TabColumn::Activity => {
                s.caption("Activity");
                s.activity(&view.activity);
                if view.activity.is_empty() {
                    s.text(NO_ACTIVITY, Font::Small, Ink::Muted, small_line());
                }
            }
        }
        content[column as usize] = s.y + CARD_PAD - place.loc.y;
        if column == TabColumn::Page {
            (s.pieces, texts, matches) = mark_page(view, s.pieces, &s.joins);
        }
        pieces[column as usize] = s.pieces;
    }

    FeatureTabLayout {
        review_switch,
        test_strip,
        review,
        frame,
        title,
        sub,
        switch,
        buttons,
        page_bar,
        bar_title,
        bar_buttons,
        compact,
        nodes,
        columns,
        content,
        strip,
        running_card,
        running,
        running_more,
        repos_label,
        repos_toggle,
        repos,
        repo_buttons,
        repo_removes,
        more_repos,
        page_buttons,
        agent_picks: choices.picks,
        agent_model: choices.model,
        agent_effort: choices.effort,
        milestone_mode,
        ship,
        finding_cards,
        hints,
        hint_spots,
        found_at: (view.marks.found_at)
            .and_then(|at| match_keys(&matches).iter().position(|k| *k == at)),
        pieces,
        texts,
        matches,
        search_button,
        search,
    }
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

/// The card of work running under the tab's header, its top at `top` and
/// from `x` `inner` wide, as `view` has it: the card, its rows and the
/// line counting those left out.
fn running_spots(
    view: &FeatureTabView,
    x: i32,
    top: i32,
    inner: i32,
) -> (Option<Rect>, Vec<RunningSpots>, Option<Rect>) {
    let lines = view.running.len() + usize::from(view.running_more > 0);
    if lines == 0 {
        return (None, Vec::new(), None);
    }
    let h = lines as i32 * run_row() + 2 * RUN_PAD;
    let card = Rectangle::new((x, top).into(), (inner, h).into());
    let line = |i: usize| {
        Rectangle::new(
            (x, top + RUN_PAD + i as i32 * run_row()).into(),
            (inner, run_row()).into(),
        )
    };
    let mid = |row: Rect, h: i32| row.loc.y + (run_row() - h) / 2;
    let rows = (view.running.iter().enumerate())
        .map(|(i, r)| {
            let row = line(i);
            let left = x + RUN_INSET;
            let spinner = Rectangle::new(
                (left, mid(row, RUN_SPIN)).into(),
                (RUN_SPIN, RUN_SPIN).into(),
            );
            // From the right: the buttons, how long, the bar and its count.
            let mut end = x + inner - RUN_INSET;
            let mut buttons = vec![Rect::default(); r.buttons.len()];
            for (b, label) in r.buttons.iter().enumerate().rev() {
                let w = button_width(label);
                end -= w;
                buttons[b] = Rectangle::new(
                    (end, mid(row, row_button())).into(),
                    (w, row_button()).into(),
                );
                end -= RUN_GAP;
            }
            let took_w = width_of("88:88", small_font_size()).ceil() as i32;
            end -= took_w;
            let took = Rectangle::new((end, row.loc.y).into(), (took_w, run_row()).into());
            end -= RUN_GAP;
            let bar = r.steps.map(|(i, n)| {
                let count_w = width_of(&format!("{i} of {n}"), small_font_size()).ceil() as i32;
                end -= count_w;
                let count = Rectangle::new((end, row.loc.y).into(), (count_w, run_row()).into());
                end -= RUN_BAR_GAP + RUN_BAR_W;
                let bar = Rectangle::new(
                    (end, mid(row, RUN_BAR_H)).into(),
                    (RUN_BAR_W, RUN_BAR_H).into(),
                );
                end -= RUN_GAP;
                (bar, count)
            });
            let word_x = left + RUN_SPIN + RUN_SPIN_GAP;
            // Bold, as it is drawn.
            let word_w = measure_bold(r.word, small_font_size())
                .unwrap_or_else(|| width_of(r.word, small_font_size()) * 9.0 / 8.0)
                .ceil() as i32
                + 1;
            let word = Rectangle::new((word_x, row.loc.y).into(), (word_w, run_row()).into());
            let what_x = word_x + word_w + RUN_GAP;
            let what = Rectangle::new(
                (what_x, row.loc.y).into(),
                ((end - what_x).max(0), run_row()).into(),
            );
            RunningSpots {
                row,
                spinner,
                word,
                what,
                bar,
                took,
                buttons,
            }
        })
        .collect();
    let more = (view.running_more > 0).then(|| {
        let row = line(view.running.len());
        let x = x + RUN_INSET + RUN_SPIN + RUN_SPIN_GAP;
        Rectangle::new(
            (x, row.loc.y).into(),
            (inner - 2 * RUN_INSET, run_row()).into(),
        )
    });
    (Some(card), rows, more)
}

/// The page's `pieces` marked as `view` has it: each place page search
/// found numbered down the page, under it a ground, the one gone to's
/// tinted more, and the ground of the text selected. Gives them, with the page's lines
/// of text and those places. `joins` are the pieces going on the line
/// before them (see `Stack::joins`).
fn mark_page(
    view: &FeatureTabView,
    pieces: Vec<(Rect, Piece)>,
    joins: &[usize],
) -> (Vec<(Rect, Piece)>, Vec<PageText>, Vec<PageMatch>) {
    let said: Vec<&str> = (pieces.iter())
        .filter_map(|(_, piece)| piece_text(piece).map(|(text, ..)| text))
        .collect();
    // A selection of lines no longer saying what they did is gone.
    let pick = (view.marks.pick.as_ref())
        .filter(|pick| {
            let says = |spot: TextSpot, text: &str| said.get(spot.line) == Some(&text);
            says(pick.anchor, &pick.said[0]) && says(pick.cursor, &pick.said[1])
        })
        .map(TextPick::ends)
        .filter(|(from, to)| from != to);
    let mut out = Vec::with_capacity(pieces.len() + 4);
    let (mut texts, mut matches) = (Vec::new(), Vec::new());
    // The card the text is in: its section, the finding's count among
    // the findings (none for a fix round's) and its frame.
    let mut card: Option<(usize, Option<usize>, Rect)> = None;
    let mut nth: std::collections::HashMap<Option<usize>, usize> = Default::default();
    for (i, (rect, piece)) in pieces.into_iter().enumerate() {
        if let Piece::FindingCard(k) = piece {
            let n = (view.page.sections[..k].iter())
                .filter(|s| matches!(s, PageSection::Finding(_)))
                .count();
            card = Some((k, Some(n), rect));
        }
        if let Piece::RoundCard(k) = piece {
            card = Some((k, None, rect));
        }
        let Some((text, font, bold, runs, code)) = piece_text(&piece) else {
            out.push((rect, piece));
            continue;
        };
        let line = texts.len();
        let in_card = card.filter(|(.., r)| r.contains(rect.loc));
        let (folds, in_card) = (in_card.map(|c| c.0), in_card.and_then(|c| c.1));
        // Under the selection's ground: it shows over them.
        if !view.marks.needle.is_empty() {
            let (needle, whole) = (&view.marks.needle, view.marks.whole);
            for range in crate::text::find::find(text, needle, whole) {
                let n = nth.entry(folds).or_default();
                let key = MatchKey {
                    card: folds,
                    nth: *n,
                };
                *n += 1;
                let current = view.marks.found_at == Some(key);
                matches.push(PageMatch {
                    line,
                    card: folds,
                    range: range.clone(),
                });
                let (text, runs) = (text.to_owned(), runs.to_vec());
                out.push((
                    rect,
                    Piece::Found {
                        text,
                        font,
                        bold,
                        runs,
                        range,
                        code,
                        current,
                    },
                ));
            }
        }
        if let Some((from, to)) = pick.filter(|(from, to)| (from.line..=to.line).contains(&line)) {
            let start = if line == from.line { from.ch } else { 0 };
            let end = if line == to.line {
                to.ch
            } else {
                text.chars().count()
            };
            if start < end {
                let (text, runs, range) = (text.to_owned(), runs.to_vec(), start..end);
                out.push((
                    rect,
                    Piece::Picked {
                        text,
                        font,
                        bold,
                        runs,
                        range,
                        code,
                    },
                ));
            }
        }
        texts.push(PageText {
            piece: out.len(),
            card: in_card,
            joins: joins.contains(&i),
        });
        out.push((rect, piece));
    }
    (out, texts, matches)
}

/// A line's runs, as `markdown::Styled` has them.
pub(super) type Runs = [(std::ops::Range<usize>, Inline)];

/// A piece's line of text, its font, whether bold, its runs and whether
/// a code block's line: what can be selected on the page.
fn piece_text(piece: &Piece) -> Option<LineText<'_>> {
    match piece {
        Piece::Text {
            text, font, bold, ..
        } => Some((text, *font, *bold, &[], false)),
        Piece::Caption(text) | Piece::GroupCaption(_, text) => {
            Some((text, Font::Detail, false, &[], false))
        }
        Piece::OutputLine(text) => Some((text, Font::Small, false, &[], true)),
        Piece::Doc(piece) => doc_text(piece),
        _ => None,
    }
}

/// A line of text: what it says, its font, whether bold, its runs and
/// whether a code block's line.
pub(super) type LineText<'a> = (&'a str, Font, bool, &'a Runs, bool);

/// The ground of chars `range` of a line of text selected, painted under
/// it in its piece's `rect`.
pub(super) fn picked_ground(
    c: &mut Canvas,
    rect: Rect,
    line: LineText,
    range: std::ops::Range<usize>,
    scale: f64,
    p: &Palette,
) {
    let color = mix(p.background, p.accent, PICKED_TINT);
    text_ground(c, rect, line, range, color, scale);
}

/// A ground in `color` under chars `range` of a line of text, in its
/// piece's `rect`.
pub(super) fn text_ground(
    c: &mut Canvas,
    rect: Rect,
    (text, font, bold, runs, code): LineText,
    range: std::ops::Range<usize>,
    color: Rgb,
    scale: f64,
) {
    let s = scale as f32;
    let (x, end) = phys(rect, scale);
    let x = x + inset(code) as f32 * s;
    let (y, h) = band(rect, scale);
    let px = font.size() * s;
    // Measured physical, as painted; the runs' room is logical.
    let width = |at: usize| {
        let measure = |t: &str, face| glyphs::width(t, mono(code, face), px) / s;
        doc_layout::x_at(text, runs, bold, at, measure) * s
    };
    let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(b, _)| b);
    let x0 = x + width(byte(range.start));
    let x1 = (x + width(byte(range.end))).min(end);
    if x1 > x0 {
        c.rounded(x0, y as f32, x1 - x0, h as f32, 2.0 * s, color);
    }
}

/// A file's line of text or code block's line, as `piece_text` gives it.
pub(super) fn doc_text(piece: &DocPiece) -> Option<LineText<'_>> {
    match piece {
        DocPiece::Text {
            text,
            runs,
            font,
            bold,
            ..
        } => Some((text, *font, *bold, runs, false)),
        DocPiece::CodeLine(text, _) => Some((text, Font::Small, false, &[], true)),
        _ => None,
    }
}

/// How far in from its piece's left a line's text starts: a code block's
/// past the block's room (`Painter::code_line`).
pub(super) fn inset(code: bool) -> i32 {
    if code { DOC_CODE_PAD } else { 0 }
}

/// `face`, or mono for a code block's line.
fn mono(code: bool, face: glyphs::Face) -> glyphs::Face {
    if code { glyphs::Face::Mono } else { face }
}

/// How wide `text` with `runs` is in `font`, bold or not (mono for a code
/// block's line), in logical pixels.
pub(super) fn text_width_of(text: &str, font: Font, bold: bool, runs: &Runs, code: bool) -> f32 {
    doc_layout::line_width(text, runs, bold, |t, face| {
        doc_layout::width_in(t, mono(code, face), font.size())
    })
}

/// The char of `text` (with `runs`, mono for a code block's line) nearest
/// `x`, its first at 0: the one whose middle `x` is before, else past the
/// last.
pub(super) fn char_at_x(
    text: &str,
    font: Font,
    bold: bool,
    runs: &Runs,
    code: bool,
    x: f32,
) -> usize {
    let mut pen = 0.0;
    let mut i = 0;
    for (range, on) in spans(text, runs) {
        let face = mono(code, doc_layout::face(on, bold));
        let pad = doc_layout::run_pad(on);
        pen += pad;
        for ch in text[range].chars() {
            let advance = doc_layout::width_in(ch.encode_utf8(&mut [0; 4]), face, font.size());
            if x < pen + advance / 2.0 {
                return i;
            }
            pen += advance;
            i += 1;
        }
        pen += pad;
    }
    i
}

/// What the strip's chip standing for `n` hidden repositories says: "+N"
/// for those after the chips, "N+" for those before.
fn more_label(n: usize, after: bool) -> String {
    match after {
        true => format!("+{n}"),
        false => format!("{n}+"),
    }
}

/// A rail node's label as it goes in a slot `w` wide: on one line, or on
/// two when it is wider than that in bold (as it is selected, so picking
/// it doesn't move it). A word too long for its line is cut when it is
/// drawn. The layout and the painter both go by it.
pub(super) fn rail_label(text: &str, w: i32) -> Vec<String> {
    let fits = |t: &str| {
        let width =
            measure_bold(t, small_font_size()).unwrap_or_else(|| width_of(t, small_font_size()));
        width <= w as f32
    };
    if fits(text) {
        return vec![text.to_owned()];
    }
    // Where to break it: the most even split that fits, else after the
    // first word.
    let words: Vec<&str> = text.split_whitespace().collect();
    let split = |k: usize| (words[..k].join(" "), words[k..].join(" "));
    let best = (1..words.len())
        .map(split)
        .filter(|(a, b)| fits(a) && fits(b))
        .min_by_key(|(a, b)| a.chars().count().abs_diff(b.chars().count()));
    match best.or_else(|| (words.len() > 1).then(|| split(1))) {
        Some((a, b)) => vec![a, b],
        None => vec![text.to_owned()],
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

/// Where the blinking dots of the feature tab showing `view` go, laid
/// out as `l`: the dot of an agent card whose agent is at work, and of a
/// repository being touched. Each as laid out, unscrolled, with the
/// column it is in (and scrolls with); `None` for one in the head (the
/// strip's chips).
pub fn feature_tab_blinkers(
    view: &FeatureTabView,
    l: &FeatureTabLayout,
) -> Vec<(Rect, Option<TabColumn>)> {
    let mut dots = Vec::new();
    for (rect, piece) in &l.pieces[TabColumn::Page as usize] {
        if let Piece::Agent(k) = piece
            && let Some(PageSection::Agent { dot, .. }) = view.page.sections.get(*k)
            && dot.blinks()
        {
            dots.push((agent_card_dot(*rect), Some(TabColumn::Page)));
        }
        if let Piece::CheckDot(dot) = piece
            && dot.blinks()
        {
            dots.push((*rect, Some(TabColumn::Page)));
        }
        if let Piece::Milestone { running: true, .. } = piece {
            let mark = milestone_mark(*rect);
            let inset = (mark.size.w - DOT) / 2;
            let spot = Rectangle::new(
                (mark.loc.x + inset, mark.loc.y + inset).into(),
                (DOT, DOT).into(),
            );
            dots.push((spot, Some(TabColumn::Page)));
        }
    }
    if view.repos_error.is_none() {
        let busy = |i: usize| view.repos.get(i).is_some_and(|r| r.busy);
        match view.expanded {
            false => dots.extend(
                (l.repos.iter().enumerate())
                    .filter(|(i, chip)| busy(*i) && chip.size.w > 0)
                    .map(|(_, chip)| (repo_blinker(repo_chip_dot(*chip)), None)),
            ),
            true => dots.extend(
                (l.repos.iter().enumerate())
                    .filter(|(i, _)| busy(*i))
                    .map(|(_, row)| (repo_blinker(repo_row_dot(*row)), Some(TabColumn::Repos))),
            ),
        }
    }
    dots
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

/// The line back: up from node `from`, along over the rail, and
/// down into node `to`, on its left, with an arrowhead.
fn rail_back(c: &mut Canvas, from: Rect, to: Rect, scale: f64, color: Rgb) {
    let s = scale as f32;
    let centre = |node: Rect| (node.loc.x + NODE / 2) as f32 * s;
    let (fx, tx) = (centre(from), centre(to));
    let end = (from.loc.y - RAIL_BACK_CLEAR) as f32 * s;
    let top = (from.loc.y - RAIL_BACK_RISE) as f32 * s;
    let r = RAIL_BACK_CORNER as f32 * s;
    let arrow = RAIL_BACK_ARROW as f32 * s;
    // As wide as the rail's connectors.
    let half = s;
    let quarter = |x: f32, y: f32, cx: f32, right: bool| {
        let cy = top + r;
        match y <= cy && (x >= cx) == right {
            true => ((x - cx).hypot(y - cy) - r).abs(),
            false => f32::INFINITY,
        }
    };
    let pad = (2.0 * s).ceil() as i32;
    let (x, y) = ((tx - arrow).floor() as i32 - pad, top.floor() as i32 - pad);
    let w = fx.ceil() as i32 + pad - x;
    let h = end.ceil() as i32 + pad - y;
    c.paint_in(x, y, w, h, color, |x, y| {
        let line = (segment(x, y, fx, end, fx, top + r))
            .min(quarter(x, y, fx - r, true))
            .min(segment(x, y, fx - r, top, tx + r, top))
            .min(quarter(x, y, tx + r, false))
            .min(segment(x, y, tx, top + r, tx, end))
            .min(segment(x, y, tx, end, tx - arrow, end - arrow))
            .min(segment(x, y, tx, end, tx + arrow, end - arrow));
        coverage(line - half)
    });
}

/// How far the glow round the current stage's node reaches past it.
const PULSE_HALO: i32 = 7;
/// How opaque the glow is at the top of its pulse.
const PULSE_PEAK: f32 = 0.7;

/// Where the glow pulsing round the current stage's node goes on the tab
/// showing `view`, laid out as `l`, if a stage is current.
pub fn feature_tab_pulse(view: &FeatureTabView, l: &FeatureTabLayout) -> Option<Rect> {
    let at = |mark| view.rail.iter().position(|n| n.mark == mark);
    let i = at(NodeMark::Fixing).or_else(|| at(NodeMark::Current))?;
    let spot = node_circle(*l.nodes.get(i)?);
    Some(Rectangle::new(
        (spot.loc.x - PULSE_HALO, spot.loc.y - PULSE_HALO).into(),
        (NODE + 2 * PULSE_HALO, NODE + 2 * PULSE_HALO).into(),
    ))
}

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

impl FeatureTabLayout {
    /// What of the tab, laid out unscrolled, `slice` holds when scrolled
    /// `down` (its column's scroll): a column's contents in full when
    /// they're not too tall at `scale`, else only what shows. A column's
    /// shows `down` higher than this, so at its place. `None` for a column
    /// the tab hasn't, or one with nothing in it.
    pub(super) fn slice_rect(&self, slice: TabSlice, down: f64, scale: f64) -> Option<Rect> {
        match slice {
            TabSlice::Head => {
                // To the repositories' card or the page's bar: it fills, and
                // they and any column's card are below.
                let repos = self.columns[TabColumn::Repos as usize];
                let bottom = repos.map_or(self.page_bar.loc.y, |card| card.loc.y);
                Some(Rectangle::new(
                    self.frame.loc,
                    (self.frame.size.w, bottom - self.frame.loc.y).into(),
                ))
            }
            // With page search's bar under it, open.
            TabSlice::Bar => Some(self.search.as_ref().map_or(self.page_bar, |(parts, _)| {
                let bottom = (parts.iter()).fold(0, |b, (_, r)| b.max(r.loc.y + r.size.h));
                let h = bottom - self.page_bar.loc.y;
                Rectangle::new(self.page_bar.loc, (self.page_bar.size.w, h).into())
            })),
            TabSlice::Hints => Some(self.hints),
            TabSlice::Column(column) => {
                let place = self.columns[column as usize]?;
                let x = place.loc.x + CARD_PAD;
                let w = (place.size.w - 2 * CARD_PAD).max(1);
                let h = self.content[column as usize];
                if h <= 0 || place.size.h <= 0 {
                    return None;
                }
                if f64::from(h) * scale <= TALL_COLUMN {
                    return Some(Rectangle::new((x, place.loc.y).into(), (w, h).into()));
                }
                let dy = down.round() as i32;
                Some(Rectangle::new(
                    (x, place.loc.y + dy).into(),
                    (w, place.size.h).into(),
                ))
            }
        }
    }
}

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
                    | H::MilestoneMode(_)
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

fn piece_section(piece: &Piece) -> Option<usize> {
    match piece {
        Piece::GroupCaption(k, _)
        | Piece::ShipRoute(k)
        | Piece::ShipStep(k, _)
        | Piece::Agent(k)
        | Piece::File(k)
        | Piece::FindingCard(k)
        | Piece::ShipCard(k)
        | Piece::RecapCard(k)
        | Piece::Fold(k)
        | Piece::Shot(k, _)
        | Piece::ShotDelete(k, _)
        | Piece::CardField(k) => Some(*k),
        _ => None,
    }
}

/// The page buttons piece `piece` paints (see `Painter::tab_piece`).
fn piece_buttons(view: &FeatureTabView, piece: &Piece) -> Vec<usize> {
    let section = piece_section(piece).and_then(|k| view.page.sections.get(k));
    match (piece, section) {
        (Piece::Button(i), _) => vec![*i],
        (Piece::GroupCaption(..), Some(PageSection::Milestones { buttons, .. }))
        | (Piece::Agent(_), Some(PageSection::Agent { buttons, .. }))
        | (Piece::File(_), Some(PageSection::File { buttons, .. }))
        | (Piece::GroupCaption(..), Some(PageSection::Review(ReviewSummary { buttons, .. }))) => {
            buttons.clone()
        }
        (Piece::FindingCard(_), Some(PageSection::Finding(card))) => card.buttons.clone(),
        (Piece::ShipCard(_), Some(PageSection::ShipGroup(group))) => group.buttons(),
        // A step of a group with no card paints its own: no card does.
        (Piece::ShipStep(_, j), Some(PageSection::ShipGroup(group))) if group.card.is_none() => {
            (group.steps.get(*j).and_then(|s| s.button).into_iter()).collect()
        }
        (Piece::RecapCard(_), Some(PageSection::Recap(card))) => card.buttons.clone(),
        _ => Vec::new(),
    }
}

/// The places of the layout besides its own and its buttons' that piece
/// `piece` paints at.
fn piece_spots(view: &FeatureTabView, l: &FeatureTabLayout, piece: &Piece) -> Vec<Rect> {
    let section = piece_section(piece).and_then(|k| view.page.sections.get(k));
    match (piece, section) {
        (Piece::MilestoneMode { .. }, _) => (l.milestone_mode.iter())
            .flat_map(|(track, segments)| [*track, segments[0], segments[1]])
            .collect(),
        (Piece::ShipRoute(_), Some(PageSection::ShipGroup(group))) => {
            let row = group.route.as_ref().map(|r| r.row);
            let pad = PICK_TRACK_PAD;
            (l.ship.routes.iter())
                .filter(|r| Some(r.0) == row)
                .flat_map(|(_, track, segments)| {
                    let around = Rectangle::new(
                        (track.loc.x - pad, track.loc.y - pad).into(),
                        (track.size.w + 2 * pad, track.size.h + 2 * pad).into(),
                    );
                    [around, *track, segments[0], segments[1], segments[2]]
                })
                .collect()
        }
        (Piece::Agent(_), Some(PageSection::Agent { stage, .. })) => (l.agent_picks.iter())
            .filter(|(s, ..)| s == stage)
            .flat_map(|(_, track, chips)| std::iter::once(*track).chain(chips.iter().copied()))
            .chain(
                (l.agent_model.iter())
                    .filter(|(s, _)| s == stage)
                    .map(|(_, r)| *r),
            )
            .collect(),
        (Piece::Repo(i), _) => (l.repo_buttons.get(*i).into_iter().flatten().copied())
            .chain(l.repo_removes.get(*i).copied().flatten())
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether piece `piece`, painting `buttons`, looks otherwise with the
/// pointer over `hit`.
fn piece_hovered(
    view: &FeatureTabView,
    piece: &Piece,
    buttons: &[usize],
    hit: FeatureTabHit,
) -> bool {
    use FeatureTabHit as H;
    // Which finding card a section is, as hits count them.
    let finding = |k: usize| {
        (view.page.sections.iter().take(k))
            .filter(|s| matches!(s, PageSection::Finding(_)))
            .count()
    };
    match (piece, hit) {
        (_, H::PageButton(i)) => buttons.contains(&i),
        (Piece::MilestoneMode { .. }, H::MilestoneMode(_))
        | (Piece::ShipRoute(_), H::ShipRoute(..))
        | (Piece::ShipStep(..), H::ShipRow(_)) => true,
        (
            Piece::Agent(k),
            H::AgentPick(stage, _) | H::AgentModel(stage) | H::AgentEffort(stage),
        ) => matches!(
            view.page.sections.get(*k),
            Some(PageSection::Agent { stage: s, .. }) if *s == stage
        ),
        (
            Piece::FindingCard(k) | Piece::Fold(k),
            H::Finding(n) | H::Fold(n) | H::Shot(n, _) | H::ShotDelete(n, _),
        ) => finding(*k) == n,
        (Piece::Shot(k, m), H::Shot(n, j)) | (Piece::ShotDelete(k, m), H::ShotDelete(n, j)) => {
            finding(*k) == n && *m == j
        }
        (Piece::Repo(i), H::Repo(r) | H::RepoButton(r, _) | H::RepoRemove(r)) => r == *i,
        _ => false,
    }
}

/// The page column's pieces in bands (see `PageBand`), the column's
/// contents starting at `top`; `None` when they don't split on whole
/// physical pixels at `scale`, or one is too tall for a buffer, when the
/// column is drawn whole.
fn page_bands(
    view: &FeatureTabView,
    l: &FeatureTabLayout,
    (x, top, w): (i32, i32, i32),
    scale: f64,
) -> Option<Vec<PageBand>> {
    let pieces = &l.pieces[TabColumn::Page as usize];
    // Each piece's extent down the column: its own and what it paints at.
    let mut spans: Vec<(i32, i32, usize)> = (pieces.iter().enumerate())
        .map(|(k, (rect, piece))| {
            let buttons = piece_buttons(view, piece);
            let around = (buttons.iter())
                .filter_map(|i| l.page_buttons.get(*i).copied().flatten())
                .chain(piece_spots(view, l, piece));
            let (y0, y1) = around.fold((rect.loc.y, rect.loc.y + rect.size.h), |(a, b), r| {
                (a.min(r.loc.y), b.max(r.loc.y + r.size.h))
            });
            (y0, y1, k)
        })
        .filter(|(y0, y1, _)| y1 > y0)
        .collect();
    spans.sort_unstable();
    // Whether `y` falls on a whole physical pixel of the column's buffer.
    let whole = |y: i32| {
        let px = f64::from(y - top) * scale;
        (px - px.round()).abs() < 1e-6
    };
    const REACH: i32 = 16;
    let down = |y: i32| (0..REACH).map(|d| y - d).find(|y| whole(*y));
    let up = |y: i32| (0..REACH).map(|d| y + d).find(|y| whole(*y));
    // Pieces reaching over one another go in a band together.
    let mut groups: Vec<(i32, i32)> = Vec::new();
    for (y0, y1, _) in &spans {
        match groups.last_mut() {
            Some((_, b)) if *y0 < *b => *b = (*b).max(*y1),
            _ => groups.push((*y0, *y1)),
        }
    }
    // Its edges go out to whole pixels, over the next band's edge when that
    // isn't on one: a band paints every piece reaching into it, so where two
    // overlap both hold the same pixels.
    let mut bands: Vec<(i32, i32, Vec<usize>)> = Vec::new();
    for (y0, y1) in groups {
        let (y0, y1) = (down(y0)?, up(y1)?);
        let pieces = (spans.iter())
            .filter(|(a, b, _)| *a < y1 && *b > y0)
            .map(|(.., k)| *k)
            .collect();
        bands.push((y0, y1, pieces));
    }
    let tall = |h: i32| f64::from(h) * scale > TALL_COLUMN;
    if bands.iter().any(|(y0, y1, _)| tall(y1 - y0)) {
        return None;
    }
    Some(
        (bands.into_iter())
            .map(|(y0, y1, mut pieces)| {
                pieces.sort_unstable();
                PageBand {
                    rect: Rectangle::new((x, y0).into(), (w, y1 - y0).into()),
                    pieces,
                }
            })
            .collect(),
    )
}

/// What a band of the page column is drawn from: its pieces where they go
/// in it, and what of the view and the layout they paint from.
#[derive(PartialEq)]
struct BandKey {
    size: Size<i32, Logical>,
    theme: super::Theme,
    scale: f64,
    pieces: Vec<(Rect, Piece)>,
    sections: Vec<PageSection>,
    buttons: Vec<(Option<PageButton>, Option<Rect>)>,
    spots: Vec<Rect>,
    activity: Vec<Option<ActivityRow>>,
    repos: Vec<Option<FeatureRepoRow>>,
    /// The repositories' focus, selected row and picked button, with any.
    repo_state: Option<(TabArea, usize, Option<usize>)>,
    hover: Option<FeatureTabHit>,
}

fn band_key(
    view: &FeatureTabView,
    l: &FeatureTabLayout,
    band: &PageBand,
    theme: super::Theme,
    scale: f64,
) -> BandKey {
    let pieces = &l.pieces[TabColumn::Page as usize];
    let at = |r: Rect| Rectangle::new(r.loc - band.rect.loc, r.size);
    let mut key = BandKey {
        size: band.rect.size,
        theme,
        scale,
        pieces: Vec::new(),
        sections: Vec::new(),
        buttons: Vec::new(),
        spots: Vec::new(),
        activity: Vec::new(),
        repos: Vec::new(),
        repo_state: None,
        hover: None,
    };
    for &k in &band.pieces {
        let (rect, piece) = &pieces[k];
        key.pieces.push((at(*rect), piece.clone()));
        if let Some(section) = piece_section(piece).and_then(|k| view.page.sections.get(k)) {
            let mut section = section.clone();
            still_clock(&mut section);
            key.sections.push(section);
        }
        let buttons = piece_buttons(view, piece);
        key.buttons.extend(buttons.iter().map(|i| {
            let spot = l.page_buttons.get(*i).copied().flatten().map(at);
            (view.page.buttons.get(*i).cloned(), spot)
        }));
        let spots = piece_spots(view, l, piece);
        key.spots.extend(spots.into_iter().map(at));
        match piece {
            Piece::Activity { row, .. } => key.activity.push(view.activity.get(*row).cloned()),
            Piece::Repo(i) => {
                key.repos.push(view.repos.get(*i).cloned());
                key.repo_state = Some((view.focus, view.repo, view.picked));
            }
            _ => {}
        }
        let hovered = |hit: &FeatureTabHit| piece_hovered(view, piece, &buttons, *hit);
        if let Some(hit) = view.hover.filter(hovered) {
            key.hover = Some(hit);
        }
    }
    key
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

#[derive(Default)]
pub(super) struct FeatureTabLayers {
    overlay: super::Overlay<BackKey>,
    head: super::Cached<SliceKey>,
    bar: super::Cached<SliceKey>,
    columns: [super::Cached<SliceKey>; 3],
    /// The page column's bands (see `PageBand`).
    bands: super::layers::RowCache<BandKey>,
    hints: super::Cached<SliceKey>,
    /// The thumbs, by their size.
    thumbs: [super::Cached<ThumbKey>; 3],
    /// Page search's ticks on the page's scrollbar.
    ticks: super::Cached<TicksKey>,
    /// The glow round the current stage's node, composed over the head
    /// at the pulse's opacity, so the head isn't drawn again for it.
    pulse: super::Cached<(super::Theme, f64)>,
    /// The spinner of work running, by how far it turned, and the line
    /// sweeping its card's top, by its width: over the head, so it isn't
    /// drawn again as they move.
    spinner: [super::Cached<(super::Theme, f64)>; super::placeholder::SPINNER_STEPS as usize],
    sweep: super::Cached<(i32, super::Theme, f64)>,
    /// The clocks of what runs, over the head and the page's cards, so
    /// these aren't drawn again as they tick (see `Piece::Clock`).
    clocks: Vec<super::Cached<ClockKey>>,
    /// What the spinner and the sweep move from: the first frame's time.
    epoch: Option<std::time::Instant>,
    /// How many buffers were drawn, for tests.
    drawn: std::cell::Cell<usize>,
}

impl FeatureTabLayers {
    /// The parts showing the feature tab in `area` at `now`, front to
    /// back: the current stage's node glowing at `pulse` (see
    /// `anim::pulse`), and `blink`'s dot over what is at work.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn parts(
        &mut self,
        view: Option<FeatureTabView>,
        area: Rect,
        theme: super::Theme,
        scale: f64,
        now: std::time::Instant,
        painter: &Painter,
        pulse: f32,
        blink: super::layers::Blink,
    ) -> Vec<super::layers::Part> {
        use super::layers::Part;
        let p = theme.page_palette();
        let output = area.size;
        let layout = view
            .as_ref()
            .map(|v| feature_tab_layout(v, Rectangle::from_size(output)));
        let placed = layout
            .as_ref()
            .map(|l| ((output, l.columns, theme, scale), area.loc, output));
        let drawn = &self.drawn;
        let epoch = *self.epoch.get_or_insert(now);
        let bar = &mut self.bar;
        let (head, columns, bands, hints, thumbs, glow) = (
            &mut self.head,
            &mut self.columns,
            &mut self.bands,
            &mut self.hints,
            &mut self.thumbs,
            &mut self.pulse,
        );
        let (spinner, sweep, clocks) = (&mut self.spinner, &mut self.sweep, &mut self.clocks);
        let found_ticks = &mut self.ticks;
        let more = |_: &BackKey| {
            let (Some(view), Some(l)) = (&view, &layout) else {
                return Vec::new();
            };
            let at = |r: Rect| Point::from((area.loc.x + r.loc.x, area.loc.y + r.loc.y));
            let slice = |cache: &mut super::Cached<SliceKey>, slice: TabSlice, down: f64| {
                let region = l.slice_rect(slice, down, scale)?;
                let key = slice_view(view, slice);
                let buffer = cache.get((key, region, output, theme, scale), |_| {
                    drawn.set(drawn.get() + 1);
                    painter.feature_tab_slice(view, output, slice, region, scale, p)
                });
                Some(Part::new(buffer, at(region), region.size, 1.0))
            };
            // Inside a column's card's edge: what of it shows.
            let inside = |place: Rect| {
                Rectangle::new(
                    at(place) + Point::from((1, 1)),
                    (place.size.w - 2, place.size.h - 2).into(),
                )
            };
            // In front: the dots of what is at work, moving with their
            // column, and the current node's glow, over the slices so
            // these aren't drawn again as they blink and pulse.
            let mut parts = Vec::new();
            if let Some((dot, alpha)) = blink.filter(|(_, a)| *a > 0.0) {
                for (rect, column) in feature_tab_blinkers(view, l) {
                    let part = Part::new(dot, at(rect), rect.size, alpha);
                    let part = match column.and_then(|c| Some((c, l.columns[c as usize]?))) {
                        Some((c, place)) => {
                            let loc = (part.loc.x, part.loc.y - view.scroll[c as usize]).into();
                            part.at(loc).clipped(inside(place))
                        }
                        None => part,
                    };
                    parts.push(part);
                }
            }
            if let Some(card) = l.running_card {
                use super::placeholder::{SPINNER_PERIOD, SPINNER_STEPS};
                let turn = crate::ui::anim::phase(epoch, SPINNER_PERIOD, now);
                let step = (turn * SPINNER_STEPS as f32) as u32 % SPINNER_STEPS;
                let buffer = spinner[step as usize]
                    .get((theme, scale), |_| painter.running_spinner(step, scale, p));
                for spots in &l.running {
                    parts.push(Part::new(
                        buffer,
                        at(spots.spinner),
                        spots.spinner.size,
                        1.0,
                    ));
                }
                // Along the card's top inside its edge, between its corners;
                // still at the left unless the chrome moves fully.
                let r = COLUMN_RADIUS.round() as i32;
                let track = Rectangle::new(
                    at(card) + Point::from((r, 1)),
                    ((card.size.w - 2 * r).max(1), SWEEP_H).into(),
                );
                let buffer = sweep.get((sweep_width(track), theme, scale), |(w, ..)| {
                    painter.running_sweep(*w, scale, p)
                });
                parts.push(sweep_part(buffer, track, epoch, now));
            }
            // The clocks: each row's under the rail, then each running
            // check's on its card, scrolling with the page.
            let page = TabColumn::Page as usize;
            let rows = (view.running.iter().zip(&l.running)).map(|(row, spots)| {
                (
                    row.took.as_str(),
                    spots.took,
                    small_font_size(),
                    p.muted,
                    None,
                )
            });
            let cards = (l.pieces[page].iter())
                .filter_map(|(rect, piece)| match piece {
                    Piece::Clock(k) => Some((*k, *rect)),
                    _ => None,
                })
                .filter_map(
                    |(k, rect)| match (view.page.sections.get(k), l.columns[page]) {
                        (Some(PageSection::Finding(card)), Some(place)) => {
                            let (font, ink) = (Font::Small.size(), Ink::Muted.color(p));
                            Some((card.clock.as_str(), rect, font, ink, Some(place)))
                        }
                        _ => None,
                    },
                );
            let ticks: Vec<_> = rows.chain(cards).collect();
            clocks.resize_with(ticks.len(), Default::default);
            for ((text, rect, font, color, place), cache) in
                ticks.into_iter().zip(clocks.iter_mut())
            {
                let key = ClockKey::new(text, rect.size, font, color, scale);
                let buffer = cache.get(key, |key| painter.clock(key));
                let part = Part::new(buffer, at(rect), rect.size, 1.0);
                parts.push(match place {
                    Some(place) => {
                        let loc = (part.loc.x, part.loc.y - view.scroll[page]).into();
                        part.at(loc).clipped(inside(place))
                    }
                    None => part,
                });
            }
            let alpha = rail_pulse_alpha(pulse);
            if let Some(halo) = feature_tab_pulse(view, l).filter(|_| alpha > 0.0) {
                let buffer = glow.get((theme, scale), |_| painter.rail_pulse(scale, p));
                parts.push(Part::new(buffer, at(halo), halo.size, alpha));
            }
            for column in TabColumn::ALL {
                let i = column as usize;
                let Some(place) = l.columns[i] else {
                    continue;
                };
                let down = view.scroll[i];
                if let Some(thumb) = l.thumb(column, down) {
                    // Where page search found, over the track under the thumb.
                    let found = l.search_ticks().filter(|_| column == TabColumn::Page);
                    if let Some(found) = found {
                        let track = thumb.track;
                        let key = (found, track.size, theme, scale);
                        let buffer = found_ticks.get(key, |(t, size, ..)| {
                            painter.search_ticks_buffer(t, *size, p.panel, scale, p)
                        });
                        parts.push(Part::new(buffer, at(track), track.size, 1.0));
                    }
                    let size = Size::from((thumb.track.size.w, thumb.h.round() as i32));
                    let buffer = thumbs[i].get((size, theme, scale), |(size, ..)| {
                        painter.bar_thumb(*size, scale, p)
                    });
                    let loc = at(thumb.track).to_f64();
                    parts.push(
                        Part::new(buffer, at(thumb.track), size, 1.0).at((
                            loc.x,
                            f64::from(area.loc.y) + thumb.top,
                        )
                            .into()),
                    );
                }
                let inside = inside(place);
                let region = l.slice_rect(TabSlice::Column(column), 0.0, scale);
                let banded = (region.filter(|_| column == TabColumn::Page))
                    .and_then(|r| page_bands(view, l, (r.loc.x, r.loc.y, r.size.w), scale));
                if let Some(banded) = banded {
                    for band in &banded {
                        let rect = band.rect;
                        let (y0, y1) = (rect.loc.y, rect.loc.y + rect.size.h);
                        let shown = f64::from(y1) - down > f64::from(place.loc.y)
                            && f64::from(y0) - down < f64::from(place.loc.y + place.size.h);
                        if !shown {
                            continue;
                        }
                        let key = band_key(view, l, band, theme, scale);
                        let buffer = bands.get(key, rect.size, scale, |_| {
                            drawn.set(drawn.get() + 1);
                            painter.feature_tab_band(view, l, band, scale, p)
                        });
                        let part = Part::new(&buffer, at(rect), rect.size, 1.0);
                        let loc = (part.loc.x, part.loc.y - down).into();
                        parts.push(part.at(loc).clipped(inside));
                    }
                } else if let Some(part) = slice(&mut columns[i], TabSlice::Column(column), down) {
                    let loc = (part.loc.x, part.loc.y - down).into();
                    parts.push(part.at(loc).clipped(inside));
                }
            }
            bands.sweep();
            parts.extend(slice(hints, TabSlice::Hints, 0.0));
            parts.extend(slice(bar, TabSlice::Bar, 0.0));
            parts.extend(slice(head, TabSlice::Head, 0.0));
            parts
        };
        self.overlay.parts(
            placed,
            now,
            true,
            |(output, columns, ..)| {
                drawn.set(drawn.get() + 1);
                painter.feature_tab_back(*output, columns, scale, p)
            },
            more,
        )
    }
}

/// The feature tab filling `output` as its parts lay it out, settled
/// (faded in), in one buffer: for the goldens and the dumps.
#[cfg(test)]
pub(super) fn feature_tab_composed(
    painter: &Painter,
    view: &FeatureTabView,
    output: Size<i32, Logical>,
    theme: super::Theme,
    scale: f64,
) -> MemoryRenderBuffer {
    let mut layers = FeatureTabLayers::default();
    let now = std::time::Instant::now();
    let area = Rectangle::from_size(output);
    // The glow half-way, the dots bright.
    let dot = super::blink_dot(Dot::Working, scale, theme.page_palette());
    let blink = Some((&dot, 1.0));
    let part = |layers: &mut FeatureTabLayers, now| {
        layers.parts(
            Some(view.clone()),
            area,
            theme,
            scale,
            now,
            painter,
            0.5,
            blink,
        )
    };
    let _ = part(&mut layers, now);
    let parts = part(&mut layers, now + std::time::Duration::from_secs(2));
    compose(&parts, output, scale)
}

/// `parts` (front to back) laid one over another on a clear buffer the
/// size of `output`, as the renderer would.
#[cfg(test)]
pub(super) fn compose(
    parts: &[super::layers::Part],
    output: Size<i32, Logical>,
    scale: f64,
) -> MemoryRenderBuffer {
    let mut c = Canvas::new(physical(output, scale));
    let (cw, ch) = (c.w, c.h);
    for part in parts.iter().rev() {
        let loc = smithay::utils::Point::from(part.loc)
            .to_physical(scale)
            .to_i32_round::<i32>();
        let size = physical(part.size, scale);
        let [x0, y0, x1, y1] = match part.clip {
            Some(clip) => {
                let r = smithay::utils::Rectangle::from(clip)
                    .to_physical_precise_round::<f64, i32>(scale);
                [r.loc.x, r.loc.y, r.loc.x + r.size.w, r.loc.y + r.size.h]
            }
            None => [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
        };
        let mut buffer = part.buffer.clone();
        let pixels = c.pixels();
        let _ = buffer.render().draw(|mem| {
            for y in 0..size.h {
                let oy = loc.y + y;
                if oy < 0 || oy >= ch || oy < y0 || oy >= y1 {
                    continue;
                }
                for x in 0..size.w {
                    let ox = loc.x + x;
                    if ox < 0 || ox >= cw || ox < x0 || ox >= x1 {
                        continue;
                    }
                    let src = ((y * size.w + x) * 4) as usize;
                    let dst = ((oy * cw + ox) * 4) as usize;
                    let Some(px) = mem.get(src..src + 4) else {
                        continue;
                    };
                    let a = u32::from(px[3]);
                    for (d, s) in pixels.px[dst..dst + 4].iter_mut().zip(px) {
                        *d = (u32::from(*s) + u32::from(*d) * (255 - a) / 255) as u8;
                    }
                }
            }
            Ok::<_, ()>(Vec::new())
        });
    }
    c.into_buffer(false)
}

impl Painter {
    /// The new feature dialog for an output of `size`, inside a margin of
    /// `SHADOW` holding its drop shadow: the title field, the root, a
    /// checkbox row per repository shown (from `top`), Cancel and Create.
    #[cfg(test)]
    pub(super) fn new_feature_dialog(
        &self,
        view: &NewFeatureView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = new_feature_layout(size, view.slots, view.error.is_some(), &view.reviewers);
        self.new_feature_dialog_in(view, &layout, scale, p)
    }

    /// The same, laid out as `layout`.
    pub(super) fn new_feature_dialog_in(
        &self,
        view: &NewFeatureView,
        layout: &NewFeatureLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let s = scale as f32;
        let shift = |r: Rect| {
            Rectangle::new(
                r.loc + Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y)),
                r.size,
            )
        };
        let line = |c: &mut Canvas, text: &str, rect: Rect, size: f32, color: Rgb| {
            let rect = shift(rect);
            let (x, end) = phys(rect, scale);
            self.text(c, text, size, x, end, band(rect, scale), scale, color)
        };
        line(
            &mut c,
            &view.heading,
            layout.title,
            label_font_size(),
            p.text,
        );
        self.field(
            &mut c,
            &view.title,
            view.hint,
            shift(layout.field),
            view.field_focus,
            scale,
            p,
        );
        if let (Some(rect), Some(error)) = (layout.error, &view.error) {
            line(&mut c, error, rect, font_size(), p.error);
        }
        let root_color = if view.root_failed { p.error } else { p.muted };
        line(&mut c, &view.root, layout.root, font_size(), root_color);
        let mut projects = layout.projects;
        projects.size.w = layout.link.loc.x - projects.loc.x - QUIT_BUTTON_GAP;
        // The picker over the form leaves the form's buttons off.
        let form = |style| match view.choosing {
            true => ButtonStyle::Off,
            false => style,
        };
        let hovered = view.hover == Some(NewFeatureHit::Link) && !view.choosing;
        self.button(
            &mut c,
            view.link,
            shift(layout.link),
            (hovered, false),
            form(ButtonStyle::Plain),
            scale,
            p,
        );
        line(&mut c, &view.projects, projects, font_size(), p.muted);

        let shown = view.repos.iter().enumerate().skip(view.top);
        let slots = layout.rows.iter().zip(&layout.bases);
        // One row's CI mark keeps a slot on every row: the names line up.
        let any_ci = view.repos.iter().any(|r| r.ci.is_some());
        for ((rect, base), (i, repo)) in slots.zip(shown) {
            let rect = shift(*rect);
            let hovered = view.hover == Some(NewFeatureHit::Repo(i)) && !repo.fixed;
            self.row_highlight(
                &mut c,
                rect,
                (view.focus == Some(i), if hovered { 1.0 } else { 0.0 }),
                scale,
                p,
            );
            let check = Rectangle::new(
                (rect.loc.x + ROW_INSET, rect.loc.y).into(),
                (rect.size.w - ROW_INSET, rect.size.h).into(),
            );
            let box_end = match view.choosing {
                // One of them: a radio.
                true => self.radio(&mut c, check, repo.touched, scale, p),
                false => {
                    let state = if repo.touched { Check::On } else { Check::Off };
                    self.checkbox(&mut c, check, state, false, scale, p)
                }
            };
            let mut end = phys(rect, scale).1 - (ROW_INSET as f32 * s).round();
            if let Some(label) = &repo.base {
                let base = shift(*base);
                let on = view.hover == Some(NewFeatureHit::Base(i));
                // A long branch name ellipsizes inside it.
                let centred = self.text_width(label, font_size(), scale)
                    <= ((BASE_BUTTON_W - 2 * BASE_BUTTON_INSET) as f64 * scale) as f32;
                let word = if centred { label.as_str() } else { "" };
                self.button(
                    &mut c,
                    word,
                    base,
                    (on, false),
                    ButtonStyle::Plain,
                    scale,
                    p,
                );
                if !centred {
                    let inside = Rectangle::new(
                        (base.loc.x + BASE_BUTTON_INSET, base.loc.y).into(),
                        (BASE_BUTTON_W - 2 * BASE_BUTTON_INSET, base.size.h).into(),
                    );
                    let (x, to) = phys(inside, scale);
                    let at = band(inside, scale);
                    self.text(&mut c, label, font_size(), x, to, at, scale, p.text);
                }
                end = phys(base, scale).0 - (PLACE_GAP as f32 * s).round();
            }
            let row_band = band(rect, scale);
            let mut start = box_end + (CHECKBOX_GAP as f32 * s).round();
            if let Some(state) = repo.ci {
                let x = (start as f64 / scale).round() as i32;
                let mark =
                    Rectangle::new((x, rect.loc.y).into(), (STATUS_WIDTH, rect.size.h).into());
                let color = super::sidebar::ci_color(state, p);
                icon_sdf(&mut c, mark, scale, color, |x, y| ci_mark(state, x, y, s));
            }
            if any_ci {
                start += ((STATUS_WIDTH + CHECKBOX_GAP) as f32 * s).round();
            }
            let after = self.text(
                &mut c,
                &repo.name,
                font_size(),
                start,
                end,
                row_band,
                scale,
                if repo.touched { p.text } else { p.muted },
            );
            self.text(
                &mut c,
                &repo.place,
                font_size(),
                after + (PLACE_GAP as f32 * s).round(),
                end,
                row_band,
                scale,
                p.placeholder,
            );
        }

        if let Some((row, track, chips)) = &layout.reviewer {
            let row = shift(*row);
            self.row_highlight(&mut c, row, (view.reviewer_focus, 0.0), scale, p);
            let label = Rectangle::new(
                (row.loc.x + ROW_INSET, row.loc.y).into(),
                (row.size.w - ROW_INSET, row.size.h).into(),
            );
            let (x, end) = phys(label, scale);
            let at = band(label, scale);
            self.text(
                &mut c,
                REVIEWER_LABEL,
                font_size(),
                x,
                end,
                at,
                scale,
                p.text,
            );
            let rects: Vec<Rect> = chips.iter().map(|r| shift(*r)).collect();
            let hover = match view.hover {
                Some(NewFeatureHit::Reviewer(i)) if !view.choosing => Some(i),
                _ => None,
            };
            let picks = &view.reviewers;
            self.agent_chips(&mut c, shift(*track), &rects, picks, hover, scale, p);
        }

        // Left of the buttons, how many repositories don't show, else the
        // keys besides the buttons; then Cancel and Create, the default.
        let first = shift(layout.buttons[0]);
        let left = shift(layout.field).loc.x;
        let end = first.loc.x - QUIT_BUTTON_GAP;
        match crate::projects::restart::more_rows(view.top, layout.rows.len(), view.repos.len()) {
            Some(more) => {
                let spot = Rectangle::new(
                    (left, first.loc.y).into(),
                    (end - left, first.size.h).into(),
                );
                let (x, end) = phys(spot, scale);
                self.text(
                    &mut c,
                    &more,
                    font_size(),
                    x,
                    end,
                    band(spot, scale),
                    scale,
                    p.muted,
                );
            }
            None => {
                let row = Rectangle::new((left, first.loc.y).into(), (0, first.size.h).into());
                self.dialog_keys(&mut c, &view.keys, Some(view.create), row, end, scale, p);
            }
        }
        // Labels as short as Create's take its width (`BUTTON_MIN_WIDTH`).
        let labels = [NEW_FEATURE_BUTTONS[0], view.create];
        for (i, (rect, label)) in layout.buttons.iter().zip(labels).enumerate() {
            let style = form(if i == CREATE {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Plain
            });
            let hovered = view.hover == Some(NewFeatureHit::Button(i)) && !view.choosing;
            self.button(
                &mut c,
                label,
                shift(*rect),
                (hovered, false),
                style,
                scale,
                p,
            );
        }
        c.into_buffer(false)
    }

    /// Agent chips `picks` at `rects` in their outline `track`, as an agent
    /// card and the review dialog show them: the lit one ringed, chip
    /// `hover` under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn agent_chips(
        &self,
        c: &mut Canvas,
        track: Rect,
        rects: &[Rect],
        picks: &[AgentChip],
        hover: Option<usize>,
        scale: f64,
        p: &Palette,
    ) {
        let on = picks.iter().position(|c| c.lit).unwrap_or(usize::MAX);
        let off: Vec<usize> = (picks.iter().enumerate())
            .filter(|(_, c)| c.off)
            .map(|(i, _)| i)
            .collect();
        self.segment_grounds(c, track, rects, (on, hover, &off), scale, p);
        for (i, (chip, rect)) in picks.iter().zip(rects).enumerate() {
            // One that can't be picked stands well back.
            let tint = match chip.off && !chip.lit {
                true => mix(p.element, p.placeholder, PICK_OFF),
                false => segment_tint(i, on, &off, p),
            };
            let logo = Rectangle::new(rect.loc, (rect.size.w.min(PICK_CHIP), rect.size.h).into());
            agent_icon(c, logo, PICK_ICON, chip.icon, tint, scale);
            // Its name, where the row has room for it.
            if rect.size.w > PICK_CHIP {
                let label = Rectangle::new(
                    (rect.loc.x + PICK_CHIP - PICK_NAME_IN, rect.loc.y).into(),
                    (rect.size.w - PICK_CHIP + PICK_NAME_IN, rect.size.h).into(),
                );
                let (x, end) = phys(label, scale);
                let at = band(label, scale);
                self.text(c, &chip.name, small_font_size(), x, end, at, scale, tint);
            }
        }
    }

    /// The feature tab's `slice` (see `TabSlice`), at `region` of a tab
    /// filling `output`: its own buffer, `region` big. A column's slice is
    /// its contents, unscrolled, from `region`'s top; the rest are what is
    /// in their place.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn feature_tab_slice(
        &self,
        view: &FeatureTabView,
        output: Size<i32, Logical>,
        slice: TabSlice,
        region: Rect,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        // Laid out with the region's top left at the origin: the canvas's.
        let frame = Rectangle::new((-region.loc.x, -region.loc.y).into(), output);
        let l = feature_tab_layout(view, frame);
        let mut c = Canvas::new(physical(region.size, scale));
        match slice {
            TabSlice::Head => {
                c.fill(0, 0, c.w, c.h, p.background);
                self.tab_head(&mut c, view, &l, scale, p);
            }
            TabSlice::Bar => {
                c.fill(0, 0, c.w, c.h, p.background);
                self.tab_bar(&mut c, view, &l, scale, p);
            }
            TabSlice::Column(column) => {
                c.fill(0, 0, c.w, c.h, p.panel);
                let tall = Rectangle::from_size(region.size);
                for (rect, piece) in &l.pieces[column as usize] {
                    if rect.loc.y > tall.size.h || rect.loc.y + rect.size.h < 0 {
                        continue;
                    }
                    self.tab_piece(&mut c, view, &l, *rect, piece, Point::default(), scale, p);
                }
            }
            TabSlice::Hints => {
                c.fill(0, 0, c.w, c.h, p.background);
                self.tab_hints(&mut c, view, &l, scale, p);
            }
        }
        c.into_buffer(true)
    }

    /// Band `band` of the page column (see `page_bands`) of the tab laid
    /// out as `l`, in output coordinates: its pieces on the column's ground.
    pub(super) fn feature_tab_band(
        &self,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        band: &PageBand,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let mut c = Canvas::new(physical(band.rect.size, scale));
        c.fill(0, 0, c.w, c.h, p.panel);
        let pieces = &l.pieces[TabColumn::Page as usize];
        for &k in &band.pieces {
            let (rect, piece) = &pieces[k];
            let rect = Rectangle::new(rect.loc - band.rect.loc, rect.size);
            self.tab_piece(&mut c, view, l, rect, piece, band.rect.loc, scale, p);
        }
        c.into_buffer(true)
    }

    /// What is behind the feature tab's slices filling `output`: its
    /// ground, and each column's card in `columns` (see
    /// `FeatureTabLayout::columns`).
    pub(super) fn feature_tab_back(
        &self,
        output: Size<i32, Logical>,
        columns: &[Option<Rect>; 3],
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let mut c = Canvas::new(physical(output, scale));
        let s = scale as f32;
        c.fill(0, 0, c.w, c.h, p.background);
        for place in columns.iter().flatten() {
            let (x, y, w, h) = rect_px(*place, scale);
            let b = s.round().max(1.0);
            c.rounded(x, y, w, h, COLUMN_RADIUS * s, p.border_variant);
            c.rounded(
                x + b,
                y + b,
                w - 2.0 * b,
                h - 2.0 * b,
                COLUMN_RADIUS * s - b,
                p.panel,
            );
        }
        c.into_buffer(true)
    }

    /// The spinner on a row of work running, `RUN_SPIN` square on nothing,
    /// turned `step` of `SPINNER_STEPS` of a full circle.
    pub(super) fn running_spinner(&self, step: u32, scale: f64, p: &Palette) -> MemoryRenderBuffer {
        let size = Size::from((RUN_SPIN, RUN_SPIN));
        let mut c = Canvas::new(physical(size, scale));
        let turn = step as f32 / super::placeholder::SPINNER_STEPS as f32;
        let s = scale as f32 * 0.8;
        icon_sdf(
            &mut c,
            Rectangle::from_size(size),
            scale,
            p.accent,
            |x, y| super::spinner(turn, x, y, s),
        );
        c.into_buffer(false)
    }

    /// A clock (see `FeatureTabLayers::clocks`): its text alone, on
    /// nothing.
    pub(super) fn clock(&self, key: &ClockKey) -> MemoryRenderBuffer {
        let rect = Rectangle::from_size(key.size);
        let mut c = Canvas::new(physical(key.size, key.scale));
        let (x, end) = phys(rect, key.scale);
        let font = f32::from_bits(key.font);
        let band = band(rect, key.scale);
        self.text(&mut c, &key.text, font, x, end, band, key.scale, key.color);
        c.into_buffer(false)
    }

    /// The line sweeping the top of the card of work running, `w` wide and
    /// `SWEEP_H` high, on nothing.
    pub(super) fn running_sweep(&self, w: i32, scale: f64, p: &Palette) -> MemoryRenderBuffer {
        let size = Size::from((w.max(1), SWEEP_H));
        let mut c = Canvas::new(physical(size, scale));
        let (cw, ch) = (c.w as f32, c.h as f32);
        c.rounded(0.0, 0.0, cw, ch, ch / 2.0, p.accent);
        c.into_buffer(false)
    }

    /// The card of work running under the tab's header, on `c`: its rows
    /// without their spinners and the line sweeping its top, which move
    /// over it (see `running_parts`).
    fn running_card(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let Some(card) = l.running_card else {
            return;
        };
        let s = scale as f32;
        let (x, y, w, h) = rect_px(card, scale);
        c.rounded(x, y, w, h, COLUMN_RADIUS * s, running_edge(p));
        let b = s.round().max(1.0);
        let r = (COLUMN_RADIUS * s - b).max(0.0);
        c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r, running_ground(p));
        let small = |c: &mut Canvas, text: &str, rect: Rect, color: Rgb| {
            let (tx, tend) = phys(rect, scale);
            self.text(
                c,
                text,
                small_font_size(),
                tx,
                tend,
                band(rect, scale),
                scale,
                color,
            );
        };
        for (i, (row, spots)) in view.running.iter().zip(&l.running).enumerate() {
            if view.hover == Some(FeatureTabHit::Running(i)) {
                self.row_highlight(c, spots.row, (false, 1.0), scale, p);
            }
            let (wx, wend) = phys(spots.word, scale);
            let word_band = band(spots.word, scale);
            self.bold_text(
                c,
                row.word,
                small_font_size(),
                wx,
                wend,
                word_band,
                scale,
                p.text,
            );
            small(c, &row.what, spots.what, p.muted);
            if let (Some((bar, count)), Some((done, total))) = (spots.bar, row.steps) {
                let (bx, by, bw, bh) = rect_px(bar, scale);
                c.rounded(bx, by, bw, bh, bh / 2.0, p.border);
                if total > 0 && done > 0 {
                    let f = done.min(total) as f32 / total as f32;
                    c.rounded(bx, by, (bw * f).max(bh), bh, bh / 2.0, p.accent);
                }
                small(c, &format!("{done} of {total}"), count, p.muted);
            }
            // `row.took` goes over the card (see `FeatureTabLayers::parts`).
            for (k, (rect, label)) in spots.buttons.iter().zip(&row.buttons).enumerate() {
                let hovered = view.hover == Some(FeatureTabHit::RunningButton(i, k));
                self.button(
                    c,
                    label,
                    *rect,
                    (hovered, false),
                    ButtonStyle::Plain,
                    scale,
                    p,
                );
            }
        }
        if let Some(more) = l.running_more {
            let text = format!("{} more running", view.running_more);
            small(c, &text, more, p.muted);
        }
    }

    /// The page's bar on `c`: its title, then its buttons, or the review's
    /// on Code review's page under the rail.
    fn tab_bar(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let (x, end) = phys(l.bar_title, scale);
        let size = Font::Heading.size();
        let line = band(l.bar_title, scale);
        self.bold_text(c, &view.page.title, size, x, end, line, scale, p.text);
        for (i, rect) in &l.bar_buttons {
            let Some(button) = view.page.buttons.get(*i) else {
                continue;
            };
            let lit = view.hover == Some(FeatureTabHit::PageButton(*i));
            self.button(
                c,
                &button.label,
                *rect,
                (lit, false),
                button.style,
                scale,
                p,
            );
        }
        if view.review_page {
            self.review_buttons(c, view, l, scale, p);
        }
        let hover = match view.hover {
            Some(FeatureTabHit::Search(part)) => Some(part),
            _ => None,
        };
        if let Some(button) = l.search_button {
            let open = [(super::SearchPart::Open, button)];
            self.search_bar(c, None, &open, None, hover, scale, p);
        }
        if let (Some(bar), Some((parts, count))) = (&view.search, &l.search) {
            self.search_bar(c, Some(bar), parts, Some(*count), hover, scale, p);
        }
    }

    /// The buttons of Code review's line, where `l` put them.
    fn review_buttons(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let (Some(switch), Some(spots)) = (&view.review_switch, &l.review_switch) else {
            return;
        };
        for (i, (b, rect)) in switch.buttons.iter().zip(&spots.buttons).enumerate() {
            let Some(rect) = rect else {
                continue;
            };
            let lit = view.hover == Some(FeatureTabHit::ReviewButton(i));
            self.button(c, &b.label, *rect, (lit, false), b.style, scale, p);
        }
        if let Some((track, chips)) = &spots.picks {
            let hover = match view.hover {
                Some(FeatureTabHit::AgentPick(Stage::Build, i)) => Some(i),
                _ => None,
            };
            self.agent_chips(c, *track, chips, &switch.picks, hover, scale, p);
        }
        if let (Some(rect), Some(label)) = (spots.model, &switch.model) {
            let lit = view.hover == Some(FeatureTabHit::AgentModel(Stage::Build));
            self.button(c, label, rect, (lit, false), ButtonStyle::Plain, scale, p);
        }
        if let (Some(rect), Some(label)) = (spots.effort, &switch.effort) {
            let lit = view.hover == Some(FeatureTabHit::AgentEffort(Stage::Build));
            self.button(c, label, rect, (lit, false), ButtonStyle::Plain, scale, p);
        }
    }

    /// The tab's header, rail, the rule under it and, on a narrow tab, the
    /// strip of repository chips, on `c`.
    fn tab_head(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let px = |v: i32| (v as f64 * scale).round() as i32;
        // The header: the title and sub line, the switch, the buttons.
        let (tx, tend) = phys(l.title, scale);
        self.bold_text(
            c,
            &view.title,
            title_font_size(),
            tx,
            tend,
            band(l.title, scale),
            scale,
            p.text,
        );
        let (sx, send) = phys(l.sub, scale);
        self.text(
            c,
            &view.sub,
            detail_font_size(),
            sx,
            send,
            band(l.sub, scale),
            scale,
            p.muted,
        );
        if let (Some((count, prev, next)), Some((i, n))) = (l.switch, view.which) {
            self.centered(
                c,
                &format!("{} of {n}", i + 1),
                font_size(),
                count,
                scale,
                p.muted,
            );
            for (rect, left, hit) in [
                (prev, true, FeatureTabHit::Prev),
                (next, false, FeatureTabHit::Next),
            ] {
                let hovered = view.hover == Some(hit);
                self.button(c, "", rect, (hovered, false), ButtonStyle::Plain, scale, p);
                let color = if hovered { p.text } else { p.muted };
                icon_sdf(c, rect, scale, color, |x, y| chevron_side(left, x, y, s));
            }
        }
        for (i, rect) in l.buttons.iter().enumerate() {
            let hovered = view.hover == Some(FeatureTabHit::Button(i));
            self.button(c, "", *rect, (hovered, false), ButtonStyle::Plain, scale, p);
            icon_sdf(c, *rect, scale, p.text, |x, y| ellipsis(x, y, s));
        }

        self.running_card(c, view, l, scale, p);

        // The rail: the lines joining the nodes, then each node with its
        // label and line under it.
        let circle = node_circle;
        // The viewed stage's band first, down to the rule like a tab over
        // its page: the connectors run over it.
        let viewed = view.rail.iter().position(|n| n.selected);
        let viewed_slot = viewed.and_then(|i| l.nodes.get(i)).copied();
        if let Some(slot) = viewed_slot {
            // A little over the node too, so its focus ring stays inside.
            let band = Rectangle::new(
                (slot.loc.x, slot.loc.y - NODE_GAP).into(),
                (slot.size.w, NODE_GAP + slot.size.h + RAIL_GAP).into(),
            );
            self.row_highlight(c, band, (true, 1.0), scale, p);
            // Square where it stands on the rule.
            let (x, y, w, h) = rect_px(band, scale);
            let half = (h / 2.0).round();
            c.fill(
                x as i32,
                (y + half) as i32,
                w as i32,
                (h - half) as i32,
                p.selected,
            );
        }
        // The hovered node's band; the viewed one stays as it is.
        if let Some(FeatureTabHit::Node(i)) = view.hover
            && Some(i) != viewed
            && let Some(slot) = l.nodes.get(i)
        {
            self.row_highlight(c, *slot, (false, 1.0), scale, p);
        }
        for (i, pair) in l.nodes.windows(2).enumerate() {
            let (a, b) = (circle(pair[0]), circle(pair[1]));
            let from = a.loc.x + NODE + CONNECTOR_GAP;
            let to = b.loc.x - CONNECTOR_GAP;
            // A stage with work sent back to it was passed all the same.
            let past = |i: usize| view.rail.get(i).map(|n| n.mark);
            let done = matches!(past(i), Some(NodeMark::Done | NodeMark::Stale))
                || !matches!(past(i + 1), Some(NodeMark::Later) | None);
            // Turned back, the flow stands good up to Build, and ran once from
            // there on.
            let ran = |i: usize| matches!(past(i), Some(NodeMark::Ran | NodeMark::Paused));
            let into_build = view.back.is_some_and(|back| i + 1 == back.to);
            let once =
                view.back.is_some_and(|back| i >= back.to) || ran(i) || (ran(i + 1) && !into_build);
            let color = match (done, once) {
                (false, _) => p.border,
                (true, false) => p.success,
                (true, true) => p.muted,
            };
            if to > from {
                c.fill(
                    px(from),
                    px(a.loc.y + NODE / 2 - 1),
                    px(to) - px(from),
                    px(2).max(1),
                    color,
                );
            }
        }
        if let Some(back) = view.back
            && let (Some(from), Some(to)) = (l.nodes.get(back.from), l.nodes.get(back.to))
        {
            let color = rail_back_color(view, back, p);
            rail_back(c, circle(*from), circle(*to), scale, color);
        }
        for (i, (slot, node)) in l.nodes.iter().zip(&view.rail).enumerate() {
            let hovered = view.hover == Some(FeatureTabHit::Node(i));
            let spot = circle(*slot);
            // What the node stands on: its band when viewed or hovered.
            let ground = super::row_fill(p, node.selected, if hovered { 1.0 } else { 0.0 })
                .unwrap_or(p.background);
            // The band says which stage is viewed; the ring only that the
            // keys are on the rail.
            if node.selected && view.focus == TabArea::Stages && !view.review_keys {
                focus_ring(c, spot, NODE as f32 / 2.0, ground, scale, p.accent);
            }
            self.rail_node(c, spot, i + 1, node.mark, ground, scale, p);
            let label = Rectangle::new(
                (slot.loc.x + 2, spot.loc.y + NODE + NODE_GAP).into(),
                (slot.size.w - 4, node_label()).into(),
            );
            let label_color = match node.mark {
                NodeMark::Later | NodeMark::Ran if !node.selected => p.muted,
                _ => p.text,
            };
            // A label too wide for its slot takes two lines, its node's
            // short line under both.
            let lines = rail_label(&node.label, label.size.w);
            for (j, text) in lines.iter().enumerate() {
                let rect = Rectangle::new(
                    (label.loc.x, label.loc.y + j as i32 * rail_label_step()).into(),
                    label.size,
                );
                let bold = node.selected;
                self.centred_cut(c, text, small_font_size(), rect, bold, scale, label_color);
            }
            if !node.line.is_empty() {
                let below = (lines.len() as i32 - 1) * rail_label_step();
                let line = Rectangle::new(
                    (label.loc.x, label.loc.y + node_label() + below).into(),
                    (label.size.w, node_line()).into(),
                );
                let color = match node.mark {
                    NodeMark::Current
                    | NodeMark::Fixing
                    | NodeMark::Paused
                    | NodeMark::Waiting
                    | NodeMark::Stale
                    | NodeMark::Failed => node.mark.dot_color(p),
                    _ => p.muted,
                };
                self.centred_cut(c, &node.line, detail_font_size(), line, false, scale, color);
            }
            if let Some((icon, what)) = &node.agent {
                let below = (lines.len() as i32 - 1) * rail_label_step() + node_line();
                let row = Rectangle::new(
                    (label.loc.x, label.loc.y + node_label() + below).into(),
                    (label.size.w, node_line()).into(),
                );
                self.rail_agent(c, *icon, what, row, scale, p);
            }
        }
        // The rule under the rail.
        if let Some(last) = l.nodes.first() {
            let y = last.loc.y + last.size.h + RAIL_GAP;
            c.fill(0, px(y), c.w, px(1).max(1), p.border_variant);
            // The viewed stage's bar on the rule.
            if let Some(slot) = viewed_slot {
                let (from, to) = (px(slot.loc.x), px(slot.loc.x + slot.size.w));
                c.fill(
                    from,
                    px(y + 1) - px(2).max(1),
                    to - from,
                    px(2).max(1),
                    p.accent,
                );
            }
        }

        self.review_switch(c, view, l, scale, p);
        self.test_strip(c, view, l, scale, p);
        self.repo_strip(c, view, l, scale, p);
    }

    /// The tab's hints, on `c`.
    fn tab_hints(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let hover = match view.hover {
            Some(FeatureTabHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(c, &hint_strs(&view.hints), &l.hint_spots, hover, scale, p);
    }

    /// `text` centred in `rect`, or from its left and cut short with "…"
    /// when it is wider; in bold when `bold`.
    #[allow(clippy::too_many_arguments)]
    fn centred_cut(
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
        let w = if bold {
            self.bold_width(text, size, scale)
        } else {
            self.text_width(text, size, scale)
        };
        let from = (x + ((end - x) - w) / 2.0).max(x).round();
        if bold {
            self.bold_text(c, text, size, from, end, band(rect, scale), scale, color);
        } else {
            self.text(c, text, size, from, end, band(rect, scale), scale, color);
        }
    }

    /// What ran a done stage on the rail: `icon` then `what`, centred
    /// together in `row`, `what` cut at its end when too wide.
    fn rail_agent(
        &self,
        c: &mut Canvas,
        icon: AgentIcon,
        what: &str,
        row: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let (x, end) = phys(row, scale);
        let logo = ((AGENT_ICON + RAIL_AGENT_GAP) as f64 * scale) as f32;
        let width = logo + self.text_width(what, detail_font_size(), scale);
        let from = (x + ((end - x) - width) / 2.0).max(x);
        let spot = Rectangle::new(
            ((f64::from(from) / scale).round() as i32, row.loc.y).into(),
            (AGENT_ICON, row.size.h).into(),
        );
        agent_icon(c, spot, AGENT_ICON, icon, p.muted, scale);
        let text = (from + logo).round();
        self.text(
            c,
            what,
            detail_font_size(),
            text,
            end,
            band(row, scale),
            scale,
            p.muted,
        );
    }

    /// A rail node in `spot` for stage `number`, marked `mark`, on `ground`.
    #[allow(clippy::too_many_arguments)]
    fn rail_node(
        &self,
        c: &mut Canvas,
        spot: Rect,
        number: usize,
        mark: NodeMark,
        ground: Rgb,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let (x, y, w, h) = rect_px(spot, scale);
        let r = w / 2.0;
        let ring = (1.5 * s).round().max(1.0);
        let disc = |c: &mut Canvas, by: f32, color: Rgb| {
            c.rounded(x + by, y + by, w - 2.0 * by, h - 2.0 * by, r - by, color)
        };
        let number = number.to_string();
        match mark {
            NodeMark::Done | NodeMark::Stale | NodeMark::Ran => {
                let color = match mark {
                    NodeMark::Done | NodeMark::Stale => mark.dot_color(p),
                    _ => p.muted,
                };
                disc(c, 0.0, color);
                disc(c, ring, mix(ground, color, 0.18));
                icon_sdf(c, spot, scale, color, |x, y| check(x, y, s * 1.1));
            }
            NodeMark::Current | NodeMark::Waiting | NodeMark::Fixing | NodeMark::Failed => {
                let color = mark.dot_color(p);
                disc(c, 0.0, color);
                self.bold_centred(c, &number, spot, scale, p.on_accent);
            }
            NodeMark::Later => {
                disc(c, 0.0, p.border);
                disc(c, ring, ground);
                self.bold_centred(c, &number, spot, scale, p.muted);
            }
            NodeMark::Paused => {
                disc(c, 0.0, p.accent);
                disc(c, ring, ground);
                self.bold_centred(c, &number, spot, scale, p.text);
            }
        }
    }

    /// The glow pulsing round the current stage's node: the accent,
    /// fading out from the node's edge over `PULSE_HALO`, on a clear
    /// buffer `NODE + 2 * PULSE_HALO` square. Its opacity is given when
    /// it is composed (`rail_pulse_alpha`).
    pub(super) fn rail_pulse(&self, scale: f64, p: &Palette) -> MemoryRenderBuffer {
        let size = NODE + 2 * PULSE_HALO;
        let mut c = Canvas::new(physical(Size::from((size, size)), scale));
        let s = scale as f32;
        let (cx, cy) = (c.w as f32 / 2.0, c.h as f32 / 2.0);
        let (r, reach) = (NODE as f32 / 2.0 * s, PULSE_HALO as f32 * s);
        let (w, h) = (c.w, c.h);
        c.paint_in(0, 0, w, h, p.accent, |x, y| {
            let d = (x - cx).hypot(y - cy) - r;
            let edge = (d + 0.5).clamp(0.0, 1.0);
            let fade = (1.0 - d / reach).clamp(0.0, 1.0);
            edge * fade * fade
        });
        c.into_buffer(false)
    }

    /// `text` in bold, small, centred on `rect`.
    fn bold_centred(&self, c: &mut Canvas, text: &str, rect: Rect, scale: f64, color: Rgb) {
        let (x, end) = phys(rect, scale);
        let w = self.bold_width(text, small_font_size(), scale);
        let from = (x + ((end - x) - w) / 2.0).round();
        self.bold_text(
            c,
            text,
            small_font_size(),
            from,
            end,
            band(rect, scale),
            scale,
            color,
        );
    }

    /// The line on Manual test's page: how many criteria passed, failed and
    /// are left, as a bar and in words.
    fn test_strip(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let (Some(strip), Some(spots)) = (&view.test_strip, &l.test_strip) else {
            return;
        };
        if let Some(bar) = spots.bar.filter(|_| strip.total() > 0) {
            let parts = [(strip.passed, p.success), (strip.failed, p.error)];
            count_bar(c, bar, &parts, strip.total(), scale, p);
        }
        let tone = if strip.good() { p.success } else { p.warning };
        let (x, end) = phys(spots.text, scale);
        self.bold_text(
            c,
            &strip.text,
            font_size(),
            x,
            end,
            band(spots.text, scale),
            scale,
            tone,
        );
    }

    /// The switch on Code review's page, with the figures that say how far its
    /// review has come.
    fn review_switch(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let (Some(switch), Some(spots)) = (&view.review_switch, &l.review_switch) else {
            return;
        };
        let [code, fixes] = switch.labels();
        let labels: [&str; 2] = match spots.full {
            true => [&code, &fixes],
            false => ["Code review", "Fixes"],
        };
        let hover = match view.hover {
            Some(FeatureTabHit::ReviewView(i)) => Some(i),
            _ => None,
        };
        let on = usize::from(switch.view == ReviewView::Fixes);
        let labelled = [
            (labels[0], spots.segments[0]),
            (labels[1], spots.segments[1]),
        ];
        self.segmented(c, spots.track, &labelled, on, hover, scale, p);
        // Under the rail, the page's bar has them.
        if !view.review_page {
            self.review_buttons(c, view, l, scale, p);
        }
        if let Some(files) = switch.files.filter(|files| files.total > 0)
            && let Some(bar) = spots.bar
        {
            let tone = if files.left().1 { p.success } else { p.warning };
            count_bar(c, bar, &[(files.viewed, tone)], files.total, scale, p);
        }
        let Some((said, good)) = switch.said() else {
            return;
        };
        let tone = if good { p.success } else { p.warning };
        let (x, end) = phys(spots.left, scale);
        self.bold_text(
            c,
            &said,
            font_size(),
            x,
            end,
            band(spots.left, scale),
            scale,
            tone,
        );
    }

    /// The repositories' line under the rail: its label, the chips or why
    /// they couldn't be read, and the toggle.
    fn repo_strip(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let line = |c: &mut Canvas, text: &str, r: Rect, color: Rgb| {
            let (x, end) = phys(r, scale);
            self.text(
                c,
                text,
                small_font_size(),
                x,
                end,
                band(r, scale),
                scale,
                color,
            )
        };
        let focused = view.focus == TabArea::Repos;
        let label = if focused { p.accent } else { p.muted };
        line(c, REPOS_LABEL, l.repos_label, label);
        let chip_ground = |c: &mut Canvas, chip: Rect, edge: Rgb, fill: Rgb| {
            let (x, y, w, h) = rect_px(chip, scale);
            let b = s.round().max(1.0);
            c.rounded(x, y, w, h, h / 2.0, edge);
            c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, h / 2.0 - b, fill);
        };
        let lit_fill =
            |lit: bool| super::row_fill(p, false, if lit { 1.0 } else { 0.0 }).unwrap_or(p.panel);
        if !view.expanded
            && let Some(why) = &view.repos_error
        {
            let from = l.repos_label.loc.x + l.repos_label.size.w + REPOS_LABEL_GAP;
            let text = Rectangle::new(
                (from, l.strip.loc.y).into(),
                (
                    (l.repos_toggle.loc.x - QUIT_BUTTON_GAP - from).max(1),
                    chip_row(),
                )
                    .into(),
            );
            line(c, &format!("couldn't read: {why}"), text, p.error);
        }
        // No chips: what the unfolded rows would say, on the strip.
        if !view.expanded && view.repos_error.is_none() && view.repos.is_empty() {
            let from = l.repos_label.loc.x + l.repos_label.size.w + REPOS_LABEL_GAP;
            let text = Rectangle::new(
                (from, l.strip.loc.y).into(),
                (
                    (l.repos_toggle.loc.x - QUIT_BUTTON_GAP - from).max(1),
                    chip_row(),
                )
                    .into(),
            );
            let (words, ink) = match view.repo_notes.first() {
                Some(note) => (
                    note.text.as_str(),
                    if note.error { p.error } else { p.muted },
                ),
                None => (NO_REPOS, p.muted),
            };
            line(c, words, text, ink);
        }
        if !view.expanded {
            for (i, (chip, repo)) in l.repos.iter().zip(&view.repos).enumerate() {
                if chip.size.w <= 0 {
                    continue;
                }
                let selected = i == view.repo && focused;
                let lit = matches!(view.hover, Some(FeatureTabHit::Repo(r)) if r == i);
                let fill =
                    super::row_fill(p, selected, if lit { 1.0 } else { 0.0 }).unwrap_or(p.panel);
                // The keyboard's chip has the accent's outline.
                let edge = if selected { p.accent } else { p.border_variant };
                chip_ground(c, *chip, edge, fill);
                self.repo_dot(c, repo_chip_dot(*chip), repo, scale, p);
                let from = chip.loc.x + CHIP_PAD + DOT_ROOM - 4;
                let to = chip.loc.x + chip.size.w - CHIP_PAD;
                let room = Rectangle::new(
                    (from, chip.loc.y).into(),
                    ((to - from).max(0), chip.size.h).into(),
                );
                let name_end = match self.repo_stat(c, repo.stat, room, scale, p) {
                    Some(stat) => stat - STAT_GAP,
                    None => to + CHIP_PAD,
                };
                let text = Rectangle::new(
                    (from, chip.loc.y).into(),
                    ((name_end - from).max(1), chip.size.h).into(),
                );
                let color = match repo.kind {
                    RepoKind::Active => p.text,
                    _ => p.muted,
                };
                line(c, &repo.name, text, color);
            }
        }
        // The chips standing for those that don't fit.
        for (chip, i, label) in &l.more_repos {
            let lit = view.hover == Some(FeatureTabHit::MoreRepos(*i));
            chip_ground(c, *chip, p.border_variant, lit_fill(lit));
            let color = if lit { p.text } else { p.muted };
            self.centered(c, label, small_font_size(), *chip, scale, color);
        }
        // The toggle: what is left to see, and which way it goes.
        let rect = l.repos_toggle;
        let lit = view.hover == Some(FeatureTabHit::ToggleRepos);
        chip_ground(c, rect, p.border_variant, lit_fill(lit));
        let color = if lit { p.text } else { p.muted };
        let mut icon = rect;
        if let Some(label) = repos_toggle_label(view) {
            let text = Rectangle::new(
                (rect.loc.x + CHIP_PAD, rect.loc.y).into(),
                ((rect.size.w - CHIP_PAD - TOGGLE_ICON).max(1), rect.size.h).into(),
            );
            line(c, &label, text, color);
            icon.loc.x = rect.loc.x + rect.size.w - TOGGLE_ICON;
            icon.size.w = TOGGLE_ICON;
        }
        let up = view.expanded;
        icon_sdf(c, icon, scale, color, |x, y| {
            chevron_down(x, if up { -y } else { y }, s)
        });
    }

    /// The × taking repository `i` out of the feature, in `rect`.
    fn repo_remove(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        i: usize,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let color = if view.hover == Some(FeatureTabHit::RepoRemove(i)) {
            p.text
        } else {
            p.muted
        };
        let s = scale as f32;
        icon_sdf(c, rect, scale, color, |x, y| cross(x, y, 0.8 * s));
    }

    /// A repository's dot in `spot`: on the branch in the success colour,
    /// context a ring, else a quiet one. One being touched blinks: it is
    /// composed over the tab (see `feature_tab_blinkers`).
    fn repo_dot(&self, c: &mut Canvas, spot: Rect, repo: &FeatureRepoRow, scale: f64, p: &Palette) {
        if repo.busy {
            return;
        }
        let d = spot.size.w as f32 * scale as f32;
        let solid = |x: f32, y: f32| x.hypot(y) - d / 2.0;
        match repo.kind {
            RepoKind::Active | RepoKind::Other => {
                icon_sdf(c, spot, scale, repo.kind.color(p), solid)
            }
            RepoKind::Context => {
                let line = 1.5 * scale as f32;
                icon_sdf(c, spot, scale, repo.kind.color(p), |x, y| {
                    (x.hypot(y) - (d - line) / 2.0).abs() - line / 2.0
                });
            }
        }
    }

    /// One of a column's pieces, in `rect` (scrolled by `dy`).
    #[allow(clippy::too_many_arguments)]
    fn tab_piece(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        l: &FeatureTabLayout,
        rect: Rect,
        piece: &Piece,
        off: Point<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let at = |r: Rect| Rectangle::new(r.loc - off, r.size);
        let line = |c: &mut Canvas, text: &str, r: Rect, size: f32, color: Rgb| {
            let (x, end) = phys(r, scale);
            self.text(c, text, size, x, end, band(r, scale), scale, color)
        };
        match piece {
            Piece::Caption(text) => {
                line(c, text, rect, detail_font_size(), p.muted);
            }
            Piece::GroupCaption(k, text) => {
                line(c, text, rect, detail_font_size(), p.muted);
                let buttons = match view.page.sections.get(*k) {
                    Some(
                        PageSection::Milestones { buttons, .. }
                        | PageSection::Review(ReviewSummary { buttons, .. }),
                    ) => buttons,
                    _ => return,
                };
                for &i in buttons {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::Text {
                text,
                font,
                ink,
                bold,
            } => {
                let at = (phys(rect, scale), band(rect, scale));
                self.page_text(c, text, (font.size(), *bold), at, scale, (ink.color(p), p));
            }
            Piece::TagPill {
                tag, faded, text, ..
            } => {
                let (ground, ink) = pill_inks(*tag, *faded, p);
                let (x, y, w, h) = rect_px(rect, scale);
                c.rounded(x, y, w, h, h / 2.0, ground);
                let mut tx = rect.loc.x + PILL_PAD;
                if tag.marked() {
                    let spot =
                        Rectangle::new((tx, rect.loc.y).into(), (PILL_MARK, rect.size.h).into());
                    icon_sdf(c, spot, scale, ink, |x, y| pill_mark(*tag, x, y, s));
                    tx += PILL_MARK + PILL_MARK_GAP;
                }
                let word = Rectangle::new(
                    (tx, rect.loc.y).into(),
                    ((rect.loc.x + rect.size.w - tx).max(1), rect.size.h).into(),
                );
                let (x, end) = phys(word, scale);
                let size = Font::Small.size();
                self.bold_text(
                    c,
                    text,
                    size,
                    x,
                    end + PILL_PAD as f32,
                    band(word, scale),
                    scale,
                    ink,
                );
            }
            Piece::Bar { done, total } => {
                let (x, y, w, h) = rect_px(rect, scale);
                c.rounded(x, y, w, h, h / 2.0, p.element);
                if *total > 0 && *done > 0 {
                    let f = (*done).min(*total) as f32 / *total as f32;
                    c.rounded(x, y, (w * f).max(h), h, h / 2.0, p.accent);
                }
            }
            Piece::ReviewBar {
                wanted,
                refused,
                total,
            } => {
                // Wanted in the done colour, refused after it muted: both
                // decided, neither in the selection's blue.
                let (x, y, w, h) = rect_px(rect, scale);
                c.rounded(x, y, w, h, h / 2.0, p.element);
                let done = (*wanted + *refused).min(*total);
                if *total > 0 && done > 0 {
                    let f = done as f32 / *total as f32;
                    c.rounded(
                        x,
                        y,
                        (w * f).max(h),
                        h,
                        h / 2.0,
                        mix(p.element, p.muted, 0.6),
                    );
                }
                if *total > 0 && *wanted > 0 {
                    let f = (*wanted).min(*total) as f32 / *total as f32;
                    c.rounded(x, y, (w * f).max(h), h, h / 2.0, p.success);
                }
            }
            Piece::Doc(DocPiece::CodeHead { lang, .. }) => {
                let page = &l.pieces[TabColumn::Page as usize];
                let lit = matches!(view.hover, Some(FeatureTabHit::CopyCode(k))
                    if page.get(k).is_some_and(|(_, at)| std::ptr::eq(at, piece)));
                self.code_head(c, rect, lang, lit, scale, p);
            }
            Piece::Doc(piece) => self.doc_piece(c, rect, piece, scale, p),
            Piece::OutputGround => {
                let ground = mix(p.background, p.text, OUTPUT_GROUND);
                let (x, y, w, h) = rect_px(rect, scale);
                c.fill(x as i32, y as i32, w as i32, h as i32, ground);
            }
            Piece::OutputLine(text) => {
                let ground = mix(p.background, p.text, OUTPUT_GROUND);
                self.code_line(c, rect, (text, &[]), ground, scale, p);
            }
            Piece::YourComment => {
                cards::your_words(c, rect, cards::comment_ground(p), scale, p);
            }
            Piece::FixGround => {
                let (x, y, w, h) = rect_px(rect, scale);
                let ground = mix(p.background, p.text, OUTPUT_GROUND);
                c.rounded(x, y, w, h, CARD_RADIUS * s, ground);
            }
            Piece::Milestone {
                done,
                next,
                running,
                failed,
            } => {
                // Its words are a text piece of their own.
                let mark = milestone_mark(rect);
                let (stage, color) = match (done, next) {
                    (true, _) => (StageMark::Done, p.success),
                    (false, true) => (StageMark::Current, p.accent),
                    _ => (StageMark::Later, p.muted),
                };
                match stage {
                    // At work it blinks: its dot is composed over the tab.
                    _ if *running => {}
                    _ if *failed => {
                        let error = Standing::Failed.color(p);
                        icon_sdf(c, mark, scale, error, |x, y| cross(x, y, 0.8 * s))
                    }
                    StageMark::Done => icon_sdf(c, mark, scale, color, |x, y| check(x, y, s)),
                    _ => icon_sdf(c, mark, scale, color, |x, y| {
                        stage_dot(stage, x, y, 9.0 * s)
                    }),
                }
            }
            Piece::MilestoneMode { fresh, fixes } => {
                let Some((track, segments)) = l.milestone_mode.as_ref() else {
                    return;
                };
                let track = at(*track);
                let label = Rectangle::new(
                    (rect.loc.x, track.loc.y).into(),
                    (PICK_LABEL, track.size.h).into(),
                );
                let name = if *fixes { "Fixes" } else { "Agents" };
                line(c, name, label, small_font_size(), p.muted);
                let [one, each] = mode_segments(*fixes);
                let hover = match view.hover {
                    Some(FeatureTabHit::MilestoneMode(i)) => Some(i),
                    _ => None,
                };
                let labelled = [(one, at(segments[0])), (each, at(segments[1]))];
                self.segmented(c, track, &labelled, usize::from(*fresh), hover, scale, p);
            }
            Piece::ShipRoute(k) => {
                let Some(PageSection::ShipGroup(group)) = view.page.sections.get(*k) else {
                    return;
                };
                let Some(route) = &group.route else {
                    return;
                };
                let Some((_, track, segments)) = (l.ship.routes.iter()).find(|r| r.0 == route.row)
                else {
                    return;
                };
                // Around the choice alone: wider, it reads as a wider track.
                let around = at(*track);
                let around = Rectangle::new(
                    (around.loc.x - PICK_TRACK_PAD, around.loc.y - PICK_TRACK_PAD).into(),
                    (
                        around.size.w + 2 * PICK_TRACK_PAD,
                        around.size.h + 2 * PICK_TRACK_PAD,
                    )
                        .into(),
                );
                let selected = group.selected == Some(route.row);
                self.row_highlight(c, around, (selected, 0.0), scale, p);
                let hover = match view.hover {
                    Some(FeatureTabHit::ShipRoute(row, i)) if row == route.row => Some(i),
                    _ => None,
                };
                let labelled: Vec<(&str, Rect)> = (SHIP_ROUTES.iter().copied())
                    .zip(segments.iter().map(|r| at(*r)))
                    .collect();
                self.segmented(c, at(*track), &labelled, route.on, hover, scale, p);
            }
            Piece::ShipStep(k, j) => {
                let Some(PageSection::ShipGroup(group)) = view.page.sections.get(*k) else {
                    return;
                };
                let Some(step) = group.steps.get(*j) else {
                    return;
                };
                let hovered = !step.done
                    && !step.bare
                    && view.hover == Some(FeatureTabHit::ShipRow(step.row));
                let selected = !step.done && !step.bare && group.selected == Some(step.row);
                let lit = if hovered { 1.0 } else { 0.0 };
                self.row_highlight(c, rect, (selected, lit), scale, p);
                let tick = Rectangle::new(
                    (rect.loc.x + SHIP_STEP_INSET, rect.loc.y).into(),
                    (CHECKBOX_SIZE, checkbox_row()).into(),
                );
                if step.done {
                    // Where the tick box would be, the size of a check's dot.
                    let dot = Rectangle::new(
                        (
                            tick.loc.x + (CHECKBOX_SIZE - DOT) / 2,
                            tick.loc.y + (checkbox_row() - DOT) / 2,
                        )
                            .into(),
                        (DOT, DOT).into(),
                    );
                    status_dot(c, dot, Dot::Done, scale, p);
                } else if !step.bare {
                    let state = if step.ticked { Check::On } else { Check::Off };
                    self.checkbox(c, tick, state, hovered, scale, p);
                }
                let text_x = tick.loc.x + CHECKBOX_SIZE + CHECKBOX_GAP;
                // Up to its button, if it holds one.
                let end = (step.button)
                    .and_then(|b| l.page_buttons.get(b).copied().flatten())
                    .map_or(rect.loc.x + rect.size.w, |b| b.loc.x - PAGE_GAP / 2);
                let text_w = (end - text_x - SHIP_STEP_INSET).max(1);
                let label =
                    Rectangle::new((text_x, rect.loc.y).into(), (text_w, checkbox_row()).into());
                let ink = if step.off { p.muted } else { p.text };
                line(c, &step.label, label, Font::Body.size(), ink);
                if let Some(detail) = &step.detail {
                    let under = Rectangle::new(
                        (text_x, rect.loc.y + checkbox_row()).into(),
                        (text_w, small_line()).into(),
                    );
                    line(
                        c,
                        &detail.text,
                        under,
                        Font::Small.size(),
                        detail.tone.color(p),
                    );
                }
                // With no card to paint it, its button is its own.
                if group.card.is_none()
                    && let Some(i) = step.button
                    && let Some(r) = l.page_buttons.get(i).copied().flatten()
                {
                    self.page_button(c, view, i, at(r), scale, p);
                }
            }
            Piece::Agent(k) => {
                let Some(PageSection::Agent {
                    stage,
                    icon,
                    name,
                    dot,
                    status,
                    tail,
                    buttons,
                    picks,
                    model,
                    effort,
                    waits,
                }) = view.page.sections.get(*k)
                else {
                    return;
                };
                match *waits {
                    true => cards::waits_frame(c, rect, scale, p),
                    false => cards::card_frame(c, rect, scale, p),
                }
                let head = agent_card_head(rect);
                let spots = (l.agent_picks.iter())
                    .find(|(s, ..)| s == stage)
                    .filter(|_| !picks.is_empty());
                if let Some((_, track, chips)) = spots {
                    let track = at(*track);
                    if name.is_empty() {
                        let word = pick_word(status);
                        let label = Rectangle::new(
                            (head.loc.x, track.loc.y).into(),
                            (pick_label_width(word), track.size.h).into(),
                        );
                        line(c, word, label, small_font_size(), p.muted);
                    }
                    let rects: Vec<Rect> = chips.iter().map(|r| at(*r)).collect();
                    let hover = match view.hover {
                        Some(FeatureTabHit::AgentPick(s, i)) if s == *stage => Some(i),
                        _ => None,
                    };
                    self.agent_chips(c, track, &rects, picks, hover, scale, p);
                }
                let model_spot = (l.agent_model.iter())
                    .find(|(s, _)| s == stage)
                    .filter(|_| model.is_some())
                    .map(|(_, r)| at(*r));
                if let (Some(label), Some(r)) = (model, model_spot) {
                    let hovered = view.hover == Some(FeatureTabHit::AgentModel(*stage));
                    self.agent_model_button(c, hovered, label, r, scale, p);
                }
                let effort_spot = (l.agent_effort.iter())
                    .find(|(s, _)| s == stage)
                    .filter(|_| effort.is_some())
                    .map(|(_, r)| at(*r));
                if let (Some(label), Some(r)) = (effort, effort_spot) {
                    let lit = view.hover == Some(FeatureTabHit::AgentEffort(*stage));
                    self.button(c, label, r, (lit, false), ButtonStyle::Plain, scale, p);
                }
                for (i, r) in (buttons.iter())
                    .filter_map(|i| Some((*i, l.page_buttons.get(*i).copied().flatten()?)))
                {
                    self.page_button(c, view, i, at(r), scale, p);
                }
                if name.is_empty() {
                    return;
                }
                let icon_spot = Rectangle::new(head.loc, (16, agent_head()).into());
                agent_icon(c, icon_spot, 16, *icon, p.text, scale);
                // A dot at work blinks: it is composed over the tab.
                status_dot(c, agent_card_dot(rect), *dot, scale, p);
                // What it asks is in its last lines: they read, on its tint.
                let tail_ink = if *waits { p.text } else { p.muted };
                // From the card's foot: rows of buttons may come before it.
                let tail_top =
                    rect.loc.y + rect.size.h - AGENT_PAD - tail.len() as i32 * tail_line_px();
                for (j, tail_line) in tail.iter().enumerate() {
                    let r = Rectangle::new(
                        (head.loc.x, tail_top + j as i32 * tail_line_px()).into(),
                        (head.size.w, tail_line_px()).into(),
                    );
                    let (lx, lend) = phys(r, scale);
                    self.mono_text(
                        c,
                        tail_line,
                        detail_font_size(),
                        lx,
                        lend,
                        band(r, scale),
                        scale,
                        tail_ink,
                    );
                }
            }
            Piece::Repo(i) => {
                let Some(repo) = view.repos.get(*i) else {
                    return;
                };
                let selected = view.focus == TabArea::Repos && view.repo == *i;
                let lit = matches!(
                    view.hover,
                    Some(FeatureTabHit::Repo(r) | FeatureTabHit::RepoButton(r, _) | FeatureTabHit::RepoRemove(r))
                        if r == *i
                );
                self.row_highlight(c, rect, (selected, if lit { 1.0 } else { 0.0 }), scale, p);
                let buttons = l.repo_buttons.get(*i).map_or(&[][..], Vec::as_slice);
                let remove = l.repo_removes.get(*i).copied().flatten().map(at);
                let first = buttons.iter().find(|b| b.size.w > 0).copied().map(at);
                let end = first
                    .or(remove)
                    .map_or(rect.loc.x + rect.size.w - 4, |b| b.loc.x - QUIT_BUTTON_GAP);
                let left = rect.loc.x + DOT_ROOM + 4;
                let y = rect.loc.y + (rect.size.h - 20) / 2;
                // The lines it changes, right of its name and line, when
                // they leave the name room.
                let stat = Rectangle::new(
                    (left + STAT_NAME_MIN, y).into(),
                    ((end - left - STAT_NAME_MIN).max(0), 20).into(),
                );
                let text_end = match self.repo_stat(c, repo.stat, stat, scale, p) {
                    Some(from) => from - STAT_GAP,
                    None => end,
                };
                self.repo_dot(c, repo_row_dot(rect), repo, scale, p);
                let detail = if repo.busy {
                    format!("{} \u{b7} touching\u{2026}", repo.line)
                } else {
                    repo.line.clone()
                };
                // The name whole if the line then still fits, else its share.
                let room = (text_end - left).max(1);
                let name_w = width_of(&repo.name, font_size()).ceil() as i32 + 1;
                let line_w = width_of(&detail, detail_font_size()).ceil() as i32 + 1;
                let name_w = match name_w + PLACE_GAP + line_w <= room {
                    true => name_w,
                    false => name_w.min(room * 45 / 100),
                };
                let name = Rectangle::new((left, y).into(), (name_w.max(1), 20).into());
                let color = match repo.kind {
                    RepoKind::Active => p.text,
                    _ => p.muted,
                };
                line(c, &repo.name, name, font_size(), color);
                let from = left + name_w + PLACE_GAP;
                if text_end - from >= REPO_LINE_MIN {
                    let place = Rectangle::new((from, y).into(), ((text_end - from), 20).into());
                    line(c, &detail, place, detail_font_size(), p.muted);
                }
                for (b, (spot, label)) in buttons.iter().zip(&repo.buttons).enumerate() {
                    if spot.size.w <= 0 {
                        continue;
                    }
                    let hovered = view.hover == Some(FeatureTabHit::RepoButton(*i, b));
                    let style = match selected && view.picked == Some(b) {
                        true => ButtonStyle::Primary,
                        false => ButtonStyle::Plain,
                    };
                    self.button(c, label, at(*spot), (hovered, false), style, scale, p);
                }
                if let Some(b) = remove {
                    self.repo_remove(c, view, *i, b, scale, p);
                }
            }
            Piece::File(k) => {
                // Its words are text pieces of their own.
                let Some(PageSection::File { buttons, .. }) = view.page.sections.get(*k) else {
                    return;
                };
                cards::card_frame(c, rect, scale, p);
                for &i in buttons {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::FindingCard(k) => {
                let Some(PageSection::Finding(card)) = view.page.sections.get(*k) else {
                    return;
                };
                if card.sheet.is_some() {
                    let n = (view.page.sections[..*k].iter())
                        .filter(|s| matches!(s, PageSection::Finding(_)))
                        .count();
                    let hovered = matches!(view.hover,
                        Some(FeatureTabHit::Finding(i) | FeatureTabHit::Fold(i) | FeatureTabHit::Shot(i, _) | FeatureTabHit::ShotDelete(i, _)) if i == n);
                    let lit = (card.selected, if hovered { 1.0 } else { 0.0 });
                    self.row_highlight(c, rect, lit, scale, p);
                    // The rule under it, across the row.
                    let (x, y, w, h) = rect_px(rect, scale);
                    let b = (scale as f32).round().max(1.0);
                    c.rounded(x, y + h - b, w, b, 0.0, p.border);
                    // The one with the keys says so plainly: a tint alone is
                    // hard to see, so an accent bar runs down its left edge.
                    if card.selected {
                        let bar = (3.0 * scale as f32).round();
                        c.rounded(x, y, bar, h - b, bar / 2.0, p.accent);
                    }
                    for &i in &card.buttons {
                        if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                            self.page_button(c, view, i, at(r), scale, p);
                        }
                    }
                    return;
                }
                cards::card_frame(c, rect, scale, p);
                // Inside the frame: the column cuts off what goes past it.
                if card.selected {
                    let (x, y, w, h) = rect_px(rect, scale);
                    let (s, b) = (scale as f32, (2.0 * scale as f32).round());
                    let r = CARD_RADIUS * s;
                    c.rounded(x, y, w, h, r, p.accent);
                    c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, p.background);
                }
                if let Some(stripe) = card.stripe {
                    let (x, y, _, h) = rect_px(rect, scale);
                    let s = scale as f32;
                    let colour = match stripe {
                        CardStripe::ToFix => Standing::Done.color(p),
                        CardStripe::ToDecide => Standing::Yours.color(p),
                        CardStripe::Sent | CardStripe::Dismissed => p.muted,
                    };
                    let inset = CARD_RADIUS * s;
                    let (bar, edge) = ((3.0 * s).round(), (2.0 * s).round());
                    let high = (h - 2.0 * inset).max(0.0);
                    c.rounded(x + edge, y + inset, bar, high, bar / 2.0, colour);
                }
                for &i in &card.buttons {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::RecapCard(k) => {
                let Some(PageSection::Recap(card)) = view.page.sections.get(*k) else {
                    return;
                };
                cards::card_frame(c, rect, scale, p);
                for &i in &card.buttons {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::ShipCard(k) => {
                let Some(PageSection::ShipGroup(group)) = view.page.sections.get(*k) else {
                    return;
                };
                cards::card_frame(c, rect, scale, p);
                for i in group.buttons() {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::RoundCard(k) => {
                let Some(PageSection::Round(card)) = view.page.sections.get(*k) else {
                    return;
                };
                cards::card_frame(c, rect, scale, p);
                for &i in &card.buttons {
                    if let Some(r) = l.page_buttons.get(i).copied().flatten() {
                        self.page_button(c, view, i, at(r), scale, p);
                    }
                }
            }
            Piece::Shot(k, m) => {
                let Some(PageSection::Finding(card)) = view.page.sections.get(*k) else {
                    return;
                };
                let Some(shot) = card.sheet.as_ref().and_then(|s| s.shots.get(*m)) else {
                    return;
                };
                let (x, y, w, h) = rect_px(rect, scale);
                let picture = (shot.size.is_some())
                    .then(|| {
                        crate::features::stages::shot_images::picture(
                            &shot.path,
                            w.max(h).round() as usize,
                        )
                    })
                    .flatten();
                match picture {
                    Some(picture) => {
                        let size = rect.size.w.max(rect.size.h);
                        c.picture_sized(&picture, rect, scale, p.text, size);
                    }
                    // Its file is gone: a box where it was (its tooltip says).
                    None => c.rounded(x, y, w, h, 0.0, p.element),
                }
                let n = (view.page.sections[..*k].iter())
                    .filter(|s| matches!(s, PageSection::Finding(_)))
                    .count();
                let color = match view.hover == Some(FeatureTabHit::Shot(n, *m)) {
                    true => p.accent,
                    false => p.border,
                };
                let b = (scale as f32).round().max(1.0) as i32;
                c.outline(x as i32, y as i32, w as i32, h as i32, b, color);
            }
            Piece::ShotDelete(k, m) => {
                let n = (view.page.sections[..*k].iter())
                    .filter(|s| matches!(s, PageSection::Finding(_)))
                    .count();
                let lit = view.hover == Some(FeatureTabHit::ShotDelete(n, *m));
                // A disc under it, so it reads on any picture.
                let (x, y, w, h) = rect_px(rect, scale);
                let back = if lit { p.selected } else { p.element };
                c.rounded(x, y, w, h, w.min(h) / 2.0, back);
                let color = if lit { p.text } else { p.muted };
                icon_sdf(c, rect, scale, color, |x, y| cross(x, y, 0.8 * s));
            }
            Piece::Fold(k) => {
                let Some(PageSection::Finding(card)) = view.page.sections.get(*k) else {
                    return;
                };
                // What shows: a criterion opened to write its note in, or by
                // a search, points down whatever the user left it as.
                let open = !card.collapsed;
                let n = (view.page.sections[..*k].iter())
                    .filter(|s| matches!(s, PageSection::Finding(_)))
                    .count();
                let color = match view.hover == Some(FeatureTabHit::Fold(n)) {
                    true => p.text,
                    false => p.muted,
                };
                icon_sdf(c, rect, scale, color, |x, y| match open {
                    true => chevron_down(x, y, 1.0 * s),
                    false => chevron_side(false, x, y, 1.0 * s),
                });
            }
            Piece::Picked {
                text,
                font,
                bold,
                runs,
                range,
                code,
            } => {
                let line = (text.as_str(), *font, *bold, runs.as_slice(), *code);
                picked_ground(c, rect, line, range.clone(), scale, p);
            }
            Piece::Found {
                text,
                font,
                bold,
                runs,
                range,
                code,
                current,
            } => {
                let line = (text.as_str(), *font, *bold, runs.as_slice(), *code);
                let color = super::search::found_color(p.background, *current, p);
                text_ground(c, rect, line, range.clone(), color, scale);
            }
            Piece::CardField(k) => {
                let Some(PageSection::Finding(card)) = view.page.sections.get(*k) else {
                    return;
                };
                let Some(text) = &card.field else {
                    return;
                };
                let hint = card.field_hint;
                self.wrap_field(c, text, hint, rect, true, scale, p);
            }
            // A dot at work blinks: it is composed over the tab.
            Piece::CheckDot(dot) => status_dot(c, rect, *dot, scale, p),
            // Composed over the tab (see `card_clock`).
            Piece::Clock(_) => {}
            Piece::Button(i) => self.page_button(c, view, *i, rect, scale, p),
            Piece::Activity { row } => {
                let Some(a) = view.activity.get(*row) else {
                    return;
                };
                let dot = Rectangle::new(
                    (rect.loc.x + 1, rect.loc.y + (tail_line_px() - 8) / 2).into(),
                    (8, 8).into(),
                );
                activity_dot(c, dot, a.tone, scale, p);
                let ago = Rectangle::new(rect.loc, (rect.size.w, tail_line_px()).into());
                let (ax, aend) = phys(ago, scale);
                let w = self.text_width(&a.ago, detail_font_size(), scale);
                self.text(
                    c,
                    &a.ago,
                    detail_font_size(),
                    (aend - w - 1.0).max(ax).floor(),
                    aend,
                    band(ago, scale),
                    scale,
                    p.muted,
                );
            }
        }
    }

    /// A page's line `text` at `size`, bold or not, from `x` to before
    /// `end` in `band`, in `color` but for its diff counts ("+12 −3"),
    /// which take the repositories panel's colours.
    pub(super) fn page_text(
        &self,
        c: &mut Canvas,
        text: &str,
        (size, bold): (f32, bool),
        ((x, end), band): ((f32, f32), (i32, i32)),
        scale: f64,
        (color, p): (Rgb, &Palette),
    ) {
        let width = |run: &str| match bold {
            true => self.bold_width(run, size, scale),
            false => self.text_width(run, size, scale),
        };
        let draw = |run: &str, x, color| match bold {
            true => self.bold_text(c, run, size, x, end, band, scale, color),
            false => self.text(c, run, size, x, end, band, scale, color),
        };
        draw_counted(text, (x, end), (color, p), width, draw);
    }

    /// A repository's `stat` as "F files +A −R" (files muted, added in
    /// the success colour, removed in the error colour, a count that is 0
    /// left out), from the right of `rect` if it fits in it: where it
    /// starts (in logical pixels), or `None` when nothing is drawn.
    fn repo_stat(
        &self,
        c: &mut Canvas,
        stat: Option<Stat>,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) -> Option<i32> {
        let parts: Vec<(String, Rgb)> = (stat_parts(stat?).into_iter())
            .zip([p.muted, p.success, p.error])
            .filter_map(|(text, color)| Some((text?, color)))
            .collect();
        if parts.is_empty() {
            return None;
        }
        let s = scale as f32;
        let gap = (STAT_SPACE as f32 * s).round();
        let widths: Vec<f32> = (parts.iter())
            .map(|(text, _)| self.text_width(text, detail_font_size(), scale).ceil())
            .collect();
        let total = widths.iter().sum::<f32>() + gap * (parts.len() - 1) as f32;
        let (x, end) = phys(rect, scale);
        if total > end - x {
            return None;
        }
        let mut from = (end - total).floor();
        let start = from;
        for ((text, color), w) in parts.iter().zip(&widths) {
            self.text(
                c,
                text,
                detail_font_size(),
                from,
                from + w + 1.0,
                band(rect, scale),
                scale,
                *color,
            );
            from += w + gap;
        }
        Some((start / s).floor() as i32)
    }

    /// The page's button `i` in `rect`, on a card or in the page's column:
    /// plain there if it is the page's primary, filled on its bar only.
    fn page_button(
        &self,
        c: &mut Canvas,
        view: &FeatureTabView,
        i: usize,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let Some(button) = view.page.buttons.get(i) else {
            return;
        };
        let hovered = view.hover == Some(FeatureTabHit::PageButton(i));
        let style = match view.page.primary == Some(i) {
            true => ButtonStyle::Plain,
            false => button.style,
        };
        self.button(c, &button.label, rect, (hovered, false), style, scale, p);
    }

    /// The button picking an agent's model: its label from the left, as it
    /// may not fit whole.
    fn agent_model_button(
        &self,
        c: &mut Canvas,
        hovered: bool,
        label: &str,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        self.button(c, "", rect, (hovered, false), ButtonStyle::Plain, scale, p);
        let text = Rectangle::new(
            (rect.loc.x + BUTTON_PADDING, rect.loc.y).into(),
            ((rect.size.w - 2 * BUTTON_PADDING).max(1), rect.size.h).into(),
        );
        let (x, end) = phys(text, scale);
        self.text(
            c,
            label,
            font_size(),
            x,
            end,
            band(text, scale),
            scale,
            p.text,
        );
    }

    /// `card`'s stages as a row of marks in `rect`, from its left, the one
    /// it is at bigger. The one that runs is left out: it blinks over this
    /// (see `sidebar_stage_blinkers`).
    pub(super) fn stage_marks(
        &self,
        c: &mut Canvas,
        card: &FeatureCard,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let n = card.marks.len() as i32;
        debug_assert!(stage_marks_width(n as usize) <= rect.size.w || rect.size.w == 0);
        let big = card.big_dot();
        for (i, mark) in card.marks.iter().enumerate() {
            if card.running_dot() == Some(i) {
                continue;
            }
            let spot = stage_dot_rect(rect, big, i);
            icon_sdf(c, spot, scale, mark.dot_color(p), |x, y| {
                stage_dot(mark.dot_shape(), x, y, stage_dot_across(spot, scale))
            });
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

/// Signed distance to the mark of `stage` (none: every stage is done),
/// centred on the origin.
pub(super) fn stage_glyph(stage: Option<Stage>, x: f32, y: f32, s: f32) -> f32 {
    match stage {
        Some(Stage::Discover) => magnifier(x, y, s),
        Some(Stage::Plan) => text_lines(x, y, s),
        Some(Stage::PlanReview) => plan_review_mark(x, y, s),
        Some(Stage::Build) => code_mark(x, y, s),
        Some(Stage::Verify) | None => check(x, y, s),
        Some(Stage::AiReview) => sparkle(x, y, s),
        Some(Stage::CodeReview) => eye(x, y, s),
        Some(Stage::ManualTest) => flask(x, y, s),
        Some(Stage::Ship) => ship_arrow(x, y, s),
    }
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

/// A running stage's dot on its own, big, on a clear buffer: composed over
/// a sidebar painted without it.
pub(super) fn stage_blink_dot(scale: f64, p: &Palette) -> MemoryRenderBuffer {
    let spot: Rect = Rectangle::from_size((STAGE_DOT_BIG, STAGE_DOT_BIG).into());
    let mut c = Canvas::new(super::physical(spot.size, scale));
    let color = NodeMark::Current.dot_color(p);
    icon_sdf(&mut c, spot, scale, color, |x, y| {
        stage_dot(StageMark::Current, x, y, stage_dot_across(spot, scale))
    });
    c.into_buffer(false)
}

/// Whether each band of `view`'s page column (see `page_bands`) holds the
/// pixels the whole column has there at `scale`, and the column has only
/// its ground between them; for the goldens.
#[cfg(test)]
pub(super) fn bands_match_column(
    painter: &Painter,
    view: &FeatureTabView,
    output: Size<i32, Logical>,
    scale: f64,
) -> Result<usize, String> {
    let bytes = |mut buffer: MemoryRenderBuffer| {
        let mut out = Vec::new();
        let _ = buffer.render().draw(|mem| {
            out.extend_from_slice(mem);
            Ok::<_, ()>(Vec::new())
        });
        out
    };
    let p = super::Theme::Dark.page_palette();
    let l = feature_tab_layout(view, Rectangle::from_size(output));
    let slice = TabSlice::Column(TabColumn::Page);
    let Some(region) = l.slice_rect(slice, 0.0, scale) else {
        return Ok(0);
    };
    let Some(bands) = page_bands(view, &l, (region.loc.x, region.loc.y, region.size.w), scale)
    else {
        return Ok(0);
    };
    let whole = bytes(painter.feature_tab_slice(view, output, slice, region, scale, p));
    let row = (physical(region.size, scale).w * 4) as usize;
    let rows = whole.len() / row;
    let [r, g, b] = p.panel;
    let ground: Vec<u8> = [b, g, r, 0xff].repeat(row / 4);
    let mut covered = vec![false; rows];
    for band in &bands {
        let got = bytes(painter.feature_tab_band(view, &l, band, scale, p));
        let from = (f64::from(band.rect.loc.y - region.loc.y) * scale).round() as usize;
        for (i, line) in got.chunks(row).enumerate() {
            let at = from + i;
            // A tall column is drawn whole only as far as it shows.
            if at >= rows && region.size.h < l.content[TabColumn::Page as usize] {
                break;
            }
            let want = whole.get(at * row..(at + 1) * row).unwrap_or(&ground);
            if line != want {
                return Err(format!("band at {:?}, its row {i}", band.rect));
            }
            if let Some(c) = covered.get_mut(at) {
                *c = true;
            }
        }
    }
    for (at, _) in covered.iter().enumerate().filter(|(_, c)| !**c) {
        if whole[at * row..(at + 1) * row] != ground[..] {
            return Err(format!("row {at} between bands"));
        }
    }
    Ok(bands.len())
}

#[cfg(test)]
mod tests {
    #[test]
    fn tag_pills_read_in_both_themes() {
        use super::{FindingTag, pill_inks};
        use crate::chrome::{Theme, sidebar::contrast};
        for p in [Theme::Dark.palette(), Theme::Light.palette()] {
            for tag in [
                FindingTag::High,
                FindingTag::Medium,
                FindingTag::Low,
                FindingTag::Yours,
            ] {
                // Its word is small text: 4.5:1 on its ground.
                let (ground, ink) = pill_inks(tag, false, p);
                let on = contrast(ink, ground);
                assert!(on >= 4.5, "{tag:?}: {on}");
                // Faded, it is no longer asked about, but still reads.
                let (ground, ink) = pill_inks(tag, true, p);
                let on = contrast(ink, ground);
                assert!(on >= 3.0, "{tag:?} faded: {on}");
            }
        }
    }

    use super::*;
    use crate::chrome::sidebar::feature_dots_rect as feature_row_dots;
    use crate::chrome::{
        ONE_DARK, ONE_LIGHT, ONE_LIGHT_PAGE, contrast, field_line, inside, wrap_field_spot,
    };

    #[test]
    fn the_dialog_stacks_its_parts_inside_it() {
        let l = new_feature_layout((1920, 1080).into(), 3, true, &[]);
        assert_eq!(l.rows.len(), 3);
        for part in l
            .rows
            .iter()
            .chain(&l.buttons)
            .chain([&l.title, &l.field, &l.root])
        {
            assert!(inside(l.panel, *part));
        }
        assert!(
            l.error
                .is_some_and(|e| e.loc.y > l.field.loc.y && e.loc.y < l.root.loc.y)
        );
        // An error showing doesn't grow it.
        let calm = new_feature_layout((1920, 1080).into(), 3, false, &[]);
        assert_eq!((calm.panel, calm.root), (l.panel, l.root));
        let short = new_feature_layout((800, 360).into(), 30, false, &[]);
        assert!(!short.rows.is_empty() && short.rows.len() < 30);
        assert!(short.panel.size.h <= 360);
    }

    /// `n` feature rows with nothing on their cards.
    fn plain_rows(n: usize) -> Vec<FeatureRowView> {
        vec![
            FeatureRowView {
                title: "A feature".into(),
                card: FeatureCard::default(),
            };
            n
        ]
    }

    #[test]
    fn feature_rows_sit_under_the_workspaces_and_scroll_with_them() {
        use crate::chrome::{Density, SidebarHit, sidebar_layout_at};
        let base = sidebar_layout_at(&[], &[], 260, Density::Comfortable);
        assert!(base.features_title.is_none() && base.features.is_empty());
        let layout = sidebar_layout_at(&[], &[], 260, Density::Comfortable).with_features(
            &plain_rows(2),
            260,
            Density::Comfortable,
        );
        let title = layout.features_title.expect("a heading");
        assert_eq!(layout.features.len(), 2);
        assert!(layout.features[0].loc.y >= title.loc.y + title.size.h);
        let mid = |r: Rect| (r.loc.x as f64 + 4.0, r.loc.y as f64 + 4.0).into();
        assert_eq!(layout.hit(mid(title)), Some(SidebarHit::FeaturesTitle));
        assert_eq!(
            layout.hit(mid(layout.features[1])),
            Some(SidebarHit::Feature(1))
        );
        // The rows count toward how far the sidebar scrolls.
        let short = 60;
        assert!(layout.max_scroll(short) > base.max_scroll(short));
        let top = layout.features[0].loc.y;
        let scrolled = layout.scrolled(20, short);
        assert_eq!(scrolled.features[0].loc.y, top - 20);
    }

    #[test]
    fn feature_workspaces_sit_under_the_features_heading() {
        use crate::WorkspaceKind;
        use crate::chrome::{Density, WorkspaceView, sidebar_layout_at};
        let ws = |name: &str, feature: bool| {
            let mut ws = WorkspaceView::new(name.into(), WorkspaceKind::Terminal, &[]);
            if feature {
                ws.feature = Some(FeatureCard {
                    marks: vec![NodeMark::Done, NodeMark::Current],
                    ..FeatureCard::default()
                });
            }
            ws
        };
        let d = Density::Comfortable;
        let workspaces = [ws("a", false), ws("b", true), ws("c", true)];
        let layout =
            sidebar_layout_at(&workspaces, &[], 260, d).with_features(&plain_rows(1), 260, d);
        let title = layout.features_title.expect("a heading");
        let blocks = &layout.blocks;
        assert!(title.loc.y >= blocks[0].loc.y + blocks[0].size.h);
        assert!(blocks[1].loc.y >= title.loc.y + title.size.h);
        // The rows of features with no workspace come after theirs.
        assert!(layout.features[0].loc.y >= blocks[2].loc.y + blocks[2].size.h);
        // A feature's workspace among others has no heading over it.
        let mixed = [ws("b", true), ws("a", false)];
        let layout = sidebar_layout_at(&mixed, &[], 260, d);
        assert!(layout.features_title.is_none());
    }

    #[test]
    fn sides_sit_under_their_heading_before_the_features() {
        use crate::WorkspaceKind;
        use crate::chrome::{Density, WorkspaceView, sidebar_layout_at};
        let ws = |name: &str, side: bool, feature: bool| {
            let mut ws = WorkspaceView::new(name.into(), WorkspaceKind::Terminal, &[]);
            ws.side = side;
            ws.feature = feature.then(FeatureCard::default);
            ws
        };
        let d = Density::Comfortable;
        let workspaces = [
            ws("api", false, false),
            ws("gerdr", true, false),
            ws("~", true, false),
            ws("f", false, true),
        ];
        let layout = sidebar_layout_at(&workspaces, &[], 260, d);
        let (sides, features) = (layout.sides_title.expect("sides"), layout.features_title);
        let blocks = &layout.blocks;
        assert_eq!(layout.sides, 2);
        assert!(sides.loc.y >= blocks[0].loc.y + blocks[0].size.h);
        assert!(blocks[1].loc.y >= sides.loc.y + sides.size.h);
        assert!(features.expect("features").loc.y >= blocks[2].loc.y + blocks[2].size.h);
        // No side, no heading.
        let layout = sidebar_layout_at(&workspaces[..1], &[], 260, d);
        assert!(layout.sides_title.is_none() && layout.sides == 0);
    }

    #[test]
    fn a_feature_card_keeps_its_dots_where_its_name_starts() {
        use crate::WorkspaceKind;
        use crate::chrome::{Density, SIDEBAR_MIN_WIDTH, WorkspaceView, sidebar_layout_at};
        let d = Density::Comfortable;
        let mut ws = WorkspaceView::new("Bulk".into(), WorkspaceKind::Terminal, &[]);
        ws.branch = Some("feature/bulk".into());
        ws.feature = Some(FeatureCard {
            marks: vec![NodeMark::Later; Stage::ALL.len()],
            repos: 3,
            ..FeatureCard::default()
        });
        let layout = sidebar_layout_at(std::slice::from_ref(&ws), &[], 200, d);
        let row = &layout.rows[0];
        let (name, dots) = (row.name, row.stages.expect("its dots"));
        assert_eq!(dots.loc.x, name.loc.x);
        // Its branch comes from its name, so its line holds only the rest.
        assert_eq!(row.branch, None);
        let count = row.repos.expect("its count of repositories");
        assert!(count.loc.x >= dots.loc.x + dots.size.w);
        // The line under the dots, within the header.
        let info = row.info.expect("its line");
        assert_eq!(info.loc.y, dots.loc.y + dots.size.h);
        assert_eq!(info.loc.y + info.size.h, row.rect.loc.y + row.rect.size.h);
        // Too narrow for the count, the dots stay and the count goes.
        let narrow = sidebar_layout_at(std::slice::from_ref(&ws), &[], SIDEBAR_MIN_WIDTH, d);
        assert_eq!(narrow.rows[0].stages.map(|r| r.loc.x), Some(dots.loc.x));
        assert_eq!(narrow.rows[0].repos, None);
    }

    #[test]
    fn the_features_rule_offers_to_start_a_feature() {
        use crate::WorkspaceKind;
        use crate::chrome::{Density, SidebarHit, WorkspaceView, sidebar_layout_at};
        let d = Density::Comfortable;
        let ws = WorkspaceView::new("api".into(), WorkspaceKind::Terminal, &[]);
        let plain = || sidebar_layout_at(std::slice::from_ref(&ws), &[], 200, d);
        let end = plain().max_scroll(0);
        let mid = |r: Rect| (r.loc.x as f64 + 8.0, r.loc.y as f64 + 8.0).into();
        // No feature yet: the heading shows, and counts toward scrolling.
        let empty = || {
            plain()
                .with_features(&[], 200, d)
                .with_feature_head(true, 0, 200)
        };
        let scrolled = empty().scrolled(4, 0);
        let empty = empty();
        assert!(empty.features.is_empty());
        let title = empty.features_title.expect("a heading");
        let plus = empty.features_plus.expect("a plus");
        assert_eq!(empty.hit(mid(plus)), Some(SidebarHit::NewFeature));
        assert_eq!(empty.hit(mid(title)), Some(SidebarHit::FeaturesTitle));
        assert!(empty.max_scroll(0) > end);
        // On the rule: just over the heading, and inside the sidebar.
        assert_eq!(plus.loc.y + plus.size.h, title.loc.y);
        assert!(plus.loc.x + plus.size.w <= 200);
        // The empty sidebar has only its hint: no project to start one in.
        let none = sidebar_layout_at(&[], &[], 200, d)
            .with_features(&[], 200, d)
            .with_feature_head(false, 0, 200);
        assert!(none.features_title.is_none() && none.features_plus.is_none());
        // It moves with the rows.
        let moved = scrolled.features_plus.expect("a plus");
        assert_eq!(moved.loc.y, plus.loc.y - 4);
    }

    #[test]
    fn the_features_heading_counts_what_waits_beside_the_label_only() {
        use crate::WorkspaceKind;
        use crate::chrome::{
            Density, SIDEBAR_MIN_WIDTH, SidebarHit, WorkspaceView, features_waiting,
            sidebar_layout_at,
        };
        let d = Density::Comfortable;
        let waits = FeatureCard {
            gate: true,
            ..FeatureCard::default()
        };
        let mut on_workspace = WorkspaceView::new("api".into(), WorkspaceKind::Terminal, &[]);
        on_workspace.feature = Some(waits.clone());
        let rows = [
            FeatureRowView {
                title: "a".into(),
                card: waits,
            },
            FeatureRowView {
                title: "b".into(),
                card: FeatureCard::default(),
            },
        ];
        let workspaces = [on_workspace];
        assert_eq!(features_waiting(&workspaces, &rows), 2);
        let layout = sidebar_layout_at(&workspaces, &[], 200, d)
            .with_features(&plain_rows(2), 200, d)
            .with_feature_head(true, 2, 200);
        let pill = layout.features_waiting.expect("a pill");
        let mid = (pill.loc.x as f64 + 2.0, pill.loc.y as f64 + 8.0).into();
        assert_eq!(layout.hit(mid), Some(SidebarHit::FeaturesWaiting));
        let quiet = sidebar_layout_at(&workspaces, &[], 200, d)
            .with_features(&plain_rows(2), 200, d)
            .with_feature_head(true, 0, 200);
        assert_eq!(quiet.features_waiting, None);
        let narrow = sidebar_layout_at(&workspaces, &[], SIDEBAR_MIN_WIDTH, d)
            .with_features(&plain_rows(2), SIDEBAR_MIN_WIDTH, d)
            .with_feature_head(true, 2, SIDEBAR_MIN_WIDTH);
        assert_eq!(narrow.features_waiting, None, "it never covers the label");
    }

    #[test]
    fn the_strip_of_agents_leaves_a_feature_cards_lines_alone() {
        use crate::agents::icons::AgentIcon;
        use crate::chrome::{Density, WorkspaceView, sidebar_layout_at};
        let mut ws = WorkspaceView::new("Bulk".into(), crate::WorkspaceKind::Terminal, &[]);
        ws.picks = vec![AgentIcon::Claude];
        ws.feature = Some(FeatureCard {
            marks: vec![NodeMark::Later; Stage::ALL.len()],
            ..FeatureCard::default()
        });
        let layout = sidebar_layout_at(std::slice::from_ref(&ws), &[], 200, Density::Comfortable);
        let (mut placed, height) = (layout, 600);
        placed.place_strips(0, height);
        let row = &placed.rows[0];
        let info = row.info.expect("its line");
        assert_eq!(
            row.picks.expect("its strip").loc.y,
            info.loc.y + info.size.h
        );
    }

    #[test]
    fn a_click_on_the_stage_dots_lands_on_the_nearest() {
        use crate::chrome::{Density, SidebarHit, WorkspaceView, sidebar_layout_at};
        let d = Density::Comfortable;
        let mut ws = WorkspaceView::new("Bulk".into(), crate::WorkspaceKind::Terminal, &[]);
        ws.feature = Some(FeatureCard {
            marks: vec![NodeMark::Later; Stage::ALL.len()],
            ..FeatureCard::default()
        });
        let layout = sidebar_layout_at(std::slice::from_ref(&ws), &[], 200, d)
            .with_features(&plain_rows(1), 200, d)
            .with_feature_head(true, 0, 200);
        let pitch = STAGE_DOT + STAGE_DOT_GAP;
        let on = |dots: Rect, k: i32| {
            let x = dots.loc.x + k * pitch + STAGE_DOT / 2;
            (x as f64, (dots.loc.y + dots.size.h / 2) as f64).into()
        };
        let dots = layout.rows[0].stages.expect("its dots");
        for k in 0..Stage::ALL.len() {
            let hit = layout.hit(on(dots, k as i32));
            assert_eq!(hit, Some(SidebarHit::Stage(0, k)));
            assert_eq!(hit.and_then(SidebarHit::row), Some(0));
        }
        // A row's dots light the row, and its other parts stay the row.
        let row = layout.features[0];
        let dots = feature_row_dots(row);
        for k in 0..Stage::ALL.len() {
            let hit = layout.hit(on(dots, k as i32)).expect("a dot");
            assert_eq!(hit, SidebarHit::FeatureDot(0, k));
            assert_eq!(hit.pill(), SidebarHit::Feature(0));
        }
        let title = (row.loc.x as f64 + 40.0, row.loc.y as f64 + 4.0).into();
        assert_eq!(layout.hit(title), Some(SidebarHit::Feature(0)));
    }

    #[test]
    fn a_feature_card_only_counts_several_repositories() {
        let card = |repos| FeatureCard {
            repos,
            ..FeatureCard::default()
        };
        assert!(!card(1).shows_repos());
        assert!(card(2).shows_repos());
    }

    #[test]
    fn a_feature_card_reads_on_the_panels_in_both_themes() {
        use crate::chrome::{mix, sidebar::ACTIVE_TINT};
        let tones = [
            CardTone::Idle,
            CardTone::Working,
            CardTone::Waits,
            CardTone::Failed,
        ];
        for p in [&ONE_DARK, &ONE_LIGHT] {
            let active = mix(p.panel, p.selected, ACTIVE_TINT);
            for tone in tones {
                for ground in [p.panel, p.element, active] {
                    let mark = contrast(tone.mark_color(p), ground);
                    assert!(mark >= 3.0, "{tone:?} mark at {mark:.2}:1");
                    let text = contrast(tone.text_color(p), ground);
                    assert!(text >= 4.5, "{tone:?} text at {text:.2}:1");
                }
            }
        }
    }

    #[test]
    fn the_dot_of_the_stage_a_feature_is_at_is_the_big_target() {
        use crate::chrome::{Density, SidebarHit, sidebar_layout_at};
        let d = Density::Comfortable;
        let rows = [FeatureRowView {
            title: "A feature".into(),
            card: FeatureCard {
                marks: vec![NodeMark::Later; Stage::ALL.len()],
                stage: Some(Stage::Build),
                ..FeatureCard::default()
            },
        }];
        let big = rows[0].card.big_dot().expect("a stage");
        let layout = sidebar_layout_at(&[], &[], 200, d).with_features(&rows, 200, d);
        let dots = feature_row_dots(layout.features[0]);
        // Every dot takes a click anywhere on it, past the big one too.
        for k in 0..Stage::ALL.len() {
            let r = stage_dot_rect(dots, Some(big), k);
            for x in [r.loc.x, r.loc.x + r.size.w - 1] {
                let at = (x as f64, (dots.loc.y + dots.size.h / 2) as f64).into();
                assert_eq!(layout.hit(at), Some(SidebarHit::FeatureDot(0, k)));
            }
        }
        // It fits its line, and is much wider than the others.
        let r = stage_dot_rect(dots, Some(big), big);
        assert_eq!((r.size.w, r.size.h), (STAGE_DOT_BIG, STAGE_DOT_BIG));
        assert!(r.loc.y >= dots.loc.y && r.loc.y + r.size.h <= dots.loc.y + dots.size.h);
        let last = stage_dot_rect(dots, Some(big), Stage::ALL.len() - 1);
        assert_eq!(last.loc.x + last.size.w, dots.loc.x + dots.size.w);
    }

    #[test]
    fn only_the_dot_of_a_stage_that_runs_blinks() {
        use crate::chrome::{Density, SidebarView, WorkspaceView, sidebar_layout_at};
        let d = Density::Comfortable;
        let card = |tone| FeatureCard {
            marks: vec![NodeMark::Later; Stage::ALL.len()],
            stage: Some(Stage::Verify),
            tone,
            ..FeatureCard::default()
        };
        // On a row and on a feature workspace's header alike.
        let view = |tone: CardTone| {
            let mut ws = WorkspaceView::new("Bulk".into(), crate::WorkspaceKind::Terminal, &[]);
            ws.feature = Some(card(tone));
            SidebarView {
                workspaces: vec![ws],
                agents: Vec::new(),
                active: None,
                project: None,
                header_lit: false,
                features: vec![FeatureRowView {
                    title: "Row".into(),
                    card: card(tone),
                }],
                state: Default::default(),
            }
        };
        let blinkers =
            |view: &SidebarView| {
                let layout = sidebar_layout_at(&view.workspaces, &view.agents, 200, d)
                    .with_features(&view.features, 200, d);
                let rects = crate::chrome::sidebar_stage_blinkers(view, &layout);
                (layout, rects)
            };
        for tone in [CardTone::Idle, CardTone::Waits, CardTone::Failed] {
            let view = view(tone);
            assert!(blinkers(&view).1.is_empty(), "{tone:?}");
            assert!(!view.moves(), "{tone:?}");
        }
        let view = view(CardTone::Working);
        assert!(view.moves(), "the frames keep coming for the blink");
        let (layout, rects) = blinkers(&view);
        let k = Stage::ALL.iter().position(|s| *s == Stage::Verify);
        let header = layout.rows[0].stages.expect("its dots");
        assert_eq!(
            rects,
            vec![
                stage_dot_rect(header, k, k.unwrap()),
                stage_dot_rect(feature_row_dots(layout.features[0]), k, k.unwrap()),
            ]
        );
        // Every stage done: no stage to be big or to blink.
        let done = FeatureCard {
            marks: vec![NodeMark::Done; Stage::ALL.len()],
            tone: CardTone::Working,
            ..FeatureCard::default()
        };
        assert_eq!((done.big_dot(), done.running_dot()), (None, None));
        // Turned back, the dots follow the rail: the one it pulses is big
        // and blinks, not the stage that sent the work back.
        let mut marks = vec![NodeMark::Later; Stage::ALL.len()];
        let at = |stage| Stage::ALL.iter().position(|s| *s == stage).unwrap();
        let (build, review) = (at(Stage::Build), at(Stage::AiReview));
        marks[build] = NodeMark::Fixing;
        marks[review] = NodeMark::Paused;
        let fixing = FeatureCard {
            marks: marks.clone(),
            stage: Some(Stage::AiReview),
            tone: CardTone::Failed,
            ..FeatureCard::default()
        };
        assert_eq!(
            (fixing.big_dot(), fixing.running_dot()),
            (Some(build), Some(build))
        );
        marks[build] = NodeMark::Current;
        marks[review] = NodeMark::Paused;
        let cleared = FeatureCard {
            marks: marks.clone(),
            stage: Some(Stage::AiReview),
            tone: CardTone::Working,
            ..FeatureCard::default()
        };
        assert_eq!(
            (cleared.big_dot(), cleared.running_dot()),
            (Some(build), Some(build))
        );
        // At rest, waiting on the stage that asked: that one stays big.
        marks[build] = NodeMark::Ran;
        marks[review] = NodeMark::Waiting;
        let waits = FeatureCard {
            marks,
            stage: Some(Stage::AiReview),
            tone: CardTone::Waits,
            ..FeatureCard::default()
        };
        assert_eq!((waits.big_dot(), waits.running_dot()), (Some(review), None));
    }

    #[test]
    fn stage_marks_read_on_the_panels_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT, &ONE_LIGHT_PAGE] {
            for mark in [
                NodeMark::Done,
                NodeMark::Current,
                NodeMark::Later,
                NodeMark::Stale,
                NodeMark::Waiting,
                NodeMark::Fixing,
                NodeMark::Ran,
                NodeMark::Paused,
            ] {
                for ground in [p.panel, p.elevated, p.selected] {
                    let ratio = contrast(mark.dot_color(p), ground);
                    assert!(ratio >= 3.0, "{mark:?} at {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn the_ship_check_reads_on_the_panels_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT, &ONE_LIGHT_PAGE] {
            for tone in [CheckTone::Blocker, CheckTone::Ready, CheckTone::Note] {
                for ground in [p.panel, p.elevated] {
                    let ratio = contrast(tone.color(p), ground);
                    assert!(ratio >= 4.5, "{tone:?} at {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn a_waiting_agent_cards_words_read_on_its_tint_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT_PAGE] {
            let ground = cards::waits_ground(p);
            for (what, colour) in [("status", p.warning), ("name and tail", p.text)] {
                let ratio = contrast(colour, ground);
                assert!(ratio >= 4.5, "{what} at {ratio:.2}:1");
            }
            let ratio = contrast(p.warning, p.background);
            assert!(ratio >= 3.0, "frame at {ratio:.2}:1");
        }
    }

    #[test]
    fn a_checks_dot_and_output_read_on_its_card_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT_PAGE] {
            for tag in [
                FindingTag::Passed,
                FindingTag::Failed,
                FindingTag::Running,
                FindingTag::Queued,
                FindingTag::Stopped,
                FindingTag::NotRun,
                FindingTag::Skipped,
            ] {
                let dot = tag.dot().expect("a check has a dot");
                let ratio = contrast(dot.color(p), p.background);
                assert!(ratio >= 3.0, "{tag:?} at {ratio:.2}:1");
            }
            let ground = mix(p.background, p.text, OUTPUT_GROUND);
            let ratio = contrast(p.text, ground);
            assert!(ratio >= 4.5, "output at {ratio:.2}:1");
        }
    }

    // ---------------------------------------------------------- feature tab

    /// The golden fixture: Build running, three repositories, the second
    /// of two features.
    fn tab_view() -> FeatureTabView {
        crate::chrome::golden::feature_tab()
    }

    #[test]
    fn a_review_on_the_page_takes_all_under_the_rail() {
        let mut view = super::super::golden::feature_tab();
        let plain = tab_at(&view, 1180);
        assert!(plain.review.is_none());
        view.review_page = true;
        view.hints.clear();
        let l = tab_at(&view, 1180);
        let review = l.review.expect("the review's place");
        // Under the rail, over all the rest of the tab.
        let rail_end = l.nodes.iter().map(|n| n.loc.y + n.size.h).max().unwrap();
        assert!(review.loc.y >= rail_end);
        assert_eq!(review.size.w, 1180);
        assert_eq!(review.loc.y + review.size.h, l.frame.loc.y + l.frame.size.h);
        // No columns under it; the repositories over it, as on every page.
        assert!(l.columns.iter().all(Option::is_none));
        assert!(l.strip.size.h > 0 && l.repos_toggle.size.w > 0);
        assert!(review.loc.y >= l.strip.loc.y + l.strip.size.h);
        assert_eq!(
            l.hit(&view, centre(l.repos[0])),
            Some(FeatureTabHit::Repo(0))
        );
        // The rail still works.
        assert_eq!(
            l.hit(&view, centre(l.nodes[2])),
            Some(FeatureTabHit::Node(2))
        );
        // Its page has its bar too, between the switch and the review, with
        // the review's buttons: not on the switch's row.
        view.review_switch = Some(ReviewSwitch {
            view: ReviewView::Code,
            files: None,
            fixes: String::new(),
            next: None,
            buttons: vec![ReviewButton {
                button: crate::chrome::ReposButton::Approve,
                label: "Approve".into(),
                style: ButtonStyle::Primary,
                key: String::new(),
                disabled: None,
            }],
            picks: Vec::new(),
            model: None,
            effort: None,
        });
        let l = tab_at(&view, 1180);
        let spots = l.review_switch.as_ref().unwrap();
        // The switch under the repositories.
        assert!(spots.track.loc.y >= l.strip.loc.y + l.strip.size.h);
        let approve = spots.buttons[0].expect("room for it");
        assert!(l.page_bar.contains_rect(approve));
        assert!(l.page_bar.loc.y >= spots.track.loc.y + spots.track.size.h);
        assert!(l.review.unwrap().loc.y >= l.page_bar.loc.y + l.page_bar.size.h);
        assert!(l.bar_buttons.is_empty());
        assert_eq!(
            l.hit(&view, centre(approve)),
            Some(FeatureTabHit::ReviewButton(0))
        );
        // The agent fixes go to, left of the buttons, as on the fixes' view.
        let chip = |name: &str, lit, off| AgentChip {
            icon: crate::agents::icons::AgentIcon::from_agent(name),
            name: name.into(),
            lit,
            off,
        };
        let switch = view.review_switch.as_mut().unwrap();
        switch.picks = vec![
            chip("Claude Code", true, false),
            chip("Cursor", false, true),
        ];
        switch.model = Some("Model: default".into());
        switch.effort = Some("Effort: high".into());
        for w in [1180, 860] {
            let l = tab_at(&view, w);
            let spots = l.review_switch.as_ref().unwrap();
            let approve = spots.buttons[0].expect("room for it");
            let (track, chips) = spots.picks.clone().expect("room for the chips");
            let model = spots.model.expect("room for the model");
            assert!(l.page_bar.contains_rect(track), "{w}");
            assert!(track.loc.x + track.size.w <= model.loc.x, "{w}");
            assert!(model.loc.x + model.size.w <= approve.loc.x, "{w}");
            let effort = spots.effort.expect("room for the effort");
            assert!(model.loc.x + model.size.w < effort.loc.x, "{w}");
            assert!(effort.loc.x + effort.size.w <= approve.loc.x, "{w}");
            assert_eq!(
                l.hit(&view, centre(effort)),
                Some(FeatureTabHit::AgentEffort(Stage::Build))
            );
            let bar_title = l.bar_title.loc.x + l.bar_title.size.w;
            assert!(track.loc.x >= bar_title, "{w}");
            assert_eq!(
                l.hit(&view, centre(chips[0])),
                Some(FeatureTabHit::AgentPick(Stage::Build, 0))
            );
            assert_eq!(
                l.hit(&view, centre(chips[1])),
                Some(FeatureTabHit::AgentPickOff(Stage::Build, 1))
            );
            assert_eq!(
                l.hit(&view, centre(model)),
                Some(FeatureTabHit::AgentModel(Stage::Build))
            );
        }
    }

    /// The viewed stage stands on a band in `selected` with the accent's
    /// bar on the rule; no other stage does.
    #[test]
    fn the_viewed_stage_has_a_band_and_a_bar() {
        let painter = crate::chrome::Painter::new();
        let p = crate::chrome::Theme::Dark.palette();
        let view = tab_view();
        let l = tab_at(&view, 1180);
        let mut c = Canvas::new((1180, 900).into());
        c.fill(0, 0, c.w, c.h, p.background);
        painter.tab_head(&mut c, &view, &l, 1.0, p);
        let at = |x: i32, y: i32| {
            let i = ((y * c.w + x) * 4) as usize;
            [c.px[i + 2], c.px[i + 1], c.px[i]]
        };
        let viewed = view.rail.iter().position(|n| n.selected).unwrap();
        let other = (viewed + 1) % l.nodes.len();
        // Beside the node, clear of the connector, and on the rule.
        let beside = |slot: Rect| (slot.loc.x + 6, slot.loc.y + 3);
        let rule = l.nodes[0].loc.y + l.nodes[0].size.h + RAIL_GAP;
        let (x, y) = beside(l.nodes[viewed]);
        assert_eq!(at(x, y), p.selected);
        assert_eq!(at(x, rule), p.accent);
        let (x, y) = beside(l.nodes[other]);
        assert_eq!(at(x, y), p.background);
        assert_ne!(at(x, rule), p.accent);
    }

    fn tab_at(view: &FeatureTabView, w: i32) -> FeatureTabLayout {
        feature_tab_layout(view, Rectangle::from_size((w, 900).into()))
    }

    fn centre(r: Rect) -> Point<i32, Logical> {
        (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2).into()
    }

    #[test]
    fn the_tab_drops_columns_as_it_narrows() {
        let view = tab_view();
        let wide = tab_at(&view, 1920);
        assert!(wide.columns[TabColumn::Page as usize].is_some());
        assert!(wide.columns[TabColumn::Activity as usize].is_some());
        assert!(!wide.compact);
        let at = tab_at(&view, ACTIVITY_BELOW);
        assert!(at.columns[TabColumn::Activity as usize].is_some());
        let under = tab_at(&view, ACTIVITY_BELOW - 1);
        assert!(under.columns[TabColumn::Activity as usize].is_none());
        assert!(!under.compact);
        assert!(tab_at(&view, COMPACT_BUTTONS_BELOW - 1).compact);
        // The repositories are a line on every width, until they unfold.
        for w in [800, ACTIVITY_BELOW, 1920] {
            let l = tab_at(&view, w);
            assert!(l.columns[TabColumn::Repos as usize].is_none());
            assert!(l.strip.size.w > 0 && l.repos_toggle.size.w > 0);
        }
        // The page keeps its room beside the activity.
        const PAGE_MIN_W: i32 = 420;
        let page = tab_at(&view, ACTIVITY_BELOW).columns[TabColumn::Page as usize].unwrap();
        assert!(page.size.w >= PAGE_MIN_W, "{}", page.size.w);
    }

    /// `tab_view` with its repositories' rows unfolded.
    fn unfolded() -> FeatureTabView {
        let mut view = tab_view();
        view.expanded = true;
        view
    }

    #[test]
    fn the_rows_unfold_across_the_tab_over_the_page() {
        let view = unfolded();
        let l = tab_at(&view, 1920);
        let card = l.columns[TabColumn::Repos as usize].unwrap();
        let page = l.columns[TabColumn::Page as usize].unwrap();
        let activity = l.columns[TabColumn::Activity as usize].unwrap();
        assert_eq!(card.size.w, l.strip.size.w);
        assert!(card.loc.y >= l.strip.loc.y + l.strip.size.h);
        // The page's bar stays right over the page, under the card.
        assert!(l.page_bar.loc.y >= card.loc.y + card.size.h);
        assert!(page.loc.y >= l.page_bar.loc.y + l.page_bar.size.h);
        assert_eq!(page.loc.y, activity.loc.y);
        // Folded, the bar starts where the card did.
        let folded = tab_at(&tab_view(), 1920);
        assert_eq!(folded.page_bar.loc.y, card.loc.y);
        // The rows don't chip: the strip only holds its toggle.
        assert!(l.more_repos.is_empty());
        assert_eq!(
            l.hit(&view, centre(l.repos_toggle)),
            Some(FeatureTabHit::ToggleRepos)
        );
    }

    #[test]
    fn many_rows_stop_at_their_share_of_the_body_and_scroll() {
        let mut view = unfolded();
        let row = view.repos[0].clone();
        view.repos = vec![row; 40];
        let l = tab_at(&view, 1920);
        let card = l.columns[TabColumn::Repos as usize].unwrap();
        let body = l.hints.loc.y - 4 - card.loc.y;
        assert!(card.size.h <= body * REPOS_CARD_SHARE / 100 + 1);
        assert!(l.scroll_room(TabColumn::Repos) > 0);
        let page = l.columns[TabColumn::Page as usize].unwrap();
        assert!(page.size.h > 100, "{}", page.size.h);
    }

    #[test]
    fn a_rows_buttons_line_up_and_each_hits() {
        let mut view = unfolded();
        view.repos[0].buttons = vec!["Context"];
        view.repos[1].buttons = vec!["Feature", "Context"];
        view.repos[1].remove = false;
        let l = tab_at(&view, 1000);
        let (one, two) = (&l.repo_buttons[0], &l.repo_buttons[1]);
        assert_eq!(one[0].loc.x + one[0].size.w, two[1].loc.x + two[1].size.w);
        assert!(two[0].loc.x + two[0].size.w <= two[1].loc.x);
        assert_eq!(
            l.hit(&view, centre(two[0])),
            Some(FeatureTabHit::RepoButton(1, 0))
        );
        assert_eq!(
            l.hit(&view, centre(two[1])),
            Some(FeatureTabHit::RepoButton(1, 1))
        );
        let remove = l.repo_removes[0].unwrap();
        assert_eq!(
            l.hit(&view, centre(remove)),
            Some(FeatureTabHit::RepoRemove(0))
        );
        assert!(l.repo_removes[1].is_none());
        // A row too narrow for them keeps none, and no overlap.
        let thin = tab_at(&view, 200);
        assert!(thin.repo_buttons[1].iter().all(|b| b.size.w == 0));
    }

    #[test]
    fn the_context_dot_differs_from_the_quiet_one() {
        let painter = crate::chrome::Painter::new();
        let spot: Rect = Rectangle::from_size((REPO_DOT, REPO_DOT).into());
        let pixels = |kind: RepoKind| {
            let mut c = Canvas::new(physical((REPO_DOT, REPO_DOT).into(), 2.0));
            let p = crate::chrome::Theme::Dark.palette();
            c.fill(0, 0, c.w, c.h, p.panel);
            let mut row = tab_view().repos[0].clone();
            row.kind = kind;
            painter.repo_dot(&mut c, spot, &row, 2.0, p);
            c.px.to_vec()
        };
        assert_ne!(pixels(RepoKind::Context), pixels(RepoKind::Other));
        assert_ne!(pixels(RepoKind::Active), pixels(RepoKind::Other));
    }

    #[test]
    fn the_tab_parts_stay_inside_and_apart() {
        let view = tab_view();
        for w in [700, 860, 999, 1000, 1179, 1180, 1920] {
            let l = tab_at(&view, w);
            let inside = |r: Rect| r.loc.x >= 0 && r.loc.x + r.size.w <= w && r.loc.y >= 0;
            assert!(l.buttons.iter().all(|b| inside(*b)), "{w}");
            assert!(l.nodes.iter().all(|n| inside(*n)), "{w}");
            let (_, prev, next) = l.switch.unwrap();
            assert!(prev.loc.x + prev.size.w <= next.loc.x, "{w}");
            assert!(next.loc.x + next.size.w <= l.buttons[0].loc.x, "{w}");
            assert!(l.title.loc.x + l.title.size.w <= prev.loc.x, "{w}");
            for pair in l.nodes.windows(2) {
                assert!(pair[0].loc.x + pair[0].size.w <= pair[1].loc.x, "{w}");
            }
            let body = l.nodes[0].loc.y + l.nodes[0].size.h;
            for column in l.columns.iter().flatten() {
                assert!(column.loc.y > body && column.loc.y + column.size.h <= l.hints.loc.y);
            }
        }
    }

    #[test]
    fn the_tab_hits_what_is_under_the_pointer() {
        let mut view = tab_view();
        let l = tab_at(&view, 1920);
        let hit = |l: &FeatureTabLayout, v: &FeatureTabView, r: Rect| l.hit(v, centre(r));
        let (_, prev, next) = l.switch.unwrap();
        assert_eq!(hit(&l, &view, prev), Some(FeatureTabHit::Prev));
        assert_eq!(hit(&l, &view, next), Some(FeatureTabHit::Next));
        for (i, b) in l.buttons.iter().enumerate() {
            assert_eq!(hit(&l, &view, *b), Some(FeatureTabHit::Button(i)));
        }
        // One `⋯` button, opening the menu of rare actions.
        assert_eq!(l.buttons.len(), 1);
        // A feature another machine writes has no menu, its page nothing rare.
        let mut seen = view.clone();
        seen.remove = "";
        seen.page.menu.clear();
        assert!(tab_at(&seen, 1920).buttons.is_empty());
        // The page's primary sits last on the page's bar, over its column,
        // and stays there however far the page is scrolled.
        let mut lead = view.clone();
        lead.page.primary = Some(0);
        let led = tab_at(&lead, 1920);
        let (i, primary) = *led.bar_buttons.last().expect("on the bar");
        assert_eq!(i, 0);
        assert!(led.page_bar.contains_rect(primary));
        let page = led.columns[TabColumn::Page as usize].unwrap();
        assert!(led.page_bar.loc.y + led.page_bar.size.h <= page.loc.y);
        assert!(led.page_bar.loc.y > led.strip.loc.y);
        assert!(led.bar_title.loc.x + led.bar_title.size.w < primary.loc.x);
        assert!(led.page_buttons[0].is_none(), "not on the page too");
        assert_eq!(
            hit(&led, &lead, primary),
            Some(FeatureTabHit::PageButton(0))
        );
        lead.scroll[TabColumn::Page as usize] = 4000.0;
        assert_eq!(tab_at(&lead, 1920).bar_buttons, led.bar_buttons);
        assert_eq!(
            hit(&tab_at(&lead, 1920), &lead, primary),
            Some(FeatureTabHit::PageButton(0))
        );
        for (i, n) in l.nodes.iter().enumerate() {
            assert_eq!(hit(&l, &view, *n), Some(FeatureTabHit::Node(i)));
        }
        // What no card holds is on the bar too.
        let (i, first) = l.bar_buttons[0];
        assert_eq!(hit(&l, &view, first), Some(FeatureTabHit::PageButton(i)));
        let (i, spot) = l.hint_spots[0];
        assert_eq!(hit(&l, &view, spot), Some(FeatureTabHit::Hint(i)));
        let page = l.columns[TabColumn::Page as usize].unwrap();
        let empty = (page.loc.x + page.size.w / 2, page.loc.y + page.size.h - 10).into();
        assert_eq!(
            l.hit(&view, empty),
            Some(FeatureTabHit::Column(TabColumn::Page))
        );
        assert_eq!(l.column_at(empty), Some(TabColumn::Page));
        assert_eq!(
            l.hit(&view, (4, l.hints.loc.y - 2).into()),
            Some(FeatureTabHit::Tab)
        );
        assert_eq!(l.hit(&view, (-4, 4).into()), None);
        // The Show agent button in the agent card counts as the page's too.
        let agent = l.page_buttons[2].unwrap();
        assert_eq!(hit(&l, &view, agent), Some(FeatureTabHit::PageButton(2)));
        // Scrolled, a card's button sits higher by as much; the bar's stays.
        view.scroll[TabColumn::Page as usize] = 20.0;
        let lifted = (centre(agent).x, centre(agent).y - 20).into();
        assert_eq!(l.hit(&view, lifted), Some(FeatureTabHit::PageButton(2)));
        assert_eq!(hit(&l, &view, first), Some(FeatureTabHit::PageButton(i)));
        view.scroll = [0.0; 3];
    }

    #[test]
    fn the_narrow_tab_hits_its_repository_chips() {
        let mut view = tab_view();
        view.repo = 2;
        let l = tab_at(&view, 860);
        let chip = l.repos[1];
        assert_eq!(l.hit(&view, centre(chip)), Some(FeatureTabHit::Repo(1)));
        // Folded it only informs: no button, no ×.
        assert!(l.repo_buttons.iter().all(|b| b.is_empty()));
        assert!(l.repo_removes.iter().all(|r| r.is_none()));
        assert_eq!(
            l.hit(&view, centre(l.repos_toggle)),
            Some(FeatureTabHit::ToggleRepos)
        );
    }

    #[test]
    fn the_selected_repository_scrolls_into_view() {
        let mut view = unfolded();
        let row = view.repos[1].clone();
        view.repos = (0..30)
            .map(|i| FeatureRepoRow {
                name: format!("repo-{i}"),
                ..row.clone()
            })
            .collect();
        let l = tab_at(&view, 1920);
        let place = l.columns[TabColumn::Repos as usize].unwrap();
        let room = f64::from(l.scroll_room(TabColumn::Repos));
        assert!(room > 0.0);
        let shows = |i: usize, down: f64| {
            let r = l.repos[i];
            let top = f64::from(r.loc.y) - down;
            top >= f64::from(place.loc.y)
                && top + f64::from(r.size.h) <= f64::from(place.loc.y + place.size.h)
        };
        // One showing stays where it is; the first goes to the top.
        assert_eq!(l.reveal_repo(1, 0.0), Some(0.0));
        assert_eq!(l.reveal_repo(0, 40.0), Some(0.0));
        // One below comes up to the bottom, one above down to the top.
        let down = l.reveal_repo(20, 0.0).unwrap();
        assert!(down > 0.0 && shows(20, down) && !shows(20, down - 20.0));
        let up = l.reveal_repo(5, room).unwrap();
        assert!(up < room && shows(5, up) && !shows(5, up + 20.0));
        // The last lands at the end, no further.
        assert_eq!(l.reveal_repo(29, 0.0), Some(room));
        // Folded chips have no column to scroll.
        view.expanded = false;
        assert_eq!(tab_at(&view, 1920).reveal_repo(20, 0.0), None);
    }

    #[test]
    fn long_columns_scroll_by_what_does_not_show() {
        // A 1080p output's height, where the page fits whole.
        let tab_at = |view: &FeatureTabView, w: i32| {
            feature_tab_layout(view, Rectangle::from_size((w, 1080).into()))
        };
        let mut view = tab_view();
        assert_eq!(tab_at(&view, 1920).scroll_room(TabColumn::Page), 0);
        let row = view.activity[0].clone();
        view.activity = (0..200).map(|_| row.clone()).collect();
        let l = tab_at(&view, 1920);
        let shown = l.columns[TabColumn::Activity as usize].unwrap().size.h;
        let room = l.scroll_room(TabColumn::Activity);
        assert!(room > 0);
        assert_eq!(room, l.content[TabColumn::Activity as usize] - shown);
        assert!(l.thumb(TabColumn::Activity, 0.0).is_some());
        assert_eq!(l.scroll_room(TabColumn::Page), 0);
        // Under ACTIVITY_BELOW the rows go to the page, and it scrolls.
        let narrow = tab_at(&view, 1000);
        assert_eq!(narrow.scroll_room(TabColumn::Activity), 0);
        assert!(
            narrow.scroll_room(TabColumn::Page) > room,
            "{} vs {room}, page {}",
            narrow.scroll_room(TabColumn::Page),
            narrow.content[TabColumn::Page as usize]
        );
    }

    /// `view`'s page carrying `blocks` as its file.
    fn with_doc(mut view: FeatureTabView, blocks: Vec<DocBlock>) -> FeatureTabView {
        view.page.sections.push(PageSection::Doc {
            name: "brief.md".to_owned(),
            blocks: Arc::new(blocks),
            here: false,
        });
        view
    }

    /// "Copy" on a file's code block is hit as that block's, and copies its
    /// lines.
    #[test]
    fn a_code_blocks_copy_is_hit_for_its_lines() {
        let mut view = tab_view();
        view.page.sections.clear();
        let blocks = crate::text::markdown::blocks("```sh\ncargo build\ncargo test\n```\n");
        let view = with_doc(view, blocks);
        let l = tab_at(&view, 1200);
        let (k, (r, _)) = (l.pieces[TabColumn::Page as usize].iter().enumerate())
            .find(|(_, (_, p))| matches!(p, Piece::Doc(DocPiece::CodeHead { .. })))
            .expect("the block's head");
        let hit = l.hit(&view, centre(doc_layout::copy_spot(*r)));
        assert_eq!(hit, Some(FeatureTabHit::CopyCode(k)));
        assert_eq!(l.code_text(k), Some("cargo build\ncargo test"));
        // Its language's side copies nothing.
        let left = Point::from((r.loc.x + 2, r.loc.y + r.size.h / 2));
        assert_ne!(l.hit(&view, left), Some(FeatureTabHit::CopyCode(k)));
    }

    #[test]
    fn a_code_blocks_lines_select_as_text() {
        let mut view = tab_view();
        view.page.sections.clear();
        let blocks = crate::text::markdown::blocks("```sh\ncargo build\ncargo test\n```\n");
        let mut view = with_doc(view, blocks);
        let l = tab_at(&view, 1200);
        let line = (0..l.texts.len())
            .find(|&n| l.line_text(n) == Some("cargo build"))
            .expect("the block's first line");
        assert_eq!(l.line_text(line + 1), Some("cargo test"));
        // Its text starts past the block's room; a press in that room picks its first char.
        let r = l.pieces[TabColumn::Page as usize][l.texts[line].piece].0;
        let x = r.loc.x + DOC_CODE_PAD;
        let at = |x: i32| l.text_at(&view, (x, r.loc.y + r.size.h / 2).into(), false);
        assert_eq!(at(x + 1), Some(TextSpot { line, ch: 0 }));
        assert_eq!(at(x - DOC_CODE_PAD / 2).map(|s| s.ch), Some(0));
        let (from, to) = (
            TextSpot { line, ch: 6 },
            TextSpot {
                line: line + 1,
                ch: 8,
            },
        );
        view.marks.pick = Some(TextPick {
            anchor: from,
            cursor: to,
            said: ["cargo build".into(), "cargo test".into()],
        });
        assert_eq!(l.picked_text(&view).as_deref(), Some("build\ncargo te"));
        // Each pick's ground paints over its line's code ground, under its text.
        let laid = tab_at(&view, 1200);
        let pieces = &laid.pieces[TabColumn::Page as usize];
        let picked: Vec<usize> = (pieces.iter().enumerate())
            .filter(|(_, (_, p))| matches!(p, Piece::Picked { code: true, .. }))
            .map(|(k, _)| k)
            .collect();
        assert_eq!(picked.len(), 2);
        for k in picked {
            assert!(matches!(pieces[k - 1].1, Piece::Doc(DocPiece::CodeFill)));
            assert!(matches!(
                pieces[k + 1].1,
                Piece::Doc(DocPiece::CodeLine(..))
            ));
        }
    }

    fn says(piece: &Piece, what: &str) -> bool {
        matches!(piece, Piece::Doc(DocPiece::Text { text, .. }) if text == what)
    }

    /// The file goes last wherever it is put; on a narrow tab, under the
    /// activity that came in beside it, with its name over it.
    #[test]
    fn a_file_reads_under_all_else_on_its_page() {
        let blocks = vec![DocBlock::Para("the-doc-text".into())];
        let view = with_doc(tab_view(), blocks);
        let page = TabColumn::Page as usize;
        let place = |l: &FeatureTabLayout, what: &dyn Fn(&Piece) -> bool| {
            (l.pieces[page].iter()).position(|(_, piece)| what(piece))
        };
        let wide = tab_at(&view, 1920);
        let text = place(&wide, &|p| says(p, "the-doc-text")).expect("its text");
        assert_eq!(text, wide.pieces[page].len() - 1);
        assert!(!(wide.pieces[page].iter()).any(|(_, p)| *p == Piece::Caption("BRIEF.MD".into())));
        let narrow = tab_at(&view, ACTIVITY_BELOW - 1);
        let text = place(&narrow, &|p| says(p, "the-doc-text")).expect("its text");
        assert_eq!(text, narrow.pieces[page].len() - 1);
        let caption = place(&narrow, &|p| *p == Piece::Caption("BRIEF.MD".into()));
        assert_eq!(caption, Some(text - 1));
        let activity = place(&narrow, &|p| *p == Piece::Caption("ACTIVITY".into()));
        assert!(activity.expect("its activity") < text - 1);
    }

    fn running_view() -> FeatureTabView {
        let mut view = tab_view();
        let row = |word, steps, buttons: Vec<&'static str>, node| RunningRow {
            word,
            what: "api: npm ci".into(),
            steps,
            took: "0:41".into(),
            buttons,
            node,
        };
        view.running = vec![
            row("setting up", Some((2, 3)), vec!["Log"], Some(3)),
            row("code graph", None, Vec::new(), None),
        ];
        view.running_more = 1;
        view
    }

    /// Work running gets a card under the rail, which stays put;
    /// a row goes to its stage's page and its buttons press; ticking time
    /// draws neither the head nor a running check's card again.
    #[test]
    fn work_running_shows_under_the_rail() {
        use crate::chrome::Theme;
        use std::time::{Duration, Instant};
        let view = running_view();
        let (plain, l) = (tab_at(&tab_view(), 1920), tab_at(&view, 1920));
        let card = l.running_card.expect("a card while work runs");
        assert!(plain.running_card.is_none() && plain.running.is_empty());
        assert_eq!(
            card.size.h,
            3 * run_row() + 2 * RUN_PAD,
            "two rows and the count"
        );
        assert!(
            card.loc.y >= l.nodes[0].loc.y + l.nodes[0].size.h,
            "it goes under the rail"
        );
        assert_eq!(l.nodes[0].loc.y, plain.nodes[0].loc.y, "the rail stays");
        assert!(l.running_more.is_some());
        let first = &l.running[0];
        assert!(first.bar.is_some() && l.running[1].bar.is_none());
        assert!(first.what.loc.x + first.what.size.w <= first.bar.unwrap().0.loc.x);
        assert_eq!(
            l.hit(&view, centre(first.word)),
            Some(FeatureTabHit::Running(0))
        );
        assert_eq!(
            l.hit(&view, centre(first.buttons[0])),
            Some(FeatureTabHit::RunningButton(0, 0))
        );
        // The graph shows on no page: its row goes nowhere.
        assert_eq!(
            l.hit(&view, centre(l.running[1].word)),
            Some(FeatureTabHit::Tab)
        );

        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((1920, 900).into());
        let mut layers = FeatureTabLayers::default();
        let t0 = Instant::now();
        let mut step = |view: &FeatureTabView, k: u64| {
            let before = layers.drawn.get();
            let parts = layers.parts(
                Some(view.clone()),
                area,
                Theme::Dark,
                1.0,
                t0 + Duration::from_millis(k),
                &painter,
                0.5,
                None,
            );
            (layers.drawn.get() - before, parts)
        };
        step(&view, 0);
        step(&view, 300);
        // The spinners and the sweep move over the slices: none drawn again.
        let (drawn, parts) = step(&view, 600);
        assert_eq!(drawn, 0);
        // Counted by their sizes: the card under the rail moves the columns
        // down, so fewer of the page's bands show than without it.
        let spin = first.spinner.size;
        let moving = |parts: &[crate::chrome::layers::Part]| {
            let spinners = parts.iter().filter(|p| p.size == spin).count();
            let sweeps = parts.iter().filter(|p| p.size.h == SWEEP_H).count();
            (spinners, sweeps)
        };
        assert_eq!(moving(&parts), (2, 1), "two spinners and the sweep");
        assert_eq!(moving(&step(&tab_view(), 900).1), (0, 0));
        // A running check's card, its clock over it as the head's are.
        let mut view = view;
        view.page.sections.push(PageSection::Finding(FindingCard {
            sheet: None,
            tag: FindingTag::Running,
            title: "cargo test".into(),
            state: "took 2m 3s last run".into(),
            place: "here".into(),
            body: String::new(),
            preview: vec!["compiling".into()],
            fix: String::new(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: false,
            faded: false,
            collapsed: false,
            folds: false,
            stripe: None,
            field: None,
            field_hint: "",
            clock: "41s".into(),
            selected: false,
            buttons: Vec::new(),
        }));
        let card = view.page.sections.len() - 1;
        let l = feature_tab_layout(&view, area);
        let clock = (l.pieces[TabColumn::Page as usize].iter())
            .find(|(_, piece)| *piece == Piece::Clock(card))
            .map(|(rect, _)| rect.size)
            .expect("the card's clock");
        let mut later = view.clone();
        later.running[0].took = "0:42".into();
        if let Some(PageSection::Finding(c)) = later.page.sections.get_mut(card) {
            c.clock = "42s".into();
        }
        step(&view, 1200);
        step(&view, 1300);
        let (drawn, parts) = step(&later, 1500);
        assert_eq!(drawn, 0, "the clocks go over what doesn't change");
        let clocks = parts.iter().filter(|p| p.size == clock).count();
        assert_eq!(clocks, 1, "the card's clock");
        assert!(
            parts.iter().any(|p| p.size == first.took.size),
            "the row's clock"
        );
    }

    #[test]
    fn the_running_card_reads_in_both_themes() {
        use crate::chrome::{Theme, sidebar::contrast};
        for p in [Theme::Dark.page_palette(), Theme::Light.page_palette()] {
            let ground = running_ground(p);
            for ink in [p.text, p.muted] {
                let on = contrast(ink, ground);
                assert!(on >= 4.5, "text {ink:?} on {ground:?}: {on}");
            }
            // The spinner, the sweep and the bar: marks, 3:1.
            let on = contrast(p.accent, ground);
            assert!(on >= 3.0, "accent on {ground:?}: {on}");
        }
    }

    /// A long file scrolls its page, and painting it paints only what
    /// shows; a hover or a scroll draws no more for it.
    #[test]
    fn a_long_file_scrolls_and_draws_only_its_slice() {
        use crate::chrome::Theme;
        use std::time::{Duration, Instant};
        // Each line its own: a band like one drawn already is not drawn.
        let lines = (0..500).map(|i| DocBlock::Para(format!("line {i} of the plan").into()));
        let view = with_doc(tab_view(), lines.collect());
        let plain = tab_at(&tab_view(), 1920);
        let l = tab_at(&view, 1920);
        assert!(l.scroll_room(TabColumn::Page) > plain.scroll_room(TabColumn::Page) + 5_000);
        assert!(l.thumb(TabColumn::Page, 0.0).is_some());
        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((1920, 900).into());
        let mut layers = FeatureTabLayers::default();
        let t0 = Instant::now();
        let step = |layers: &mut FeatureTabLayers, view: &FeatureTabView, k: u64| {
            let before = layers.drawn.get();
            layers.parts(
                Some(view.clone()),
                area,
                Theme::Dark,
                1.0,
                t0 + Duration::from_secs(k),
                &painter,
                0.5,
                None,
            );
            layers.drawn.get() - before
        };
        step(&mut layers, &view, 0);
        step(&mut layers, &view, 1);
        assert_eq!(step(&mut layers, &view, 2), 0);
        let mut hovered = view.clone();
        hovered.hover = Some(FeatureTabHit::Node(3));
        assert_eq!(step(&mut layers, &hovered, 3), 1);
        // Scrolled, what shows now is drawn, and only that: the bands
        // shown already are kept.
        let mut scrolled = hovered.clone();
        scrolled.scroll[TabColumn::Page as usize] = 4000.4;
        let shown = shown_bands(&scrolled, area, 4000.4);
        assert_eq!(step(&mut layers, &scrolled, 4), shown);
        assert_eq!(step(&mut layers, &scrolled, 5), 0);
        scrolled.scroll[TabColumn::Page as usize] = 4040.4;
        let more = step(&mut layers, &scrolled, 6);
        assert!(more > 0 && more < shown_bands(&scrolled, area, 4040.4));
        scrolled.scroll[TabColumn::Page as usize] = 4000.4;
        let place = feature_tab_layout(&scrolled, area).columns[TabColumn::Page as usize].unwrap();
        let parts = layers.parts(
            Some(scrolled),
            area,
            Theme::Dark,
            1.0,
            t0 + Duration::from_secs(7),
            &painter,
            0.5,
            None,
        );
        // Each band where it shows, in the column, at its place in the page
        // as scrolled: the first at the column's top or across it.
        let page: Vec<_> = (parts.iter())
            .filter(|p| p.clip.is_some_and(|c| c.loc.x == place.loc.x + 1))
            .filter(|p| p.size.w < place.size.w - 2)
            .collect();
        let shown = shown_bands(&scrolled_again(&view), area, 4000.4);
        assert_eq!(page.len(), shown);
        let top = f64::from(place.loc.y);
        let bottom = f64::from(place.loc.y + place.size.h);
        let inside = |y: f64, h: i32| y < bottom && y + f64::from(h) > top;
        assert!(page.iter().all(|p| inside(p.loc.y, p.size.h)));
        assert!(page.iter().any(|p| p.loc.y <= top + 0.5));
    }

    /// `view` scrolled down its page by 4000.4.
    fn scrolled_again(view: &FeatureTabView) -> FeatureTabView {
        let mut v = view.clone();
        v.scroll[TabColumn::Page as usize] = 4000.4;
        v
    }

    /// How many bands of `view`'s page show in `area`, its page scrolled
    /// `down`.
    fn shown_bands(view: &FeatureTabView, area: Rect, down: f64) -> usize {
        let l = feature_tab_layout(view, area);
        let place = l.columns[TabColumn::Page as usize].unwrap();
        let slice = TabSlice::Column(TabColumn::Page);
        let r = l.slice_rect(slice, 0.0, 1.0).unwrap();
        let bands = page_bands(view, &l, (r.loc.x, r.loc.y, r.size.w), 1.0).unwrap();
        (bands.iter())
            .filter(|b| {
                f64::from(b.rect.loc.y + b.rect.size.h) - down > f64::from(place.loc.y)
                    && f64::from(b.rect.loc.y) - down < f64::from(place.loc.y + place.size.h)
            })
            .count()
    }

    /// How long drawing the tab's parts takes at 2810x1856, scale 1:
    /// all of them, then after a page button's hover changes, a column
    /// scrolls a step and a rail node's hover changes. Run with `cargo
    /// test --release --bin gerdr paint_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_tab_paint_cost() {
        use crate::chrome::{Theme, layers::Part};
        use std::time::{Duration, Instant};
        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((2810, 1856).into());
        let mut view = tab_view();
        let row = view.activity[0].clone();
        view.activity = (0..120).map(|_| row.clone()).collect();
        let t0 = Instant::now();
        let frame = std::cell::Cell::new(0);
        let parts = |layers: &mut FeatureTabLayers, view: &FeatureTabView| -> Vec<Part> {
            frame.set(frame.get() + 1);
            let now = t0 + Duration::from_secs(frame.get());
            layers.parts(
                Some(view.clone()),
                area,
                Theme::Dark,
                1.0,
                now,
                &painter,
                0.5,
                None,
            )
        };
        let n = 20;
        let time = |what: &str, f: &mut dyn FnMut(usize)| {
            let start = Instant::now();
            for i in 0..n {
                f(i);
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
            eprintln!("{what}: {ms:.2} ms");
        };
        time("full", &mut |_| {
            let _ = parts(&mut FeatureTabLayers::default(), &view);
        });
        let mut layers = FeatureTabLayers::default();
        let _ = parts(&mut layers, &view);
        let mut run = |what: &str, change: &dyn Fn(&mut FeatureTabView, usize)| {
            let before = layers.drawn.get();
            time(what, &mut |i| {
                change(&mut view, i);
                let _ = parts(&mut layers, &view);
            });
            eprintln!("  buffers drawn: {}", layers.drawn.get() - before);
        };
        run("hover page button", &|v, i| {
            v.hover = Some(FeatureTabHit::PageButton(i % 2));
        });
        run("scroll activity", &|v, i| {
            v.hover = None;
            v.scroll[TabColumn::Activity as usize] = (i + 1) as f64 * 20.0;
        });
        run("hover rail node", &|v, i| {
            v.hover = Some(FeatureTabHit::Node(i % 2));
        });
    }

    /// How long the tab takes with a long file on its page: laid out at
    /// first, laid out again, and its parts for a frame with nothing to
    /// draw. Run with `cargo test --profile fast --bin gerdr
    /// a_long_files_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_long_files_cost() {
        use crate::chrome::Theme;
        use std::time::{Duration, Instant};
        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((1920, 1080).into());
        let para = "A line of the plan that says what is to be done, and goes on \
                    long enough to wrap in a column of the tab at this width.";
        // 500 lines, and as much as `FILE_MAX` lets through.
        for n in [500, 512 * 1024 / para.len()] {
            let view = with_doc(tab_view(), vec![DocBlock::Para(para.into()); n]);
            let start = Instant::now();
            let l = feature_tab_layout(&view, area);
            eprintln!("{n} blocks, first layout: {:?}", start.elapsed());
            eprintln!("  {} pieces", l.pieces[TabColumn::Page as usize].len());
            let start = Instant::now();
            for _ in 0..20 {
                feature_tab_layout(&view, area);
            }
            eprintln!("  layout: {:?}", start.elapsed() / 20);
            let mut layers = FeatureTabLayers::default();
            let t0 = Instant::now();
            let mut frame = |view: &FeatureTabView, k: u64| {
                layers.parts(
                    Some(view.clone()),
                    area,
                    Theme::Dark,
                    1.0,
                    t0 + Duration::from_secs(k),
                    &painter,
                    0.5,
                    None,
                );
            };
            let start = Instant::now();
            frame(&view, 0);
            eprintln!("  first parts: {:?}", start.elapsed());
            frame(&view, 1);
            let start = Instant::now();
            for k in 0..20 {
                frame(&view, 2 + k);
            }
            eprintln!("  parts, nothing to draw: {:?}", start.elapsed() / 20);
        }
    }

    /// A change to one slice of the view draws only that slice again,
    /// and a scroll only moves its column's buffer.
    #[test]
    fn a_hover_or_a_scroll_draws_only_its_slice() {
        use crate::chrome::Theme;
        use std::time::{Duration, Instant};
        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((1920, 900).into());
        let mut view = tab_view();
        let row = view.activity[0].clone();
        view.activity = (0..80).map(|_| row.clone()).collect();
        let mut layers = FeatureTabLayers::default();
        let t0 = Instant::now();
        let step = |layers: &mut FeatureTabLayers, view: &FeatureTabView, k: u64| {
            let now = t0 + Duration::from_secs(k);
            let before = layers.drawn.get();
            let parts = layers.parts(
                Some(view.clone()),
                area,
                Theme::Dark,
                1.0,
                now,
                &painter,
                0.5,
                None,
            );
            (layers.drawn.get() - before, parts)
        };
        // The head, the page's bar, the hints, the activity and each band of
        // the page that shows, then the ground once it starts to show.
        let bands = shown_bands(&view, area, 0.0);
        assert!(bands > 1);
        assert_eq!(step(&mut layers, &view, 0).0, 4 + bands);
        assert_eq!(step(&mut layers, &view, 1).0, 1);
        assert_eq!(step(&mut layers, &view, 2).0, 0);
        // The bar with the button; then the head, and the bar without it.
        view.hover = Some(FeatureTabHit::PageButton(0));
        assert_eq!(step(&mut layers, &view, 2).0, 1);
        view.hover = Some(FeatureTabHit::Node(3));
        assert_eq!(step(&mut layers, &view, 3).0, 2);
        view.hover = Some(FeatureTabHit::Column(TabColumn::Page));
        assert_eq!(step(&mut layers, &view, 4).0, 1);
        let (_, at_top) = step(&mut layers, &view, 5);
        view.scroll[TabColumn::Activity as usize] = 40.0;
        let (drawn, scrolled) = step(&mut layers, &view, 6);
        assert_eq!(drawn, 0);
        let moved: Vec<f64> = (at_top.iter().zip(&scrolled))
            .map(|(a, b)| a.loc.y - b.loc.y)
            .filter(|dy| *dy != 0.0)
            .collect();
        assert_eq!(moved.len(), 2, "the column's contents and its thumb");
        assert_eq!(moved[1], 40.0);
    }

    /// A narrow tab's strip ends in "+N" for the repositories past it,
    /// and starts with "N+" when it starts past the first; a click on
    /// either selects the nearest hidden one.
    #[test]
    fn the_strip_marks_the_repositories_it_hides() {
        let mut view = tab_view();
        let row = view.repos[0].clone();
        view.repos = (0..12)
            .map(|i| FeatureRepoRow {
                name: format!("repository-{i}"),
                ..row.clone()
            })
            .collect();
        let l = tab_at(&view, 850);
        let shown = l.repos.iter().filter(|r| r.size.w > 0).count();
        assert!(shown > 0 && shown < 12);
        let [(chip, i, label)] = l.more_repos.as_slice() else {
            panic!("one mark: {:?}", l.more_repos);
        };
        assert_eq!(
            (*i, label.as_str()),
            (shown, format!("+{}", 12 - shown).as_str())
        );
        assert!(chip.loc.x + chip.size.w <= l.repos_toggle.loc.x);
        assert_eq!(
            l.hit(&view, centre(*chip)),
            Some(FeatureTabHit::MoreRepos(shown))
        );
        // From the 10th: the strip starts there, after "9+".
        view.repo = 10;
        let l = tab_at(&view, 850);
        let (lead, i, label) = &l.more_repos[0];
        assert_eq!((*i, label.as_str()), (9, "10+"));
        assert!(l.repos[10].size.w > 0);
        assert!(lead.loc.x + lead.size.w <= l.repos[10].loc.x);
        assert_eq!(
            l.hit(&view, centre(*lead)),
            Some(FeatureTabHit::MoreRepos(9))
        );
    }

    /// A label wider than its slot (in bold, as when selected) goes on
    /// two lines. "Manual test" and "Code review" fit on one down to
    /// about 540 px wide (a slot of about 64 px in bold).
    #[test]
    fn long_rail_labels_take_two_lines_on_a_narrow_tab() {
        let painter = crate::chrome::Painter::new();
        assert!(painter.has_font(), "the widths need a font");
        let view = tab_view();
        let lines = |w: i32| -> Vec<Vec<String>> {
            let l = tab_at(&view, w);
            (l.nodes.iter().zip(&view.rail))
                .map(|(slot, node)| rail_label(&node.label, slot.size.w - 4))
                .collect()
        };
        for w in [870, 1180, 1920] {
            assert!(
                lines(w).iter().all(|l| l.len() == 1),
                "at {w}: {:?}",
                lines(w)
            );
        }
        let narrow = lines(500);
        let at = |label: &str| {
            let i = view.rail.iter().position(|n| n.label == label).unwrap();
            narrow[i].clone()
        };
        assert_eq!(at("Manual test"), ["Manual", "test"]);
        assert_eq!(at("Code review"), ["Code", "review"]);
        assert_eq!(at("Ship"), ["Ship"]);
        // One word stays one line, however narrow: it is cut instead.
        assert_eq!(rail_label("Discover", 10), ["Discover"]);
    }

    /// The dots blinking over the tab: the agent card's while its agent
    /// works, a repository's while it is touched, on its row or chip.
    #[test]
    fn the_blinking_dots_sit_on_what_is_at_work() {
        let mut view = tab_view();
        // Build's list blinks where it says: all that are at work, in its rows.
        let l = tab_at(&view, 1920);
        let rows: Vec<Rect> = (l.pieces[TabColumn::Page as usize].iter())
            .filter(|(_, piece)| matches!(piece, Piece::Milestone { running: true, .. }))
            .map(|(rect, _)| *rect)
            .collect();
        assert_eq!(rows.len(), 2);
        let dots = feature_tab_blinkers(&view, &l);
        for row in rows {
            assert!(dots.iter().any(|(dot, column)| {
                *column == Some(TabColumn::Page) && row.contains_rect(*dot)
            }));
        }
        // A round card's dot blinks while its fixes are made.
        let l = tab_at(&view, 1920);
        let round = (l.pieces[TabColumn::Page as usize].iter())
            .find(|(_, piece)| matches!(piece, Piece::RoundCard(_)))
            .map(|(rect, _)| *rect)
            .unwrap();
        let dots = feature_tab_blinkers(&view, &l);
        assert!(dots.iter().any(|(dot, _)| round.contains_rect(*dot)));
        for section in &mut view.page.sections {
            match section {
                PageSection::Milestones { running, .. } => running.clear(),
                PageSection::Round(card) => card.dot = Dot::Done,
                _ => {}
            }
        }
        let l = tab_at(&view, 1920);
        let dots = feature_tab_blinkers(&view, &l);
        let card = (l.pieces[TabColumn::Page as usize].iter())
            .find(|(_, piece)| matches!(piece, Piece::Agent(_)))
            .map(|(rect, _)| *rect)
            .unwrap();
        assert_eq!(dots.len(), 1);
        assert_eq!(dots[0].1, Some(TabColumn::Page));
        assert!(card.contains_rect(dots[0].0));
        assert_eq!(dots[0].0.size, Size::from((DOT, DOT)));

        if let Some(PageSection::Agent { dot, .. }) = view.page.sections.first_mut() {
            *dot = Dot::Idle;
        }
        view.repos[1].busy = true;
        view.expanded = true;
        let l = tab_at(&view, 1920);
        let dots = feature_tab_blinkers(&view, &l);
        assert_eq!(dots.len(), 1);
        assert_eq!(dots[0].1, Some(TabColumn::Repos));
        assert!(l.repos[1].contains_rect(dots[0].0));

        view.expanded = false;
        let l = tab_at(&view, 850);
        let dots = feature_tab_blinkers(&view, &l);
        assert_eq!(dots.len(), 1);
        assert_eq!(dots[0].1, None);
        assert!(l.repos[1].contains_rect(dots[0].0));
        view.repos_error = Some("no".into());
        assert!(feature_tab_blinkers(&view, &tab_at(&view, 850)).is_empty());
    }

    /// The current node's glow and the dots at work change only their
    /// parts' opacity: nothing is drawn again for them. A dot in a
    /// column moves with its scroll and shows only inside the column.
    #[test]
    fn the_pulse_and_the_blink_draw_nothing_again() {
        use crate::chrome::Theme;
        use std::time::{Duration, Instant};
        let painter = crate::chrome::Painter::new();
        let area = Rectangle::from_size((1920, 900).into());
        let p = Theme::Dark.palette();
        let dot = crate::chrome::blink_dot(Dot::Working, 1.0, p);
        let mut view = tab_view();
        let row = view.activity[0].clone();
        view.activity = (0..80).map(|_| row.clone()).collect();
        let mut layers = FeatureTabLayers::default();
        let t0 = Instant::now();
        let mut step = |view: &FeatureTabView, k: u64, pulse: f32, blink: f32| {
            let now = t0 + Duration::from_secs(k);
            let before = layers.drawn.get();
            let parts = layers.parts(
                Some(view.clone()),
                area,
                Theme::Dark,
                1.0,
                now,
                &painter,
                pulse,
                Some((&dot, blink)),
            );
            (layers.drawn.get() - before, parts)
        };
        let _ = step(&view, 0, 0.0, 1.0);
        let _ = step(&view, 1, 0.0, 1.0);
        let l = tab_at(&view, 1920);
        let halo = feature_tab_pulse(&view, &l).unwrap();
        assert!(halo.contains_rect(node_circle(l.nodes[3])));
        let (drawn, parts) = step(&view, 2, 0.8, 0.4);
        assert_eq!(drawn, 0);
        let glow = (parts.iter())
            .find(|part| part.loc == halo.loc.to_f64())
            .unwrap();
        assert_eq!(glow.alpha, rail_pulse_alpha(0.8));
        let (spot, _) = feature_tab_blinkers(&view, &l)[0];
        let blinker = |parts: &[crate::chrome::layers::Part]| {
            parts
                .iter()
                .find(|part| part.alpha == 0.4 && part.size == spot.size)
                .cloned()
                .unwrap()
        };
        assert_eq!(blinker(&parts).loc, spot.loc.to_f64());
        let page = l.columns[TabColumn::Page as usize].unwrap();
        assert!(page.contains_rect(blinker(&parts).clip.unwrap()));
        view.scroll[TabColumn::Page as usize] = 12.5;
        let (_, parts) = step(&view, 3, 0.8, 0.4);
        assert_eq!(blinker(&parts).loc.y, f64::from(spot.loc.y) - 12.5);
        // No pulse at all: no glow.
        let (drawn, parts) = step(&view, 4, 0.0, 0.4);
        assert_eq!(drawn, 0);
        assert!(!parts.iter().any(|part| part.loc == halo.loc.to_f64()));
        for node in &mut view.rail {
            node.mark = NodeMark::Done;
        }
        assert_eq!(feature_tab_pulse(&view, &l), None);
    }

    /// Each kind of dot reads on a row at rest, hovered and selected.
    #[test]
    fn the_repository_dots_read_on_the_rows_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT_PAGE] {
            for kind in [RepoKind::Active, RepoKind::Context, RepoKind::Other] {
                for ground in [p.panel, p.element, p.selected] {
                    let ratio = contrast(kind.color(p), ground);
                    assert!(ratio >= 3.0, "{kind:?} on {ground:?} at {ratio:.2}:1");
                }
            }
        }
    }

    /// A stat says only the counts it has, a lone file in the singular.
    #[test]
    fn the_stat_leaves_out_what_is_zero() {
        let parts = |files, added, removed| {
            let stat = Stat {
                files,
                added,
                removed,
            };
            stat_parts(stat).into_iter().flatten().collect::<Vec<_>>()
        };
        assert_eq!(parts(3, 12, 4), ["3 files", "+12", "\u{2212}4"]);
        assert_eq!(parts(1, 0, 0), ["1 file"]);
        assert_eq!(parts(0, 0, 0), [""; 0]);
        assert_eq!(stat_width(None), 0);
        assert_eq!(stat_width(Some(Stat::default())), 0);
    }

    /// The line stat's colours read on the repositories' column, on a
    /// row at rest, hovered and selected.
    #[test]
    fn the_line_stat_reads_on_the_rows_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT_PAGE] {
            for color in [p.success, p.error] {
                for ground in [p.panel, p.element, p.selected] {
                    let ratio = contrast(color, ground);
                    assert!(ratio >= 3.0, "{color:?} on {ground:?} at {ratio:.2}:1");
                }
            }
        }
    }

    /// The fixture's agent card, with chips.
    #[test]
    fn the_milestone_choice_is_hit_by_segment_and_scrolls_with_the_page() {
        let mut view = tab_with_picks(false);
        view.page.sections = vec![PageSection::MilestoneMode {
            fresh: false,
            fixes: false,
        }];
        let l = tab_at(&view, 1180);
        let (track, [one, each]) = l.milestone_mode.expect("placed");
        assert!(track.size.w >= one.size.w + each.size.w);
        assert_eq!(one.loc.x + one.size.w, each.loc.x);
        let mid = |r: Rect| Point::from((r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2));
        assert_eq!(
            l.hit(&view, mid(one)),
            Some(FeatureTabHit::MilestoneMode(0))
        );
        assert_eq!(
            l.hit(&view, mid(each)),
            Some(FeatureTabHit::MilestoneMode(1))
        );
        view.scroll[TabColumn::Page as usize] = 10.0;
        let mut lifted = mid(each);
        lifted.y -= 10;
        assert_eq!(l.hit(&view, lifted), Some(FeatureTabHit::MilestoneMode(1)));
    }

    #[test]
    fn the_milestone_choice_fits_a_narrow_column() {
        let row = Rectangle::new((0, 0).into(), (200, pick_track()).into());
        for fixes in [false, true] {
            let (track, [_, each]) = milestone_mode_rects(row, fixes);
            assert!(track.loc.x + track.size.w <= 200);
            assert!(each.loc.x + each.size.w <= 200);
        }
    }

    fn tab_with_picks(off: bool) -> FeatureTabView {
        let mut view = tab_view();
        let chips = vec![
            AgentChip {
                icon: AgentIcon::Claude,
                name: "Claude Code".into(),
                lit: true,
                off: false,
            },
            AgentChip {
                icon: AgentIcon::Cursor,
                name: "Cursor".into(),
                lit: false,
                off,
            },
        ];
        let card = view
            .page
            .sections
            .iter_mut()
            .find_map(|s| match s {
                PageSection::Agent { picks, .. } => Some(picks),
                _ => None,
            })
            .expect("the fixture has an agent card");
        *card = chips;
        view
    }

    #[test]
    fn an_agent_chip_is_hit_where_it_shows_also_scrolled() {
        let mut view = tab_with_picks(false);
        let l = tab_at(&view, 1180);
        let (stage, track, chips) = l.agent_picks[0].clone();
        assert!(chips[0].size.w > 0 && chips[1].loc.x >= chips[0].loc.x + chips[0].size.w);
        let page = l.columns[TabColumn::Page as usize].unwrap();
        assert!(inside(page, track));
        assert_eq!(
            l.hit(&view, centre(chips[1])),
            Some(FeatureTabHit::AgentPick(stage, 1))
        );
        view.scroll[TabColumn::Page as usize] = 12.0;
        let lifted = Point::from((centre(chips[0]).x, centre(chips[0]).y - 12));
        assert_eq!(
            l.hit(&view, lifted),
            Some(FeatureTabHit::AgentPick(stage, 0))
        );
    }

    /// The reviewer's card and the card of the agent fixes go to: each
    /// chip and model button is hit as its own card's, hovered on it alone.
    #[test]
    fn two_agent_cards_hit_their_own_stages() {
        let mut view = super::super::golden::feature_tab_fix_picks();
        for w in [500, 860, 1180] {
            let l = tab_at(&view, w);
            let stages: Vec<Stage> = l.agent_picks.iter().map(|(s, ..)| *s).collect();
            assert_eq!(stages, [Stage::AiReview, Stage::Build], "{w}");
            for (stage, _, chips) in &l.agent_picks {
                let hit = l.hit(&view, centre(chips[1]));
                assert_eq!(hit, Some(FeatureTabHit::AgentPick(*stage, 1)), "{w}");
            }
            assert_eq!(l.agent_model.len(), 1, "{w}");
            let (stage, button) = l.agent_model[0];
            assert_eq!(stage, Stage::Build);
            let hit = l.hit(&view, centre(button));
            assert_eq!(hit, Some(FeatureTabHit::AgentModel(Stage::Build)), "{w}");
        }
        // The builder can't review: off on the reviewer's card only.
        let l = tab_at(&view, 1180);
        let reviewer = &l.agent_picks[0].2;
        assert_eq!(
            l.hit(&view, centre(reviewer[0])),
            Some(FeatureTabHit::AgentPickOff(Stage::AiReview, 0))
        );
        let pieces = &l.pieces[TabColumn::Page as usize];
        let cards: Vec<&Piece> = (pieces.iter())
            .map(|(_, p)| p)
            .filter(|p| matches!(p, Piece::Agent(_)))
            .collect();
        view.hover = Some(FeatureTabHit::AgentPick(Stage::Build, 0));
        let hovered: Vec<bool> = (cards.iter())
            .map(|p| piece_hovered(&view, p, &[], view.hover.unwrap()))
            .collect();
        assert_eq!(hovered, [false, true]);
    }

    #[test]
    fn a_chip_that_cant_be_picked_only_says_why() {
        let view = tab_with_picks(true);
        let l = tab_at(&view, 1180);
        let (stage, _, chips) = l.agent_picks[0].clone();
        assert_eq!(
            l.hit(&view, centre(chips[1])),
            Some(FeatureTabHit::AgentPickOff(stage, 1))
        );
    }

    #[test]
    fn the_line_back_moves_nothing_and_is_drawn_with_the_head() {
        let frame = Rectangle::from_size((1400, 800).into());
        let mut view = super::super::golden::feature_tab();
        let without = feature_tab_layout(&view, frame);
        view.back = Some(RailBack { from: 5, to: 3 });
        let with = feature_tab_layout(&view, frame);
        assert_eq!(with.nodes, without.nodes);
        assert_eq!(slice_view(&view, TabSlice::Head).back, view.back);
        assert_eq!(slice_view(&view, TabSlice::Hints).back, None);
        // It runs clear of the header above and of a node's focus ring below.
        const {
            assert!(RAIL_BACK_RISE < RAIL_GAP + RAIL_BACK);
            assert!(RAIL_BACK_CLEAR as f32 > crate::chrome::FOCUS_GAP + crate::chrome::FOCUS_RING);
        }
    }

    /// The keys sheet at 900 px: a long key's words wrap whole, none cut
    /// with "…" (the sheet scrolls).
    #[test]
    fn a_long_key_on_the_keys_sheet_wraps_whole() {
        let mut view = super::super::golden::feature_tab();
        let what = "word ".repeat(80) + "end";
        // Its rows' lines would go after the sheet's on a tab this narrow.
        view.activity.clear();
        view.page.sections = vec![PageSection::Lines {
            label: "Keys".into(),
            lines: vec![CheckLine {
                text: format!("Ctrl+Enter\t{what}"),
                tone: CheckTone::Note,
            }],
        }];
        let l = tab_at(&view, 900);
        let texts: Vec<&str> = (l.pieces[TabColumn::Page as usize].iter())
            .filter_map(|(_, p)| match p {
                Piece::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.len() > 5, "{texts:?}");
        assert!(texts.iter().all(|t| !t.ends_with('\u{2026}')), "{texts:?}");
        assert!(texts.last().is_some_and(|t| t.ends_with("end")));
    }

    /// A card taking the page's primary (keys on the review cards) changes
    /// the bar's: the bar is drawn again, not left with a stale one, and the
    /// head is left as it is.
    #[test]
    fn the_bar_is_drawn_again_when_its_primary_goes() {
        let mut view = super::super::golden::feature_tab();
        view.page.buttons = vec![PageButton {
            label: "Review in plan".into(),
            style: ButtonStyle::Primary,
        }];
        view.page.primary = Some(0);
        let with = slice_view(&view, TabSlice::Bar);
        let head = slice_view(&view, TabSlice::Head);
        assert_eq!(with.page.primary, Some(0));
        view.page.primary = None;
        view.page.buttons[0].style = ButtonStyle::Plain;
        assert!(slice_view(&view, TabSlice::Bar) != with);
        assert!(slice_view(&view, TabSlice::Head) == head);
    }

    #[test]
    fn grey_marks_read_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT, &ONE_LIGHT_PAGE] {
            // A ran stage's tick on its disc, its ring on the ground.
            let disc = mix(p.background, p.muted, 0.18);
            assert!(
                contrast(p.muted, disc) >= 3.0,
                "tick {:.2}",
                contrast(p.muted, disc)
            );
            let ring = contrast(p.muted, p.background);
            assert!(ring >= 3.0, "ring {ring:.2}");
            // A paused stage's number.
            let number = contrast(p.text, p.background);
            assert!(number >= 4.5, "number {number:.2}");
            // The line back, in its two colours.
            for line in [p.accent, p.warning] {
                let ratio = contrast(line, p.background);
                assert!(ratio >= 3.0, "line {ratio:.2}");
            }
        }
    }

    #[test]
    fn the_rail_keeps_a_line_for_what_ran_a_stage_from_the_start() {
        let frame = Rectangle::from_size((1400, 800).into());
        let height = |view: &FeatureTabView| feature_tab_layout(view, frame).nodes[0].size.h;
        let mut view = super::super::golden::feature_tab();
        let with = height(&view);
        for node in &mut view.rail {
            node.agent = None;
        }
        // No stage says what ran it yet: the page doesn't drop once one does.
        assert_eq!(with, height(&view));
        assert!(with >= NODE + NODE_GAP + node_label() + 2 * node_line());
    }

    /// `view` with its agent card's model button saying `label`.
    fn with_model(mut view: FeatureTabView, label: &str) -> FeatureTabView {
        for section in &mut view.page.sections {
            if let PageSection::Agent { model, .. } = section {
                *model = Some(label.to_owned());
            }
        }
        view
    }

    /// The effort's button sits right of the model's on the card's row, both
    /// hit as their own, on a card with no run and on the fix bar.
    #[test]
    fn the_effort_button_follows_the_model_and_is_hit_as_its_own() {
        let mut view = with_model(tab_with_picks(false), "Model: opus");
        for section in &mut view.page.sections {
            if let PageSection::Agent { effort, .. } = section {
                *effort = Some("Effort: high".to_owned());
            }
        }
        for w in [500, 860, 1180] {
            let l = feature_tab_layout(&view, Rectangle::from_size((w, 800).into()));
            let (stage, model) = l.agent_model[0];
            let (s, effort) = l.agent_effort[0];
            assert_eq!(s, stage);
            assert_eq!(effort.loc.y, model.loc.y, "{w}");
            assert!(model.loc.x + model.size.w < effort.loc.x, "{w}");
            assert_eq!(
                l.hit(&view, centre(model)),
                Some(FeatureTabHit::AgentModel(stage))
            );
            assert_eq!(
                l.hit(&view, centre(effort)),
                Some(FeatureTabHit::AgentEffort(stage))
            );
        }
        // No room for the model's next to it: the effort's goes, not the model's.
        let tight = Rectangle::new((0, 0).into(), (60, 20).into());
        assert_eq!(split_pair(tight, Some("Effort: xhigh")), (tight, None));
        assert_eq!(split_pair(tight, None), (tight, None));
    }

    #[test]
    fn the_model_button_follows_the_chips_and_is_hit_where_it_shows() {
        let mut view = with_model(tab_with_picks(false), "Model: opus");
        let l = feature_tab_layout(&view, Rectangle::from_size((1180, 800).into()));
        let (stage, track, _) = l.agent_picks[0].clone();
        let (_, button) = l.agent_model[0];
        assert_eq!(button.loc.y, track.loc.y);
        assert!(button.loc.x >= track.loc.x + track.size.w);
        let at = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2).into();
        assert_eq!(
            l.hit(&view, at(button)),
            Some(FeatureTabHit::AgentModel(stage))
        );
        view.scroll[TabColumn::Page as usize] = 40.0;
        let lifted = Rectangle::new(button.loc - Point::from((0, 40)), button.size);
        let l = feature_tab_layout(&view, Rectangle::from_size((1180, 800).into()));
        assert_eq!(
            l.hit(&view, at(lifted)),
            Some(FeatureTabHit::AgentModel(stage))
        );
    }

    #[test]
    fn no_label_no_model_button() {
        let view = tab_with_picks(false);
        let l = feature_tab_layout(&view, Rectangle::from_size((1180, 800).into()));
        assert!(l.agent_model.is_empty());
    }

    #[test]
    fn a_long_model_stays_on_the_card_of_a_narrow_tab() {
        let long = "Model: claude-opus-4-8[context=1m,effort=high,fast=false]";
        let view = with_model(tab_with_picks(false), long);
        for w in [500, 860, 1180] {
            let l = feature_tab_layout(&view, Rectangle::from_size((w, 800).into()));
            let (_, button) = l.agent_model[0];
            assert!(button.size.w <= AGENT_MODEL_MAX, "{button:?}");
            assert!(button.loc.x + button.size.w <= w, "{w}: {button:?}");
            let (_, track, _) = l.agent_picks[0].clone();
            let (a, b) = (button, track);
            let apart = a.loc.x >= b.loc.x + b.size.w || a.loc.y >= b.loc.y + b.size.h;
            assert!(apart, "{w}: {a:?} on {b:?}");
        }
    }

    #[test]
    fn agent_chips_too_wide_together_share_the_room() {
        let (track, chips) = agent_pick_rects(&["Claude Code"; 8], 10, 20, 150);
        assert!(track.size.w <= 150, "{track:?}");
        assert_eq!(chips[0].size.w, chips[7].size.w);
        assert!(chips[7].loc.x + chips[7].size.w <= 10 + 150, "{chips:?}");
    }

    #[test]
    fn the_word_before_the_chips_gets_the_room_it_needs() {
        assert_eq!(pick_word(""), "Agent");
        assert_eq!(pick_label_width("Agent"), PICK_LABEL);
        let summary = width_of("Summary", small_font_size());
        assert!(pick_label_width("Summary") as f32 >= summary + PICK_LABEL_GAP as f32);
    }

    #[test]
    fn rows_from_right_fill_from_the_first_and_end_at_the_right() {
        // Two fit, the third starts a row, all ending at 100.
        assert_eq!(
            rows_from_right(&[40, 40, 60], 0, 100),
            [
                (100 - 40 - QUIT_BUTTON_GAP - 40, 0),
                (100 - 40, 0),
                (100 - 60, 1)
            ]
        );
        assert_eq!(
            rows_height(&rows_from_right(&[40, 40, 60], 0, 100)),
            2 * row_button() + QUIT_BUTTON_GAP
        );
        assert_eq!(rows_height(&[]), 0);
    }

    /// A view with a page of `n` finding cards, each with three buttons.
    fn findings_view(n: usize, text: &str) -> FeatureTabView {
        let mut view = tab_view();
        view.page.buttons.clear();
        view.page.sections.clear();
        for i in 0..n {
            let at = view.page.buttons.len();
            for label in ["Fix", "Edit\u{2026}", "Dismiss\u{2026}", "Show in diff"] {
                view.page.buttons.push(PageButton {
                    label: label.to_owned(),
                    style: ButtonStyle::Plain,
                });
            }
            view.page.sections.push(PageSection::Finding(FindingCard {
                sheet: None,
                tag: FindingTag::High,
                title: format!("Finding {i}: {text}"),
                state: String::new(),
                place: format!("r1-{i} \u{b7} src/a.rs:12"),
                body: format!("{text}\n\n{text}"),
                preview: Vec::new(),
                fix: format!("Fix: {text}"),
                note: String::new(),
                comment: String::new(),
                comment_buttons: Vec::new(),
                head: 0,
                made: false,
                faded: false,
                collapsed: false,
                folds: false,
                stripe: None,
                field: None,
                field_hint: "",
                clock: String::new(),
                selected: false,
                buttons: (at..at + 4).collect(),
            }));
        }
        view
    }

    #[test]
    fn a_note_being_written_holds_its_lines_and_the_pointer_finds_each() {
        let field_of = |view: &FeatureTabView| {
            let l = tab_at(view, 1200);
            let page = &l.pieces[TabColumn::Page as usize];
            let (rect, _) = (page.iter())
                .find(|(_, p)| matches!(p, Piece::CardField(0)))
                .expect("the note's field");
            (*rect, l.finding_cards[0], l.finding_cards[1])
        };
        let mut view = findings_view(2, "short");
        let note = |view: &mut FeatureTabView, text: &str| {
            if let Some(PageSection::Finding(card)) = view.page.sections.get_mut(0) {
                card.field = Some(Line {
                    text: text.into(),
                    caret: text.len(),
                    anchor: text.len(),
                    scroll: 0,
                });
            }
        };
        note(&mut view, "one line");
        let (one, card, _) = field_of(&view);
        assert_eq!(one.size.h, quit_button());
        note(&mut view, "first\nsecond\nthird");
        let (three, grown, next) = field_of(&view);
        assert_eq!(three.size.h - one.size.h, 2 * field_line());
        assert_eq!(grown.size.h - card.size.h, 2 * field_line());
        assert!(three.loc.y + three.size.h <= grown.loc.y + grown.size.h);
        assert!(
            grown.loc.y + grown.size.h <= next.loc.y,
            "the next card moves down"
        );
        let whole = Line {
            text: "first\nsecond\nthird".into(),
            caret: 0,
            anchor: 0,
            scroll: 0,
        };
        let at = |y: i32| Point::from((three.loc.x as f64 + 5.0, (three.loc.y + y) as f64));
        let line_at = |y: i32| {
            let (spot, base) = wrap_field_spot(three, &whole, at(y), 1.0);
            (spot.line.text, base)
        };
        assert_eq!(line_at(5), ("first".to_owned(), 0));
        assert_eq!(line_at(field_line() + 5), ("second".to_owned(), 6));
        assert_eq!(line_at(three.size.h + 40), ("third".to_owned(), 13));
        // A long note wraps to the card, five rows at most.
        note(&mut view, &"word ".repeat(400));
        let (long, _, _) = field_of(&view);
        assert_eq!(
            long.size.h,
            one.size.h + (crate::chrome::WRAP_MAX_ROWS as i32 - 1) * field_line()
        );
    }

    #[test]
    fn the_users_comment_on_a_finding_sits_inside_it_with_its_text_and_buttons() {
        let text = "a long sentence that goes on and on ".repeat(12);
        let mut view = findings_view(2, "short");
        let at = view.page.buttons.len();
        for label in ["Edit", "Delete"] {
            view.page.buttons.push(PageButton {
                label: label.to_owned(),
                style: ButtonStyle::Plain,
            });
        }
        if let Some(PageSection::Finding(card)) = view.page.sections.get_mut(0) {
            card.comment = text.clone();
            card.comment_buttons = vec![at, at + 1];
        }
        for width in [870, 1200, 1920] {
            let l = tab_at(&view, width);
            let page = &l.pieces[TabColumn::Page as usize];
            let (back, _) = page
                .iter()
                .find(|(_, p)| matches!(p, Piece::YourComment))
                .expect("the comment's card");
            let card = l.finding_cards[0];
            assert!(
                back.loc.x >= card.loc.x
                    && back.loc.x + back.size.w <= card.loc.x + card.size.w
                    && back.loc.y >= card.loc.y
                    && back.loc.y + back.size.h <= card.loc.y + card.size.h,
                "inside the finding at {width}"
            );
            // Its first line and its last are in it, as are its buttons.
            let words = page.iter().filter(|(r, p)| {
                matches!(
                    p,
                    Piece::Text {
                        ink: Ink::Text,
                        bold: false,
                        ..
                    }
                ) && r.loc.y >= back.loc.y
                    && r.loc.y < back.loc.y + back.size.h
            });
            let last = words.max_by_key(|(r, _)| r.loc.y).expect("what it says").0;
            assert!(last.loc.y + last.size.h <= back.loc.y + back.size.h);
            for b in [at, at + 1] {
                // On it alone, not with the page's own too.
                let places = page
                    .iter()
                    .filter(|(_, p)| matches!(p, Piece::Button(i) if *i == b));
                assert_eq!(places.count(), 1, "button {b} at {width}");
                let r = l.page_buttons[b].expect("placed");
                assert!(r.loc.x >= back.loc.x && r.loc.x + r.size.w <= back.loc.x + back.size.w);
                assert!(r.loc.y >= back.loc.y && r.loc.y + r.size.h <= back.loc.y + back.size.h);
            }
        }
    }

    #[test]
    fn the_users_comment_on_a_finding_reads_in_both_themes() {
        for p in [&ONE_DARK, &ONE_LIGHT, &ONE_LIGHT_PAGE] {
            let ground = cards::comment_ground(p);
            let ratio = contrast(p.text, ground);
            assert!(ratio >= 4.5, "its words are {ratio:.2}:1");
            let ratio = contrast(cards::comment_stripe(p), ground);
            assert!(ratio >= 3.0, "its stripe is {ratio:.2}:1");
        }
    }

    #[test]
    fn a_list_of_fixes_holds_its_button_at_its_captions_right() {
        let area = Rectangle::new((0, 0).into(), (1000, 800).into());
        let mut view = tab_view();
        view.page.sections.clear();
        view.page.buttons = vec![PageButton {
            label: "Open plan".into(),
            style: ButtonStyle::Plain,
        }];
        view.page.sections.push(PageSection::Milestones {
            label: "Code review 1".into(),
            state: None,
            done: 1,
            total: 1,
            items: vec![(true, "a.rs:1".into())],
            running: Vec::new(),
            buttons: vec![0],
        });
        let l = feature_tab_layout(&view, area);
        let button = l.page_buttons[0].expect("placed");
        let caption = (l.pieces.iter().flatten())
            .find_map(|(rect, piece)| matches!(piece, Piece::GroupCaption(0, _)).then_some(*rect))
            .expect("its caption");
        assert_eq!(button.loc.x + button.size.w, caption.loc.x + caption.size.w);
        assert!((button.loc.y - caption.loc.y).abs() <= row_button() - caption_px());
    }

    #[test]
    fn a_collapsed_card_is_one_line_with_only_its_first_button() {
        let area = Rectangle::new((0, 0).into(), (1000, 800).into());
        let mut view = tab_view();
        view.page.sections.clear();
        view.page.buttons = ["Reopen", "Comment", "Show in diff"]
            .map(|label| PageButton {
                label: label.into(),
                style: ButtonStyle::Plain,
            })
            .to_vec();
        let card = |collapsed| FindingCard {
            sheet: None,
            tag: FindingTag::Low,
            title: "A title long enough to go past the end of any line it is cut to fit on, \
                    however wide the page it sits on happens to be today"
                .repeat(3),
            state: "dismissed: why".into(),
            place: "r1-1 \u{b7} a.rs:1".into(),
            body: "Body".into(),
            preview: Vec::new(),
            fix: "Fix: this".into(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: false,
            faded: true,
            collapsed,
            folds: true,
            stripe: None,
            field: None,
            field_hint: "",
            clock: String::new(),
            selected: false,
            buttons: vec![0, 1, 2],
        };
        view.page.sections.push(PageSection::Finding(card(true)));
        let closed = feature_tab_layout(&view, area);
        let frame = closed.finding_cards[0];
        assert_eq!(frame.size.h, 2 * AGENT_PAD + row_button());
        assert!(closed.page_buttons[0].is_some());
        assert!(closed.page_buttons[1].is_none() && closed.page_buttons[2].is_none());
        // The decision bold, then why, then the title: a title past the line
        // can't hide why.
        let texts = |l: &FeatureTabLayout| -> Vec<(String, bool)> {
            (l.pieces.iter().flatten())
                .filter_map(|(_, p)| match p {
                    Piece::Text { text, bold, .. } => Some((text.clone(), *bold)),
                    _ => None,
                })
                .collect()
        };
        let line = texts(&closed);
        let at = |want: (&str, bool)| line.iter().position(|(t, b)| (t.as_str(), *b) == want);
        let (word, why) = (at(("dismissed:", true)), at(("why", false)));
        assert!(word.is_some() && word < why, "{line:?}");
        assert!(
            line[why.unwrap() + 1].0.starts_with(" \u{b7} A title"),
            "{line:?}"
        );
        let button = closed.page_buttons[0].unwrap();
        assert!(button.loc.x + button.size.w <= frame.loc.x + frame.size.w);
        // Its text stays clear of the button.
        assert_eq!(
            width_of(&cut_to_width("abc def ghi", 12.0, 1), 12.0) as i32,
            width_of("\u{2026}", 12.0) as i32
        );
        assert_eq!(cut_to_width("short", 12.0, 500), "short");
        view.page.sections[0] = PageSection::Finding(card(false));
        let open = feature_tab_layout(&view, area);
        assert!(open.finding_cards[0].size.h > frame.size.h);
        // Opened, why is in a box of its own.
        let open_texts = texts(&open);
        let boxed = (open_texts.iter()).position(|t| *t == ("Why dismissed".to_owned(), true));
        assert!(
            boxed.is_some_and(|i| open_texts[i + 1].0 == "why"),
            "{open_texts:?}"
        );
        // Its chevron folds it, open or not.
        for layout in [&closed, &open] {
            let chevron = (layout.pieces.iter().flatten())
                .find_map(|(r, p)| matches!(p, Piece::Fold(0)).then_some(*r))
                .expect("a chevron");
            assert_eq!(layout.hit(&view, chevron.loc), Some(FeatureTabHit::Fold(0)));
        }
        assert!(open.page_buttons.iter().take(3).all(Option::is_some));
    }

    #[test]
    fn a_finding_cards_frame_holds_all_its_text_and_buttons_at_any_width() {
        let text = "a long sentence that goes on and on ".repeat(12);
        let view = findings_view(2, &text);
        for width in [870, 1200, 1920] {
            let l = tab_at(&view, width);
            let page = &l.pieces[TabColumn::Page as usize];
            assert_eq!(l.finding_cards.len(), 2);
            let (a, b) = (l.finding_cards[0], l.finding_cards[1]);
            assert!(a.loc.y + a.size.h <= b.loc.y, "cards apart at {width}");
            for (k, card) in l.finding_cards.iter().enumerate() {
                let at = page
                    .iter()
                    .position(|(r, p)| r == card && matches!(p, Piece::FindingCard(i) if *i == k));
                let at = at.expect("its frame");
                // The frame paints first, under what it holds.
                let held: Vec<&Rect> = page[at + 1..]
                    .iter()
                    .take_while(|(_, p)| {
                        !matches!(p, Piece::FindingCard(_) | Piece::Activity { .. })
                    })
                    .filter(|(_, p)| matches!(p, Piece::Text { .. }))
                    .map(|(r, _)| r)
                    .collect();
                assert!(held.len() > 4, "all of its text at {width}");
                for r in held {
                    assert!(card.contains_rect(*r), "{r:?} in {card:?} at {width}");
                }
                for b in k * 4..k * 4 + 4 {
                    let r = l.page_buttons[b].expect("placed");
                    assert!(card.contains_rect(r), "button {b} in {card:?} at {width}");
                }
            }
        }
    }

    #[test]
    fn a_review_summarys_pill_is_hit_to_go_to_its_cards() {
        let mut view = findings_view(2, "some words");
        view.page.sections.insert(
            0,
            PageSection::Review(ReviewSummary {
                label: "Findings".into(),
                counts: vec![(FindingTag::High, 1), (FindingTag::Low, 1)],
                open: vec![1, 0],
                decided: 1,
                refused: 0,
                total: 2,
                words: "1 to decide \u{b7} 1 to fix".into(),
                notes: Vec::new(),
                buttons: Vec::new(),
            }),
        );
        let l = tab_at(&view, 1200);
        let pills: Vec<(Rect, FindingTag)> = (l.pieces[TabColumn::Page as usize].iter())
            .filter_map(|(r, p)| match p {
                Piece::TagPill {
                    tag, jump: true, ..
                } => Some((*r, *tag)),
                _ => None,
            })
            .collect();
        assert_eq!(pills.len(), 2);
        for (r, tag) in pills {
            assert_eq!(l.hit(&view, centre(r)), Some(FeatureTabHit::Jump(tag)));
        }
    }

    #[test]
    fn a_narrow_card_wraps_its_buttons_rather_than_cut_them() {
        let view = findings_view(1, "short");
        let l = tab_at(&view, 420);
        let card = l.finding_cards[0];
        for b in 0..4 {
            let r = l.page_buttons[b].expect("placed");
            assert!(card.contains_rect(r), "{r:?} in {card:?}");
        }
    }

    #[test]
    fn a_card_is_hit_past_its_buttons_and_the_keyboards_one_scrolls_into_view() {
        let view = findings_view(30, "some words");
        let l = tab_at(&view, 1200);
        let (card, button) = (l.finding_cards[1], l.page_buttons[4].unwrap());
        let on = (card.loc.x + 3, card.loc.y + 3).into();
        assert_eq!(l.hit(&view, on), Some(FeatureTabHit::Finding(1)));
        assert_eq!(
            l.hit(&view, centre(button)),
            Some(FeatureTabHit::PageButton(4))
        );
        // In view: where it was. Below: its bottom shows. Above: its top.
        assert_eq!(l.reveal_finding(0, 0.0), Some(0.0));
        let place = l.columns[TabColumn::Page as usize].unwrap();
        let last = l.finding_cards[29];
        let to = l.reveal_finding(29, 0.0).unwrap();
        assert!(to > 0.0);
        assert!(
            f64::from(last.loc.y + last.size.h - place.loc.y)
                <= to + f64::from(place.size.h) + f64::from(CARD_PAD)
        );
        assert!(l.reveal_finding(0, to).unwrap() < to);
        assert_eq!(l.reveal_finding(99, 0.0), None);
    }

    /// Run by hand (`--ignored --nocapture`): what a full page of findings,
    /// at the import's caps, costs a frame's layout.
    #[test]
    #[ignore]
    fn a_full_page_of_findings_lays_out_fast() {
        let text = "word ".repeat(800);
        let view = findings_view(100, &text);
        let first = std::time::Instant::now();
        let _ = tab_at(&view, 1920);
        let first = first.elapsed();
        let again = std::time::Instant::now();
        let _ = tab_at(&view, 1920);
        println!("first layout {first:?}, then {:?}", again.elapsed());
    }

    #[test]
    fn a_stages_own_buttons_end_its_bar_and_leave_when_they_dont_fit() {
        let view = tab_view();
        let l = tab_at(&view, 1180);
        let (i, free) = *l.bar_buttons.last().expect("on the bar");
        assert_eq!(i, 0);
        assert!(l.page_bar.contains_rect(free));
        // Page search's button ends the bar, after them.
        let search = l.search_button.expect("searchable");
        assert_eq!(free.loc.x + free.size.w + QUIT_BUTTON_GAP, search.loc.x);
        assert_eq!(
            search.loc.x + search.size.w,
            l.page_bar.loc.x + l.page_bar.size.w
        );
        assert!(l.bar_title.loc.x + l.bar_title.size.w < free.loc.x);
        assert!(l.page_buttons[0].is_none(), "not in the column too");
        // Too many for the bar: in the page's column, at its end; the primary
        // alone stays on the bar.
        let mut many = tab_view();
        many.page.buttons = (0..12)
            .map(|i| PageButton {
                label: format!("Button {i}"),
                style: ButtonStyle::Plain,
            })
            .collect();
        many.page.buttons[11].style = ButtonStyle::Primary;
        many.page.primary = Some(11);
        let l = tab_at(&many, 600);
        assert_eq!(l.bar_buttons.len(), 1);
        assert_eq!(l.bar_buttons[0].0, 11);
        let first = l.page_buttons[0].expect("placed");
        assert!(first.loc.y >= l.page_bar.loc.y + l.page_bar.size.h);
        assert!(l.page_buttons[11].is_none());
    }

    #[test]
    fn a_narrow_agent_card_keeps_its_name_and_moves_its_buttons_below() {
        let view = tab_with_picks(false);
        let wide = tab_at(&view, 1180);
        let narrow = tab_at(&view, 420);
        let card = |l: &FeatureTabLayout| {
            l.pieces[TabColumn::Page as usize]
                .iter()
                .find(|(_, p)| matches!(p, Piece::Agent(_)))
                .map(|(r, _)| *r)
                .expect("a card")
        };
        let (wide_card, narrow_card) = (card(&wide), card(&narrow));
        assert!(narrow_card.size.h > wide_card.size.h);
        let (_, track, _) = narrow.agent_picks[0].clone();
        assert!(track.loc.y >= narrow_card.loc.y + AGENT_PAD + agent_head());
        assert!(
            track.loc.x >= narrow_card.loc.x,
            "{track:?} {narrow_card:?}"
        );
        assert!(track.loc.y + track.size.h <= narrow_card.loc.y + narrow_card.size.h);
        for r in narrow.page_buttons.iter().flatten() {
            assert!(r.loc.x >= narrow_card.loc.x, "{r:?} {narrow_card:?}");
        }
    }

    #[test]
    fn a_runs_chips_end_its_heads_row_right_of_its_buttons() {
        let view = tab_with_picks(false);
        let l = tab_at(&view, 1180);
        let (_, track, _) = l.agent_picks[0].clone();
        let button = (view.page.sections.iter())
            .find_map(|s| match s {
                PageSection::Agent { buttons, .. } => buttons.last().copied(),
                _ => None,
            })
            .and_then(|i| l.page_buttons[i])
            .expect("the fixture's card has a button");
        assert_eq!(track.loc.y, button.loc.y);
        assert_eq!(track.size.h, button.size.h);
        assert_eq!(button.loc.x + button.size.w + QUIT_BUTTON_GAP, track.loc.x);
    }

    /// Page search's button ends the page's bar; open, its bar goes over
    /// the page's column, as wide, and the columns go under it.
    #[test]
    fn page_search_keeps_over_the_page_column() {
        for w in [1600, 860, 600] {
            let mut view = tab_view();
            view.searchable = true;
            let closed = tab_at(&view, w);
            let button = closed.search_button.expect("searchable");
            assert!(closed.page_bar.contains_rect(button), "{w}");
            let right = (closed.bar_buttons.iter())
                .map(|(_, r)| r.loc.x + r.size.w)
                .max();
            assert!(right.is_none_or(|r| r < button.loc.x), "{w}");
            assert!(closed.search.is_none());
            view.search = Some(super::super::SearchBar::default());
            let open = tab_at(&view, w);
            let (parts, count) = open.search.clone().expect("open");
            let page = open.columns[TabColumn::Page as usize].unwrap();
            for (_, r) in parts
                .iter()
                .chain([(super::super::SearchPart::Open, count)].iter())
            {
                assert!(r.loc.x >= page.loc.x && r.loc.x + r.size.w <= page.loc.x + page.size.w);
                assert!(r.loc.y + r.size.h <= page.loc.y, "{w}");
            }
            let was = closed.columns[TabColumn::Page as usize].unwrap();
            assert!(page.loc.y > was.loc.y && page.size.h < was.size.h, "{w}");
            // Code review's page under the rail has no page to search.
            view.review_page = true;
            let review = tab_at(&view, w);
            assert!(review.search_button.is_none() && review.search.is_none());
        }
    }
}
