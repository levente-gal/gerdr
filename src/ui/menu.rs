//! Context menus: what a region of the chrome offers on a right click (or
//! under a button's chevron), one component for all of them. A region
//! builds a `MenuSpec`; `open_menu` shows it; a pick runs its
//! `MenuAction` through `menu_action`, which maps onto what the keys do.
//! The arrow keys (and Home, End) walk the menu, Enter picks, Esc closes;
//! any other key only closes it. A menu taller than its output shows the
//! items that fit.

#[cfg(feature = "desktop")]
mod desktop;

use std::path::PathBuf;

use crate::{
    chrome::{self, MenuRow, MenuView, Rect, ReposButton, ThemeMode},
    geometry::{Logical, Point, Size},
    inbox::store,
    panes::layout::{Dir, Side},
};

/// What a menu item does when picked.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    NewTerminal,
    /// Change one of a project's settings (see `settings_panel`): a pick in
    /// its menu, or a toast's Undo.
    ProjectSetting(Box<crate::projects::settings_panel::Change>),
    /// Edit this row of the open project settings panel, in place.
    EditSetting(crate::projects::settings_panel::Item),
    /// Run project `.0`'s start commands now.
    RunStartCommands(String),
    /// Show project `.0`'s home setup: its toast's button.
    HomeSetup(String),
    /// Start the flow daemon again: the toast saying it isn't running.
    RestartFlow,
    /// Put back the files gerdr changed to hear agents live: its toast's
    /// Undo (see `Gerdr::install_live_hooks`).
    UndoLiveHooks(Vec<crate::agents::integrations::common::install::Changed>),
    /// Give project `.0` the id `.1` (see `Gerdr::change_project_id`): a
    /// change's Undo.
    ChangeProjectId(String, String),
    /// An action of the repositories panel, as its footer offers it.
    ReposAction(ReposButton),
    /// The dialog raising the inotify limit (see `sys::watch::limit`).
    RaiseInotifyLimit,
    /// Put the staged copy of these files of the checkout at `.0` back to
    /// HEAD's: a commit toast's Unstage (see `Gerdr::unstage`).
    Unstage(std::path::PathBuf, Vec<String>),
    /// The name and email git wants, asked for the panel's batch that
    /// failed for want of them (see `Gerdr::open_identity`).
    SetGitIdentity,
    /// The project's Cursor workspace (see `Gerdr::open_cursor`).
    NewCursor,
    /// The agent picker, for an agent CLI in a new tab of workspace `.0`
    /// (see `Gerdr::open_agent_picker`).
    NewAgent(usize),
    /// The fixes of AI review of a project's feature, planned (see
    /// `Gerdr::send_findings`).
    PlanFixes(String, String),
    /// The same with no fix plan (see `Gerdr::make_finding_fixes`).
    MakeFindingFixes(String, String),
    /// Reopen a done stage of a project's feature (see
    /// `Gerdr::reopen_stage`): a toast's Undo of finishing it.
    ReopenStage(String, String, crate::feature::Stage),
    /// Every agent paused, or let go on (see `agent_pause`).
    ToggleAgentsPaused,
    /// The apps project `.0` keeps running, stopped (see `keep::stop`).
    StopKept(String),
    /// The dialog connecting another machine (see `machines`).
    AddMachine,
    /// The connect dialog, filled in for a gerdr that reached this machine.
    AddMachineFrom {
        target: String,
        name: String,
    },
    /// The machines panel, on the machine of this name.
    OpenMachines(String),
    /// The Phone connections dialog (see `phone_devices`).
    OpenPhones,
    /// A button of it.
    Phone(crate::phone::devices::PhoneDo),
    /// Connect, disconnect or forget the machine of this name.
    ConnectMachine(String),
    DisconnectMachine(String),
    /// Stop taking this feature over from another machine: project, slug.
    StopTakeOver(String, String),
    /// Stop keeping earlier AI work, or drawing its stats again.
    StopAiWork,
    /// Stop bringing the AI work of a feature (project, slug) from the
    /// machine it was taken over from.
    StopAiWorkPull(String, String),
    RemoveMachine(String),
    /// A toast's "Undo" after a machine was removed: back in the settings,
    /// connecting.
    RestoreMachine {
        name: String,
        addresses: crate::config::Addresses,
    },
    /// A toast's "Undo" after a machine was renamed: machine `from` is
    /// called `to` again.
    RenameMachine {
        from: String,
        to: String,
    },
    /// A GitHub page in a tab of workspace `.0` (see `Gerdr::open_page`).
    OpenPage(usize, String),
    /// The same in a new tab, even when a tab shows it already.
    OpenPageInNewTab(usize, String),
    /// Stop watching the CI of a pull request, by repository key and
    /// number (see `ci_watch`).
    Unwatch(String, u64),
    /// Review the pull request whose page is `.1` (see `pr_review`), the
    /// project's repositories found from workspace `.0`.
    ReviewPr(usize, String),
    /// Move this project's pull request review to its new head (see
    /// `pr_watch`).
    UpdatePrHead(String, String),
    OpenFolder,
    NewProject,
    CloseWorkspace(usize),
    RenameWorkspace(usize),
    /// Show workspace `w` among the project's sides (`true`) or its own
    /// workspaces.
    MoveToSides(usize, bool),
    /// What of the shown project differs from its shared file, to take or
    /// port (see `Gerdr::open_shared_review`).
    SharedReview,
    /// Take item `key` of project `project`'s shared file over the user's;
    /// `None`, each one marked Shared changed.
    TakeShared {
        project: String,
        key: Option<String>,
    },
    /// Ask to write the user's item `key` into project `project`'s shared
    /// file.
    PortShared { project: String, key: String },
    /// Put back what a Take or Port changed (a toast's Undo).
    UndoShared(Box<crate::projects::shared_sync::Undo>),
    /// Write this project's shared file, which it has none of (see
    /// `Gerdr::share_project`).
    ShareProject(String),
    /// Clone the shown project's missing repositories (see
    /// `Gerdr::clone_missing_repos`).
    CloneMissing,
    /// Ask which of workspace `w`'s commands to restart, agents aside
    /// (see `Gerdr::workspace_restarts`).
    RestartWorkspace(usize),
    /// Close feature workspace `w`'s tabs of old agents (see
    /// `Gerdr::old_agent_tabs`).
    CloseOldAgentTabs(usize),
    /// A new tab in workspace `w`.
    NewTab(usize),
    /// Tab `t` of workspace `w`.
    CloseTab(usize, usize),
    RenameTab(usize, usize),
    /// Split pane `id` of the active tab.
    SplitPane(u32, Dir),
    ClosePane(u32),
    /// Move pane `id` of the active tab to `side`: beside its neighbour
    /// there, or to the tab's edge.
    MovePane(u32, Side),
    /// Swap pane `id` of the active tab with its neighbour on `side`.
    SwapPane(u32, Side),
    /// Turn the split pane `id` of the active tab is in.
    FlipPane(u32),
    /// Zoom pane `id` of the active tab to fill it, or unzoom it.
    ZoomPane(u32),
    /// Move pane `id` of the active tab to tab `t` of the workspace, or a
    /// new tab (`None`).
    PaneToTab(u32, Option<usize>),
    /// Open the scrollback viewer over terminal pane `id`.
    Scrollback(u32),
    /// Show terminal pane `id`'s agent as a chat, or its screen again.
    ToggleChat(u32),
    RestartPane(u32),
    StopPane(u32),
    SendPrompt(u32),
    /// Take the web page in pane `id` of the active tab back, forward, or
    /// load it again.
    WebStep(u32, crate::panes::web_control::WebStep),
    /// Copy the address of the web page in pane `id` of the active tab.
    CopyPaneUrl(u32),
    /// Show the agent.
    FocusAgent(crate::agents::AgentKey),
    /// Close the agent, asking first if it runs (see `Gerdr::close_agent`).
    CloseAgent(crate::agents::AgentKey),
    CopyPath(PathBuf),
    /// A project's shared file, opened (see `Gerdr::share_project`).
    OpenSharedFile(PathBuf),
    /// A project's settings file, opened to fix it by hand.
    OpenSettingsFile(PathBuf),
    Theme(ThemeMode),
    /// Start again what pane `id` of the active tab waits for, after it
    /// failed to show a window (or its window went away).
    RetryExpected(u32),
    /// Ask again to unlock the keyring, which apps wait for (see `keyring`).
    UnlockKeyring,
    /// Give up on what pane `id` of the active tab waits for, and close
    /// the pane.
    CloseExpected(u32),
    /// Open the run prompt for an app in `place`.
    RunApp(crate::panes::launch::Place),
    /// Open the worktrees popup, the repository of the workspace in this
    /// folder first.
    Worktrees(PathBuf),
    /// Delete the worktree in this folder, squashed in: it loses nothing.
    DeleteWorktree(PathBuf),
    /// Open the repositories panel.
    Repos,
    /// Open the inbox.
    Inbox,
    /// Open the feature panel (the new feature dialog without features).
    Features,
    /// The shown project's history: its shipped and abandoned features that
    /// can come back, in the launcher (see `Gerdr::open_feature_history`).
    FeatureHistory,
    /// Start a project run of this kind: a retro across the team's
    /// features shipped since the last, an architecture review (see
    /// `project_run`).
    StartRun(crate::features::project_run::RunKind),
    /// Review the last run of this kind's proposals.
    ReviewRun(crate::features::project_run::RunKind),
    /// Make proposal `.1` of project run `.0` a feature.
    RunProposalFeature(u64, usize),
    /// The new feature dialog, from the folder of workspace `.0` (else the
    /// active one's; see `Gerdr::open_new_feature`).
    NewFeature(Option<usize>),
    /// The new feature dialog picking pull requests to review, from the
    /// folder of workspace `.0` (see `Gerdr::open_review_pulls`).
    ReviewPulls(Option<usize>),
    /// The feature panel on feature `.1` of project `.0`.
    OpenFeature(String, String),
    /// The Starting page of feature `.1` of project `.0`, being made.
    OpenStarting(String, String),
    /// A toast's "Undo" after stage `stage` of feature `slug` was reopened:
    /// mark it done again, as its page would, while it is the current one.
    Redone {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// A toast's "Undo" after inbox items were dismissed or snoozed: list
    /// the items (by `inbox::ItemId`) of project `project` (by id) again,
    /// and mark the service errors `unsee` as not looked at again.
    InboxRestore {
        project: String,
        ids: Vec<String>,
        unsee: Vec<crate::projects::services::ServiceErrorKey>,
    },
    /// A toast's "Undo" after an inbox todo was deleted: put `todo` back
    /// in project `project`'s file (by id), at index `at` of its todos,
    /// with how it was triaged.
    InboxUndelete {
        project: String,
        todo: store::Todo,
        at: usize,
        triage: Option<store::Triage>,
    },
    /// A toast's "Undo" after a service's error was ignored, or ignored
    /// no more: put it back as it was.
    ServiceErrorsRestore(Box<crate::projects::services::ErrorsSnapshot>),
    /// A toast's button undoing what followed shipping feature `.1` of
    /// project `.0`: its workspace closing, its worktrees going.
    UndoAfterShip(String, String, crate::feature::AfterStep),
    /// Undo dropping a feature's context repository.
    RestoreContextRepo {
        project: String,
        slug: String,
        repo: Box<crate::feature::ContextRepo>,
    },
    /// Undo deleting the user's comment on a review item: an AI review
    /// finding, or a Plan review suggestion (`of`).
    RestoreItemComment {
        project: String,
        slug: String,
        of: crate::feature::review_items::ItemOf,
        id: String,
        note: String,
    },
    /// Undo deciding a review item left to decide: an AI review finding,
    /// or a Plan review suggestion (`of`), back to undecided.
    ReopenItem {
        project: String,
        slug: String,
        of: crate::feature::review_items::ItemOf,
        id: String,
    },
    /// Undo accepting every open suggestion of feature `slug`: those of
    /// `ids` still accepted open again.
    ReopenSuggestions {
        project: String,
        slug: String,
        ids: Vec<String>,
    },
    /// Write feature `slug`'s final plan from its decided suggestions, or go
    /// on with the plan as it is (see `Gerdr::write_final_plan`).
    WriteFinalPlan(String, String),
    /// Run the checks of feature `slug` that failed in its last Verify run
    /// again.
    RunFailedChecks {
        project: String,
        slug: String,
    },
    /// Make branch `to.0`, at commit `to.1`, the base of repository `repo` of
    /// feature `slug`; `undoing` when it puts back the one it had.
    SetFeatureBase {
        project: String,
        slug: String,
        repo: String,
        to: (String, String),
        undoing: bool,
    },
    /// Undo deleting an item of the user's own from an AI review: put it back
    /// at index `at`.
    RestoreOwnFinding {
        project: String,
        slug: String,
        at: usize,
        finding: Box<crate::feature::review_import::Finding>,
    },
    /// Undo deleting a comment of the user's own from a feature's manual test.
    RestoreManualComment {
        project: String,
        slug: String,
        removed: Box<crate::feature::manual::Removed>,
    },
    /// Undo deleting a comment the user left in a feature's diff: put it back
    /// at index `at` of their comments.
    RestoreDiffNote {
        project: String,
        slug: String,
        at: usize,
        comment: Box<crate::git::repos::review::Comment>,
    },
    /// Undo removing one of the user's own suggestions of a plan review:
    /// put it back at index `at`.
    RestoreSuggestion {
        project: String,
        slug: String,
        at: usize,
        suggestion: Box<crate::feature::plan_review::Suggestion>,
    },
    /// Undo a change of the checks only one feature runs, or skips.
    RestoreOwnChecks(Box<crate::features::own_checks::Before>),
    /// Send `act` to feature `slug` (a press plan's Undo, `HereStep::Undo`).
    FlowAct {
        project: String,
        slug: String,
        act: Box<crate::flow::Act>,
    },
    /// Run the command of a row of the project settings panel.
    RunSetting(crate::projects::settings_panel::Item),
    /// Open the project's settings at its commands, for feature `slug` if
    /// one is given.
    EditCommands {
        project: String,
        slug: Option<String>,
        to: crate::projects::settings_panel::Place,
    },
    /// Ask before removing what sandboxes of gone features left.
    AskRemoveSandboxLeftovers(Vec<crate::features::stages::gerdr_sandbox::LeftStack>),
    /// Read the project files again, after one was edited by hand.
    ReloadProjects,
    /// Join project `id`, open in another gerdr, here (see
    /// `Gerdr::attach_project`).
    AttachProject(String),
    /// Open the settings file, in a tab.
    OpenSettings,
    /// Open gerdr's log file, in a tab.
    OpenLog,
    /// Show the setup log of feature `.1` of project `.0`.
    SetupLog(String, String),
    /// Show what the failed Prepare step of feature `.1`'s sandbox printed.
    SandboxLog(String, String),
    /// Have an agent plan how to fix why shipping feature `.1` stopped.
    FixShipProblem(String, String),
    /// Show tab `t` of workspace `w`.
    SwitchTab(usize, usize),
    /// Go back (`true`) or forward to tab `id`, as the back or forward
    /// button's menu lists it (see `nav_history`).
    GoToVisited(crate::nav::history::Visit, bool),
    /// Open file `.2` of feature `.1` of project `.0` in its tab, to review
    /// it: a toast's button once it is ready.
    ReviewDoc(String, String, crate::features::stages::doc_review::DocFile),
    /// Do what a button of the feature tab does, from its `⋯` menu (see
    /// `Gerdr::apply_feature_panel`).
    FeatureOutcome(Box<crate::features::PanelOutcome>),
    /// Fold every workspace in the sidebar (`Some(true)`), unfold every
    /// one (`Some(false)`), or leave each to fold while quiet (`None`).
    FoldAll(Option<bool>),
    /// Fold workspace `.0`'s Checks group, or unfold it.
    FoldChecks(usize),
    /// Dismiss every check of workspace `.0`'s Checks group (see
    /// `Gerdr::dismiss_checks`).
    DismissChecks(usize),
    /// Dismiss check `.1` of workspace `.0`'s Checks group, as its card's
    /// "×" does: its menu stays open (see `Gerdr::dismiss_check`).
    DismissCheck(usize, crate::agents::AgentKey),
}

