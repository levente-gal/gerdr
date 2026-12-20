//! What a gerdr with a window adds to `menu`.

use super::*;
use crate::{Action, Gerdr, WorkspaceKind, ui::rename::RenameTarget};
use xkeysym::Keysym;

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
    /// its "×" end its "×" (the menu staying open), anything else just
    /// closes the menu. The press goes no further.
    pub fn menu_press(&mut self, pos: Point<f64, Logical>) {
        let at = self.menu_item_at(pos);
        let rect = at.and_then(|at| self.menu_drawn()?.1.get(at).copied());
        let item = (self.ui.overlays.context_menu.as_ref())
            .and_then(|menu| menu.items().get(at?).filter(|item| item.enabled).cloned());
        if let (Some(remove), Some(rect)) = (item.as_ref().and_then(|i| i.remove.clone()), rect)
            && on_remove(rect, pos)
        {
            return self.menu_action(remove);
        }
        let picked = item.map(|item| item.action);
        self.close_menu();
        if let Some(action) = picked {
            self.menu_action(action);
        }
    }

    /// A key while the menu is open: the arrows, Home and End walk it,
    /// Enter picks, Del does the picked row's "×" (the menu stays open),
    /// Shift+Del picks the row taking everything away, Esc closes.
    /// Whether the key was the menu's: with one open every key is, and
    /// any other only closes it, so a key meant for the menu never
    /// reaches the app under it.
    pub fn menu_key(&mut self, shift: bool, sym: Keysym) -> bool {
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
            Keysym::Delete | Keysym::KP_Delete if shift => {
                if let Some(action) = menu.remove_all() {
                    self.close_menu();
                    self.menu_action(action);
                }
            }
            Keysym::Delete | Keysym::KP_Delete => {
                if let Some(action) = menu.remove() {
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
                self.flow_do(&project, &slug, crate::flow::Act::UpdatePrHead)
            }
            MenuAction::OpenFolder => self.pick_workspace(WorkspaceKind::Terminal),
            MenuAction::NewProject => self.run_action(Action::NewProject),
            MenuAction::CloseWorkspace(w) => self.close_workspace(w),
            MenuAction::RenameWorkspace(w) => self.start_rename(RenameTarget::Workspace(w)),
            MenuAction::MoveToSides(w, side) => self.move_to_sides(w, side),
            MenuAction::SharedReview => self.open_shared_review(),
            MenuAction::TakeShared { project, key } => self.take_shared_item(&project, key),
            MenuAction::UndoShared(undo) => self.undo_shared(*undo),
            MenuAction::PortShared { project, key } => self.ask_port_shared(&project, key),
            MenuAction::ShareProject(id) => self.share_project(&id),
            MenuAction::CloneMissing => self.clone_missing_repos(),
            MenuAction::RestartWorkspace(w) => self.restart_workspace(w),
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
            MenuAction::OpenSettingsFile(path) => self.open_in_zed(
                &path,
                crate::panes::launch::Place::Tab,
                "the project's settings file",
            ),
            MenuAction::AttachProject(id) => self.attach_project(&id),
            MenuAction::OpenSettings => self.open_settings(crate::panes::launch::Place::Tab),
            MenuAction::OpenLog => self.open_log(crate::panes::launch::Place::Tab),
            MenuAction::SetupLog(project, slug) => self.open_setup_log(&project, &slug),
            MenuAction::SandboxLog(project, slug) => self.open_sandbox_log(&project, &slug),
            MenuAction::FixShipProblem(project, slug) => {
                self.fix_ship_problem(&project, &slug, true);
            }
            MenuAction::FoldAll(folded) => self.fold_all(folded),
            MenuAction::FoldChecks(w) => self.fold_checks(w),
            MenuAction::DismissChecks(w) => self.dismiss_checks(w),
            MenuAction::DismissCheck(w, key) => self.dismiss_check(w, &key),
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
            MenuAction::FlowAct { project, slug, act } => {
                self.send_acts(&project, &slug, vec![*act]);
            }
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
                self.flow_do(&project, &slug, crate::flow::Act::WriteFinalPlan)
            }
            MenuAction::RunFailedChecks { project, slug } => {
                self.flow_do(&project, &slug, crate::flow::Act::RerunFailedChecks);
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
        mods: &crate::keys::ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.menu_key(mods.shift, sym);
        None
    }

    fn close(&self, g: &mut Gerdr) {
        g.close_menu();
    }
}
