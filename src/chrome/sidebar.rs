//! The workspace sidebar: the views of workspaces and agents, where they
//! go, and how they are drawn.
//!
//! It reads as a tree. A workspace is a one-line header: a chevron folding
//! it (when it has anything under it), its kind's icon, its name, its
//! branch with the marks of where its repository stands, and at the right
//! the count of its repository's other worktrees, the mark of its CI while
//! that needs no look, and its status while it is folded or an agent in it
//! is blocked. Under it, unless folded: a line per worktree that needs a
//! look (a few at most), a flat row per agent (the most pressing first:
//! its status mark, its name or kind, what it is on, a line per subagent
//! that runs; Verify's checks under one Checks group row among them, see
//! `ChecksSummary`), a "+N more" line listing the chats it counts when clicked,
//! then the CI and pull requests of its folder's repository, green or
//! not: a line per group, each a label and a chip per branch or pull
//! request, and a count of the other pull requests. Folded, the CI is one
//! mark on the header. Quiet things stay quiet: an idle agent is muted,
//! and a workspace with nothing going on (a green CI is nothing) folds
//! itself (see `WorkspaceView::is_quiet`); its chevron is fainter than one
//! folded by hand. Above the workspaces, a "Needs you" list
//! gathers the agents of the other workspaces that are blocked or done. The
//! active workspace's block is tinted, and its header's buttons show
//! faintly even without the pointer, so they can be found. The header of
//! the sidebar holds the project's name, a button opening the repositories
//! panel and a "+" button opening the menu of what to add; with no
//! workspace, a hint under it says so. What moves (hover pills, the
//! pulse on a blocked agent, a name being renamed) comes in through
//! `SidebarState`.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    AGENT_ICON, BAR_HEIGHT, Badge, Density, Dot, FieldSpot, GAP, HEADER_BUTTON, HEADER_MARGIN,
    PILL_PADDING, Palette, ROW_ICON_WIDTH, ROW_INSET, Rect, Rgb, STATUS_GAP, STATUS_WIDTH,
    card_line_px, centred_dot, detail_font_size, font_size, line, mix, rect_px, small_font_size,
    tab_line,
};
use crate::WorkspaceKind;
use crate::agents::AgentKey;
use crate::agents::cursor::CursorChat;
use crate::agents::icons::AgentIcon;
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::git::GitStatus;
use crate::github::ci::{CiState, Group};
use crate::panes::app_icons::AppIcon;
use crate::panes::herdr::{AgentInfo, AgentStatus, PaneState};
use crate::sys::paths::{repo_root, short_path, tidy_title};
use crate::ui::text_field::Line;
use std::path::PathBuf;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// How many steps a hover or pulse alpha in `SidebarState` has: the value
/// `anim::quantize` gives 1.0.
const ALPHA_STEPS: f32 = 16.0;
/// A workspace header's height, in comfortable and compact density.
fn header_row() -> i32 {
    line(font_size(), 15)
}
fn header_row_compact() -> i32 {
    line(font_size(), 11)
}
/// A header with a branch: the band of its name, then the line under it
/// of its branch, in comfortable and compact density.
fn name_line() -> i32 {
    line(font_size(), 9)
}
fn name_line_compact() -> i32 {
    line(font_size(), 7)
}
fn branch_line() -> i32 {
    line(detail_font_size(), 4)
}
fn branch_line_compact() -> i32 {
    line(detail_font_size(), 1)
}
/// An agent row's first line, in comfortable and compact density.
fn agent_row_px() -> i32 {
    line(small_font_size(), 11)
}
fn agent_row_compact() -> i32 {
    line(small_font_size(), 9)
}
/// The gap between the rows under a header.
const CHILD_GAP: i32 = 2;
/// The room after a workspace's block, in comfortable and compact density.
const BLOCK_GAP: i32 = 8;
const BLOCK_GAP_COMPACT: i32 = 4;
/// The fold chevron's column, left of the kind's icon.
const FOLD_X: i32 = ROW_INSET + 2;
const FOLD_WIDTH: i32 = 12;
/// Where a header's kind icon starts, and its name.
const ICON_X: i32 = FOLD_X + FOLD_WIDTH;
const NAME_X: i32 = ICON_X + ROW_ICON_WIDTH + 7;
/// How far a row under a header reaches left of its status mark, which
/// sits under the header's name; and where the row starts.
const CHILD_PAD: i32 = 6;
const CHILD_X: i32 = NAME_X - CHILD_PAD;
/// Where an agent row's icon starts on its row: a little left of the
/// status marks of the other rows, as it is wider, clear of the open
/// row's accent bar.
const AGENT_ICON_X: i32 = CHILD_PAD - 1;
/// Where a row's text starts under a header: after an agent's icon.
const CHILD_TEXT_X: i32 = NAME_X + STATUS_WIDTH + STATUS_GAP;
/// The "×" at the right end of a header, and of a closable agent row.
const CLOSE_SLOT: i32 = 22;
/// The restart button left of a header's "×".
const RESTART_SLOT: i32 = 22;
/// The AI button starting an agent, left of the restart button, else of
/// the "×"; and each agent of the strip it opens.
const AGENT_SLOT: i32 = 22;
/// The height of the strip of agents the AI button opens under itself.
const STRIP_HEIGHT: i32 = 24;
/// The room of the header's CI mark.
const CI_SLOT: i32 = 18;
/// The room of the header's status mark, and the gap before the count of
/// agents a folded workspace hides.
const STATUS_SLOT: i32 = 16;
const COUNT_GAP: i32 = 2;
/// The gap between a header's name and what is right of it.
const NAME_GAP: i32 = 4;
/// The gap between a header's pill of errors and its status right of it.
const PILL_GAP: i32 = 3;
/// Room for the count of other worktrees on the header.
const WORKTREE_COUNT_WIDTH: i32 = 30;
/// How far a hover pill on the header's count or CI mark reaches past it.
const COUNT_PILL_PAD: i32 = 4;
/// The most lines a workspace gives worktrees that need a look; a last
/// line counts the rest.
const WORKTREE_LINES: usize = 3;
/// The room a header's worktree lines leave under them.
const ATTENTION_BOTTOM: i32 = 4;
/// The gap between the header's name pill and its repositories button,
/// and between that and the "+".
const HEADER_GAP: i32 = 4;
const HEADER_BUTTON_GAP: i32 = 2;
/// How far the repositories button's count badge sticks out of its top
/// right corner: up only, the "+" being right next to it.
const REPOS_BADGE_OUT: i32 = 1;
/// The repositories button's ↑ and ↓ marks (commits to push, to pull):
/// how small their arrows are drawn, the room each takes, and their inset
/// from the button's bottom right corner, clear of its icon.
const REPOS_ARROW_SCALE: f32 = 0.6;
const REPOS_ARROW_SLOT: (i32, i32) = (5, 7);
const REPOS_ARROW_INSET: i32 = 3;
/// The field a header's name turns into while renaming: its height and
/// how far it reaches left of the name.
fn rename_height() -> i32 {
    line(font_size(), 9)
}
const RENAME_INSET: i32 = 5;
/// How much of the warning colour a blocked agent's row carries at the
/// top of its pulse.
const BLOCKED_TINT: f32 = 0.15;
/// How much of the tint a blocked row keeps at the bottom of its
/// breathing; the rest comes and goes with the pulse.
const BLOCKED_REST: f32 = 0.4;
/// How much of the selection colour tints the active workspace's block.
pub(super) const ACTIVE_TINT: f32 = 0.45;
/// How strongly the active workspace's header buttons show at rest, as
/// a fraction of their hovered look.
const ACTIVE_BUTTONS: f32 = 0.45;
/// How much of the warning colour a blocked agent's "blocked" pill has,
/// over the panel (see `blocked_pill`).
const BLOCKED_PILL_TINT: f32 = 0.2;
/// The hint an empty sidebar shows under its header, a line each, and
/// how far under the header it starts.
const EMPTY_HINT: [&str; 2] = [
    "No workspaces yet",
    "Use + to open a terminal, Zed or Cursor",
];
const EMPTY_HINT_TOP: i32 = 12;
/// The "Needs you" list: its heading's height, and the room after it.
fn inbox_title_px() -> i32 {
    line(small_font_size(), 7)
}
const INBOX_GAP: i32 = 6;
/// The features section under the workspaces: the room from the last
/// block to its heading, with a rule across the sidebar halfway, and its
/// heading's height (a header's, as it heads a list of its own).
const SECTION_TOP: i32 = 16;
fn section_title() -> i32 {
    line(small_font_size(), 13)
}
const FEATURES_LABEL: &str = "Features";
/// What a Checks group's row is called, and what goes between its counts.
pub const CHECKS_LABEL: &str = "Checks";
const CHECKS_SEP: &str = " · ";
const SIDES_LABEL: &str = "Sides";
/// How big the "+" on the rule is, the room the rule leaves it each side,
/// and how far past it each way a click still lands on it.
const FEATURES_PLUS: i32 = 16;
const FEATURES_PLUS_GAP: i32 = 2;
const FEATURES_PLUS_REACH: (i32, i32) = (4, 2);
/// The line under a feature row's title holding its stage dots, as high as
/// the biggest of them.
const STAGE_LINE: i32 = super::STAGE_DOT_BIG;
/// The line under a feature's stage dots saying how its stage stands.
fn feature_info_line() -> i32 {
    line(detail_font_size(), 3)
}
/// How far a feature row's lines tuck up under its title.
const FEATURE_TUCK: i32 = 3;
/// How wide a feature's count of repositories is.
const REPO_COUNT_WIDTH: i32 = 44;
/// The most of an inbox row its workspace's name takes, as a part of it.
const INBOX_PLACE: f32 = 0.4;
/// The gap between an agent row's name and what it is on.
const TITLE_GAP: i32 = 6;
/// A GitHub section's chip: the room around its mark and label, and the
/// gap between them; the gap between chips.
const CI_CHIP_PAD: i32 = 4;
const CI_MARK_GAP: i32 = 4;
const CI_CHIP_GAP: i32 = 4;
const CI_PILL_RADIUS: f32 = 4.0;
/// How big GitHub's mark is at the start of a GitHub section.
const CI_ICON_SIZE: i32 = 12;
/// The gap between the GitHub section's widest line label and its chips.
const CI_LABEL_GAP: i32 = 8;
/// The room above and below a GitHub section's lines.
const CI_PAD: i32 = 2;
/// How far the GitHub section's count of other pull requests tints its
/// pill toward the muted text colour at rest; under the pointer, twice as
/// far.
const CI_COUNT_TINT: f32 = 0.15;
/// The room left under the last workspace when the sidebar is scrolled to
/// its end, and the scrollbar's width and its gap from the right edge.
const SCROLL_END: i32 = 8;
const SCROLLBAR_WIDTH: i32 = 4;
const SCROLLBAR_INSET: i32 = 1;
/// Without a font, how wide a character is guessed to be, as a part of
/// its size.
const GUESS_CHAR: f32 = 0.55;

