//! The tab strip: what each tab shows, where the tabs, the "+" button, the
//! chips and the watch button at the right end and the theme switch go,
//! and how the strip is drawn. Every rect the layout hands out is the rect the painter draws,
//! so a click lands where the pill is.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    Badge, Dot, FieldSpot, GAP, NEW_TAB_SIZE, PADDING, Rect, TAB_MAX_WIDTH, ThemeMode, dot_slot,
    field_text, font_size, line, row_dot, small_font_size, status_label,
};
use crate::agents::icons::AgentIcon;
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::panes::herdr::{AgentInfo, AgentStatus, PaneState, Process, TabDetail};
use crate::panes::prepare::is_interactive_shell;
use crate::sys::paths::{repo_root, short_path, tidy_title};
use crate::ui::text_field::Line;

/// What a tab shows: its title, and everything herdr reports about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabView {
    /// Its name, or what runs in it (see `TabView::derive`).
    pub title: String,
    /// The most pressing status among its agents, if it has any.
    pub status: Option<AgentStatus>,
    /// The Git branches its panes are on.
    pub branch: Option<String>,
    /// The repository and the folders its panes are in.
    pub place: String,
    /// What runs in its panes: agents, foreground processes, terminal
    /// titles; the distinct ones, split by "  |  ". Idle shells say nothing.
    pub activity: String,
    /// Whether its focused terminal's command runs again after a reboot:
    /// `None` when nothing runs in it.
    pub restart: Option<bool>,
    /// Whether its focused pane shows a GitHub page: its tab carries
    /// GitHub's mark.
    pub github: bool,
    /// The icon of the agent its status is of: the one in its focused
    /// pane, else the first standing as the tab does.
    pub agent: Option<AgentIcon>,
    /// One of its panes is zoomed to fill it: it carries a mark that
    /// unzooms it.
    pub zoomed: bool,
    /// It is a feature's panel tab: it has no "×" (see `Tab::pinned`).
    pub pinned: bool,
    /// On a feature's panel tab, the stage the feature is at: the tab
    /// shows it in place of its title.
    pub stage: Option<&'static str>,
    /// A feature's work runs in it with no agent: checks not ended, sandbox
    /// commands. Its dot blinks, with no agent's icon.
    pub running: bool,
}

/// What `TabView::derive` was given for a herdr tab, and gave.
struct Derived {
    label: Option<String>,
    window: Option<String>,
    detail: TabDetail,
    agents: Vec<AgentInfo>,
    view: TabView,
}

/// How many tabs `DERIVED` keeps before it starts over: every tab of a
/// session, many times over.
const DERIVED_MAX: usize = 512;