/// One row of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    /// The key that does the same, shown at the right.
    pub hint: Option<String>,
    pub action: MenuAction,
    pub enabled: bool,
    /// A line of text, not a choice (see `note`).
    pub note: bool,
    /// It loses something: drawn in the error colour (see `danger`).
    pub danger: bool,
    /// What its "×" at the right does, as Del on it does: the menu stays
    /// open (see `removes`).
    pub remove: Option<MenuAction>,
    /// Shift+Del picks it, wherever the pick is (see `removes_all`).
    pub all: bool,
}

impl MenuItem {
    pub fn new(label: &str, action: MenuAction) -> Self {
        Self {
            label: label.into(),
            hint: None,
            action,
            enabled: true,
            note: false,
            danger: false,
            remove: None,
            all: false,
        }
    }

    /// A row with a "×" at its right doing `action`, as Del does on it,
    /// the menu staying open.
    pub fn removes(mut self, action: MenuAction) -> Self {
        self.remove = Some(action);
        self
    }

    /// The row taking everything away, which Shift+Del picks.
    pub fn removes_all(mut self) -> Self {
        self.all = true;
        self.hint("Shift+Del")
    }

    /// A row that loses something (Abandon), in the error colour.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// A line of a message the menu says (`text`): it can't be picked, and
    /// its lines sit as close as a paragraph's.
    pub fn note(text: &str) -> Self {
        Self {
            enabled: false,
            note: true,
            ..Self::new(text, MenuAction::OpenLog)
        }
    }