fn header_height(density: Density) -> i32 {
    match density {
        Density::Comfortable => header_row(),
        Density::Compact => header_row_compact(),
    }
}

fn agent_row(density: Density) -> i32 {
    match density {
        Density::Comfortable => agent_row_px(),
        Density::Compact => agent_row_compact(),
    }
}

fn block_gap(density: Density) -> i32 {
    match density {
        Density::Comfortable => BLOCK_GAP,
        Density::Compact => BLOCK_GAP_COMPACT,
    }
}

/// The first line of an agent row at `row`, as `agent_row` tints it when
/// blocked: the part the pulse breathes over.
pub fn blocked_band(row: Rect, density: Density) -> Rect {
    Rectangle::new(
        row.loc,
        (row.size.w, agent_row(density).min(row.size.h)).into(),
    )
}

/// Where the icon of the agent row at `row` goes: at its start, on its
/// first line, `AGENT_ICON` wide.
pub fn agent_icon_rect(row: Rect, density: Density) -> Rect {
    let first = blocked_band(row, density);
    Rectangle::new(
        (row.loc.x + AGENT_ICON_X, row.loc.y).into(),
        (AGENT_ICON, first.size.h).into(),
    )
}

/// Where the status dot of the agent row at `row` goes: left of the
/// row, under its header's kind icon, centred on its first line. Clear
/// of the row's right end, which a panel beside the sidebar can cover.
pub fn agent_dot(row: Rect, density: Density) -> Rect {
    let first = blocked_band(row, density);
    let column = Rectangle::new(
        (row.loc.x - CHILD_X + ICON_X, first.loc.y).into(),
        (ROW_ICON_WIDTH, first.size.h).into(),
    );
    centred_dot(column)
}

/// Where the status mark of a CI chip at `chip` goes: at its start.
pub fn ci_chip_mark(chip: Rect) -> Rect {
    Rectangle::new(
        (chip.loc.x + CI_CHIP_PAD, chip.loc.y).into(),
        (STATUS_WIDTH, chip.size.h).into(),
    )
}

/// Where a workspace header's CI mark goes in its slot `mark`.
fn header_ci_icon(mark: Rect) -> Rect {
    Rectangle::new(
        (mark.loc.x + (CI_SLOT - STATUS_WIDTH) / 2, mark.loc.y).into(),
        (STATUS_WIDTH, mark.size.h).into(),
    )
}

/// Where a workspace header's status mark goes in its status `slot`.
fn header_status_mark(slot: Rect) -> Rect {
    Rectangle::new(slot.loc, (STATUS_SLOT, slot.size.h).into())
}

/// Where the blinking dots of `view` go, laid out (and scrolled) as
/// `layout` on a sidebar `height` high: one per agent row at work (in a
/// workspace or the "Needs you" list), per Checks group with a check
/// running or waiting, per running CI chip, per header
/// whose CI runs or whose status is working. None on a row scrolled
/// under the header or past the bottom.
pub fn sidebar_blinkers(view: &SidebarView, layout: &SidebarLayout, height: i32) -> Vec<Rect> {
    let card = |i: usize, k: usize| view.agents.get(i).and_then(|cards| cards.get(k));
    let at_work = |i: usize, k: usize, row: Rect| {
        card(i, k)
            .filter(|card| card.badge().dot.blinks())
            .map(|_| agent_dot(row, view.state.density))
    };
    let mut dots: Vec<Rect> = layout
        .cards
        .iter()
        .enumerate()
        .flat_map(|(i, rows)| rows.iter().filter_map(move |(k, row)| at_work(i, *k, *row)))
        .chain(
            layout
                .inbox
                .iter()
                .filter_map(|(i, k, row)| at_work(*i, *k, *row)),
        )
        .collect();
    for (i, ws) in view.workspaces.iter().enumerate() {
        let Some(row) = layout.rows.get(i) else {
            continue;
        };
        if let (Some(mark), Some(ci)) = (row.ci, &ws.ci)
            && ci.rollup() == CiState::Running
        {
            dots.push(centred_dot(header_ci_icon(mark)));
        }
        let cards = view.agents.get(i).map_or(&[][..], |cards| cards.as_slice());
        if let Some(Some(group)) = layout.checks.get(i)
            && ChecksSummary::of(cards).is_some_and(|c| c.mark == CiState::Running)
        {
            dots.push(agent_dot(*group, view.state.density));
        }
        if let Some(slot) = row.chip
            && ws.status == Some(AgentStatus::Working)
            && blocked_count(cards) == 0
        {
            dots.push(centred_dot(header_status_mark(slot)));
        }
        let (Some(Some(section)), Some(ci)) = (layout.ci.get(i), &ws.ci) else {
            continue;
        };
        dots.extend(
            ci.chips
                .iter()
                .zip(&section.chips)
                .filter(|(chip, _)| chip.state == CiState::Running)
                .map(|(_, rect)| centred_dot(ci_chip_mark(*rect))),
        );
    }
    dots.retain(|dot| dot.loc.y >= BAR_HEIGHT && dot.loc.y + dot.size.h <= height);
    dots
}

/// Where the blinking dots of the stages that run go, laid out as `layout`:
/// on a feature's row or on the header of its workspace. Their dots are
/// bigger than the rest of `sidebar_blinkers`, so they have a buffer of
/// their own.
pub fn sidebar_stage_blinkers(view: &SidebarView, layout: &SidebarLayout) -> Vec<Rect> {
    let headers = (view.workspaces.iter().zip(&layout.rows))
        .filter_map(|(ws, row)| Some((ws.feature.as_ref()?, row.stages?)));
    let rows = (view.features.iter().zip(&layout.features))
        .map(|(row, rect)| (&row.card, feature_dots_rect(*rect)));
    headers
        .chain(rows)
        .filter_map(|(card, dots)| {
            let k = card.running_dot()?;
            Some(super::stage_dot_rect(dots, card.big_dot(), k))
        })
        .collect()
}

/// How opaque the pulse band over a blocked agent's row is drawn when the
/// pulse stands at `pulse` (0 to 1).
pub fn pulse_alpha(pulse: f32) -> f32 {
    BLOCKED_TINT * (1.0 - BLOCKED_REST) * pulse.clamp(0.0, 1.0)
}

/// One line of what is known of an agent, past its name.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentLine {
    /// What the agent is on, from its terminal title.
    Title(String),
    /// A labelled value.
    Field(String, String),
}

/// What an agent row shows: everything herdr (or Cursor) reports about
/// the agent. The row shows its name and what it is on, and a line per
/// subagent that runs; the rest is for its tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentView {
    /// Which agent; a click on the row shows it.
    pub key: AgentKey,
    /// The folder it works in, for "Copy path".
    pub dir: Option<PathBuf>,
    pub status: AgentStatus,
    /// How herdr names its kind, and the name it was given.
    pub kind: String,
    pub name: Option<String>,
    /// The model it runs, as its status line reports it to herdr.
    pub model: Option<String>,
    pub lines: Vec<AgentLine>,
    /// Whether a "×" on the row closes it (see `close_label`).
    pub closable: bool,
    /// Its subagents that run.
    pub subagents: Vec<SubagentView>,
    /// Whether it also shows in the "Needs you" list at the top.
    pub inbox: bool,
    /// For a test run (see `test_runs`), how it went: its mark shows that
    /// instead of the status.
    pub test: Option<CiState>,
    /// What its badge shows it is.
    pub icon: AgentIcon,
    /// Stopped where it was until resumed (see `agent_pause`): its status
    /// is herdr's from before.
    pub paused: bool,
    /// A stage or retro agent whose turn is the user's, as its card says:
    /// shown as blocked, but nothing was asked (see `stage_turn_at`).
    pub turn: bool,
    /// A Verify check's card: it goes under its workspace's Checks group
    /// (see `ChecksSummary`), not among the agent rows.
    pub check: bool,
}

/// A subagent on its parent's row: what it is on, and the agent a click
/// on its line shows, once known.
#[derive(Clone, Debug, PartialEq)]
pub struct SubagentView {
    pub key: Option<AgentKey>,
    pub task: String,
}