thread_local! {
    /// The views `TabView::derive` gave lately, by herdr tab id. The strip
    /// and the sidebar derive every tab every frame, about a tenth of
    /// gerdr's time with 45 panes, while herdr's report changes once a
    /// second.
    static DERIVED: std::cell::RefCell<std::collections::HashMap<String, Derived>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

impl TabView {
    /// The view of a tab whose first window is titled `title`, mirroring
    /// herdr tab `detail` (if any), whose agents are among `agents`. The
    /// title is only a fallback: see `derive`, which also takes the name
    /// the tab was given.
    pub fn new(title: String, detail: Option<&TabDetail>, agents: &[AgentInfo]) -> Self {
        Self::derive(None, Some(&title), detail, agents)
    }

    /// The view of a tab named `label` (if it was given a name) whose first
    /// window is titled `window` (if it has one), mirroring herdr tab
    /// `detail` (if any), whose agents are among `agents`. Its title is the
    /// name; else what the focused pane runs; else the folder it is in;
    /// else the window's title, tidied. The window title of a bare
    /// terminal ("Alacritty") says nothing and is never used.
    pub fn derive(
        label: Option<&str>,
        window: Option<&str>,
        detail: Option<&TabDetail>,
        agents: &[AgentInfo],
    ) -> Self {
        let Some(detail) = detail else {
            return Self::derive_now(label, window, None, agents);
        };
        // Only its panes' agents count (each found by its pane).
        let mine: Vec<&AgentInfo> = (agents.iter())
            .filter(|a| detail.panes.iter().any(|p| p.pane_id == a.pane_id))
            .collect();
        DERIVED.with_borrow_mut(|memo| {
            if let Some(d) = memo.get(&detail.tab.tab_id)
                && d.label.as_deref() == label
                && d.window.as_deref() == window
                && d.detail == *detail
                && d.agents.iter().eq(mine.iter().copied())
            {
                return d.view.clone();
            }
            let agents: Vec<AgentInfo> = mine.into_iter().cloned().collect();
            let view = Self::derive_now(label, window, Some(detail), &agents);
            if memo.len() >= DERIVED_MAX {
                memo.clear();
            }
            memo.insert(
                detail.tab.tab_id.clone(),
                Derived {
                    label: label.map(str::to_owned),
                    window: window.map(str::to_owned),
                    detail: detail.clone(),
                    agents,
                    view: view.clone(),
                },
            );
            view
        })
    }

    /// `derive`, working it out.
    fn derive_now(
        label: Option<&str>,
        window: Option<&str>,
        detail: Option<&TabDetail>,
        agents: &[AgentInfo],
    ) -> Self {
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        let Some(TabDetail { tab, panes, .. }) = detail else {
            let title = label
                .map(str::to_owned)
                .or_else(|| window_title(window))
                .unwrap_or_else(|| if window.is_some() { "terminal" } else { "…" }.into());
            return Self {
                title,
                ..Default::default()
            };
        };
        let focused = panes.iter().find(|p| p.focused).or(panes.first());
        let title = label
            .map(str::to_owned)
            .or_else(|| focused.and_then(|p| foreground_program(p, agents)))
            .or_else(|| focused.and_then(pane_folder))
            .or_else(|| window_title(window))
            .unwrap_or_else(|| "terminal".into());
        let status = (tab.agent_status != AgentStatus::Unknown).then_some(tab.agent_status);
        // The agent the status is of: in the focused pane, else the first
        // standing as the tab does, else any; known by herdr's id, else by
        // name.
        let has_agent = |p: &&PaneState| p.agent.is_some();
        let standing = |p: &&PaneState| has_agent(p) && p.agent_status == tab.agent_status;
        let agent = focused
            .filter(standing)
            .or_else(|| panes.iter().find(standing))
            .or_else(|| focused.filter(has_agent))
            .or_else(|| panes.iter().find(has_agent))
            .map(|pane| {
                agents
                    .iter()
                    .find(|a| a.pane_id == pane.pane_id)
                    .map(AgentIcon::from_info)
                    .filter(|icon| *icon != AgentIcon::Generic)
                    .unwrap_or_else(|| AgentIcon::from_agent(pane.agent.as_deref().unwrap_or("")))
            });
        let branch = distinct(panes.iter().filter_map(|p| {
            let worktree = p.worktree.as_ref()?;
            let name = match (&worktree.branch, worktree.is_detached) {
                (Some(branch), false) => branch.clone(),
                _ => "detached HEAD".into(),
            };
            Some(if worktree.is_linked_worktree {
                format!("{name} (linked worktree)")
            } else {
                name
            })
        }));
        let place = distinct(panes.iter().filter_map(|p| {
            let root = repo_root(p);
            let cwd = p.cwd.as_deref().map(|cwd| short_path(cwd, root));
            let fg = p
                .foreground_cwd
                .as_ref()
                .filter(|fg| Some(*fg) != p.cwd.as_ref())
                .map(|fg| short_path(fg, root));
            match (cwd, fg) {
                (Some(cwd), Some(fg)) => Some(format!("{cwd} → {fg}")),
                (cwd, fg) => cwd.or(fg),
            }
        }))
        .unwrap_or_default();
        let activity = unique(
            panes
                .iter()
                .map(|p| pane_activity(p, &title, agents))
                .filter(|a| !a.is_empty()),
        );
        Self {
            title,
            status,
            branch,
            place,
            activity: activity.join("  |  "),
            restart: None,
            github: false,
            agent,
            zoomed: false,
            pinned: false,
            stage: None,
            running: false,
        }
    }

    /// The tooltip of its tab: the title, then where it is, then what its
    /// "⊘" mark says, if it has one.
    pub fn tooltip(&self) -> String {
        let mut parts = vec![self.title.as_str()];
        parts.extend(self.stage);
        if !self.place.is_empty() {
            parts.push(&self.place);
        }
        parts.extend(self.branch.as_deref());
        if self.restart == Some(false) {
            parts.push("⊘ won't run again after a reboot");
        }
        parts.join(" · ")
    }
}

/// `window`, a window's title, tidied: `None` when it says nothing (a
/// terminal's default title is its app's name).
fn window_title(window: Option<&str>) -> Option<String> {
    let title = tidy_title(window?);
    let lower = title.to_lowercase();
    (!title.is_empty()
        && !["alacritty", "ghostty"]
            .iter()
            .any(|app| lower.contains(app)))
    .then_some(title)
}

/// The program in front in pane `p`: its agent, by name, else the leader
/// of its foreground process group unless that is the shell at its prompt.
fn foreground_program(p: &PaneState, agents: &[AgentInfo]) -> Option<String> {
    let agent = agents.iter().find(|a| a.pane_id == p.pane_id);
    agent
        .and_then(|a| a.display_agent.clone())
        .or_else(|| p.agent.clone())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| running_leader(p).map(program_name))
}

