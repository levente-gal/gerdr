//! What a gerdr with a window adds to `confirm`.

use super::*;
use crate::Gerdr;
use crate::features::shipping::run::ShipRun;
use calloop::timer::{TimeoutAction, Timer};

impl Gerdr {
    /// The card of agent `key`, if one shows.
    fn agent_card(&self, key: &AgentKey) -> Option<AgentView> {
        self.agent_views()
            .into_iter()
            .flatten()
            .find(|card| card.key == *key)
    }

    /// Close the agent of card `key`, as its "×" does (see
    /// `AgentView::close_label`): one whose pane still runs asks first. A
    /// Cursor chat never does: it runs on there and comes back.
    pub fn close_agent(&mut self, key: &AgentKey) {
        let Some(card) = self.agent_card(key).filter(|card| card.closable) else {
            return;
        };
        let runs = match &card.key {
            // Done or idle, the agent still runs in its pane.
            AgentKey::Herdr(pane_id) => card.running() || self.herdr_pane_runs(pane_id),
            AgentKey::Test(_) => card.running(),
            AgentKey::Cursor(_) | AgentKey::Ci(_) => false,
        };
        if !runs {
            return self.close_agent_now(&card);
        }
        let (title, body) = close_question(&card);
        self.ask(
            title,
            body,
            card.close_label(),
            Then::CloseAgent(key.clone()),
        );
    }

    /// Dismiss every check of workspace `w`'s Checks group, as each card's
    /// "×" would: at once, or, while any still runs, asking once first
    /// (their panes close).
    pub fn dismiss_checks(&mut self, w: usize) {
        let cards = self.agent_views().into_iter().nth(w).unwrap_or_default();
        let checks: Vec<AgentView> = cards.into_iter().filter(|c| c.check).collect();
        let running: Vec<String> = (checks.iter())
            .filter(|c| c.running())
            .map(|c| c.heading().to_owned())
            .collect();
        if running.is_empty() {
            return checks.iter().for_each(|card| self.close_agent_now(card));
        }
        let (title, body) = dismiss_checks_question(checks.len(), &running);
        let keys = checks.into_iter().map(|c| c.key).collect();
        self.ask(title, body, "Dismiss all", Then::DismissChecks(keys));
    }

    /// Ask before closing pane `id` of the active tab, where `what` runs.
    pub fn ask_close_pane(&mut self, id: u32, what: String) {
        let (title, body) = close_pane_question(&what);
        self.ask(title, body, "Close pane", Then::ClosePane(id));
    }

    /// Ask before closing tab `idx` of the active workspace, holding
    /// `panes`, where `running` runs.
    pub fn ask_close_tab(&mut self, idx: usize, panes: Vec<u32>, running: &[String]) {
        let Some(ws) = self.workspace() else {
            return;
        };
        let Some(view) = self.tab_views(ws).into_iter().nth(idx) else {
            return;
        };
        let (title, body) = close_many_question("tab", &view.title, running);
        self.ask(title, body, "Close tab", Then::CloseTab(panes));
    }

    /// Close feature workspace `w`'s tabs of old agents (see
    /// `old_agent_tabs`), asking first: their sessions end.
    pub fn close_old_agent_tabs(&mut self, w: usize) {
        let tabs = self.old_agent_tabs(w);
        let Some(ws) = self.workspaces.get(w).filter(|_| !tabs.is_empty()) else {
            return self.show_notice("No old agent tabs to close".into());
        };
        let views = self.tab_views(ws);
        let cards = self.agent_views().into_iter().nth(w).unwrap_or_default();
        // A tab with no name of its own says only its agent ("claude"): what
        // the agent was on tells those apart.
        let unnamed = |tab: &crate::Tab| {
            let card = (cards.iter()).find(|c| {
                tab.herdr_panes()
                    .any(|h| c.key == AgentKey::Herdr(h.pane_id.clone()))
            })?;
            let label = tab.label.as_deref().filter(|l| !l.trim().is_empty());
            label.is_none().then(|| unnamed_agent_tab(card))
        };
        let names: Vec<String> = (tabs.iter())
            .filter_map(|&t| unnamed(&ws.tabs[t]).or_else(|| Some(views.get(t)?.title.clone())))
            .collect();
        let ids = tabs.iter().map(|&t| ws.tabs[t].id).collect();
        let (title, body) = close_old_agents_question(&names);
        self.ask(title, body, "Close tabs", Then::CloseOldAgentTabs(ids));
    }