impl AgentView {
    /// The view of `info`, running in herdr pane `pane`.
    pub fn new(info: &AgentInfo, pane: Option<&PaneState>) -> Self {
        let mut lines = Vec::new();
        let field = |label: &str, value: String| AgentLine::Field(label.into(), value);
        let title = info
            .title
            .as_deref()
            .map(tidy_title)
            .filter(|t| !t.is_empty());
        let term_title = info
            .terminal_title_stripped
            .as_deref()
            .or(info.terminal_title.as_deref())
            .map(tidy_title);
        let term_title = term_title.filter(|t| !t.is_empty() && Some(t) != title.as_ref());
        match (title, term_title) {
            (Some(title), term) => {
                lines.push(AgentLine::Title(title));
                lines.extend(term.map(|t| field("Terminal title", t)));
            }
            (None, Some(term)) => lines.push(AgentLine::Title(term)),
            (None, None) => {}
        }
        let kind = info
            .display_agent
            .clone()
            .or_else(|| info.agent.clone())
            .unwrap_or_else(|| "agent".into());
        if let Some(agent) = info.agent.as_ref().filter(|a| **a != kind) {
            lines.push(field("Agent", agent.clone()));
        }
        let root = pane.and_then(repo_root);
        if let Some(cwd) = &info.cwd {
            lines.push(field(FOLDER, short_path(cwd, root)));
        }
        if let Some(fg) = info
            .foreground_cwd
            .as_ref()
            .filter(|fg| Some(*fg) != info.cwd.as_ref())
        {
            lines.push(field("Running in", short_path(fg, root)));
        }
        lines.extend(
            info.state_labels
                .iter()
                .map(|(k, v)| field(&sentence_case(k), v.clone())),
        );
        let model = info.tokens.get("model").filter(|m| !m.is_empty()).cloned();
        lines.extend(
            info.tokens
                .iter()
                .filter(|(k, _)| *k != "model")
                .map(|(k, v)| field(&sentence_case(k), v.clone())),
        );
        Self {
            key: AgentKey::Herdr(info.pane_id.clone()),
            dir: info.cwd.clone(),
            status: info.agent_status,
            kind,
            name: info.name.clone(),
            model,
            lines,
            closable: true,
            subagents: Vec::new(),
            inbox: false,
            test: None,
            icon: AgentIcon::from_info(info),
            paused: false,
            turn: false,
            check: false,
        }
    }

    /// The view of Cursor chat `chat`.
    pub fn cursor(chat: &CursorChat) -> Self {
        let row = &chat.row;
        let field = |label: &str, value: String| AgentLine::Field(label.into(), value);
        let mut lines = Vec::new();
        lines.extend(
            row.subtitle
                .as_deref()
                .map(tidy_title)
                .filter(|t| !t.is_empty())
                .map(AgentLine::Title),
        );
        let dir = row.paths.first().cloned();
        if let Some(dir) = &dir {
            lines.push(field(FOLDER, short_path(dir, None)));
        }
        if let Some(pct) = row.context_pct {
            lines.push(field("Context used", format!("{pct:.0}%")));
        }
        if let Some(files) = row.files.filter(|n| *n > 0) {
            let plural = if files == 1 { "" } else { "s" };
            let (added, removed) = (row.added.unwrap_or(0), row.removed.unwrap_or(0));
            lines.push(field(
                "Changes",
                format!("{files} file{plural} \u{b7} +{added} \u{2212}{removed}"),
            ));
        }
        if row.worktree {
            lines.push(field("Worktree", "its own".into()));
        }
        lines.push(field("chat", row.id.clone()));
        let subagents = chat
            .subagents
            .iter()
            .map(|run| SubagentView {
                key: run.chat.clone().map(AgentKey::Cursor),
                task: run.task.clone().unwrap_or_else(|| "Working".into()),
            })
            .collect();
        // A chat not in agent mode says which it is in.
        let kind = match row.mode_name() {
            Some(mode) => format!("cursor {mode}"),
            None => "cursor".into(),
        };
        Self {
            key: AgentKey::Cursor(row.id.clone()),
            dir,
            status: chat.status,
            kind,
            name: row.name.clone().filter(|n| !n.trim().is_empty()),
            model: chat.model.clone(),
            lines,
            closable: false,
            subagents,
            inbox: false,
            test: None,
            icon: AgentIcon::Cursor,
            paused: false,
            turn: false,
            check: false,
        }
    }

    /// Its badge: its icon, and a dot for how its test run went or else
    /// for its status.
    pub fn badge(&self) -> Badge {
        let dot = match self.test {
            Some(test) => Dot::of_ci(test),
            None if self.paused => Dot::Unknown,
            None => Dot::of_status(self.status),
        };
        Badge {
            icon: self.icon,
            dot,
        }
    }

    /// What it is on: its title line, if any. Paused, it says so instead.
    pub fn title(&self) -> Option<&str> {
        if self.paused {
            return Some("paused");
        }
        self.lines.iter().find_map(|l| match l {
            AgentLine::Title(title) => Some(title.as_str()),
            _ => None,
        })
    }

    /// What its tooltip calls the agent: its kind, then its name and its
    /// model. A name starting with its kind ("claude · Plan") says it.
    pub fn label(&self) -> String {
        let named = (self.name.as_ref()).is_some_and(|n| n.starts_with(self.kind.as_str()));
        [
            (!named).then_some(&self.kind),
            self.name.as_ref(),
            self.model.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// Whether it is busy: working, waiting on the user mid-run, or a
    /// test still running. Closing one asks first.
    pub fn running(&self) -> bool {
        match self.test {
            Some(test) => test == CiState::Running,
            None => matches!(self.status, AgentStatus::Working | AgentStatus::Blocked),
        }
    }

    /// Why it has no "×", when one would be expected: a Cursor chat that
    /// runs before Cursor saved it can't be deleted yet.
    pub fn close_unavailable(&self) -> Option<&'static str> {
        match (&self.key, self.closable) {
            (AgentKey::Cursor(_), false) => {
                Some("Cursor hasn't saved this chat yet; it can be deleted once it has")
            }
            _ => None,
        }
    }

    /// What closing it does, as its "×" and menu say: a terminal agent or
    /// a running test goes with its pane; a finished test run, its card;
    /// a Cursor chat goes from gerdr until it changes again.
    pub fn close_label(&self) -> &'static str {
        match (&self.key, self.running()) {
            (AgentKey::Herdr(_), _) | (AgentKey::Test(_), true) => "Close pane",
            (AgentKey::Test(_), false) => "Dismiss",
            _ => "Delete from gerdr",
        }
    }

    /// What its row calls the agent: the name it was given, else its kind.
    pub fn heading(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.kind)
    }

    /// How many lines its subagents take below its first: one each up to
    /// `SUBAGENT_LINES`, and one counting the rest.
    pub fn subagent_lines(&self) -> usize {
        let n = self.subagents.len();
        if n > SUBAGENT_LINES {
            SUBAGENT_LINES + 1
        } else {
            n
        }
    }

    /// Where line `j` of its subagents sits on its row at `row`: from a
    /// pill's padding before the text to the row's padding.
    pub fn subagent_line(&self, row: Rect, density: Density, j: usize) -> Rect {
        let x = row.loc.x + CHILD_TEXT_X - CHILD_X - PILL_PADDING;
        let y = row.loc.y + agent_row(density) + j as i32 * card_line_px();
        let w = (row.loc.x + row.size.w - CHILD_PAD / 2 - x).max(0);
        Rectangle::new((x, y).into(), (w, card_line_px()).into())
    }

    /// What its status means, said in full: a stage or retro agent's turn says so
    /// in place of "blocked".
    pub fn meaning(&self) -> &'static str {
        if self.turn && self.status == AgentStatus::Blocked {
            YOUR_TURN
        } else {
            status_meaning(self.status)
        }
    }

    /// Everything known of it, for its tooltip under `label`: a line each,
    /// its status first, said in full.
    pub fn tooltip_fields(&self) -> Vec<(String, String)> {
        // A test run says how it went, not what an agent would.
        let status = match self.test {
            Some(state) => test_meaning(state),
            None if self.paused => "Paused until resumed",
            None => self.meaning(),
        };
        let mut fields = vec![("Status".to_owned(), status.to_owned())];
        fields.extend(self.lines.iter().map(|l| match l {
            AgentLine::Title(title) => ("Working on".to_owned(), title.clone()),
            AgentLine::Field(label, value) => (label.clone(), value.clone()),
        }));
        let subagents = self.subagents.iter();
        fields.extend(subagents.map(|sub| (SUBAGENT.to_owned(), sub.task.clone())));
        fields
    }

    /// Its row's height at `density`, in logical pixels: a line, and one
    /// per subagent line.
    pub fn height(&self, density: Density) -> i32 {
        agent_row(density) + self.subagent_lines() as i32 * card_line_px()
    }
}

/// The label of the field holding the folder an agent works in.
const FOLDER: &str = "Folder";
/// The label of a field holding what a subagent that runs is to do.
const SUBAGENT: &str = "Subagent";
/// How many subagents a row shows a line each at most.
pub const SUBAGENT_LINES: usize = 5;
/// How far a subagent's line starts its text in, past its elbow.
const SUBAGENT_INDENT: i32 = 12;

/// `key` as a label: its words split on `_` and `-`, the first capitalised.
fn sentence_case(key: &str) -> String {
    let words = key.replace(['_', '-'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => words,
    }
}

pub fn status_label(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "idle",
        AgentStatus::Working => "working",
        AgentStatus::Blocked => "blocked",
        AgentStatus::Done => "done",
        AgentStatus::Unknown => "unknown",
    }
}

/// What a stage or retro agent waiting on the user means, said in full for
/// a tooltip.
pub const YOUR_TURN: &str = "Your turn, its work waits on you";