/// Whether a program runs in front in pane `p`: not the shell at its prompt.
pub fn runs_program(p: &PaneState) -> bool {
    running_leader(p).is_some()
}

/// The process in front in pane `p`, if it is not the shell at its prompt.
fn running_leader(p: &PaneState) -> Option<&Process> {
    let info = p.process.as_ref()?;
    let group = info.foreground_process_group_id?;
    if Some(group) == info.shell_pid {
        return None;
    }
    let leader = info
        .foreground_processes
        .iter()
        .find(|p| p.pid == group)
        .or(info.foreground_processes.first())?;
    (!is_interactive_shell(leader)).then_some(leader)
}

/// A process by the name it was started as: "/usr/bin/cargo build" is "cargo".
fn program_name(process: &Process) -> String {
    let argv0 = process.argv.first().map(String::as_str);
    let name = argv0
        .filter(|a| !a.is_empty())
        .unwrap_or(&process.name)
        .trim_start_matches('-');
    name.rsplit('/').next().unwrap_or(name).to_owned()
}

/// The name of the folder pane `p` is in: "~" for home.
fn pane_folder(p: &PaneState) -> Option<String> {
    let path = p.cwd.as_deref().or(p.foreground_cwd.as_deref())?;
    if crate::home_dir().is_some_and(|home| home == path) {
        return Some("~".into());
    }
    Some(match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    })
}

/// What runs in pane `p` of a tab titled `title`: its agent and its status,
/// else its foreground processes (not a shell at its prompt); its terminal
/// title when that says more; how far it is scrolled back.
pub(super) fn pane_activity(p: &PaneState, title: &str, agents: &[AgentInfo]) -> String {
    let mut parts = Vec::new();
    let agent = agents.iter().find(|a| a.pane_id == p.pane_id);
    if let Some(kind) = agent
        .and_then(|a| a.display_agent.clone())
        .or_else(|| p.agent.clone())
    {
        let name = agent
            .and_then(|a| a.name.as_ref())
            .map_or(String::new(), |n| format!(" \"{n}\""));
        parts.push(format!("{kind}{name} {}", status_label(p.agent_status)));
    }
    let processes = p
        .process
        .iter()
        .flat_map(|info| &info.foreground_processes)
        .filter(|proc| !is_interactive_shell(proc));
    let commands =
        processes.map(|proc| command_line(&proc.cmdline).unwrap_or_else(|| proc.name.clone()));
    let commands = unique(commands).join(" | ");
    if !commands.is_empty() && !parts.iter().any(|part| part.starts_with(&commands)) {
        parts.push(commands);
    }
    let term_title = p
        .terminal_title_stripped
        .as_deref()
        .or(p.terminal_title.as_deref())
        .map(tidy_title);
    if let Some(term_title) = term_title.filter(|t| {
        !t.is_empty()
            && t != title
            && window_title(Some(t)).is_some()
            && !parts.iter().any(|part| part.contains(t.as_str()))
    }) {
        parts.push(format!("\"{term_title}\""));
    }
    if let Some(agent_title) = agent
        .and_then(|a| a.title.as_deref())
        .map(tidy_title)
        .filter(|t| !t.is_empty())
    {
        parts.push(agent_title);
    }
    if let Some(scroll) = p.scroll.filter(|s| s.offset_from_bottom > 0) {
        parts.push(format!(
            "scrolled back {}/{}",
            scroll.offset_from_bottom, scroll.max_offset_from_bottom
        ));
    }
    parts.join(" · ")
}

/// A command line with the program's folder left out: "/usr/bin/zsh -l" is
/// "zsh -l".
pub fn command_line(cmdline: &str) -> Option<String> {
    let mut words: Vec<&str> = cmdline.split_whitespace().collect();
    let program = *words.first()?;
    let program = program.rsplit('/').next().unwrap_or(program);
    words[0] = program;
    // A CLI that is an interpreter under its own name runs its bundled
    // script (Cursor's: `cursor-agent --use-system-ca /…/index.js`): the
    // interpreter's flags and the script say nothing of what the user ran.
    let script = |w: &&str| w.starts_with('/') && w.ends_with(".js");
    if !matches!(program, "node" | "nodejs" | "bun" | "deno")
        && let Some(at) = words.iter().position(script)
        && words[1..at].iter().all(|w| w.starts_with('-'))
    {
        words.drain(1..=at);
    }
    Some(words.join(" "))
}

/// The distinct values of `items`, in order of first appearance.
fn unique(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen
}

/// The distinct values of `items` in order, joined; `None` if there are none.
pub(super) fn distinct(items: impl Iterator<Item = String>) -> Option<String> {
    let seen = unique(items);
    (!seen.is_empty()).then(|| seen.join(", "))
}