    /// A rule between groups of rows: a note with no text.
    pub fn separator() -> Self {
        Self::note("")
    }

    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// A menu to open: below `anchor` (window coordinates), with `items`.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuSpec {
    pub anchor: Rect,
    pub items: Vec<MenuItem>,
}

/// The menu open now.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    pub spec: MenuSpec,
    /// The item under the pointer, or picked with the arrow keys.
    pub hover: Option<usize>,
    /// The output the menu opened on, which it stays within.
    pub output: Size<i32, Logical>,
}

impl ContextMenu {
    pub fn new(spec: MenuSpec, output: Size<i32, Logical>) -> Self {
        Self {
            spec,
            hover: None,
            output,
        }
    }

    /// The items shown: as many as fit on the output.
    fn items(&self) -> &[MenuItem] {
        let fit = chrome::menu_rows_fitting(self.output.h);
        &self.spec.items[..self.spec.items.len().min(fit)]
    }

    fn rows(&self) -> Vec<MenuRow> {
        self.items()
            .iter()
            .map(|item| MenuRow {
                label: item.label.clone(),
                // A row's "×" goes where a key would.
                hint: (item.hint.clone()).or_else(|| item.remove.as_ref().map(|_| "×".into())),
                enabled: item.enabled,
                note: item.note,
                danger: item.danger,
            })
            .collect()
    }