/// What `status` means, said in full for a tooltip.
pub fn status_meaning(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "Idle, waiting for a prompt",
        AgentStatus::Working => "Working",
        AgentStatus::Blocked => "Blocked, needs your answer",
        AgentStatus::Done => "Done, not looked at yet",
        AgentStatus::Unknown => "Unknown",
    }
}

/// What a test run's `state` means, said in full for a tooltip.
pub fn test_meaning(state: CiState) -> &'static str {
    match state {
        CiState::Running => "Running",
        CiState::Passed => "Done, passed",
        CiState::Failed => "Done, failed",
        CiState::Unknown => "Done",
    }
}

/// What a workspace header shows: its name and kind, and what its tabs
/// show, put together.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceView {
    pub name: String,
    pub kind: WorkspaceKind,
    /// The most pressing status among its tabs.
    pub status: Option<AgentStatus>,
    pub branch: Option<String>,
    /// Where its folder's repository stands, shown after `branch`.
    pub git: Option<std::sync::Arc<GitStatus>>,
    /// Where its tabs are; the header leaves it to its tooltip.
    pub place: String,
    /// How many tabs it has and what runs in them; empty without herdr.
    /// The tab strip shows this, so the header leaves it to its tooltip.
    pub activity: String,
    /// The app icon its header shows in place of its kind's, if any.
    pub icon: Option<AppIcon>,
    /// What the agents kept under it that its rows leave out are called:
    /// a "+N more" line after the rows counts them.
    pub more_agents: Vec<String>,
    /// The CI and pull requests of its folder's repository: a mark on its
    /// header while folded, else a GitHub section after its agents.
    pub ci: Option<CiView>,
    /// Whether it shows just its header: folded by hand, or quiet.
    pub folded: bool,
    /// Whether it has commands to restart, agents aside (see
    /// `Gerdr::workspace_restarts`): its header then has a button for them.
    pub restart: bool,
    /// The agents its header's strip offers to start, while it is open
    /// (the pointer on its AI button or the strip); else none.
    pub picks: Vec<AgentIcon>,
    /// How many errors its services printed that weren't looked at: a
    /// pill counting them on its header, left of its status.
    pub errors: usize,
    /// The card of the feature it is the workspace of: its stage marks
    /// on the line under its name, and how its stage stands on one more.
    pub feature: Option<super::FeatureCard>,
    /// Whether it is one of the project's sides: under the Sides heading.
    pub side: bool,
    /// Whether its Checks group shows its checks (unfolded by hand).
    pub checks_open: bool,
}

impl WorkspaceView {
    /// The other worktrees of its folder's repository; none on a feature's
    /// card, as those are the main one's and other features'.
    pub fn worktrees(&self) -> &[crate::git::Worktree] {
        match self.feature {
            Some(_) => &[],
            None => self.git.as_ref().map_or(&[], |g| &g.worktrees),
        }
    }

    /// Those of them that need a look: unmerged, changed or gone.
    pub fn needing_attention(&self) -> Vec<&crate::git::Worktree> {
        let all = self.worktrees().iter();
        all.filter(|w| w.needs_attention()).collect()
    }
}

/// What a GitHub section shows: a chip per branch or pull request, a line
/// per group of them, and how many other pull requests the repository has
/// (a count that opens its pull requests page).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiView {
    pub chips: Vec<CiChip>,
    pub other_prs: usize,
}

/// A chip of the GitHub section: a status mark and a label, `main` or
/// `#42`.
#[derive(Clone, Debug, PartialEq)]
pub struct CiChip {
    pub label: String,
    pub state: CiState,
    /// A pull request's title, for the tooltip.
    pub title: Option<String>,
    /// Watched by the user, so it can be unwatched.
    pub watched: bool,
    /// Its checks, by name, for the tooltip.
    pub checks: Vec<(String, CiState)>,
    /// The line it shows on; a view's chips come line by line.
    pub group: Group,
}

impl CiView {
    /// Whether it has anything to show, neither a chip nor another pull
    /// request: nothing shows otherwise.
    pub fn is_empty(&self) -> bool {
        self.chips.is_empty() && self.other_prs == 0
    }

    /// Whether it needs no look: no run failed and no review waits. Its
    /// workspace may then fold itself.
    pub fn quiet(&self) -> bool {
        !self
            .chips
            .iter()
            .any(|c| c.state == CiState::Failed || c.group == Group::Review)
    }

    /// Where its runs stand together, as the header's mark shows it:
    /// failed if one did, else running if one runs, else passed if one
    /// passed.
    pub fn rollup(&self) -> CiState {
        let any = |state| self.chips.iter().any(|c| c.state == state);
        [CiState::Failed, CiState::Running, CiState::Passed]
            .into_iter()
            .find(|s| any(*s))
            .unwrap_or(CiState::Unknown)
    }
}

/// The count of `n` other pull requests, as the GitHub section says it.
fn prs_label(n: usize) -> String {
    format!("+{n} PRs")
}

/// The word the GitHub section's lines of `group` start with.
pub fn group_label(group: Group) -> &'static str {
    match group {
        Group::Branch => "CI",
        Group::Mine => "Mine",
        Group::Review => "Review",
    }
}

/// The colour of the mark of a CI run standing at `state`: a done agent's
/// when it passed, the error colour when it failed, a working agent's
/// while it runs.
pub(super) fn ci_color(state: CiState, p: &Palette) -> Rgb {
    match state {
        CiState::Passed => p.success,
        CiState::Failed => p.error,
        CiState::Running => p.accent,
        CiState::Unknown => p.placeholder,
    }
}

/// How pressing `status` is, for picking the one a workspace shows and
/// ordering the rows.
pub fn urgency(status: AgentStatus) -> u8 {
    match status {
        AgentStatus::Blocked => 4,
        AgentStatus::Done => 3,
        AgentStatus::Working => 2,
        AgentStatus::Idle => 1,
        AgentStatus::Unknown => 0,
    }
}

/// The order `cards` show in: the most pressing first, and among equals
/// as given (by tab). Indices into `cards`.
pub fn card_order(cards: &[AgentView]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(urgency(cards[*i].status)));
    order
}

/// What a workspace's Checks group says of its Verify checks (the cards
/// marked `check`): how many it holds, how many ran (passed or failed;
/// an interrupted one is in the total only) and failed, its mark, and the
/// most pressing status among them, which it sorts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChecksSummary {
    pub total: usize,
    pub ran: usize,
    pub failed: usize,
    /// Running while any of them runs or waits; else failed, interrupted
    /// (unknown), passed: the worst there.
    pub mark: CiState,
    pub status: AgentStatus,
}

impl ChecksSummary {
    /// That of `cards`, while any is a check.
    pub fn of(cards: &[AgentView]) -> Option<Self> {
        let checks: Vec<&AgentView> = cards.iter().filter(|c| c.check).collect();
        let status = checks
            .iter()
            .map(|c| c.status)
            .max_by_key(|s| urgency(*s))?;
        let count = |s: CiState| checks.iter().filter(|c| c.test == Some(s)).count();
        let (passed, failed) = (count(CiState::Passed), count(CiState::Failed));
        let mark = if checks.iter().any(|c| c.status == AgentStatus::Working) {
            CiState::Running
        } else if failed > 0 {
            CiState::Failed
        } else if passed < checks.len() {
            CiState::Unknown
        } else {
            CiState::Passed
        };
        Some(Self {
            total: checks.len(),
            ran: passed + failed,
            failed,
            mark,
            status,
        })
    }

    /// What its row says after "Checks", as (text, how it is coloured)
    /// parts: `wordy` with "ran" and "failed", else the numbers alone.
    pub fn parts(&self, wordy: bool) -> Vec<(String, ChecksPart)> {
        let word = |n: usize, w: &str| match wordy {
            true => format!("{n} {w}"),
            false => n.to_string(),
        };
        let mut parts = vec![
            (self.total.to_string(), ChecksPart::Total),
            (word(self.ran, "ran"), ChecksPart::Ran),
        ];
        if self.failed > 0 {
            parts.push((word(self.failed, "failed"), ChecksPart::Failed));
        }
        parts
    }
}

/// A part of a Checks group's counts, by its colour: muted, the success
/// colour, the error colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecksPart {
    Total,
    Ran,
    Failed,
}

/// A row under a workspace's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildRow {
    /// Agent `k` as the data lists them.
    Card(usize),
    /// The Checks group's own row.
    Checks,
}

/// The rows under a workspace's header showing `cards`: the agent rows as
/// `card_order` has them, its checks' cards left out; the Checks group's
/// row among them by its most pressing check (after the rows as pressing),
/// and while `open` its checks after it, as `cards` lists them.
pub fn child_rows(cards: &[AgentView], open: bool) -> Vec<ChildRow> {
    let loose = card_order(cards).into_iter().filter(|k| !cards[*k].check);
    let mut rows: Vec<ChildRow> = loose.map(ChildRow::Card).collect();
    let Some(checks) = ChecksSummary::of(cards) else {
        return rows;
    };
    let at = rows
        .iter()
        .position(|r| matches!(r, ChildRow::Card(k) if urgency(cards[*k].status) < urgency(checks.status)))
        .unwrap_or(rows.len());
    let members = (0..cards.len()).filter(|k| open && cards[*k].check);
    let group = std::iter::once(ChildRow::Checks).chain(members.map(ChildRow::Card));
    rows.splice(at..at, group);
    rows
}

/// How many rows `cards` take under a folded workspace's header, as its
/// count says: the Checks group counts as one.
pub fn row_count(cards: &[AgentView]) -> usize {
    let loose = cards.iter().filter(|c| !c.check).count();
    loose + usize::from(loose < cards.len())
}