    /// Ask before closing workspace `idx`, holding `panes`, where `running`
    /// runs.
    pub fn ask_close_workspace(&mut self, idx: usize, panes: Vec<u32>, running: &[String]) {
        let Some(name) = self.workspaces.get(idx).map(|ws| ws.name.clone()) else {
            return;
        };
        let (title, body) = close_many_question("workspace", &name, running);
        self.ask(title, body, "Close workspace", Then::CloseWorkspace(panes));
    }

    /// Ask before closing the Run workspace, holding `panes`, where `n` of
    /// the flow daemon's run commands run: they are stopped first.
    pub fn ask_close_runs(&mut self, panes: Vec<u32>, n: usize) {
        let (title, body) = match n {
            1 => (
                "Stop 1 run command?".to_owned(),
                "It stops, then its console closes",
            ),
            _ => (
                format!("Stop {n} run commands?"),
                "They stop, then their consoles close",
            ),
        };
        self.ask(title, body.into(), "Stop and close", Then::CloseRuns(panes));
    }

    /// Ask before closing workspace `w` of shipped feature `slug`, with
    /// `running` running in it (see `Gerdr::ask_close_shipped`).
    pub fn ask_close_shipped_workspace(
        &mut self,
        project: &str,
        slug: &str,
        w: usize,
        running: &[String],
    ) {
        let Some(name) = self.workspaces.get(w).map(|ws| ws.name.clone()) else {
            return;
        };
        let (title, body) = close_many_question("workspace", &name, running);
        let then = Then::CloseShipped {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.ask(title, body, "Close workspace", then);
    }

    /// Ask before closing feature `slug`'s retro agent to write its retro
    /// again: what it was told since is lost with its chat.
    pub fn ask_retro_again(&mut self, project: &str, slug: &str) {
        let then = Then::RetroAgain {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.ask(
            "Write the retro again?".into(),
            "The retro agent closes with its chat, and a new one writes it again".into(),
            "Retro again",
            then,
        );
    }

    /// Stop project `id`, its session and its apps (see
    /// `stop_project_now`), as its project press plan says: asked first.
    /// `yes` as in `enter_project_as`.
    pub fn stop_project(&mut self, id: &str, yes: Option<&str>) {
        let Some(project) = self.projects.project(id) else {
            return tracing::warn!("no project {id} to stop");
        };
        let sees = crate::projects::press::Sees {
            runs: self.life.session_runs(&self.projects, id),
            ..self.project_sees(project)
        };
        // Its question names them; a yes doesn't need them.
        let agents = match sees.runs && yes.is_none() {
            true => crate::phone::agent_names(&project.session).unwrap_or_else(|why| {
                tracing::warn!("asking herdr for project {id}'s agents: {why}");
                Vec::new()
            }),
            false => Vec::new(),
        };
        let press = crate::projects::press::stop(&sees, &keep::app_names(id), &agents, yes);
        if self.carry_press(id, press, ProjectAct::Stop).is_some() {
            self.stop_project_now(id, Stops::ALL);
            self.refresh_project_menu();
        }
    }

    /// What this window sees of `project`, for its project press plan
    /// (see `projects::press`).
    pub(crate) fn project_sees<'a>(
        &self,
        project: &'a crate::projects::Project,
    ) -> crate::projects::press::Sees<'a> {
        crate::projects::press::Sees {
            project,
            trusted: crate::projects::trust::trusted(project),
            runs: crate::panes::herdr::is_running(&project.session),
            window: self.open_elsewhere(&project.id),
            cloning: self.clones_in_tab(&project.id) || crate::phone::clone::busy(&project.id),
            edited: self.projects.file_changed(&project.id),
            unreadable: self.projects.settings_unreadable(&project.id),
        }
    }

    /// Carry out project `id`'s press plan `press` of `act`: what it
    /// refuses says why, a question asks and presses `act` again on a yes;
    /// going on, `act` comes back to be done, what it runs trusted first
    /// when the plan says so.
    pub(crate) fn carry_press(
        &mut self,
        id: &str,
        press: crate::projects::press::Press,
        act: ProjectAct,
    ) -> Option<ProjectAct> {
        use crate::projects::press::Press;
        match press {
            Press::Refused(why) => self.show_warning(why),
            Press::Ask {
                title,
                body,
                go,
                loses,
                seen,
            } => {
                let id = id.to_owned();
                let then = Then::Project {
                    id,
                    act,
                    seen,
                    loses,
                };
                self.ask(title, body, go, then);
            }
            Press::Go { trust } => {
                if let Some(project) = self.projects.project(id).filter(|_| trust) {
                    crate::projects::trust::trust(project);
                }
                return Some(act);
            }
        }
        None
    }

