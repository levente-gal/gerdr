//! Context menus: what a region of the chrome offers on a right click (or
//! under a button's chevron), one component for all of them. A region
//! builds a `MenuSpec`; `open_menu` shows it; a pick runs its
//! `MenuAction` through `menu_action`, which maps onto what the keys do.
//! The arrow keys (and Home, End) walk the menu, Enter picks, Esc closes;
//! any other key only closes it. A menu taller than its output shows the
//! items that fit.

use std::path::PathBuf;

use smithay::{
    input::keyboard::Keysym,
    utils::{Logical, Point, Size},
};

use crate::{
    Action, Gerdr, WorkspaceKind,
    chrome::{self, MenuRow, MenuView, Rect, ReposButton, ThemeMode},
    inbox::store,
    panes::layout::{Dir, Side},
    ui::rename::RenameTarget,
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
    /// Take this item of the shown project's shared file over the user's;
    /// `None`, each one marked Shared changed.
    TakeShared(Option<String>),
    /// Ask to write the user's item into the shown project's shared file.
    PortShared(String),
    /// Clone the shown project's missing repositories (see
    /// `Gerdr::clone_missing_repos`).
    CloneMissing,
    /// Restart workspace `w`'s commands, agents aside (see
    /// `Gerdr::workspace_restarts`).
    RestartWorkspace(usize),
    /// Choose which of workspace `w`'s commands restarting it runs again.
    ChooseRestarts(usize),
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
        }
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
                hint: item.hint.clone(),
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
}

impl Gerdr {
    /// Show `spec`; it takes every press and key until it closes.
    pub fn open_menu(&mut self, spec: MenuSpec) {
        self.ui.hover.tooltip.hide();
        self.ui.overlays.context_menu = Some(ContextMenu::new(spec, self.output_size()));
        self.refresh_pointer_focus();
    }

    /// The menu as the last frame drew it (its panel and one rect per
    /// item), while it is open.
    pub fn menu_drawn(&self) -> Option<&(Rect, Vec<Rect>)> {
        let drawn = self.chrome.drawn().menu.as_ref();
        drawn.filter(|_| self.ui.overlays.context_menu.is_some())
    }

    /// The item of the menu at `pos`, as drawn, if any.
    fn menu_item_at(&self, pos: Point<f64, Logical>) -> Option<usize> {
        item_at(&self.menu_drawn()?.1, pos)
    }

    pub fn close_menu(&mut self) {
        if self.ui.overlays.context_menu.take().is_some() {
            self.refresh_pointer_focus();
        }
    }

    /// Any press at `pos` while the menu is open: an enabled item runs,
    /// anything else just closes the menu. The press goes no further.
    pub fn menu_press(&mut self, pos: Point<f64, Logical>) {
        let at = self.menu_item_at(pos);
        let picked = self.ui.overlays.context_menu.as_ref().and_then(|menu| {
            let item = menu.items().get(at?)?;
            item.enabled.then(|| item.action.clone())
        });
        self.close_menu();
        if let Some(action) = picked {
            self.menu_action(action);
        }
    }

    /// A key while the menu is open: the arrows, Home and End walk it,
    /// Enter picks, Esc closes. Whether the key was the menu's: with one
    /// open every key is, and any other only closes it, so a key meant
    /// for the menu never reaches the app under it.
    pub fn menu_key(&mut self, sym: Keysym) -> bool {
        let Some(menu) = self.ui.overlays.context_menu.as_mut() else {
            return false;
        };
        match sym {
            Keysym::Up | Keysym::KP_Up => menu.step(-1),
            Keysym::Down | Keysym::KP_Down => menu.step(1),
            Keysym::Home | Keysym::KP_Home | Keysym::Page_Up | Keysym::KP_Page_Up => {
                menu.step_to_end(false)
            }
            Keysym::End | Keysym::KP_End | Keysym::Page_Down | Keysym::KP_Page_Down => {
                menu.step_to_end(true)
            }
            Keysym::Return | Keysym::KP_Enter => {
                let picked = menu.pick();
                self.close_menu();
                if let Some(action) = picked {
                    self.menu_action(action);
                }
            }
            _ => self.close_menu(),
        }
        true
    }