/// How many of `cards` are blocked.
pub fn blocked_count(cards: &[AgentView]) -> usize {
    cards
        .iter()
        .filter(|c| c.status == AgentStatus::Blocked)
        .count()
}

/// The agents the "Needs you" list shows, as (workspace, agent) indices:
/// those marked for it, the most pressing first, and among equals by
/// workspace and as each workspace orders them.
pub fn inbox_order(agents: &[Vec<AgentView>]) -> Vec<(usize, usize)> {
    let mut entries: Vec<(usize, usize)> = agents
        .iter()
        .enumerate()
        .flat_map(|(i, cards)| {
            card_order(cards)
                .into_iter()
                .filter(|k| cards[*k].inbox)
                .map(move |k| (i, k))
        })
        .collect();
    entries.sort_by_key(|(i, k)| std::cmp::Reverse(urgency(agents[*i][*k].status)));
    entries
}

/// What moves in a workspace header: its hover pill's alpha (0 to 16) and
/// whether the pointer is on its "×", its restart button, its AI button,
/// which agent of its strip, its worktree count, its fold chevron, its CI
/// mark; and whether it was folded or unfolded by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowState {
    pub hover: u8,
    pub close: bool,
    pub restart: bool,
    pub agent: bool,
    pub pick: Option<usize>,
    pub worktrees: bool,
    pub fold: bool,
    pub ci: bool,
    /// The pointer is on its git marks.
    pub git: bool,
    /// Which of its feature's stage marks the pointer is on.
    pub stage: Option<usize>,
    /// Folded or unfolded by hand, not left to fold while quiet.
    pub by_hand: bool,
}

/// What moves in an agent row: its hover pill's alpha (0 to 16). A blocked
/// row's pulse is not here: it is composed over the sidebar as its own
/// part (see `blocked_band`), so it never redraws it. Also whether its
/// agent is open (its pane has the keyboard in the shown tab), whether the
/// pointer is on its "×", and the hover alphas of its subagents' lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardState {
    pub hover: u8,
    pub open: bool,
    pub close: bool,
    /// The hover alpha of each of its subagents' lines.
    pub subagents: [u8; SUBAGENT_LINES],
}

/// What moves in a GitHub section: the hover alphas (0 to 16) of the
/// section off its chips and count, of each chip (as `CiView::chips`
/// lists them) and of its count of other pull requests. A part lights
/// alone: the section fades while the pointer is on a chip, as
/// `SidebarHit::pill` has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CiCardState {
    pub hover: u8,
    pub chips: Vec<u8>,
    pub others: u8,
}

impl CiCardState {
    fn chip(&self, k: usize) -> u8 {
        self.chips.get(k).copied().unwrap_or(0)
    }
}

/// What the sidebar shows beyond its data: the density, the hover and
/// pulse alphas, whether the "+" menu is open, and the name being renamed.
/// Alphas are quantized so a buffer drawn from it is drawn again only when
/// a step changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SidebarState {
    pub density: Density,
    /// Per workspace header.
    pub rows: Vec<RowState>,
    /// Per workspace, per agent as the data lists them (not as drawn).
    pub cards: Vec<Vec<CardState>>,
    /// Per workspace, its GitHub section.
    pub ci: Vec<CiCardState>,
    /// Per workspace, its Checks group's row: its hover and whether the
    /// pointer is on its "×".
    pub checks: Vec<CardState>,
    /// The hover alpha of each row of the "Needs you" list, as
    /// `inbox_order` lists them.
    pub inbox: Vec<u8>,
    /// The hover alpha of each feature row, as `SidebarView::features`
    /// lists them.
    pub features: Vec<u8>,
    /// The stage dot under the pointer in a feature row: the row, as
    /// `features` lists them, and the dot.
    pub feature_dot: Option<(usize, usize)>,
    /// The hover alpha of the "+" on the Features section's rule.
    pub features_plus: u8,
    /// The "+" button's hover alpha, and whether its menu is open.
    pub plus: u8,
    pub plus_open: bool,
    /// The repositories button's hover alpha, and whether the panel is
    /// open.
    pub repos: u8,
    pub repos_open: bool,
    /// How many of the project's repositories have uncommitted changes or
    /// are stopped half-way (a merge, a rebase, a conflict), the button's
    /// badge; and whether any is stopped, which turns it red.
    pub repos_changed: usize,
    pub repos_stuck: bool,
    /// Whether any of them has commits to push, and to pull: the button's
    /// ↑ and ↓ marks.
    pub repos_ahead: bool,
    pub repos_behind: bool,
    /// The workspace being renamed, and the name typed so far.
    pub rename: Option<(usize, Line)>,
    /// How far the rows are scrolled up under the header, in logical
    /// pixels, to the fraction (within what they can scroll).
    pub scroll: f64,
    /// How far the rows are moved down past where `scroll` puts them, in
    /// logical pixels, while they stretch past an end (see
    /// `Scroll::overscroll`).
    pub over: f64,
}

impl SidebarState {
    fn row(&self, i: usize) -> RowState {
        self.rows.get(i).copied().unwrap_or_default()
    }

    fn card(&self, i: usize, k: usize) -> CardState {
        self.cards
            .get(i)
            .and_then(|cards| cards.get(k))
            .copied()
            .unwrap_or_default()
    }

    fn ci(&self, i: usize) -> CiCardState {
        self.ci.get(i).cloned().unwrap_or_default()
    }

    fn checks(&self, i: usize) -> CardState {
        self.checks.get(i).copied().unwrap_or_default()
    }

    fn inbox(&self, n: usize) -> u8 {
        self.inbox.get(n).copied().unwrap_or(0)
    }

    fn feature(&self, n: usize) -> u8 {
        self.features.get(n).copied().unwrap_or(0)
    }

    /// The stage dot under the pointer in feature row `n`.
    fn dot_of(&self, n: usize) -> Option<usize> {
        self.feature_dot
            .filter(|(row, _)| *row == n)
            .map(|(_, k)| k)
    }
}

/// Everything the sidebar is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub struct SidebarView {
    pub workspaces: Vec<WorkspaceView>,
    /// Per workspace, the agents running in it.
    pub agents: Vec<Vec<AgentView>>,
    pub active: Option<usize>,
    /// The project shown, by name, and whether its name is lit (under the
    /// pointer, or its menu open).
    pub project: Option<String>,
    pub header_lit: bool,
    /// The project's open features, under its workspaces.
    pub features: Vec<super::FeatureRowView>,
    pub state: SidebarState,
}

impl SidebarView {
    /// Whether anything in it moves: an agent blocked (its pulse), or
    /// something running (its dot blinks).
    pub fn moves(&self) -> bool {
        let cards = self
            .agents
            .iter()
            .flatten()
            .any(|card| card.status == AgentStatus::Blocked || card.badge().dot.blinks());
        let runs = |card: &super::FeatureCard| card.running_dot().is_some();
        cards
            || self.workspaces.iter().any(|ws| {
                ws.status == Some(AgentStatus::Working)
                    || ws.ci.as_ref().is_some_and(|ci| {
                        ci.chips.iter().any(|chip| chip.state == CiState::Running)
                    })
                    || ws.feature.as_ref().is_some_and(runs)
            })
            || self.features.iter().any(|row| runs(&row.card))
    }
}

/// How many agents a strip of agents laid out as `strip` has slots for.
fn strip_slots(strip: Rect) -> usize {
    (strip.size.w / AGENT_SLOT).max(0) as usize
}

/// Where the parts of a workspace header sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowLayout {
    /// The header and its worktree lines.
    pub rect: Rect,
    /// The band holding its name.
    pub title: Rect,
    /// Where its name goes: under the "×", the restart button and the
    /// agent button too while nothing else is right of them, since they
    /// show only under the pointer.
    pub name: Rect,
    /// The line under the name holding its branch, when it has one.
    pub branch: Option<Rect>,
    /// Its fold chevron, when it has anything to fold.
    pub fold: Option<Rect>,
    /// Its status, when it shows: folded, or an agent blocked.
    pub chip: Option<Rect>,
    /// The pill counting its services' errors not looked at, when it has
    /// any: left of its status.
    pub errors: Option<Rect>,
    /// The mark of its CI, while that shows on the header: at the right
    /// end of the branch's line, else of the name's band.
    pub ci: Option<Rect>,
    /// Its "×" close button, at the right end.
    pub close: Rect,
    /// Its button restarting its commands, left of the "×", when it has
    /// commands to restart.
    pub restart: Option<Rect>,
    /// Its AI button, starting an agent in its folder, left of the restart
    /// button, else of the "×".
    pub agent: Rect,
    /// The strip of agents to start while it is open: floating under the
    /// whole header (the name's band and the branch's line), its right
    /// end at the AI button's, so it covers nothing on the header; above
    /// the header instead when it would reach past the sidebar's bottom
    /// (see `SidebarLayout::place_strips`). An `AGENT_SLOT` each, as many
    /// as fit, the last an ellipsis when not all do (see `pick_slots`).
    pub picks: Option<Rect>,
    /// The count of its other worktrees, when it has any.
    pub worktrees: Option<Rect>,
    /// Its feature's stage marks, when it is a feature's workspace: where
    /// the line under its name starts.
    pub stages: Option<Rect>,
    /// Which of those marks is the big one.
    pub stage_big: Option<usize>,
    /// What of that line is free for its git marks, past the stage marks.
    pub git: Option<Rect>,
    /// Its git marks, after its branch or on its feature's line, while it
    /// shows any: they open the repositories panel on its repository.
    pub marks: Option<Rect>,
    /// Its feature's count of repositories, when it holds several.
    pub repos: Option<Rect>,
    /// The line under the stage marks saying how its stage stands.
    pub info: Option<Rect>,
    /// The lines under the header of the worktrees needing a look, when
    /// it shows any.
    pub attention: Option<Rect>,
}