    /// Forget project `id` (see `forget_project_now`), as its project press
    /// plan says: asked first; one that still runs stops before it is
    /// forgotten: a session left behind could never be reached again. Not
    /// the shown one. `yes` as in `enter_project_as`.
    pub fn forget_project(&mut self, id: &str, yes: Option<&str>) {
        if self.project.as_deref() == Some(id) {
            return tracing::warn!("not forgetting project {id}: it is the one shown");
        }
        let Some(project) = self.projects.project(id) else {
            return;
        };
        let runs = self.life.session_runs(&self.projects, id) || !keep::app_names(id).is_empty();
        let sees = crate::projects::press::Sees {
            runs,
            ..self.project_sees(project)
        };
        let all = self.view.features.all.get(id).into_iter().flatten();
        let unfinished: Vec<String> = (all.filter(|f| f.status == crate::feature::Status::Open))
            .map(|f| f.title.clone())
            .collect();
        let press = crate::projects::press::forget(&sees, &unfinished, true, yes);
        let name = project.name.clone();
        if self.carry_press(id, press, ProjectAct::Forget).is_none() {
            return;
        }
        if !runs {
            self.forget_project_now(id);
            return self.show_success(format!("Forgot {name}"));
        }
        self.life.forget_after_stop.insert(id.to_owned());
        self.stop_project_now(id, Stops::ALL);
        self.refresh_project_menu();
    }

    /// Whether herdr pane `pane_id` runs a command (an agent, say), as its
    /// bar says.
    fn herdr_pane_runs(&self, pane_id: &str) -> bool {
        self.pane_bar_content(pane_id).status.runs()
    }

    /// Stop the apps project `id` keeps running, after asking: their
    /// windows close.
    pub fn ask_stop_kept(&mut self, id: &str) {
        let apps = keep::app_names(id);
        let Some(name) = self.projects.project(id).map(|p| p.name.clone()) else {
            return tracing::warn!("no project {id} to stop the apps of");
        };
        if apps.is_empty() {
            return self.show_notice(format!("{name} keeps no apps running"));
        }
        let (title, body) = stop_kept_question(&name, &apps);
        self.ask(title, body, "Stop apps", Then::StopKept(id.to_owned()));
    }

    /// Ask before closing `source`'s app to import its profile.
    pub fn ask_import_closing(&mut self, source: Source) {
        let (title, body) = import_question(source.name);
        self.ask(title, body, "Close and import", Then::ImportProfile(source));
    }

    /// Ask before removing a feature's worktrees (see
    /// `Gerdr::remove_feature`).
    pub fn ask_remove_worktrees(
        &mut self,
        title: String,
        body: String,
        go: &'static str,
        then: Then,
    ) {
        self.ask(title, body, go, then);
    }

    /// Ask before allowing the plan of chat item `item_id` while `count`
    /// review comments on it are unsent (see `Gerdr::doc_approve`).
    pub fn ask_allow_plan_unsent(&mut self, pane_id: String, item_id: String, count: usize) {
        let title = match count {
            1 => "Approve with 1 comment unsent?".to_owned(),
            n => format!("Approve with {n} comments unsent?"),
        };
        let body = "The comments on the plan are deleted, not sent to its agent. \
                    Send back sends them.";
        let then = Then::AllowChatPlan { pane_id, item_id };
        self.ask(title, body.into(), "Approve", then);
    }

    /// Ask before making the fixes of feature `slug`'s plan while `count`
    /// review comments on it are unsent (see `Gerdr::doc_approve`).
    /// `back`: whether Send back can still send them; not once the agent
    /// stopped making the fixes.
    pub fn ask_make_fixes_unsent(
        &mut self,
        project: String,
        slug: String,
        count: usize,
        back: bool,
    ) {
        let (title, body) = make_fixes_unsent_words(count, back);
        self.ask(title, body, "Make fixes", Then::MakeFixes { project, slug });
    }