/// Something in the tab strip the pointer can be over or press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    Tab(usize),
    /// The "×" of tab `i`.
    Close(usize),
    /// The zoom mark of tab `i`, whose pane fills it.
    Unzoom(usize),
    /// The "+" button.
    Plus,
    /// The chip holding the tabs that don't fit.
    More,
    /// The chip saying other workspaces need attention.
    Overflow,
    /// The badge showing the prefix is armed.
    Prefix,
    /// The theme switch.
    Toggle,
    /// The button watching (or no longer watching) the CI of the pull
    /// request the focused pane shows.
    Watch,
    /// The inbox button.
    Inbox,
    /// The button listing what went wrong (see `crate::problems`).
    Problems,
    /// The back button, to the tab shown before (see `crate::nav::history`).
    Back,
    /// The forward button, undoing a step back.
    Forward,
}

/// Everything the tab strip is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub struct TabStripView {
    pub tabs: Vec<TabView>,
    pub active: usize,
    /// The prefix is armed (or the help pinned): the PREFIX badge shows.
    pub prefix: bool,
    /// The theme mode the switch shows.
    pub mode: ThemeMode,
    /// What the pointer is over, if anything.
    pub hover: Option<TabHit>,
    /// How far the hover highlight has faded in, in `anim::quantize` steps
    /// (0 to 16).
    pub hover_alpha: u8,
    /// The tab being renamed, and the name typed so far.
    pub renaming: Option<(usize, Line)>,
    /// The workspaces not shown, and how many of them have a blocked agent.
    pub elsewhere: (usize, usize),
    /// Whether the CI of the pull request the focused pane shows is
    /// watched; `None` hides the watch button (not a pull request's page).
    pub watch: Option<bool>,
    /// How many items the inbox button counts, its badge; `None` hides the
    /// button.
    pub inbox: Option<usize>,
    /// How many problems the problems button counts; `None` hides it (there
    /// are none).
    pub problems: Option<usize>,
    /// A workspace is shown, so the "+" can open a tab in it, even with
    /// no tabs left.
    pub plus: bool,
    /// Whether going back, and going forward, would show a tab: else the
    /// back or forward button is greyed.
    pub nav: (bool, bool),
}

impl TabStripView {
    /// A view of `tabs` with `active` shown, the prefix badge when
    /// `prefix`, and nothing else going on.
    pub fn plain(tabs: Vec<TabView>, active: usize, prefix: bool, mode: ThemeMode) -> Self {
        Self {
            tabs,
            active,
            prefix,
            mode,
            hover: None,
            hover_alpha: 0,
            renaming: None,
            elsewhere: (0, 0),
            watch: None,
            inbox: None,
            problems: None,
            plus: true,
            nav: (false, false),
        }
    }

    /// Where everything in it sits on a strip `size` big: the tabs that
    /// fit taking in the active one (see `tab_layout_at`).
    pub fn layout(&self, size: Size<i32, Logical>) -> TabLayout {
        let parts = StripParts {
            plus: self.plus,
            prefix: self.prefix,
            overflow: self.overflow(),
            watch: self.watch.is_some(),
            inbox: self.inbox.is_some(),
            problems: self.problems.is_some(),
            pinned: self.tabs.first().is_some_and(|t| t.pinned),
        };
        let mut layout = tab_layout_at(self.tabs.len(), self.active, size, parts);
        // A pinned tab can't close: no "×" to show or press.
        for (close, tab) in layout.closes.iter_mut().zip(&self.tabs) {
            if tab.pinned {
                close.size.w = 0;
            }
        }
        layout
    }

    /// Whether the overflow chip shows: some workspace not shown is blocked.
    pub fn overflow(&self) -> bool {
        self.elsewhere.1 > 0
    }

    /// The hover highlight's opacity, 0 to 1.
    fn alpha(&self) -> f32 {
        f32::from(self.hover_alpha.min(16)) / 16.0
    }
}