impl RowLayout {
    /// Where the buttons showing only under the pointer start: the AI
    /// button.
    pub fn buttons_x(&self) -> i32 {
        self.agent.loc.x
    }

    /// How many slots its strip of agents has.
    pub fn pick_slots(&self) -> usize {
        self.picks.map_or(0, strip_slots)
    }

    /// Where its strip of agents sits under the header, and over it.
    fn strip_spots(&self) -> (i32, i32) {
        let line = self.branch.or(self.stages).map_or(0, |b| b.size.h);
        let info = self.info.map_or(0, |i| i.size.h);
        let below = self.agent.loc.y + self.agent.size.h + line + info;
        (below, self.agent.loc.y - STRIP_HEIGHT)
    }

    /// The gap between the AI button and its open strip of agents: the
    /// branch's line over which the pointer goes from one to the other.
    /// It takes no hits from the line (its worktree count and CI mark
    /// stay clickable); the strip only stays open over it.
    pub fn strip_bridge(&self) -> Option<Rect> {
        let strip = self.picks?;
        let top = self.agent.loc.y + self.agent.size.h;
        (strip.loc.y > top).then(|| {
            Rectangle::new(
                (strip.loc.x, top).into(),
                (strip.size.w, strip.loc.y - top).into(),
            )
        })
    }

    /// Slot `k` of its strip of agents, from the left.
    pub fn pick(&self, k: usize) -> Option<Rect> {
        let strip = self.picks.filter(|_| k < self.pick_slots())?;
        Some(Rectangle::new(
            (strip.loc.x + k as i32 * AGENT_SLOT, strip.loc.y).into(),
            (AGENT_SLOT, strip.size.h).into(),
        ))
    }

    /// The field the name turns into while renaming: over the name and
    /// the branch.
    pub fn rename_field(&self) -> Rect {
        let x = self.name.loc.x - RENAME_INSET;
        let y = self.title.loc.y + (self.title.size.h - rename_height()) / 2;
        let end = [self.worktrees, self.ci, self.errors, self.chip]
            .into_iter()
            .flatten()
            .filter(|r| r.loc.y == self.title.loc.y)
            .map(|r| r.loc.x)
            .min()
            .unwrap_or(self.buttons_x())
            - 2;
        Rectangle::new((x, y).into(), ((end - x).max(0), rename_height()).into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarLayout {
    /// The project's name, opening the project menu: the pill at the left
    /// of the header, exactly as it lights up.
    pub header: Rect,
    /// The "+" button at the right of the header, opening the menu of what
    /// to add.
    pub plus: Rect,
    /// The button left of the "+", opening the repositories panel.
    pub repos: Rect,
    /// The "Needs you" heading, when the list shows, and its rows: each
    /// with its agent's workspace and index among that workspace's agents.
    pub inbox_title: Option<Rect>,
    pub inbox: Vec<(usize, usize, Rect)>,
    /// The "Features" heading under the workspaces, when the project has
    /// open features, and a row per feature (see `with_features`).
    pub features_title: Option<Rect>,
    pub features: Vec<Rect>,
    /// The "Sides" heading over the project's sides, when it has any, and
    /// how many there are.
    pub sides_title: Option<Rect>,
    pub sides: usize,
    /// Which stage dot of each of those rows is the big one.
    pub feature_big: Vec<Option<usize>>,
    /// The "+" on the rule over the heading, starting a feature; and the
    /// pill on the heading counting the features that wait for the user
    /// (see `with_feature_head`).
    pub features_plus: Option<Rect>,
    pub features_waiting: Option<Rect>,
    /// How many of the workspaces are features'.
    pub feature_workspaces: usize,
    /// One per workspace.
    pub rows: Vec<RowLayout>,
    /// Per workspace, its agent rows as drawn (the most pressing first):
    /// each with its index among the workspace's agents as the data lists
    /// them. None while folded.
    pub cards: Vec<Vec<(usize, Rect)>>,
    /// Per workspace, the "×" of each agent row that has one, by its index.
    pub card_closes: Vec<Vec<(usize, Rect)>>,
    /// Per workspace, the lines of the subagents a click shows: each with
    /// its agent's index and its own among the agent's subagents.
    pub subagents: Vec<Vec<(usize, usize, Rect)>>,
    /// Per workspace, the "+N more" line after its agent rows, if it has
    /// one.
    pub more: Vec<Option<Rect>>,
    /// Per workspace, its Checks group's row, if it has checks and shows
    /// what is under its header.
    pub checks: Vec<Option<Rect>>,
    /// Per workspace, its GitHub section, if it shows one.
    pub ci: Vec<Option<CiLayout>>,
    /// Per workspace, all it takes: its header, what is under it and the
    /// gap after them.
    pub blocks: Vec<Rect>,
    /// The gap closing each block.
    pub block_gap: i32,
    /// How far everything under the header is scrolled up (see `scrolled`).
    pub scroll: i32,
}

/// Where the parts of a GitHub section sit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiLayout {
    pub card: Rect,
    /// One per chip, as `CiView::chips` lists them.
    pub chips: Vec<Rect>,
    /// The label starting each line of chips, by the group it names, in
    /// the band of that line's chips.
    pub labels: Vec<(Group, Rect)>,
    /// The count of other pull requests, when there are any.
    pub others: Option<Rect>,
}

/// Where the "×" of an agent row at `row` sits: at the right end of its
/// first line.
pub fn card_close(row: Rect, density: Density) -> Rect {
    Rectangle::new(
        (row.loc.x + row.size.w - CLOSE_SLOT, row.loc.y).into(),
        (CLOSE_SLOT, agent_row(density)).into(),
    )
}

/// Where the "×" dismissing a Checks group's checks sits on its row at
/// `row`: where an agent row's is.
pub fn checks_close(row: Rect) -> Rect {
    Rectangle::new(
        (row.loc.x + row.size.w - CLOSE_SLOT, row.loc.y).into(),
        (CLOSE_SLOT, row.size.h).into(),
    )
}

/// Where the chevron folding a Checks group's row at `row` sits: where
/// an agent row's icon is, from the row's start.
pub fn checks_fold(row: Rect) -> Rect {
    Rectangle::new(row.loc, (AGENT_ICON_X + AGENT_ICON, row.size.h).into())
}

/// What is under a point of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarHit {
    /// The project's name.
    Header,
    /// The "+" button.
    Plus,
    /// The repositories button.
    Repos,
    /// Workspace `i`: its header off any part below, its name, its status,
    /// the count of its services' errors, its "×", its restart button, its
    /// agent button, the count of its other worktrees, its fold chevron,
    /// the mark of its CI.
    Row(usize),
    Name(usize),
    Chip(usize),
    Errors(usize),
    Close(usize),
    Restart(usize),
    NewAgent(usize),
    /// Slot `k` of the strip of agents its AI button opens.
    PickAgent(usize, usize),
    Worktrees(usize),
    Fold(usize),
    CiMark(usize),
    /// Its git marks: they open the repositories panel on its repository.
    GitMarks(usize),
    /// Stage dot `k` of the feature it is the workspace of.
    Stage(usize, usize),
    /// Line `k` of workspace `i`'s worktrees needing a look: the worktree
    /// `k` of `WorkspaceView::needing_attention`, or the "+N more" line.
    Attention(usize, usize),
    /// Agent `k` (as the data lists them) of workspace `i`: its row, its
    /// "×", and the line of its subagent `j`.
    Card(usize, usize),
    CardClose(usize, usize),
    Subagent(usize, usize, usize),
    /// The "Needs you" list's heading: it opens the inbox.
    InboxTitle,
    /// Agent `k` of workspace `i` in the "Needs you" list.
    Inbox(usize, usize),
    /// The "+N more" line after workspace `i`'s agent rows.
    More(usize),
    /// Workspace `i`'s Checks group: its row off its chevron and "×" (its
    /// menu), its chevron (folds it) and its "×" (dismisses them all).
    Checks(usize),
    ChecksFold(usize),
    ChecksClose(usize),
    /// The "Features" heading: it opens the feature panel.
    FeaturesTitle,
    /// The "+" on the Features section's rule: it starts a feature.
    NewFeature,
    /// The heading's count of features waiting for the user: it opens the
    /// inbox on their gates.
    FeaturesWaiting,
    /// Feature `n` of `SidebarView::features`, and stage dot `k` of it.
    Feature(usize),
    FeatureDot(usize, usize),
    /// Workspace `i`'s GitHub section off its chips and count (its mark,
    /// its line labels, the gaps), chip `k` of it (as `CiView::chips` lists
    /// them), and its count of other pull requests.
    Ci(usize),
    CiChip(usize, usize),
    CiPrs(usize),
}

impl SidebarHit {
    /// The workspace whose header a hit is on any part of.
    pub fn row(self) -> Option<usize> {
        match self {
            Self::Row(i)
            | Self::Name(i)
            | Self::Chip(i)
            | Self::Errors(i)
            | Self::Close(i)
            | Self::Restart(i)
            | Self::NewAgent(i)
            | Self::PickAgent(i, _)
            | Self::Worktrees(i)
            | Self::Fold(i)
            | Self::CiMark(i)
            | Self::GitMarks(i)
            | Self::Stage(i, _)
            | Self::Attention(i, _) => Some(i),
            _ => None,
        }
    }

    /// Whether it moves as the rows scroll: all but the header's parts.
    pub fn scrolls(self) -> bool {
        !matches!(self, Self::Header | Self::Plus | Self::Repos)
    }