    /// What the chrome draws of it.
    pub fn view(&self) -> MenuView {
        MenuView {
            anchor: self.spec.anchor,
            rows: self.rows(),
            hover: self.hover,
        }
    }

    /// Move the pick by `delta` rows (down for positive), over the enabled
    /// items, wrapping around; from the first or last with none picked.
    pub fn step(&mut self, delta: i32) {
        let items = self.items();
        let n = items.len() as i32;
        if n == 0 || !items.iter().any(|item| item.enabled) {
            return;
        }
        let mut at = match self.hover {
            Some(at) => at as i32 + delta,
            None if delta > 0 => 0,
            None => n - 1,
        };
        for _ in 0..n {
            at = at.rem_euclid(n);
            if items[at as usize].enabled {
                self.hover = Some(at as usize);
                return;
            }
            at += delta.signum();
        }
    }

    /// Pick the first enabled item (`last`: the last one).
    pub fn step_to_end(&mut self, last: bool) {
        self.hover = None;
        self.step(if last { -1 } else { 1 });
    }

    /// What the picked item does, if one is picked and enabled.
    pub fn pick(&self) -> Option<MenuAction> {
        let item = self.items().get(self.hover?)?;
        item.enabled.then(|| item.action.clone())
    }

    /// What Del does: the "×" of the row picked, if it has one.
    pub fn remove(&self) -> Option<MenuAction> {
        let item = self.items().get(self.hover?)?;
        item.remove.clone().filter(|_| item.enabled)
    }