/// The "+" button, the theme switch and the overflow chip are square
/// pills this big, vertically centred in the strip.
const PILL: i32 = NEW_TAB_SIZE;
const PILL_RADIUS: f32 = 6.0;
/// Room between the last tab and the "+".
const PLUS_GAP: i32 = 4;
/// Room between the back and forward buttons, at the strip's left end.
const NAV_GAP: i32 = 2;
/// Where the first tab starts: right of the back and forward buttons.
const NAV_WIDTH: i32 = EDGE + PILL + NAV_GAP + PILL + EDGE;
/// How far a greyed back or forward button's icon goes from the strip's
/// colour to the placeholder colour.
const NAV_GREYED: f32 = 0.45;
/// Room between the chips at the right end, and the room left of them.
const CHIP_GAP: i32 = 6;
/// Inset of the theme switch from the strip's right edge.
const EDGE: i32 = 4;
/// The overflow chip ("⋯ N" with its warning dot) and the PREFIX badge.
const OVERFLOW_WIDTH: i32 = 44;
const PREFIX_WIDTH: i32 = 64;
fn prefix_height() -> i32 {
    line(small_font_size(), 7)
}
/// The watch button: an eye and "Watch CI" (or "Watching"), and the gap
/// between them.
const WATCH_WIDTH: i32 = 96;
const WATCH_ICON: i32 = 16;
const WATCH_GAP: i32 = 5;
/// How far the inbox button's count badge sticks out of its top right
/// corner.
const BADGE_OUT: i32 = 4;
/// The "×" of a tab: its square, and its inset from the tab's right edge.
const CLOSE: i32 = 22;
const CLOSE_INSET: i32 = 5;
/// A tab narrower than this has no "×".
const CLOSE_MIN_TAB: i32 = 2 * PADDING as i32 + CLOSE + 40;
/// The narrowest a tab gets: past that, the tabs that don't fit hide
/// behind the "more tabs" chip, after those shown.
const TAB_MIN_WIDTH: i32 = CLOSE_MIN_TAB + 24;
/// The "more tabs" chip: a chevron and how many it holds.
const MORE_WIDTH: i32 = 44;
/// A feature's panel tab: its mark and its longest stage, "Code review".
const PINNED_TAB_WIDTH: i32 = 140;
/// The square the stairs mark of a feature's panel tab sits in.
const PINNED_ICON: i32 = 16;
/// How far a feature's panel tab, not shown, tints toward the accent.
const PINNED_TINT: f32 = 0.10;
/// The accent line along a feature's panel tab's top edge.
const PINNED_LINE: i32 = 2;
/// How many tabs have a number, and a key going to them.
const NUMBERED_TABS: usize = 9;
/// The rename field inside a tab: this far in from the tab's edges.
const RENAME_INSET: i32 = 4;
/// How big GitHub's mark is on a tab showing a GitHub page, as in the
/// sidebar's GitHub card.
const GITHUB_ICON_SIZE: i32 = 12;

/// Where everything in a strip sits (strip coordinates): the back and
/// forward buttons at the left end, the tabs right of them (each
/// one's rect runs up to and including its 1 px border on the right, so
/// the strip has no dead gaps; an empty one for a tab that doesn't fit),
/// their "×" buttons (empty rects on tabs too narrow for one), the "more
/// tabs" chip while some don't fit, the "+" pill (empty while no
/// workspace is shown), the overflow chip, the PREFIX badge, the watch
/// button and the inbox button when shown, and the theme switch at the
/// right end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLayout {
    pub back: Rect,
    pub forward: Rect,
    pub tabs: Vec<Rect>,
    pub closes: Vec<Rect>,
    /// The chip holding the tabs that don't fit, while some don't.
    pub more: Option<Rect>,
    pub plus: Rect,
    pub overflow: Option<Rect>,
    pub prefix: Option<Rect>,
    /// The watch button, when shown.
    pub watch: Option<Rect>,
    /// The inbox button, when shown.
    pub inbox: Option<Rect>,
    /// The problems button, left of the inbox button, when shown.
    pub problems: Option<Rect>,
    pub toggle: Rect,
}

impl TabLayout {
    /// The tabs that don't fit, behind the "more tabs" chip.
    pub fn hidden(&self) -> Vec<usize> {
        (0..self.tabs.len())
            .filter(|&i| self.tabs[i].size.w == 0)
            .collect()
    }

    /// What is at `(x, y)` (strip coordinates), if anything.
    pub fn hit(&self, x: i32, y: i32) -> Option<TabHit> {
        let inside = |r: &Rect| r.contains((x, y));
        if inside(&self.toggle) {
            return Some(TabHit::Toggle);
        }
        if inside(&self.back) {
            return Some(TabHit::Back);
        }
        if inside(&self.forward) {
            return Some(TabHit::Forward);
        }
        if self.inbox.as_ref().is_some_and(inside) {
            return Some(TabHit::Inbox);
        }
        if self.problems.as_ref().is_some_and(inside) {
            return Some(TabHit::Problems);
        }
        if self.overflow.as_ref().is_some_and(inside) {
            return Some(TabHit::Overflow);
        }
        if self.prefix.as_ref().is_some_and(inside) {
            return Some(TabHit::Prefix);
        }
        if self.watch.as_ref().is_some_and(inside) {
            return Some(TabHit::Watch);
        }
        if let Some(i) = self.closes.iter().position(inside) {
            return Some(TabHit::Close(i));
        }
        if let Some(i) = self.tabs.iter().position(inside) {
            return Some(TabHit::Tab(i));
        }
        if self.more.as_ref().is_some_and(inside) {
            return Some(TabHit::More);
        }
        inside(&self.plus).then_some(TabHit::Plus)
    }