    /// Open the confirm dialog: `title`, `body` under it, and the `go`
    /// button doing `then`. Cancel is selected.
    pub(crate) fn ask(&mut self, title: String, body: String, go: impl Into<String>, then: Then) {
        self.ask_or(title, body, None, go, then);
    }

    /// `ask`, with `other`, a plain button doing the other way of it,
    /// between Cancel and `go`.
    pub(crate) fn ask_or(
        &mut self,
        title: String,
        body: String,
        other: Option<(&'static str, Then)>,
        go: impl Into<String>,
        then: Then,
    ) {
        self.ui.overlays.context_menu = None;
        self.ui.overlays.confirm = Some(ConfirmDialog {
            title,
            body,
            go: go.into(),
            then,
            other,
            selected: CANCEL,
            hover: None,
            countdown: None,
            cancel: None,
        });
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// `ask_or`, going on unanswered as `countdown` says, its line counting
    /// down under the body each second; Cancel also doing `cancel`.
    pub(crate) fn ask_timed(
        &mut self,
        ask: (String, String),
        other: Option<(&'static str, Then)>,
        go: impl Into<String>,
        then: Then,
        countdown: Countdown,
        cancel: Option<Then>,
    ) {
        self.ask_or(ask.0, ask.1, other, go, then);
        let Some(dialog) = self.ui.overlays.confirm.as_mut() else {
            return;
        };
        let due = countdown.due;
        dialog.countdown = Some(countdown);
        dialog.cancel = cancel;
        let every = std::time::Duration::from_secs(1);
        // Until the dialog is gone or another's: its line moves each second.
        let tick = move |_, _: &mut (), state: &mut Gerdr| {
            let Some(c) = (state.ui.overlays.confirm.as_ref()).and_then(|d| d.countdown.as_ref())
            else {
                return TimeoutAction::Drop;
            };
            if c.due != due {
                return TimeoutAction::Drop;
            }
            if crate::feature::now() < due {
                return TimeoutAction::ToDuration(every);
            }
            match c.press {
                Some(outcome) => {
                    let late = (state.ui.overlays.confirm.as_mut())
                        .and_then(|d| d.countdown.as_mut()?.late.take());
                    if let Some(late) = late {
                        state.apply_then(late);
                    }
                    state.apply_confirm(outcome);
                }
                // Its ask goes on elsewhere: the dialog closes with it.
                None => return TimeoutAction::ToDuration(every),
            }
            TimeoutAction::Drop
        };
        if let Err(err) = (self.loop_handle).insert_source(Timer::from_duration(every), tick) {
            tracing::warn!("timing the confirm dialog: {err}");
        }
    }

    /// Close the agent of `card` without asking: a terminal agent, or a
    /// test still running, goes with its pane (and its tab, if alone
    /// there); a finished test run's card goes; a Cursor chat is deleted
    /// from gerdr.
    fn close_agent_now(&mut self, card: &AgentView) {
        match &card.key {
            AgentKey::Herdr(pane_id) => self.close_herdr_pane(pane_id),
            AgentKey::Test(pane_id) => {
                if card.running() {
                    self.close_herdr_pane(pane_id);
                }
                self.dismiss_test(pane_id);
            }
            AgentKey::Cursor(chat) => self.delete_cursor_chat(chat),
            AgentKey::Ci(_) => {}
        }
    }

    /// Do what the confirm dialog asked.
    pub fn apply_confirm(&mut self, outcome: Outcome) {
        let Some(dialog) = self.ui.overlays.confirm.take() else {
            return;
        };
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
        let then = match (outcome, dialog.other) {
            (Outcome::Go, _) => dialog.then,
            (Outcome::Other, Some((_, then))) => then,
            (Outcome::Other, None) => return,
            (Outcome::Cancel, _) => match dialog.cancel {
                Some(then) => then,
                None => return,
            },
        };
        self.apply_then(then);
    }

    /// Do `then`, a confirm dialog's answer.
    fn apply_then(&mut self, then: Then) {
        match then {
            Then::Acts {
                project,
                slug,
                acts,
                after,
                ..
            } => self.acts_then(&project, &slug, acts, after),
            // As it is now: it may have stopped running since.
            Then::CloseAgent(key) => {
                if let Some(card) = self.agent_card(&key) {
                    self.close_agent_now(&card);
                }
            }
            Then::DismissChecks(keys) => {
                for key in keys {
                    if let Some(card) = self.agent_card(&key) {
                        self.close_agent_now(&card);
                    }
                }
            }
            Then::ClosePane(id) => self.close_pane_now(id),
            Then::TakeOver(project, slug) => self.take_feature_anyway(&project, &slug),
            Then::EndStarting { project, slug } => {
                let act = crate::features::starting::Act::Stop;
                self.flow_do(&project, &slug, crate::flow::Act::Starting { act });
            }
            Then::OpenSandboxLan(project, slug) => self.open_sandbox_lan(&project, &slug),
            Then::RaiseInotifyLimit => self.raise_inotify_limit(),
            Then::Project { id, act, seen, .. } => {
                let yes = Some(seen.as_str());
                match act {
                    ProjectAct::Open { pick, folders } => {
                        self.enter_project_as(&id, pick, folders, yes)
                    }
                    ProjectAct::StartCommands => self.run_start_commands_as(&id, yes),
                    ProjectAct::Start(only) => self.run_start_as(&id, only, yes),
                    ProjectAct::Restart(only) => _ = self.run_restart_as(&id, only, yes),
                    ProjectAct::Stop => self.stop_project(&id, yes),
                    ProjectAct::Forget => self.forget_project(&id, yes),
                }
            }
            Then::CloneMissing { id, home, seen } => {
                self.clone_missing_in(&id, Some(home), Some(&seen));
            }
            Then::PortShared { project, key, seen } => self.port_shared(&project, &key, &seen),
            Then::StopKept(id) => {
                let apps = keep::app_names(&id).join(", ");
                let name = self.projects.project(&id).map(|p| p.name.clone());
                self.stop_kept(&id);
                if let Some(name) = name.filter(|_| !apps.is_empty()) {
                    self.show_success(format!("Stopped {apps} for {name}"));
                }
            }
            Then::ImportProfile(source) => self.start_import(source, true),
            Then::RemoveSandboxLeftovers(stacks) => self.remove_sandbox_leftovers(stacks),
            Then::RemoveMachine(name) => self.remove_machine(&name),
            Then::MergeMachines { keep, drop } => self.merge_machines(&keep, &drop),
            Then::DeleteAiWork {
                project,
                slug,
                title,
            } => self.delete_ai_work(&project, &slug, title),
            Then::DeleteShot {
                project,
                slug,
                id,
                name,
            } => self.delete_shot(&project, &slug, &id, &name),
            Then::RemoveFeature {
                project,
                slug,
                abandon,
                force,
            } => {
                let how = crate::features::FeatureRemoval { abandon, force };
                self.remove_feature(&project, &slug, how)
            }
            Then::RemoveRepos {
                project,
                slug,
                keys,
                force,
                to_context,
            } => {
                let how = crate::features::RepoRemoval { force, to_context };
                self.remove_repos(&project, &slug, &keys, how)
            }
            Then::ShipFeature { project, slug } => self.ship_feature(&project, &slug, None),
            Then::FileProposals(origin) => self.file_proposals(origin),
            Then::RetroFeature { project, slug } => {
                self.flow_do(&project, &slug, crate::flow::Act::RetroFeature)
            }
            Then::RunFeature(id) => self.run_feature(id),
            Then::StartRun(kind) => self.start_run_without_skills(kind),
            Then::StartRetro { project, slug } => {
                self.flow_do(&project, &slug, crate::flow::Act::StartRetro { sent: None })
            }
            Then::RetroAgain { project, slug } => self.retro_again(&project, &slug),
            Then::StartStage {
                project,
                slug,
                stage,
            } => self.flow_do(
                &project,
                &slug,
                crate::flow::Act::Start {
                    stage,
                    fresh: false,
                },
            ),
            Then::InstallSkills(lines) => self.type_install_lines(lines),
            Then::FixHere {
                project,
                slug,
                head_repos,
            } => self.set_fix_here(&project, &slug, Some(head_repos)),
            Then::UndoShip {
                project,
                slug,
                repo,
                step,
            } => self.ship_run(&project, &slug, ShipRun::Undo { repo, step }),
            Then::PullBase {
                project,
                slug,
                repo,
            } => self.ship_run(&project, &slug, ShipRun::PullBase { repo }),
            Then::CloseShipped { project, slug } => self.close_shipped_said(&project, &slug),
            Then::MakeFixes { project, slug } => self.make_fixes_now(&project, &slug),
            Then::FixAgent {
                project,
                slug,
                fresh,
                again,
            } => self.fix_agent_picked(&project, &slug, fresh, again),
            Then::FixesGo {
                project,
                slug,
                go,
                fresh,
            } => self.fixes_agent_picked(&project, &slug, go, fresh),
            Then::Unanswered {
                project,
                slug,
                said,
            } => self.flow_do(&project, &slug, crate::flow::Act::Unanswered { said }),
            Then::AllowChatPlan { pane_id, item_id } => {
                self.allow_chat_plan_now(&pane_id, &item_id)
            }
            Then::CloseTab(panes) => {
                let tab = self.workspace().and_then(|ws| {
                    ws.tabs
                        .iter()
                        .position(|tab| tab.panes.iter().any(|p| panes.contains(&p.id)))
                });
                if let Some(idx) = tab {
                    self.close_tab_now(idx);
                }
            }
            Then::CloseWorkspace(panes) => {
                let found = self.workspaces.iter().position(|ws| {
                    ws.tabs
                        .iter()
                        .flat_map(|tab| &tab.panes)
                        .any(|p| panes.contains(&p.id))
                });
                if let Some(idx) = found {
                    self.close_workspace_asked(idx);
                }
            }
            Then::CloseOldAgentTabs(ids) => self.close_old_agent_tabs_now(&ids),
            Then::CloseRuns(panes) => {
                let Some(project) = self.project.clone() else {
                    return;
                };
                self.after_runs_stop(&project, move |gerdr| {
                    let found = gerdr.workspaces.iter().position(|ws| {
                        (ws.tabs.iter().flat_map(|tab| &tab.panes)).any(|p| panes.contains(&p.id))
                    });
                    if let Some(idx) = found {
                        gerdr.close_workspace_asked(idx);
                    }
                });
            }
            Then::ChangeProjectId(id, new) => {
                self.life.id_after_stop.insert(id.clone(), new);
                self.stop_project_now(&id, Stops::ALL);
                self.refresh_project_menu();
            }
        }
    }

    /// A left click while the confirm dialog is open; `false` if it isn't.
    pub fn confirm_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let layout = self.confirm_drawn().cloned();
        let Some(dialog) = self.ui.overlays.confirm.as_mut() else {
            return false;
        };
        // Not drawn yet: nothing to press.
        let Some(layout) = layout else {
            return true;
        };
        let outcome = match button_at(&layout, pos) {
            Some(button) => Some(dialog.press(button)),
            None if layout.panel.to_f64().contains(pos) => None,
            None => Some(Outcome::Cancel),
        };
        if let Some(outcome) = outcome {
            self.apply_confirm(outcome);
        }
        true
    }

    /// The pointer moved while the confirm dialog is open.
    pub fn confirm_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self
            .confirm_drawn()
            .and_then(|layout| button_at(layout, pos));
        if let Some(dialog) = self.ui.overlays.confirm.as_mut() {
            dialog.hover = hit;
        }
    }

    /// The confirm dialog as the last frame drew it, while it is open.
    fn confirm_drawn(&self) -> Option<&chrome::ConfirmLayout> {
        let drawn = self.chrome.drawn().confirm.as_ref();
        drawn.filter(|_| self.ui.overlays.confirm.is_some())
    }
}

impl crate::overlay::Popup for ConfirmPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the dialog", false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.confirm.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.confirm_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.confirm_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.confirm_drawn()
            .is_some_and(|layout| button_at(layout, pos).is_some())
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.confirm_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut Gerdr,
        _mods: &crate::keys::ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.ui.overlays.confirm.as_mut()?.key(sym)?;
        Some(crate::overlay::later(move |g| g.apply_confirm(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_confirm(Outcome::Cancel);
    }

    /// A dialog without a field never repeated a held key.
    fn repeats(&self, _sym: Keysym, _took: bool) -> bool {
        false
    }
}

impl crate::state::Life {
    /// Whether project `id` (of `projects`)'s herdr session runs, as last
    /// found out, else asked now.
    pub(crate) fn session_runs(&self, projects: &crate::projects::Store, id: &str) -> bool {
        if self.stopping.contains(id) {
            return false;
        }
        // One seen stopped may have been started since, from the web.
        match self.running.get(id) {
            Some(true) => true,
            _ => projects
                .project(id)
                .is_some_and(|p| herdr::is_running(&p.session)),
        }
    }
}