    /// Do what a menu item asks for, as the keys would.
    pub fn menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::NewTerminal => self.run_action(Action::NewTerminal),
            MenuAction::ProjectSetting(change) => self.change_project_setting(*change),
            MenuAction::EditSetting(item) => self.edit_project_setting(item),
            MenuAction::RunStartCommands(id) => self.run_start_commands(&id),
            MenuAction::UndoLiveHooks(changed) => self.undo_live_hooks(&changed),
            MenuAction::ReviewDoc(project, slug, file) => self.open_doc_tab(&project, &slug, file),
            MenuAction::FeatureOutcome(outcome) => {
                self.apply_feature_panel(*outcome);
                self.sync_feature_page();
            }
            MenuAction::ChangeProjectId(id, new) => self.change_project_id(&id, &new),
            MenuAction::UndoAfterShip(project, slug, step) => {
                self.undo_after_ship(&project, &slug, step);
            }
            MenuAction::NewCursor => self.open_cursor(None),
            MenuAction::OpenPage(w, url) => self.open_page(w, url),
            MenuAction::OpenPageInNewTab(w, url) => self.open_page_in_new_tab(w, url),
            MenuAction::Unwatch(key, n) => self.unwatch(&key, n),
            MenuAction::ReviewPr(w, url) => self.start_pr_review(Some(w), &url),
            MenuAction::UpdatePrHead(project, slug) => {
                self.flow_act::<()>(&project, &slug, crate::flow::Act::UpdatePrHead)
            }
            MenuAction::OpenFolder => self.pick_workspace(WorkspaceKind::Terminal),
            MenuAction::NewProject => self.run_action(Action::NewProject),
            MenuAction::CloseWorkspace(w) => self.close_workspace(w),
            MenuAction::RenameWorkspace(w) => self.start_rename(RenameTarget::Workspace(w)),
            MenuAction::MoveToSides(w, side) => self.move_to_sides(w, side),
            MenuAction::SharedReview => self.open_shared_review(),
            MenuAction::TakeShared(key) => self.take_shared_item(key),
            MenuAction::PortShared(key) => self.ask_port_shared(key),
            MenuAction::CloneMissing => self.clone_missing_repos(),
            MenuAction::RestartWorkspace(w) => self.restart_workspace(w),
            MenuAction::ChooseRestarts(w) => self.choose_restarts(w),
            MenuAction::CloseOldAgentTabs(w) => self.close_old_agent_tabs(w),
            MenuAction::NewAgent(w) => self.open_agent_picker(w),
            MenuAction::ToggleAgentsPaused => self.toggle_agents_paused(),
            MenuAction::StopKept(id) => self.ask_stop_kept(&id),
            MenuAction::AddMachine => self.open_machine_dialog(),
            MenuAction::AddMachineFrom { target, name } => self.add_machine_from(target, name),
            MenuAction::OpenMachines(name) => self.open_machines(Some(&name)),
            MenuAction::OpenPhones => self.open_phones(),
            MenuAction::Phone(what) => self.phone_do(what),
            MenuAction::ConnectMachine(name) => self.connect_machine(&name),
            MenuAction::DisconnectMachine(name) => self.disconnect_machine(&name),
            MenuAction::StopTakeOver(project, slug) => self.stop_take(&project, &slug),
            MenuAction::StopAiWork => self.ai_work.stop_busy(),
            MenuAction::StopAiWorkPull(project, slug) => self.ai_work.stop_pull(&project, &slug),
            MenuAction::RemoveMachine(name) => self.ask_remove_machine(&name),
            MenuAction::RestoreMachine { name, addresses } => {
                self.restore_machine(&name, addresses)
            }
            MenuAction::RenameMachine { from, to } => self.rename_machine_back(&from, &to),
            MenuAction::NewTab(w) => {
                self.switch_workspace(w);
                self.new_tab();
            }
            MenuAction::CloseTab(w, t) => {
                self.switch_workspace(w);
                self.close_tab(t);
            }
            MenuAction::RenameTab(w, t) => self.start_rename(RenameTarget::Tab(w, t)),
            MenuAction::SplitPane(id, dir) => {
                self.focus_pane(|_| Some(id));
                self.split_pane(dir);
            }
            MenuAction::ClosePane(id) => {
                self.focus_pane(|_| Some(id));
                self.close_pane();
            }
            MenuAction::MovePane(id, side) => self.move_pane(id, side),
            MenuAction::SwapPane(id, side) => self.swap_pane(id, side),
            MenuAction::FlipPane(id) => self.flip_pane(id),
            MenuAction::ZoomPane(id) => self.zoom_pane(id),
            MenuAction::PaneToTab(id, to) => self.move_pane_to_tab(id, to),
            MenuAction::Scrollback(id) => self.open_scrollback(id),
            MenuAction::ToggleChat(id) => self.toggle_pane_chat(id),
            MenuAction::RestartPane(id) => {
                self.focus_pane(|_| Some(id));
                self.restart_focused_pane();
            }
            MenuAction::StopPane(id) => {
                self.focus_pane(|_| Some(id));
                self.stop_focused_pane();
            }
            MenuAction::SendPrompt(id) => {
                self.focus_pane(|_| Some(id));
                self.send_focused_prompt();
            }
            MenuAction::WebStep(id, step) => {
                self.web_pane_step(id, step);
            }
            MenuAction::CopyPaneUrl(id) => self.copy_pane_url(id),
            MenuAction::FocusAgent(key) => self.focus_agent(&key),
            MenuAction::CloseAgent(key) => self.close_agent(&key),
            MenuAction::CopyPath(path) => self.copy_text(path.display().to_string()),
            MenuAction::OpenSharedFile(path) => {
                self.open_in_zed(&path, crate::panes::launch::Place::Tab, "the shared file")
            }
            MenuAction::AttachProject(id) => self.attach_project(&id),
            MenuAction::OpenSettings => self.open_settings(crate::panes::launch::Place::Tab),
            MenuAction::OpenLog => self.open_log(crate::panes::launch::Place::Tab),
            MenuAction::SetupLog(project, slug) => self.open_setup_log(&project, &slug),
            MenuAction::SandboxLog(project, slug) => self.open_sandbox_log(&project, &slug),
            MenuAction::FixShipProblem(project, slug) => {
                self.fix_ship_problem(&project, &slug, true);
            }
            MenuAction::FoldAll(folded) => self.fold_all(folded),
            MenuAction::SwitchTab(w, t) => {
                self.switch_workspace(w);
                self.switch_tab(t);
            }
            MenuAction::GoToVisited(id, back) => self.go_to_visited(id, back),
            MenuAction::ReposAction(button) => self.repos_press(button),
            MenuAction::HomeSetup(id) => self.show_home_setup(&id),
            MenuAction::SetGitIdentity => self.open_identity(),
            MenuAction::Unstage(root, files) => self.unstage(root, files),
            MenuAction::RaiseInotifyLimit => self.ask_raise_inotify(),
            MenuAction::Theme(mode) => self.set_theme_mode(mode),
            MenuAction::RetryExpected(pane) => self.retry_expected(pane),
            MenuAction::UnlockKeyring => crate::sys::keyring::ask(),
            MenuAction::CloseExpected(pane) => self.close_expected(pane),
            MenuAction::RunApp(place) => self.open_run_prompt(place),
            MenuAction::Worktrees(dir) => self.open_worktrees(Some(dir)),
            MenuAction::DeleteWorktree(path) => self.delete_merged_worktree(&path),
            MenuAction::Repos => self.open_repos(),
            MenuAction::Inbox => self.open_inbox(None),
            MenuAction::Features => self.open_features(),
            MenuAction::FeatureHistory => self.open_feature_history(),
            MenuAction::StartRun(kind) => self.start_run(kind),
            MenuAction::ReviewRun(kind) => self.review_run(kind),
            MenuAction::RunProposalFeature(id, n) => self.run_proposal_feature(id, n),
            MenuAction::NewFeature(at) => self.open_new_feature(at),
            MenuAction::ReviewPulls(at) => self.open_review_pulls(at),
            MenuAction::OpenFeature(project, slug) => self.open_linked_feature(&project, &slug),
            MenuAction::OpenStarting(project, slug) => self.show_starting(&project, &slug),
            MenuAction::Redone {
                project,
                slug,
                stage,
            } => {
                let current = self.feature(&project, &slug).and_then(|f| f.current());
                match current == Some(stage) {
                    true => self.tick_current(&project, &slug),
                    false => self.show_warning(format!("{} isn't open any more", stage.label())),
                }
            }
            MenuAction::PlanFixes(project, slug) => self.send_findings(&project, &slug),
            MenuAction::MakeFindingFixes(project, slug) => {
                self.make_finding_fixes(&project, &slug);
            }
            MenuAction::ReopenStage(project, slug, stage) => {
                self.reopen_stage(&project, &slug, stage);
            }
            MenuAction::InboxRestore {
                project,
                ids,
                unsee,
            } => {
                self.inbox_restore(&project, &ids);
                self.unsee_service_errors(&unsee);
            }
            MenuAction::InboxUndelete {
                project,
                todo,
                at,
                triage,
            } => self.inbox_undelete(&project, todo, at, triage),
            MenuAction::ServiceErrorsRestore(before) => self.restore_service_errors(*before),
            MenuAction::RestoreOwnChecks(before) => self.restore_own_checks(*before),
            MenuAction::RunSetting(item) => self.run_project_setting(item),
            MenuAction::RestartFlow => self.restart_flow(),
            MenuAction::EditCommands { project, slug, to } => {
                self.open_project_commands(&project, slug.as_deref(), to);
            }
            MenuAction::AskRemoveSandboxLeftovers(stacks) => {
                self.ask_remove_sandbox_leftovers(stacks);
            }
            MenuAction::RestoreContextRepo {
                project,
                slug,
                repo,
            } => self.restore_context_repo(&project, &slug, *repo),
            MenuAction::RestoreItemComment {
                project,
                slug,
                of,
                id,
                note,
            } => match of {
                crate::feature::review_items::ItemOf::Finding => {
                    self.note_finding(&project, &slug, &id, &note);
                }
                crate::feature::review_items::ItemOf::Suggestion => {
                    self.restore_suggestion_comment(&project, &slug, &id, &note);
                }
            },
            MenuAction::ReopenItem {
                project,
                slug,
                of,
                id,
            } => match of {
                crate::feature::review_items::ItemOf::Finding => {
                    let reopen = crate::feature::review_import::Decision::Reopen;
                    self.decide_finding(&project, &slug, &id, reopen);
                }
                crate::feature::review_items::ItemOf::Suggestion => {
                    let clear = crate::feature::plan_review::Decision::Clear;
                    self.decide_suggestion_said(&project, &slug, &id, clear);
                }
            },
            MenuAction::ReopenSuggestions { project, slug, ids } => {
                self.reopen_suggestions(&project, &slug, &ids);
            }
            MenuAction::WriteFinalPlan(project, slug) => {
                self.flow_act::<()>(&project, &slug, crate::flow::Act::WriteFinalPlan)
            }
            MenuAction::RunFailedChecks { project, slug } => {
                self.flow_act::<()>(&project, &slug, crate::flow::Act::RerunFailedChecks);
            }
            MenuAction::SetFeatureBase {
                project,
                slug,
                repo,
                to,
                undoing,
            } => self.set_feature_base(&project, &slug, &repo, to, undoing),
            MenuAction::RestoreOwnFinding {
                project,
                slug,
                at,
                finding,
            } => self.restore_own_finding(&project, &slug, at, *finding),
            MenuAction::RestoreManualComment {
                project,
                slug,
                removed,
            } => self.restore_manual_comment(&project, &slug, *removed),
            MenuAction::RestoreDiffNote {
                project,
                slug,
                at,
                comment,
            } => self.restore_diff_note(&project, &slug, at, *comment),
            MenuAction::RestoreSuggestion {
                project,
                slug,
                at,
                suggestion,
            } => self.restore_suggestion(&project, &slug, at, *suggestion),
            MenuAction::ReloadProjects => self.reload_projects(),
        }
    }
}