    /// Where the field renaming tab `t` goes.
    pub fn rename_field(&self, t: usize) -> Option<Rect> {
        let tab = self.tabs.get(t)?;
        Some(Rectangle::new(
            (tab.loc.x + RENAME_INSET, self.plus.loc.y).into(),
            ((tab.size.w - GAP - 2 * RENAME_INSET).max(0), PILL).into(),
        ))
    }
}

/// The layout of a strip of `size` holding `count` tabs, the first ones
/// shown if not all fit, with the "+": see `tab_layout_at`, which takes
/// in the active tab. Tests use it; the chrome lays a strip out with
/// `TabStripView::layout`.
#[cfg(test)]
pub fn tab_layout(
    count: usize,
    size: Size<i32, Logical>,
    prefix: bool,
    overflow: bool,
    watch: bool,
    inbox: bool,
) -> TabLayout {
    let parts = StripParts {
        plus: true,
        prefix,
        overflow,
        watch,
        inbox,
        problems: false,
        pinned: false,
    };
    tab_layout_at(count, 0, size, parts)
}

/// What a tab strip shows besides its tabs, for `tab_layout_at`.
#[derive(Clone, Copy, Debug, Default)]
pub struct StripParts {
    /// The "+".
    pub plus: bool,
    /// The PREFIX badge.
    pub prefix: bool,
    /// The overflow chip.
    pub overflow: bool,
    /// The watch button.
    pub watch: bool,
    /// The inbox button, by the switch.
    pub inbox: bool,
    /// The problems button, left of the inbox button.
    pub problems: bool,
    /// The first tab is a feature's panel tab: `PINNED_TAB_WIDTH` wide
    /// and always shown.
    pub pinned: bool,
}

/// The layout of a strip of `size` holding `count` tabs, `active` among
/// them, with the `parts` it shows. The back and forward buttons keep the
/// left end. The chips, the buttons and
/// the switch keep the right end, the PREFIX badge's room kept whether it
/// shows or not, so it moves nothing; the tabs share what is left of the
/// "+", at most `TAB_MAX_WIDTH` each. Past `TAB_MIN_WIDTH` each, those
/// that fit show, taking in `active`, and the rest go behind the "more
/// tabs" chip between them and the "+". A pinned first tab takes
/// `PINNED_TAB_WIDTH` before them and always shows.
pub fn tab_layout_at(
    count: usize,
    active: usize,
    size: Size<i32, Logical>,
    parts: StripParts,
) -> TabLayout {
    let StripParts {
        plus,
        prefix,
        overflow,
        watch,
        inbox,
        problems,
        pinned,
    } = parts;
    let (width, height) = (size.w, size.h);
    let top = (height - PILL) / 2;
    let toggle = Rectangle::new((width - EDGE - PILL, top).into(), (PILL, PILL).into());
    let back = Rectangle::new((EDGE, top).into(), (PILL, PILL).into());
    let forward = Rectangle::new((EDGE + PILL + NAV_GAP, top).into(), (PILL, PILL).into());
    let mut right = toggle.loc.x;
    let inbox = inbox.then(|| {
        right -= CHIP_GAP + PILL;
        Rectangle::new((right, top).into(), (PILL, PILL).into())
    });
    let problems = problems.then(|| {
        right -= CHIP_GAP + PILL;
        Rectangle::new((right, top).into(), (PILL, PILL).into())
    });
    right -= CHIP_GAP + PREFIX_WIDTH;
    let prefix = prefix.then(|| {
        Rectangle::new(
            (right, (height - prefix_height()) / 2).into(),
            (PREFIX_WIDTH, prefix_height()).into(),
        )
    });
    let overflow = overflow.then(|| {
        right -= CHIP_GAP + OVERFLOW_WIDTH;
        Rectangle::new((right, top).into(), (OVERFLOW_WIDTH, PILL).into())
    });
    let watch = watch.then(|| {
        right -= CHIP_GAP + WATCH_WIDTH;
        Rectangle::new((right, top).into(), (WATCH_WIDTH, PILL).into())
    });
    // The pinned tab first, then the rest share what is left.
    let lead = usize::from(pinned && count > 0);
    let lead_w = lead as i32 * PINNED_TAB_WIDTH;
    let (count_rest, active) = (count - lead, active.saturating_sub(lead));
    let start = NAV_WIDTH + lead_w;
    let room = (right - CHIP_GAP - PILL - PLUS_GAP - start).max(0);
    // How many show, from which: all, or as many as fit at the narrowest
    // beside the "more tabs" chip, the active one last if it is past them.
    let all_fit = count_rest as i32 * TAB_MIN_WIDTH <= room;
    let (first, shown, room) = if all_fit {
        (0, count_rest, room)
    } else {
        let room = (room - MORE_WIDTH - PLUS_GAP).max(0);
        let shown = ((room / TAB_MIN_WIDTH) as usize).clamp(1, count_rest);
        let first = (active + 1).saturating_sub(shown).min(count_rest - shown);
        (first, shown, room)
    };
    let tab_w = if shown == 0 {
        0
    } else {
        (room / shown as i32).min(TAB_MAX_WIDTH)
    };
    let end = start + shown as i32 * tab_w;
    let pinned_tab = Rectangle::new((NAV_WIDTH, 0).into(), (lead_w, height).into());
    let tabs: Vec<Rect> = std::iter::repeat_n(pinned_tab, lead)
        .chain((0..count_rest).map(|i| {
            if (first..first + shown).contains(&i) {
                let x = start + (i - first) as i32 * tab_w;
                Rectangle::new((x, 0).into(), (tab_w, height).into())
            } else {
                // Not shown: no room, before or after those that are.
                let x = if i < first { start } else { end };
                Rectangle::new((x, 0).into(), (0, height).into())
            }
        }))
        .collect();
    let more =
        (!all_fit).then(|| Rectangle::new((end + PLUS_GAP, top).into(), (MORE_WIDTH, PILL).into()));
    let plus_x = more.map_or(end, |m| m.loc.x + m.size.w) + PLUS_GAP;
    let closes = tabs
        .iter()
        .map(|tab| {
            let end = tab.loc.x + tab.size.w - GAP;
            if tab.size.w < CLOSE_MIN_TAB {
                Rectangle::new((end, top).into(), (0, 0).into())
            } else {
                Rectangle::new(
                    (end - CLOSE_INSET - CLOSE, (height - CLOSE) / 2).into(),
                    (CLOSE, CLOSE).into(),
                )
            }
        })
        .collect();
    let plus = Rectangle::new(
        (plus_x, top).into(),
        if plus { (PILL, PILL) } else { (0, 0) }.into(),
    );
    TabLayout {
        back,
        forward,
        tabs,
        closes,
        more,
        plus,
        overflow,
        prefix,
        watch,
        inbox,
        problems,
        toggle,
    }
}