    /// What lights up under this hit: a header for any part of it, an
    /// agent row for its "×"; anything else (a GitHub chip, its count, an
    /// inbox row) itself.
    pub fn pill(self) -> Self {
        match (self.row(), self) {
            (Some(i), _) => Self::Row(i),
            (None, Self::CardClose(i, k)) => Self::Card(i, k),
            (None, Self::FeatureDot(n, _)) => Self::Feature(n),
            (None, Self::ChecksFold(i) | Self::ChecksClose(i)) => Self::Checks(i),
            (None, _) => self,
        }
    }
}

impl SidebarLayout {
    /// What is at `pos`. Rows scrolled under the header are not.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<SidebarHit> {
        let inside = |r: Rect| r.to_f64().contains(pos);
        if inside(self.plus) {
            return Some(SidebarHit::Plus);
        }
        if inside(self.repos) {
            return Some(SidebarHit::Repos);
        }
        if inside(self.header) {
            return Some(SidebarHit::Header);
        }
        if pos.y < BAR_HEIGHT as f64 {
            return None;
        }
        // An open strip of agents floats over what is under its header.
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(strip) = row.picks.filter(|r| inside(*r)) {
                let k = ((pos.x - strip.loc.x as f64) / AGENT_SLOT as f64) as usize;
                return Some(SidebarHit::PickAgent(i, k));
            }
        }
        if self.inbox_title.is_some_and(inside) {
            return Some(SidebarHit::InboxTitle);
        }
        if let Some((i, k, _)) = self.inbox.iter().find(|(_, _, rect)| inside(*rect)) {
            return Some(SidebarHit::Inbox(*i, *k));
        }
        if self
            .features_plus
            .is_some_and(|r| inside(features_plus_reach(r)))
        {
            return Some(SidebarHit::NewFeature);
        }
        if self.features_waiting.is_some_and(inside) {
            return Some(SidebarHit::FeaturesWaiting);
        }
        if self.features_title.is_some_and(inside) {
            return Some(SidebarHit::FeaturesTitle);
        }
        if let Some(n) = self.features.iter().position(|r| inside(*r)) {
            let dots = feature_dots_rect(self.features[n]);
            return Some(if inside(dots) {
                let big = self.feature_big.get(n).copied().flatten();
                SidebarHit::FeatureDot(n, super::stage_dot_at(dots, big, pos.x))
            } else {
                SidebarHit::Feature(n)
            });
        }
        for (i, closes) in self.card_closes.iter().enumerate() {
            if let Some((k, _)) = closes.iter().find(|(_, rect)| inside(*rect)) {
                return Some(SidebarHit::CardClose(i, *k));
            }
        }
        for (i, lines) in self.subagents.iter().enumerate() {
            if let Some((k, j, _)) = lines.iter().find(|(_, _, rect)| inside(*rect)) {
                return Some(SidebarHit::Subagent(i, *k, *j));
            }
        }
        for (i, cards) in self.cards.iter().enumerate() {
            if let Some((k, _)) = cards.iter().find(|(_, rect)| inside(*rect)) {
                return Some(SidebarHit::Card(i, *k));
            }
        }
        if let Some((i, row)) =
            (self.checks.iter().enumerate()).find_map(|(i, r)| Some((i, r.filter(|r| inside(*r))?)))
        {
            return Some(match (inside(checks_fold(row)), inside(checks_close(row))) {
                (true, _) => SidebarHit::ChecksFold(i),
                (_, true) => SidebarHit::ChecksClose(i),
                _ => SidebarHit::Checks(i),
            });
        }
        if let Some(i) = self.more.iter().position(|m| m.is_some_and(inside)) {
            return Some(SidebarHit::More(i));
        }
        for (i, ci) in self.ci.iter().enumerate() {
            let Some(ci) = ci.as_ref().filter(|ci| inside(ci.card)) else {
                continue;
            };
            return Some(if ci.others.is_some_and(inside) {
                SidebarHit::CiPrs(i)
            } else if let Some(k) = ci.chips.iter().position(|r| inside(*r)) {
                SidebarHit::CiChip(i, k)
            } else {
                SidebarHit::Ci(i)
            });
        }
        let (i, row) = self.rows.iter().enumerate().find(|(_, r)| inside(r.rect))?;
        Some(if inside(row.close) {
            SidebarHit::Close(i)
        } else if row.restart.is_some_and(inside) {
            SidebarHit::Restart(i)
        } else if inside(row.agent) {
            SidebarHit::NewAgent(i)
        } else if row.fold.is_some_and(inside) {
            SidebarHit::Fold(i)
        } else if row.worktrees.is_some_and(inside) {
            SidebarHit::Worktrees(i)
        } else if row.ci.is_some_and(inside) {
            SidebarHit::CiMark(i)
        } else if row.marks.is_some_and(inside) {
            SidebarHit::GitMarks(i)
        } else if let Some(dots) = row.stages.filter(|r| inside(*r)) {
            SidebarHit::Stage(i, super::stage_dot_at(dots, row.stage_big, pos.x))
        } else if let Some(lines) = row.attention.filter(|r| inside(*r)) {
            SidebarHit::Attention(
                i,
                ((pos.y - lines.loc.y as f64) / tab_line() as f64) as usize,
            )
        } else if row.chip.is_some_and(inside) {
            SidebarHit::Chip(i)
        } else if row.errors.is_some_and(inside) {
            SidebarHit::Errors(i)
        } else if inside(row.name) {
            SidebarHit::Name(i)
        } else {
            SidebarHit::Row(i)
        })
    }
}

/// Where the header's parts, the "Needs you" list, the headers of
/// `workspaces`, their `agents` rows and their GitHub sections sit in a
/// sidebar `width` wide, in comfortable density.
#[cfg(all(test, feature = "desktop"))]
pub fn sidebar_layout(
    workspaces: &[WorkspaceView],
    agents: &[Vec<AgentView>],
    width: i32,
) -> SidebarLayout {
    sidebar_layout_at(workspaces, agents, width, Density::Comfortable)
}

/// Where the header's parts sit in a sidebar `width` wide: the project's
/// name, the repositories button and the "+".
fn header_rects(width: i32) -> (Rect, Rect, Rect) {
    let plus = Rectangle::new(
        (
            width - GAP - HEADER_MARGIN - HEADER_BUTTON,
            (BAR_HEIGHT - HEADER_BUTTON) / 2,
        )
            .into(),
        (HEADER_BUTTON, HEADER_BUTTON).into(),
    );
    let repos = Rectangle::new(
        (plus.loc.x - HEADER_BUTTON_GAP - HEADER_BUTTON, plus.loc.y).into(),
        plus.size,
    );
    let header = Rectangle::new(
        (ROW_INSET, 5).into(),
        (
            (repos.loc.x - HEADER_GAP - ROW_INSET).max(0),
            BAR_HEIGHT - 10,
        )
            .into(),
    );
    (header, repos, plus)
}

/// Where the "Needs you" list of `n` agents sits from `y` down in a
/// sidebar `width` wide: its heading and its rows, none when it is empty,
/// and where what follows it starts.
fn inbox_rects(n: usize, y: i32, width: i32, density: Density) -> (Option<Rect>, Vec<Rect>, i32) {
    if n == 0 {
        return (None, Vec::new(), y);
    }
    let title = Rectangle::new((0, y).into(), (width - GAP, inbox_title_px()).into());
    let child_w = (width - GAP - ROW_INSET - CHILD_X).max(0);
    let mut y = y + inbox_title_px();
    let rows = (0..n)
        .map(|_| {
            let rect = Rectangle::new((CHILD_X, y).into(), (child_w, agent_row(density)).into());
            y += rect.size.h + CHILD_GAP;
            rect
        })
        .collect();
    (Some(title), rows, y + INBOX_GAP)
}

/// The features section with `n` rows starting at `y` (where the
/// workspaces' blocks end) in a sidebar `width` wide: its heading, under
/// a rule, when `heading` (else the rows start at `y`); its rows, lined
/// up with the agent rows; and where it ends.
fn features_rects(
    n: usize,
    y: i32,
    heading: bool,
    width: i32,
    density: Density,
) -> (Option<Rect>, Vec<Rect>, i32) {
    if n == 0 {
        return (None, Vec::new(), y);
    }
    let title = heading.then(|| features_title_rect(y, width));
    // A row per feature, as an agent row with lines under its first for
    // the stage dots and how the stage stands.
    let child_w = (width - GAP - ROW_INSET - CHILD_X).max(0);
    let mut y = title.map_or(y, |t| t.loc.y + section_title());
    let rows = (0..n)
        .map(|_| {
            let h = agent_row(density) + STAGE_LINE + feature_info_line() - FEATURE_TUCK;
            let rect = Rectangle::new((CHILD_X, y).into(), (child_w, h).into());
            y += h + CHILD_GAP;
            rect
        })
        .collect();
    (title, rows, y + INBOX_GAP)
}

/// The part of `r` from `x`, `w` wide.
fn within_x(r: Rect, x: i32, w: i32) -> Rect {
    Rectangle::new((x, r.loc.y).into(), (w, r.size.h).into())
}

/// Where a feature row at `row` has its stage dots: where its title
/// starts, on the line above the last.
pub(super) fn feature_dots_rect(row: Rect) -> Rect {
    Rectangle::new(
        (
            row.loc.x - CHILD_X + NAME_X,
            row.loc.y + row.size.h - feature_info_line() - STAGE_LINE,
        )
            .into(),
        (
            super::stage_marks_width(crate::feature::Stage::ALL.len()),
            STAGE_LINE,
        )
            .into(),
    )
}