    /// What Shift+Del does: the row taking everything away, if any.
    pub fn remove_all(&self) -> Option<MenuAction> {
        let item = self.items().iter().find(|item| item.all && item.enabled)?;
        Some(item.action.clone())
    }

    /// Show `items` in place of its own, the pick kept on the same row
    /// (the last, once fewer; off a rule): after a row's "×", the menu
    /// stays open.
    pub fn replace(&mut self, items: Vec<MenuItem>) {
        self.spec.items = items;
        let n = self.items().len();
        self.hover = self.hover.filter(|_| n > 0).map(|at| at.min(n - 1));
        // On a rule, back to the row before it.
        if self.hover.is_some_and(|at| !self.items()[at].enabled) {
            self.step(-1);
        }
    }
}

/// How wide the end of a row with a "×" is that takes a press as its "×".
pub const REMOVE_SLOT: i32 = 28;

/// Whether `pos` is on the "×" end of the row at `item`.
pub fn on_remove(item: Rect, pos: Point<f64, Logical>) -> bool {
    pos.x >= (item.loc.x + item.size.w - REMOVE_SLOT) as f64
}

/// Which of the menu's `items` is at `pos`, if any.
fn item_at(items: &[Rect], pos: Point<f64, Logical>) -> Option<usize> {
    items.iter().position(|item| item.to_f64().contains(pos))
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct MenuPopup;

#[cfg(test)]
mod tests {
    /// Where `m`'s panel and items go, as paint lays them out.
    #[cfg(feature = "desktop")]
    fn laid(m: &super::ContextMenu) -> (crate::chrome::Rect, Vec<crate::chrome::Rect>) {
        crate::chrome::menu_layout(m.spec.anchor, &m.view().rows, m.output)
    }

    use super::{ContextMenu, MenuAction, MenuItem, MenuSpec, item_at};
    use crate::chrome::Rect;

    #[test]
    #[cfg(feature = "desktop")]
    fn a_menu_lights_nothing_off_its_items() {
        let (_, items) = laid(&menu());
        assert_eq!(item_at(&items, (-100.0, -100.0).into()), None);
    }

    fn menu() -> ContextMenu {
        ContextMenu::new(
            MenuSpec {
                anchor: Rect::new((10, 10).into(), (20, 20).into()),
                items: vec![
                    MenuItem::new("New tab", MenuAction::NewTab(0)).hint("Ctrl+B c"),
                    MenuItem::new("Rename", MenuAction::RenameWorkspace(0)).enabled(false),
                    MenuItem::new("Close", MenuAction::CloseWorkspace(0)),
                ],
            },
            (800, 600).into(),
        )
    }

    #[test]
    fn del_takes_the_picked_rows_x_and_shift_del_the_all_row() {
        let row = |n: usize| {
            MenuItem::new("check", MenuAction::FocusAgent(test_key(n)))
                .removes(MenuAction::DismissCheck(0, test_key(n)))
        };
        let all = MenuItem::new("Dismiss all", MenuAction::DismissChecks(0)).removes_all();
        let mut open = ContextMenu::new(
            MenuSpec {
                anchor: Rect::new((10, 10).into(), (20, 20).into()),
                items: vec![row(0), row(1), MenuItem::separator(), all.clone()],
            },
            (800, 600).into(),
        );
        assert_eq!(open.remove(), None);
        assert_eq!(open.remove_all(), Some(MenuAction::DismissChecks(0)));
        open.hover = Some(1);
        assert_eq!(
            open.remove(),
            Some(MenuAction::DismissCheck(0, test_key(1)))
        );
        assert_eq!(open.view().rows[1].hint.as_deref(), Some("×"));
        assert_eq!(open.view().rows[3].hint.as_deref(), Some("Shift+Del"));
        // The last check gone, the pick goes back to the one before.
        open.replace(vec![row(0), MenuItem::separator(), all]);
        assert_eq!(open.hover, Some(0));
        open.replace(vec![row(0)]);
        assert_eq!(open.hover, Some(0));
        // A press on a row's right end is on its "×".
        let item = Rect::new((0, 0).into(), (200, 24).into());
        assert!(super::on_remove(item, (190.0, 5.0).into()));
        assert!(!super::on_remove(item, (100.0, 5.0).into()));
    }

    fn test_key(n: usize) -> crate::agents::AgentKey {
        crate::agents::AgentKey::Test(format!("p{n}"))
    }

    #[test]
    fn the_arrow_keys_walk_the_enabled_items_and_wrap() {
        let mut open = menu();
        assert_eq!(open.pick(), None);
        open.step(1);
        assert_eq!(open.hover, Some(0));
        // Down skips the disabled row and wraps at the end.
        open.step(1);
        assert_eq!(open.hover, Some(2));
        open.step(1);
        assert_eq!(open.hover, Some(0));
        open.step(-1);
        assert_eq!(open.hover, Some(2));
        assert_eq!(open.pick(), Some(MenuAction::CloseWorkspace(0)));
        // Up from nothing starts at the end.
        let mut open = menu();
        open.step(-1);
        assert_eq!(open.hover, Some(2));
        // A disabled row under the pointer picks nothing.
        open.hover = Some(1);
        assert_eq!(open.pick(), None);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn home_and_end_go_to_the_ends_and_a_short_output_cuts_the_menu() {
        let mut open = menu();
        open.step_to_end(true);
        assert_eq!(open.hover, Some(2));
        open.step_to_end(false);
        assert_eq!(open.hover, Some(0));
        // Room for two rows: the third is not shown, picked or walked to.
        let two = (1..)
            .find(|&h| crate::chrome::menu_rows_fitting(h) == 2)
            .unwrap();
        let mut short = ContextMenu::new(menu().spec, (800, two).into());
        assert_eq!(laid(&short).1.len(), 2);
        assert_eq!(short.view().rows.len(), 2);
        short.step(-1);
        assert_eq!(short.hover, Some(0));
        short.hover = Some(2);
        assert_eq!(short.pick(), None);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn nothing_moves_with_every_item_disabled() {
        let mut menu = ContextMenu::new(
            MenuSpec {
                anchor: Rect::new((0, 0).into(), (1, 1).into()),
                items: vec![MenuItem::new("Nope", MenuAction::NewTerminal).enabled(false)],
            },
            (800, 600).into(),
        );
        menu.step(1);
        assert_eq!(menu.hover, None);
        let (panel, items) = laid(&menu);
        assert_eq!(items.len(), 1);
        let on_item = (panel.loc.x as f64 + 5.0, panel.loc.y as f64 + 10.0).into();
        assert!(item_at(&items, on_item).is_some());
        assert!(item_at(&items, (0.0, 0.0).into()).is_none());
    }
}