/// Where a tab dragged to `x` (strip coordinates) goes in a strip laid
/// out as `layout`: the place under `x`, the first or last beside them all.
pub fn tab_slot(layout: &TabLayout, x: f64) -> usize {
    layout
        .tabs
        .iter()
        .rposition(|tab| x >= tab.loc.x as f64)
        .unwrap_or(0)
}

/// The tab strip as a frame drew it: where it sits in the window, its
/// layout (strip coordinates) and each tab's zoom mark, if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabStripDrawn {
    pub rect: Rect,
    pub layout: TabLayout,
    pub zooms: Vec<Option<Rect>>,
}

impl TabStripDrawn {
    /// The strip showing `view`, sitting at `rect` in the window.
    pub fn of(view: &TabStripView, rect: Rect) -> Self {
        let layout = view.layout(rect.size);
        let zooms = (0..view.tabs.len())
            .map(|i| tab_zoom_rect(view, &layout, i, rect.size.h))
            .collect();
        Self {
            rect,
            layout,
            zooms,
        }
    }

    /// What `pos` (window coordinates) is over in the strip, if it is over
    /// the strip at all: a tab's zoom mark too.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<TabHit> {
        if !self.rect.to_f64().contains(pos) {
            return None;
        }
        let at = (
            pos.x as i32 - self.rect.loc.x,
            pos.y as i32 - self.rect.loc.y,
        )
            .into();
        self.hit_at(at)
    }

    /// What `pos` (strip coordinates) is over in the strip.
    pub fn hit_at(&self, pos: Point<i32, Logical>) -> Option<TabHit> {
        let hit = self.layout.hit(pos.x, pos.y)?;
        if let TabHit::Tab(i) = hit
            && let Some(Some(mark)) = self.zooms.get(i)
            && mark.contains(pos)
        {
            return Some(TabHit::Unzoom(i));
        }
        Some(hit)
    }

    /// `rect` (strip coordinates) in the window.
    pub fn anchor(&self, mut rect: Rect) -> Rect {
        rect.loc += self.rect.loc;
        rect
    }
}

/// The field renaming a tab in the strip showing `view`, drawn as
/// `drawn`, for clicks into it.
pub fn tab_rename_field(
    view: &TabStripView,
    drawn: &TabStripDrawn,
    scale: f64,
) -> Option<FieldSpot> {
    let (t, line) = view.renaming.as_ref()?;
    let area = drawn.anchor(drawn.layout.rename_field(*t)?);
    Some(FieldSpot {
        size: font_size(),
        area,
        text: field_text(area, scale),
        line: line.clone(),
    })
}