/// Where a feature row at `row` says how its stage stands: its last line.
fn feature_info_rect(row: Rect) -> Rect {
    Rectangle::new(
        (
            row.loc.x - CHILD_X + NAME_X,
            row.loc.y + row.size.h - feature_info_line(),
        )
            .into(),
        (
            row.size.w - (NAME_X - CHILD_X) - CHILD_PAD,
            feature_info_line(),
        )
            .into(),
    )
}

/// The "Features" heading of a section starting at `y`, under its rule,
/// in a sidebar `width` wide.
fn features_title_rect(y: i32, width: i32) -> Rect {
    Rectangle::new(
        (0, y + SECTION_TOP).into(),
        (width - GAP, section_title()).into(),
    )
}

/// The "+" of the heading at `title`: on the rule over it, in the column
/// of the workspaces' "×".
fn features_plus_rect(title: Rect) -> Rect {
    let right = title.loc.x + title.size.w - ROW_INSET;
    Rectangle::new(
        (
            right - (CLOSE_SLOT + FEATURES_PLUS) / 2,
            title.loc.y - SECTION_TOP,
        )
            .into(),
        (FEATURES_PLUS, SECTION_TOP).into(),
    )
}

/// How far a click lands on the "+" at `plus`.
fn features_plus_reach(plus: Rect) -> Rect {
    let (x, y) = FEATURES_PLUS_REACH;
    Rectangle::new(
        (plus.loc.x - x, plus.loc.y - y).into(),
        (plus.size.w + 2 * x, plus.size.h + 2 * y).into(),
    )
}

/// How many features of `workspaces` and `rows` wait for the user.
pub fn features_waiting(workspaces: &[WorkspaceView], rows: &[super::FeatureRowView]) -> usize {
    let on_workspaces = workspaces.iter().filter_map(|ws| ws.feature.as_ref());
    let cards = on_workspaces.chain(rows.iter().map(|row| &row.card));
    cards.filter(|card| card.gate).count()
}

/// Where a part of the features section with `n` rows, from its top,
/// puts its heading when it has one (`heading`) and its rows; and where
/// it ends. A heading alone is that of the feature workspaces under it.
fn features_part_rects(
    heading: bool,
    n: usize,
    width: i32,
    density: Density,
) -> (Option<Rect>, Vec<Rect>, i32) {
    if heading && n == 0 {
        let title = features_title_rect(0, width);
        return (Some(title), Vec::new(), title.loc.y + title.size.h);
    }
    features_rects(n, 0, heading, width, density)
}

/// The first of `workspaces` from which on all are features' (have stage
/// marks): the Features section starts there, over them. None without any
/// feature workspace at the end.
fn features_from(workspaces: &[WorkspaceView]) -> Option<usize> {
    let n = (workspaces.iter().rev())
        .take_while(|ws| ws.feature.is_some())
        .count();
    (n > 0).then(|| workspaces.len() - n)
}

/// Where workspace `held` goes when dragged to height `y`: the first place
/// where its block would hold `y`, the first or last above or below them
/// all. `held` stays put while `y` falls between two such places.
pub fn workspace_slot(blocks: &[Rect], held: usize, y: f64) -> usize {
    let Some(first) = blocks.first() else {
        return held;
    };
    let others: Vec<_> = (0..blocks.len()).filter(|i| *i != held).collect();
    let height = blocks[held].size.h as f64;
    let mut top = first.loc.y as f64;
    for to in 0..blocks.len() {
        if y < top + height {
            return if y >= top || to == 0 { to } else { held };
        }
        if let Some(other) = others.get(to) {
            top += blocks[*other].size.h as f64;
        }
    }
    blocks.len() - 1
}

/// A quantized alpha from `SidebarState` as a fraction.
fn alpha(step: u8) -> f32 {
    (step as f32 / ALPHA_STEPS).clamp(0.0, 1.0)
}

/// The field renaming a workspace, drawn in `area` (see
/// `RowLayout::rename_field`) and showing `line`, for clicks into it.
pub fn sidebar_rename_field(area: Rect, line: &Line, scale: f64) -> FieldSpot {
    let (x, _, w, _) = rect_px(area, scale);
    let pad = (RENAME_INSET as f32 * scale as f32).round();
    FieldSpot {
        size: font_size(),
        area,
        text: (x + pad, x + w - pad),
        line: line.clone(),
    }
}

/// What the sidebar's header shows: the project's name and whether it is
/// lit, the "+" and repositories buttons' hover alphas and whether what
/// they open is, and the repositories button's badge.
#[derive(Clone, Debug, PartialEq)]
struct SidebarHead {
    /// No workspace shows: a hint under the header says how to add one.
    empty: bool,
    project: Option<String>,
    lit: bool,
    plus: u8,
    plus_open: bool,
    repos: u8,
    repos_open: bool,
    repos_changed: usize,
    repos_stuck: bool,
    repos_ahead: bool,
    repos_behind: bool,
}

impl SidebarHead {
    fn of(view: &SidebarView) -> Self {
        let state = &view.state;
        Self {
            empty: view.workspaces.is_empty(),
            project: view.project.clone(),
            lit: view.header_lit,
            plus: state.plus,
            plus_open: state.plus_open,
            repos: state.repos,
            repos_open: state.repos_open,
            repos_changed: state.repos_changed,
            repos_stuck: state.repos_stuck,
            repos_ahead: state.repos_ahead,
            repos_behind: state.repos_behind,
        }
    }
}

/// Where the scrollbar of a sidebar `size` big runs: along its right
/// edge, under the header.
fn scroll_track(size: Size<i32, Logical>) -> Rect {
    Rectangle::new(
        (
            size.w - GAP - SCROLLBAR_INSET - SCROLLBAR_WIDTH,
            BAR_HEIGHT + SCROLLBAR_INSET,
        )
            .into(),
        (SCROLLBAR_WIDTH, size.h - BAR_HEIGHT - 2 * SCROLLBAR_INSET).into(),
    )
}

/// The fill of a blocked card's status pill: the warning colour over the
/// panel, not over the card, so its label reads at 4.5:1 or more however
/// lit the card is (hovered, open, pulsing), in both themes.
fn blocked_pill(p: &Palette) -> Rgb {
    mix(p.panel, p.warning, BLOCKED_PILL_TINT)
}

/// How far apart `a` and `b` are in WCAG contrast, 1 to 21.
pub(super) fn contrast(a: Rgb, b: Rgb) -> f32 {
    let luminance = |[r, g, b]: Rgb| {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Of `p.on_accent` and `p.text`, the one that reads best on `fill`, so
/// a count or label on a coloured pill keeps its contrast in both themes.
pub(super) fn ink_on(fill: Rgb, p: &Palette) -> Rgb {
    if contrast(p.on_accent, fill) >= contrast(p.text, fill) {
        p.on_accent
    } else {
        p.text
    }
}

/// How far above its top a workspace's block buffer reaches: a name being
/// renamed stands out of a compact header's band.
const BLOCK_OVER: i32 = 2;

/// What a workspace's block is drawn from: its view and its agents',
/// whether it is the active one, what moves in it, the name typed while
/// it is renamed, the density, the sidebar's width, the theme and the
/// scale. Not where it is.
/// What an open strip of agents shows: its agents, the one lit, its
/// size, the theme and the scale. Not where it is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StripKey {
    pub(super) picks: Vec<AgentIcon>,
    pub(super) pick: Option<usize>,
    pub(super) size: Size<i32, Logical>,
    pub(super) theme: super::Theme,
    pub(super) scale: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct BlockKey {
    ws: WorkspaceView,
    cards: Vec<AgentView>,
    active: bool,
    row: RowState,
    states: Vec<CardState>,
    ci: CiCardState,
    checks: CardState,
    rename: Option<Line>,
    density: Density,
    width: i32,
    theme: super::Theme,
    scale: f64,
}

impl BlockKey {
    /// A sidebar of this workspace alone, as the key has it.
    fn view(&self) -> SidebarView {
        SidebarView {
            workspaces: vec![self.ws.clone()],
            agents: vec![self.cards.clone()],
            active: self.active.then_some(0),
            project: None,
            header_lit: false,
            features: Vec::new(),
            state: SidebarState {
                density: self.density,
                rows: vec![self.row],
                cards: vec![self.states.clone()],
                ci: vec![self.ci.clone()],
                checks: vec![self.checks],
                rename: self.rename.clone().map(|line| (0, line)),
                ..SidebarState::default()
            },
        }
    }
}

/// What the "Needs you" list is drawn from: each row's agent, its
/// workspace's name and its hover alpha; then as `BlockKey`.
#[derive(Clone, Debug, PartialEq)]
struct InboxKey {
    rows: Vec<(AgentView, String, u8)>,
    density: Density,
    width: i32,
    theme: super::Theme,
    scale: f64,
}

/// What the Features heading says: how many features there are and how
/// many wait for the user, and its "+" button's hover alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FeaturesHeading {
    count: usize,
    waiting: usize,
    plus: u8,
}

/// What the feature rows are drawn from: each row and its hover alpha;
/// then as `BlockKey`.
#[derive(Clone, Debug, PartialEq)]
struct FeaturesKey {
    /// The heading, when the part starts with it.
    heading: Option<FeaturesHeading>,
    rows: Vec<(super::FeatureRowView, u8, Option<usize>)>,
    density: Density,
    width: i32,
    theme: super::Theme,
    scale: f64,
}

/// What the Sides heading is drawn from: its count, the sidebar's width,
/// the theme and the scale.
type SidesKey = (usize, i32, super::Theme, f64);

/// What the sidebar's frame is drawn from: its header, its size, the theme
/// and the scale.
type FrameKey = (SidebarHead, Size<i32, Logical>, super::Theme, f64);