/// Which of the menu's `items` is at `pos`, if any.
fn item_at(items: &[Rect], pos: Point<f64, Logical>) -> Option<usize> {
    items.iter().position(|item| item.to_f64().contains(pos))
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct MenuPopup;

impl crate::overlay::Popup for MenuPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the menu",
            class: crate::overlay::Class::Menu,
            grabs: false,
            keys: crate::overlay::Keys::Menu,
            over: crate::overlay::Over::Nothing,
            toggled_by: None,
            outside: crate::overlay::Outside::Close,
            field: false,
            all_buttons: true,
        }
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.context_menu.is_some())
    }

    /// A press anywhere while the menu is open goes to it: off it, it
    /// closes the menu.
    fn covers(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        true
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.menu_press(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.menu_item_at(pos).is_some()
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        // Off the items, none is lit, so Enter picks nothing it left.
        let at = g.menu_item_at(pos);
        if let Some(menu) = g.ui.overlays.context_menu.as_mut() {
            menu.hover = at;
        }
        None
    }

    /// The wheel over the menu leaves it be; off it, the wheel closes it,
    /// as a press outside would, and scrolls nothing.
    fn scroll(&self, g: &mut Gerdr, _motion: Option<crate::ui::scroll::Motion>) {
        let pos = g.ui.mouse.pos;
        let over_menu = (g.menu_drawn()).is_some_and(|(panel, _)| panel.to_f64().contains(pos));
        if !over_menu {
            g.close_menu();
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        _mods: &smithay::input::keyboard::ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.menu_key(sym);
        None
    }

    fn close(&self, g: &mut Gerdr) {
        g.close_menu();
    }
}

#[cfg(test)]
mod tests {
    /// Where `m`'s panel and items go, as paint lays them out.
    fn laid(m: &super::ContextMenu) -> (crate::chrome::Rect, Vec<crate::chrome::Rect>) {
        crate::chrome::menu_layout(m.spec.anchor, &m.view().rows, m.output)
    }

    use super::{ContextMenu, MenuAction, MenuItem, MenuSpec, item_at};
    use crate::chrome::Rect;

    #[test]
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