/// Signed distance to three dots in a row centred on the origin: more.
fn ellipsis(x: f32, y: f32, s: f32) -> f32 {
    [-4.5, 0.0, 4.5]
        .into_iter()
        .map(|cx: f32| (x - cx * s).hypot(y) - 1.4 * s)
        .fold(f32::MAX, f32::min)
}

/// Where the strip's tabs are hit, for the `hover` of a `TabStripView`:
/// `pos` in strip coordinates.
/// How big an agent's badge is on its tab.
const TAB_ICON: i32 = GITHUB_ICON_SIZE;

/// The status a tab's mark shows: one that says something, or idle for
/// a tab whose agent is known, so a tab with an agent shows whose it is.
fn tab_status(tab: &TabView) -> Option<AgentStatus> {
    tab.status.filter(|s| match s {
        AgentStatus::Working | AgentStatus::Blocked | AgentStatus::Done => true,
        AgentStatus::Idle => tab.agent.is_some(),
        AgentStatus::Unknown => false,
    })
}

/// The badge a tab shows before its number, while its status says
/// something: its agent's icon (a generic one if not known) and dot.
fn tab_badge(tab: &TabView) -> Option<Badge> {
    tab_status(tab).map(|status| Badge {
        icon: tab.agent.unwrap_or(AgentIcon::Generic),
        dot: Dot::of_status(status),
    })
}

/// The dot a tab shows: its badge's, else a blinking one while a
/// feature's work runs in it.
fn tab_dot_kind(tab: &TabView) -> Option<Dot> {
    tab_badge(tab)
        .map(|b| b.dot)
        .or(tab.running.then_some(Dot::Working))
}

/// Where the badge of the tab at `rect` goes on a strip `h` high.
fn tab_icon_rect(rect: Rect, h: i32) -> Rect {
    Rectangle::new(
        (rect.loc.x + PADDING as i32, 0).into(),
        (TAB_ICON, h).into(),
    )
}

/// The line a tab at `rect` with its "×" at `close` (none when too
/// narrow) puts its dot at the end of: up to the "×".
fn tab_dot_line(rect: Rect, close: Rect, h: i32) -> Rect {
    let end = if close.size.w > 0 {
        close.loc.x - PLUS_GAP
    } else {
        rect.loc.x + rect.size.w - GAP - PADDING as i32
    };
    Rectangle::new(
        (rect.loc.x, 0).into(),
        ((end - rect.loc.x).max(0), h).into(),
    )
}

/// Where the dot of a tab at `rect` with its "×" at `close` goes.
fn tab_dot(rect: Rect, close: Rect, h: i32) -> Rect {
    row_dot(tab_dot_line(rect, close, h))
}

/// Where the zoom mark of `tab`, at `rect` with its "×" at `close`, goes:
/// before its dot's place, shown or not, so it stays put. None while no
/// pane of it is zoomed, or on a tab too narrow for a "×".
fn tab_zoom_mark(tab: &TabView, rect: Rect, close: Rect, h: i32) -> Option<Rect> {
    if !tab.zoomed || close.size.w == 0 {
        return None;
    }
    let slot = dot_slot(tab_dot_line(rect, close, h));
    Some(Rectangle::new(
        (slot.loc.x - CLOSE, (h - CLOSE) / 2).into(),
        (CLOSE, CLOSE).into(),
    ))
}

/// Where the blinking dots of `view`'s tabs go on its strip, `size` big
/// (strip coordinates): one per tab at work, but the one being renamed.
pub fn tab_blinkers(view: &TabStripView, size: Size<i32, Logical>) -> Vec<Rect> {
    let layout = view.layout(size);
    let renaming = view.renaming.as_ref().map(|(i, _)| *i);
    layout
        .tabs
        .iter()
        .zip(&layout.closes)
        .zip(&view.tabs)
        .enumerate()
        .filter(|(i, ((rect, _), tab))| {
            Some(*i) != renaming
                && rect.size.w > TAB_ICON
                && tab_dot_kind(tab).is_some_and(Dot::blinks)
        })
        .map(|(_, ((rect, close), _))| tab_dot(*rect, *close, size.h))
        .collect()
}

/// Where the zoom mark of tab `i` of `view`, laid out as `layout` on a
/// strip `h` high, goes, if it has one.
pub fn tab_zoom_rect(view: &TabStripView, layout: &TabLayout, i: usize, h: i32) -> Option<Rect> {
    tab_zoom_mark(
        view.tabs.get(i)?,
        *layout.tabs.get(i)?,
        *layout.closes.get(i)?,
        h,
    )
}
