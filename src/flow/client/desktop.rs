//! What a gerdr with a window adds to `client`.

use super::*;
use crate::Gerdr;
use crate::flow::outcome::{self, Outcome};
use crate::flow::ask::{self, Asked, Failed};
use calloop::timer::{TimeoutAction, Timer};

/// The problems' source for what reading the shown project's GitHub state
/// failed at, in the daemon's words (ADR 0033).
const GITHUB_PROBLEMS: &str = "github:state";

impl Gerdr {
    /// Connect to the flow daemon, starting it when none runs. Failing, the
    /// user is told, with a way to try again.
    pub(crate) fn flow_start(&mut self) -> bool {
        self.flow.display = Some(self.flow_display());
        match self.flow.start() {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("flow: {err}");
                self.flow_down();
                false
            }
        }
    }

    /// Project `project`'s features, read from disk again by the daemon.
    pub(crate) fn flow_load(&mut self, project: &str) -> Result<Vec<Held>, String> {
        let load = ask::Load {
            project: project.to_owned(),
        };
        let loaded = ask::ask(load, |request| self.flow.call(request, LOAD_TIME))?;
        told(project, loaded.problems, loaded.moved);
        Ok(loaded.features)
    }

    /// Hear the changes of the projects shown here.
    pub(crate) fn flow_subscribe(&mut self) {
        let projects: Vec<String> = self
            .projects
            .projects
            .iter()
            .map(|p| p.id.clone())
            .collect();
        if let Some(sub) = &mut self.flow.sub {
            let line = serde_json::to_string(&Request::Subscribe {
                projects: projects.clone(),
            });
            if line.is_ok_and(|line| writeln!(sub, "{line}").is_ok()) {
                return;
            }
        }
        self.flow.sub_gen += 1;
        let round = self.flow.sub_gen;
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, gerdr| {
            if let channel::Event::Msg(push) = event {
                gerdr.flow_pushed(push);
            }
        });
        if let Err(err) = inserted {
            return tracing::warn!("flow: {err}");
        }
        match subscribe(projects, round, tx) {
            Ok(write) => {
                self.flow.sub = Some(write);
                self.flow.showing_told = false;
                self.flow_showing();
            }
            Err(err) => tracing::warn!("flow: hearing changes: {err}"),
        }
    }

    /// Tell the daemon the projects this desktop shows (`Request::Showing`)
    /// when they changed since it was last told: their GitHub state comes
    /// (ADR 0033). The shown project, and the linked projects of an open
    /// review dialog, which lists their pull requests. Run once all an
    /// event did is done.
    pub(crate) fn flow_showing(&mut self) {
        let mut projects: Vec<String> = self.project.iter().cloned().collect();
        projects.extend(self.dialog_projects());
        projects.sort();
        projects.dedup();
        if self.flow.showing != projects {
            self.flow.showing = projects.clone();
            self.flow.showing_told = false;
            self.github_shown();
        }
        if !self.flow.showing_told {
            self.flow.showing_told = self.flow_tell(&Request::Showing { projects });
        }
    }

    /// Have the daemon read project `project`'s GitHub state now (a GitHub
    /// round), with `pulls` its open pull requests too: what it reads comes
    /// even unchanged.
    pub(crate) fn flow_refresh_github(&mut self, project: &str, pulls: bool) {
        self.flow_tell(&Request::RefreshGithub {
            project: project.to_owned(),
            pulls,
        });
    }

    /// Project `project`'s GitHub state came: what shows it takes it.
    fn github_came(
        &mut self,
        project: String,
        version: super::super::Version,
        state: crate::github::state::GithubState,
    ) {
        if !self.view.take_github(&project, version, state) {
            return;
        }
        if self.project.as_deref() == Some(project.as_str()) {
            self.ci_came();
            self.github_shown();
        }
        self.dialog_pulls_came();
    }

    /// Show what the shown project's GitHub state holds outside the view:
    /// the inbox's issues (`Inbox::issues`), and why reading it failed, in
    /// the problems. Nothing while none came.
    fn github_shown(&mut self) {
        let state = (self.project.as_deref()).and_then(|p| self.view.github(p));
        self.inbox.issues.last = state.map(|s| s.issues.clone()).unwrap_or_default();
        let problems = state.map(|s| s.problems.values().cloned().collect());
        crate::problems::set(GITHUB_PROBLEMS, problems.unwrap_or_default());
    }

    /// Write `request` on the subscription, which isn't answered: whether
    /// it went. One that doesn't is lost, and said so in the log.
    fn flow_tell(&mut self, request: &Request) -> bool {
        let Some(sub) = &mut self.flow.sub else {
            return false;
        };
        match serde_json::to_string(request) {
            Ok(line) => {
                if let Err(err) = writeln!(sub, "{line}") {
                    tracing::warn!("flow: telling the daemon: {err}");
                    self.flow.sub = None;
                    return false;
                }
                true
            }
            Err(err) => {
                tracing::warn!("flow: {err}");
                false
            }
        }
    }

    fn flow_pushed(&mut self, push: Push) {
        match push {
            Push::Lost(round) if round == self.flow.sub_gen => {
                tracing::warn!("flow: the daemon went away");
                // What it had under way isn't known until it is back.
                self.desktop.pushed = Default::default();
                self.mirror_own_work();
                self.flow.drop_links();
                self.flow_down();
            }
            Push::Lost(_) => {}
            Push::Changed(held) => self.flow_take(*held, None),
            Push::Gone { project, slug } => self.flow_gone(&project, &slug),
            Push::News {
                project,
                slug,
                text,
                level,
            } => self.flow_news(&project, &slug, text, level),
            Push::Said(effect) => {
                self.desktop.said.push(*effect);
                self.engine_said();
            }
            Push::Mirror(mirror) => {
                crate::problems::set(MACHINES, mirror.machine_troubles.clone());
                crate::machines::set_rides(mirror.links.iter().cloned().collect());
                for source in MIRRORED_PROBLEMS {
                    let texts = mirror.problems.get(source).cloned().unwrap_or_default();
                    crate::problems::set(source, texts);
                }
                self.desktop.pushed = (*mirror).clone();
                self.viewed_came(*mirror);
                self.starts_came();
            }
            Push::Probed {
                project,
                slug,
                probe,
            } => self.probe_came(project, slug, *probe),
            Push::HomeSetup { project, standing } => {
                self.home_setup_came(&project, *standing);
            }
            Push::Project(project) => {
                // Also how the run commands tell a change (`runs_tell`).
                self.runs_came(&project);
                self.project_file_came(&project);
            }
            Push::ProjectStopped { project, end } => self.project_stopped(&project, end),
            Push::Settings { project, settings } => {
                self.project_settings_came(&project, *settings);
            }
            Push::SettingsUnread { project, why } => settings_unread(&project, &why),
            Push::Github {
                project,
                version,
                state,
            } => self.github_came(project, version, *state),
        }
    }

    /// Project `id`'s file was saved or removed by a client, this one too.
    pub(crate) fn project_file_came(&mut self, id: &str) {
        use crate::projects::FileRead;
        match self.projects.file_read(id) {
            FileRead::Same => return,
            // Shown here, it stays until it isn't.
            FileRead::Gone if self.project.as_deref() == Some(id) => return,
            FileRead::Gone => {
                self.projects.file_gone(id);
                self.view.features.all.remove(id);
                if self.life.previous_project.as_deref() == Some(id) {
                    self.life.previous_project = None;
                }
                self.flow_subscribe();
            }
            FileRead::Changed => {}
            FileRead::Added => {
                match self.flow_load(id) {
                    Ok(held) => self.view.take_loaded(id, held),
                    Err(why) => {
                        self.show_error(format!("Couldn't read the features of {id}: {why}"));
                    }
                }
                self.flow_subscribe();
            }
        }
        self.refresh_project_menu();
        self.refresh_switcher();
        let rows = self.project_rows();
        if let Some(welcome) = self.ui.overlays.welcome.as_mut() {
            welcome.set_projects(rows);
        }
    }

    /// Say so if the flow daemon didn't answer a save of the projects. Run
    /// once all an event did is done, as any of it may have saved.
    pub(crate) fn flow_saves_down(&mut self) {
        if self.projects.daemon_down() && !self.flow.told && !self.flow.starting {
            self.flow_down();
        }
    }

    /// The flow daemon's settings of `project` are `settings`.
    pub(crate) fn project_settings_came(
        &mut self,
        project: &str,
        settings: crate::projects::settings::ProjectSettings,
    ) {
        // Its file reads again.
        crate::problems::clear_at(SETTINGS_READ_PROBLEM, project);
        if !self.projects.settings_came(project, settings) {
            return;
        }
        self.settings_panel_stale(project);
        // What differs from its shared file may have changed with them.
        if self.project.as_deref() == Some(project) {
            self.refresh_shared_marks();
        }
    }

    /// Take the settings the flow daemon holds: they may have changed while
    /// this desktop wasn't subscribed. One edited by hand waits to be sent.
    pub(crate) fn flow_take_settings(&mut self) {
        let ids: Vec<String> = self
            .projects
            .projects
            .iter()
            .map(|p| p.id.clone())
            .collect();
        for project in ids {
            if !self.projects.settings_unchanged(&project) {
                continue;
            }
            let of = ask::SettingsOf {
                project: project.clone(),
            };
            match ask::ask(of, |request| self.flow.call(request, LOAD_TIME)) {
                Ok(held) => self.project_settings_came(&project, held.settings),
                Err(Failed::NotDone(why)) => settings_unread(&project, &why),
                Err(Failed::Refused { .. }) => {}
                Err(Failed::Down(err)) => {
                    tracing::warn!("flow: reading {project}'s settings: {err}");
                    return;
                }
            }
        }
    }

    /// Project `project`'s settings changed here weren't taken: no toast
    /// offers to undo them any more.
    fn drop_setting_undo(&mut self, project: &str) {
        self.drop_toasts(|t| {
            matches!(&t.action, Some((_, MenuAction::ProjectSetting(c))) if c.project == project)
        });
    }

    /// Ask the flow daemon to make project `changed.id`'s settings those of
    /// `changed`, a copy of it changed here: it alone writes them
    /// (`projects::settings`). Here they change only once it saved them
    /// (ADR 0036). `Ok(false)`: they are as they were. The error is said as
    /// it is, `press::CHANGED` where they changed meanwhile.
    pub(crate) fn save_settings(&mut self, changed: &crate::projects::Project) -> Result<bool, String> {
        let now = crate::projects::settings::ProjectSettings::of(changed);
        let held = self.projects.project(&changed.id);
        if held.map(crate::projects::settings::ProjectSettings::of).as_ref() == Some(&now) {
            return Ok(false);
        }
        self.send_settings(&changed.id, &changed.name, now).map(|()| true)
    }

    /// Send project `id` (called `name`) the settings `settings`, changed
    /// from the daemon's last as this desktop heard of them.
    fn send_settings(
        &mut self,
        id: &str,
        name: &str,
        settings: crate::projects::settings::ProjectSettings,
    ) -> Result<(), String> {
        use crate::projects::press;
        let unsaved = |why: &str| press::unsaved(name, why);
        let base = self.settings_base(id).map_err(|why| unsaved(&why))?;
        let set = ask::SetSettings {
            project: id.to_owned(),
            settings: settings.clone(),
            base: Some(base),
        };
        match self.flow_ask_within(set, PUT_TIME) {
            Ok(ask::SettingsSet::Saved) => {
                self.project_settings_came(id, settings);
                Ok(())
            }
            Ok(ask::SettingsSet::Newer { settings }) => {
                self.project_settings_came(id, *settings);
                self.drop_setting_undo(id);
                Err(press::CHANGED.into())
            }
            Err(failed) => Err(unsaved(failed.why())),
        }
    }

    /// The stamp of the flow daemon's settings of project `id`, asked of it
    /// when this desktop has none yet: a project just made.
    fn settings_base(&mut self, id: &str) -> Result<String, String> {
        if let Some(stamp) = self.projects.settings_stamp(id) {
            return Ok(stamp.to_owned());
        }
        let held = self.flow_ask_within(ask::SettingsOf { project: id.to_owned() }, LOAD_TIME)?;
        self.project_settings_came(id, held.settings);
        Ok(held.stamp)
    }

    /// Send the flow daemon the settings edited by hand in the project
    /// files read again (`Store::hand_edits`): a hand edit still works.
    /// Run once all an event did is done.
    pub(crate) fn flow_put_hand_edits(&mut self) {
        for (id, settings) in self.projects.hand_edits() {
            let name = self.projects.project(&id).map(|p| p.name.clone()).unwrap_or_default();
            if let Err(why) = self.send_settings(&id, &name, settings) {
                tracing::warn!("{why}");
                self.toast(why, Level::Error);
            }
        }
    }

    /// Tell the daemon what this desktop knows of the panes of the project
    /// it shows: it runs that project's flow with them.
    pub(crate) fn flow_facts(&mut self) {
        if self.flow.sub.is_none() {
            return;
        }
        let facts = Box::new(self.pane_facts());
        self.flow_tell(&Request::Facts { facts });
    }

    /// This desktop's display, as the panes the flow makes take it.
    pub(crate) fn flow_display(&self) -> Display {
        Display {
            wayland: self.socket_name.to_string_lossy().into_owned(),
            x: (self.x11.display()).map(|d| d.to_string_lossy().into_owned()),
            dark: self.settings.theme() == crate::chrome::Theme::Dark,
        }
    }

    /// Do `op`, sent by a web client, to the agent in pane `pane`, as this
    /// desktop's chat does: its asks and replies held are this desktop's.
    /// A reply held that can't go comes back to this desktop's chat.
    fn web_chat(&mut self, pane: &str, op: super::super::ChatOp) {
        use super::super::ChatOp;
        match op {
            ChatOp::Drive(act) => {
                let facts = self.chat_facts(pane);
                if let Err(why) = self.drive(pane, facts, act, crate::chat::LineFor::Chat) {
                    self.show_error(format!("Couldn't type to the agent: {why}"));
                }
            }
            ChatOp::Answer {
                ask,
                reply,
                answers,
            } => {
                if !self.phone_answer(pane, &ask, reply, answers) {
                    tracing::info!("a web client's answer to {ask}: it was answered already");
                }
            }
            ChatOp::CompactSend { text } => {
                let held =
                    crate::chat::compact_send::Held::new(text.clone(), text, Vec::new(), false);
                if let Err(why) = self.compact_and_send(pane, held) {
                    tracing::warn!("a web client's compact and send to pane {pane}: {why}");
                    self.show_error(format!("Couldn't compact: {why}"));
                }
            }
            ChatOp::TakeBack => drop(self.held_take_back(pane, false)),
        }
    }

    /// Do what the flow daemon asked of this desktop (`Desktop::said`).
    pub(crate) fn engine_said(&mut self) {
        for effect in std::mem::take(&mut self.desktop.said) {
            match effect {
                super::super::engine::Effect::Say {
                    text,
                    level,
                    button,
                } => {
                    let button = button.and_then(|(label, b)| Some((label, menu_action(b)?)));
                    self.toast_with(text, level, button)
                }
                super::super::engine::Effect::Focus(key) => self.focus_agent(&key),
                // Only the daemon saves records.
                super::super::engine::Effect::Save { project, slug } => {
                    tracing::warn!("flow: {project}/{slug} was changed on a desktop, not saved")
                }
                // The daemon's own: it forgets the record, and says so.
                super::super::engine::Effect::Gone { .. } => {}
                super::super::engine::Effect::LeftHere {
                    project,
                    slug,
                    running,
                    closed,
                } => self.close_feature_workspace(&project, &slug, running, closed),
                super::super::engine::Effect::TakeEnded { project, slug, end } => {
                    self.take_ended_here(&project, &slug, end)
                }
                super::super::engine::Effect::Notify {
                    project,
                    slug,
                    pane,
                    summary,
                } => self.notify_feature(&project, &slug, pane, &summary),
                super::super::engine::Effect::Drive { pane, act, then } => {
                    // A web client's chat: guarded as this desktop's chat is.
                    let facts = match then {
                        crate::chat::LineFor::Chat => self.chat_facts(&pane),
                        _ => crate::chat::drive::Facts::default(),
                    };
                    if let Err(why) = self.drive(&pane, facts, act, then) {
                        tracing::warn!("typing to {pane}: {why}");
                        self.show_error(format!("Couldn't type to the agent: {why}"));
                    }
                }
                super::super::engine::Effect::Chat { pane, op } => self.web_chat(&pane, op),
                super::super::engine::Effect::ClosePane(pane) => self.close_herdr_pane(&pane),
                super::super::engine::Effect::CloseDoneDocs {
                    project,
                    slug,
                    stage,
                } => self.close_done_doc_tabs(&project, &slug, |file| file.stage() == stage),
                super::super::engine::Effect::ForgetDocs {
                    project,
                    slug,
                    stage,
                } => self.forget_doc_tabs(&project, &slug, stage),
                super::super::engine::Effect::DiffChanged { project, slug } => {
                    self.feature_diff_changed(&project, &slug);
                }
                super::super::engine::Effect::CloseFeatureTabs { project, slug } => {
                    let open = (self.feature_workspace(&project, &slug))
                        .map_or(0, |w| self.workspaces[w].tabs.len());
                    self.close_feature_tabs(&project, &slug, open);
                }
                super::super::engine::Effect::RemoveAfterShip {
                    project,
                    slug,
                    losses,
                } => self.remove_after_ship(project, slug, losses),
                // Its own workspace closes with it; anything else in it refuses.
                super::super::engine::Effect::RemoveFeature { project, slug, how } => {
                    match self.feature_folder_in_use(&project, &slug) {
                        Some(user) => {
                            let title = self.feature(&project, &slug).map(|f| f.title.clone());
                            let title = title.unwrap_or(slug);
                            self.show_warning(format!(
                                "\u{201c}{title}\u{201d} has {user} in it; close it first"
                            ))
                        }
                        None => self.remove_feature(&project, &slug, how),
                    }
                }
                super::super::engine::Effect::FeatureRemoved {
                    project,
                    slug,
                    title,
                    text,
                    abandoned,
                } => self.feature_removed(&project, &slug, &title, text, abandoned),
                super::super::engine::Effect::SquashDraft {
                    project,
                    slug,
                    message,
                } => self.keep_squash_draft(&project, &slug, "", message),
                super::super::engine::Effect::RefreshGit => self.refresh_git(),
                super::super::engine::Effect::CiDone {
                    summary,
                    body,
                    link,
                    push,
                } => {
                    let key = crate::agents::AgentKey::Ci(link.clone()).to_string();
                    if let Some(notifier) = self.notices.notifier.as_mut() {
                        notifier.send(&key, &summary, &body);
                    }
                    if push {
                        let note = crate::phone::web_push::Note {
                            title: summary,
                            body,
                            tag: key,
                            url: link,
                        };
                        self.push_phone(note, false);
                    }
                }
                super::super::engine::Effect::SelectRepo { project, slug, key } => {
                    let features = &self.view.features;
                    (self.ui.overlays.feature_tab).select_repo(features, &project, &slug, &key);
                }
                super::super::engine::Effect::ReviewPosted {
                    project,
                    slug,
                    text,
                    url,
                } => {
                    let w =
                        (self.feature_workspace(&project, &slug)).unwrap_or(self.active_workspace);
                    let open = (
                        "Open".to_owned(),
                        crate::ui::menu::MenuAction::OpenPage(w, url),
                    );
                    self.toast_with(text, crate::ui::toast::Level::Success, Some(open));
                }
                super::super::engine::Effect::OpenReview { project, slug } => {
                    if self.project.as_deref() == Some(project.as_str()) {
                        self.open_feature(&project, &slug);
                    }
                }
                super::super::engine::Effect::DropRepos {
                    project,
                    slug,
                    keys,
                } => self.check_remove_repos(project, slug, keys, false),
                super::super::engine::Effect::ReviewRetitled { slug, old, title } => {
                    self.review_retitled(&slug, &old, &title)
                }
                super::super::engine::Effect::WorktreesBack {
                    project,
                    slug,
                    dirs,
                    text,
                } => self.worktrees_back(&project, &slug, dirs, text),
                super::super::engine::Effect::Shipped {
                    project,
                    slug,
                    text,
                } => self.show_shipped(&project, &slug, text),
                super::super::engine::Effect::ShipFailed {
                    project,
                    slug,
                    text,
                } => {
                    self.ui.overlays.feature_tab.forget_just_closed();
                    self.ship_failed(&project, &slug, text);
                }
                super::super::engine::Effect::AskShip {
                    project,
                    slug,
                    waited,
                } => self.ask_ship_checked(&project, &slug, waited),
                super::super::engine::Effect::OpenStarting {
                    project,
                    slug,
                    title,
                    focus,
                } => self.open_starting(&project, &slug, &title, focus),
                super::super::engine::Effect::EndStarting { slug } => self.starting_ended(&slug),
                super::super::engine::Effect::StartingRekeyed {
                    project: _,
                    old,
                    new,
                    title,
                } => self.rekey_starting(&old, &new, &title),
                super::super::engine::Effect::StartingMade {
                    project,
                    slug,
                    text,
                } => self.feature_started(&project, &slug, text),
                super::super::engine::Effect::SeededMade {
                    project,
                    slug,
                    seed,
                } => self.seeded_made(seed, project, slug),
                super::super::engine::Effect::IssueRead {
                    project,
                    slug,
                    from,
                    title,
                    seed,
                } => self.issue_read(project, slug, from, &title, seed),
                super::super::engine::Effect::StartingRenamed { slug, title } => {
                    if let Some(w) = self.starting_workspace(&slug) {
                        self.workspaces[w].name = title;
                    }
                }
                super::super::engine::Effect::StartFailed { project, slug } => {
                    self.start_failed(&project, &slug);
                }
                super::super::engine::Effect::DropToastsSaying(start) => {
                    self.drop_toasts(|t| t.text.starts_with(&start));
                }
                super::super::engine::Effect::ShowBuildAgent { project, slug } => {
                    self.show_build_agent(&project, &slug);
                }
                super::super::engine::Effect::FixesStarted {
                    project,
                    slug,
                    stage,
                } => self.fixes_started(&project, &slug, stage),
                super::super::engine::Effect::DropToasts(button) => {
                    if let Some(action) = menu_action(button) {
                        self.drop_toast_actions(|a| *a == action)
                    }
                }
                super::super::engine::Effect::CursorToCurrent { project, slug } => {
                    self.feature_cursor_to_current_of(&project, &slug)
                }
                super::super::engine::Effect::CheckCards => self.sync_check_cards(),
                super::super::engine::Effect::ShowStagePage { project, slug } => {
                    self.show_stage_page(&project, &slug)
                }
                super::super::engine::Effect::FindingsChanged { project, slug } => {
                    self.feature_findings_changed(&project, &slug)
                }
                super::super::engine::Effect::FixPlanDone {
                    project,
                    slug,
                    code_review,
                } => {
                    use crate::features::stages::doc_review::DocFile;
                    self.doc_done(&project, &slug, DocFile::FixPlan);
                    self.close_done_doc_tabs(&project, &slug, |file| file == DocFile::FixPlan);
                    // Code review's page shows its fixes again, whatever was
                    // looked at while they were made, or its code once there
                    // are none.
                    if code_review
                        && let Some(panel) = self.ui.overlays.feature_tab.on_mut(&project, &slug)
                    {
                        panel.review_view_by_stand();
                    }
                }
                super::super::engine::Effect::Doc {
                    project,
                    slug,
                    file,
                    done: true,
                } => self.doc_done(&project, &slug, file),
                super::super::engine::Effect::Doc {
                    project,
                    slug,
                    file,
                    done: false,
                } => self.doc_reread_shown(&project, &slug, file),
                super::super::engine::Effect::ShowMachinePane(pane) => {
                    self.show_machine_pane(&pane);
                }
                super::super::engine::Effect::Ask(ask) => {
                    let super::super::engine::AskUser {
                        title,
                        body,
                        other,
                        go,
                        then,
                        fallback,
                    } = *ask;
                    let feature = match &then {
                        super::super::button::Button::Act { project, slug, .. } => {
                            Some((project.clone(), slug.clone()))
                        }
                        _ => None,
                    };
                    let Some(then) = ask_then(then) else { continue };
                    let other = other.and_then(|(label, b)| Some((leak(label), ask_then(b)?)));
                    let fallback = fallback.filter(|f| f.secs > 0 && (!f.other || other.is_some()));
                    match fallback {
                        None => self.ask_or(title, body, other, leak(go), then),
                        Some(f) => {
                            use crate::ui::confirm::{Countdown, Outcome};
                            let late = feature.zip(f.said).map(|((project, slug), said)| {
                                crate::ui::confirm::Then::Unanswered { project, slug, said }
                            });
                            let (what, press) = match f.other {
                                true => (other.as_ref().map_or("", |o| o.0), Outcome::Other),
                                false => (leak(go.clone()), Outcome::Go),
                            };
                            let countdown = Countdown {
                                due: crate::feature::now() + f.secs,
                                what: what.to_owned(),
                                press: Some(press),
                                late,
                            };
                            self.ask_timed((title, body), other, leak(go), then, countdown, None);
                        }
                    }
                }
                super::super::engine::Effect::CommentsBack {
                    project, slug, own, ..
                } => self.code_review_comments_back(&project, &slug, own),
                super::super::engine::Effect::CodeComments { project, slug } => {
                    self.code_comments_saved(&project, &slug);
                }
            }
        }
    }

    /// What the flow did on its own to feature `slug` of `project`.
    fn flow_news(&mut self, project: &str, slug: &str, text: String, level: super::super::Level) {
        self.notify_feature(project, slug, None, &text);
        self.toast_with(text, toast_level(level), None);
    }

    /// Have the flow do `acted` to feature `slug` of `project`: what it
    /// answers (ADR 0039). What the flow says of it is done here, as the
    /// flow's own. Refused, the daemon not answering, or its answer not an
    /// `A::Answer`, the user is told why, and the answer is its default.
    pub(crate) fn flow_act<A: crate::flow::acted::Acted>(
        &mut self,
        project: &str,
        slug: &str,
        acted: A,
    ) -> A::Answer {
        self.flow_try(project, slug, acted).unwrap_or_default()
    }

    /// `flow_act`, but what kept it from being done comes back: refused,
    /// or not done at all (the daemon down, failing or confused, or an
    /// answer that isn't an `A::Answer`: null reads as its default). The
    /// user is told why either way.
    pub(crate) fn flow_try<A: crate::flow::acted::Acted>(
        &mut self,
        project: &str,
        slug: &str,
        acted: A,
    ) -> Result<A::Answer, Unsent> {
        let act: Act = acted.into();
        let asked = format!("{act:?}");
        let (value, said) = self.flow_answer(project, slug, act)?;
        self.desktop.said.extend(said);
        outcome::read_answer(value).map_err(|err| {
            tracing::error!("flow: {project}/{slug}: the answer to {asked} doesn't read: {err}");
            self.show_warning("gerdr couldn't read what the flow daemon answered".into());
            Unsent::Failed
        })
    }

    /// Have the flow do `act` to feature `slug` of `project`, when what it
    /// answers doesn't matter. What the flow says of it is done here; the
    /// user is told why if it wasn't done.
    pub(crate) fn flow_do(&mut self, project: &str, slug: &str, act: Act) {
        if let Ok((_, said)) = self.flow_answer(project, slug, act) {
            self.desktop.said.extend(said);
        }
    }

    /// Send the commands of a press (`features::press`), in turn, until one
    /// `stopped` it: whether all were done. What each says is done here.
    pub(crate) fn send_acts(&mut self, project: &str, slug: &str, acts: Vec<Act>) -> bool {
        for act in acts {
            let Ok((value, said)) = self.flow_answer(project, slug, act.clone()) else {
                return false;
            };
            let stop = crate::features::stopped(&act, &value, &said);
            if let Some(why) = crate::features::why_not(&act, &value) {
                self.show_warning(why.to_owned());
            }
            self.desktop.said.extend(said);
            if stop {
                return false;
            }
        }
        true
    }

    /// `flow_try`'s answer as the daemon sent it: its value, and what the
    /// flow says of it, not done yet.
    fn flow_answer(
        &mut self,
        project: &str,
        slug: &str,
        act: Act,
    ) -> Result<(serde_json::Value, Vec<super::super::engine::Effect>), Unsent> {
        let request = Request::Command {
            project: project.to_owned(),
            slug: slug.to_owned(),
            act,
        };
        let done = self.flow_done(&request, &format!("{project}/{slug}"))?;
        for held in done.changed {
            self.flow_take(held, None);
        }
        Ok((done.value, done.said))
    }

    /// Have the flow do `act` to feature `slug` of `project`, as `flow_do`,
    /// but why it wasn't done comes back for the caller to say.
    pub(crate) fn flow_quiet(&mut self, project: &str, slug: &str, act: Act) -> Result<(), String> {
        let request = Request::Command {
            project: project.to_owned(),
            slug: slug.to_owned(),
            act,
        };
        let reply = self.flow.call(&request, COMMAND_TIME).inspect_err(|_| self.flow_down())?;
        match Outcome::of(Ok(reply)) {
            Outcome::Done(done) => {
                for held in done.changed {
                    self.flow_take(held, None);
                }
                self.desktop.said.extend(done.said);
                Ok(())
            }
            Outcome::Refused { why, .. } | Outcome::NotDone(why) => Err(why),
        }
    }

    /// Ask the flow daemon `request`: what came of it, done. Refused or
    /// failed, the user is told why; not answering, the daemon is down.
    /// `what`: what it was asked of, for the log.
    fn flow_done(&mut self, request: &Request, what: &str) -> Result<outcome::Done, Unsent> {
        let reply = match self.flow.call(request, COMMAND_TIME) {
            Ok(reply) => reply,
            Err(err) => {
                tracing::warn!("flow: {what}: {err}");
                self.flow_down();
                return Err(Unsent::Failed);
            }
        };
        match Outcome::of(Ok(reply)) {
            Outcome::Done(done) => Ok(done),
            Outcome::Refused { why, level } => {
                tracing::debug!("flow: refused {request:?}: {why}");
                self.toast_with(why, toast_level(level), None);
                Err(Unsent::Refused)
            }
            Outcome::NotDone(why) => {
                self.show_error(why);
                Err(Unsent::Failed)
            }
        }
    }

    /// Ask the flow daemon `asked` (ADR 0038): its answer, or why not. Not
    /// answering, the daemon is down, and said to be.
    pub(crate) fn flow_ask<A: Asked>(&mut self, asked: A) -> Result<A::Answer, Failed> {
        self.flow_ask_within(asked, COMMAND_TIME)
    }

    /// `flow_ask`, waiting `time` for the answer.
    fn flow_ask_within<A: Asked>(&mut self, asked: A, time: Duration) -> Result<A::Answer, Failed> {
        let answer = ask::ask(asked, |request| self.flow.call(request, time));
        if let Err(Failed::Down(why)) = &answer {
            tracing::warn!("flow: {why}");
            self.flow_down();
        }
        answer
    }

    /// `flow_ask`, the user told why not: refused at the level the flow
    /// said, failed as an error. None then.
    pub(crate) fn flow_ask_told<A: Asked>(&mut self, asked: A) -> Option<A::Answer> {
        match self.flow_ask(asked) {
            Ok(answer) => Some(answer),
            Err(Failed::Down(_)) => None,
            Err(Failed::Refused { why, level }) => {
                self.toast_with(why, toast_level(level), None);
                None
            }
            Err(Failed::NotDone(why)) => {
                self.show_error(why);
                None
            }
        }
    }

    /// Take record `held` from the daemon in place of the one here, unless
    /// it is already the one here. `told`: what the user is told it changed.
    fn flow_take(&mut self, held: Held, told: Option<String>) {
        let key = (held.feature.project.clone(), held.feature.slug.clone());
        if !self.view.take_record(held) {
            return;
        }
        if let Some(text) = told {
            self.show_warning(text);
        }
        // What shows it follows the record now.
        self.plan_doc_follows();
        self.feature_diff_stands(&key.0, &key.1);
        self.sync_feature_panel();
        self.fix_group_ask_here();
    }

    /// Have the flow daemon connect machine `name` again.
    pub(crate) fn flow_retry_machine(&mut self, name: &str) {
        let request = Request::RetryMachine {
            name: name.to_owned(),
        };
        if let Err(why) = self.flow.call(&request, PUT_TIME) {
            tracing::warn!("flow: connecting {name} again: {why}");
        }
    }

    /// Feature `slug` of `project` is no longer written on this machine: it
    /// moved, or its record went aside. What shows it here goes with it.
    fn flow_gone(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        self.view.take_gone(project, slug);
        // Only the writer opens its sandbox to the network.
        self.desktop.sandbox_lan.remove(&key);
        self.seen_folders_changed();
        self.prune();
        self.sync_feature_panel();
        self.sync_feature_page();
    }

    /// Whether this desktop is connected to a running flow daemon.
    pub(crate) fn flow_running(&self) -> bool {
        self.flow.conn.is_some()
    }

    /// Stop the flow daemon, for every desktop: quitting, asked to.
    pub(crate) fn stop_flow(&mut self) {
        if let Err(err) = self.flow.call(&Request::Quit, PUT_TIME) {
            tracing::warn!("flow: stopping the daemon: {err}");
        }
        self.flow.drop_links();
    }

    /// Have the daemon stop project `id` (ADR 0043), started when it doesn't
    /// run: taken, it stops it on its own and tells how that ended
    /// (`project_stopped`). Why not, else.
    pub(crate) fn flow_stop_project(&mut self, id: &str) -> Result<(), String> {
        let ask = || ask::RunCommands {
            project: id.to_owned(),
            ask: crate::projects::run_commands::Ask::StopProject,
        };
        let mut asked = self.flow_ask(ask());
        if matches!(asked, Err(Failed::Down(_))) {
            self.flow.drop_links();
            if self.flow_start() {
                self.flow.told = false;
                self.drop_toasts(|t| t.text == NOT_RUNNING);
                self.flow_restarted();
                asked = self.flow_ask(ask());
            }
        }
        asked.map(drop).map_err(|failed| match failed {
            Failed::Down(_) => "the flow daemon isn't running".into(),
            failed => failed.why().to_owned(),
        })
    }

    /// Connect to the daemon anew, starting it when none runs.
    pub(crate) fn flow_again(&mut self) {
        self.flow.drop_links();
        self.flow_start();
    }

    /// A daemon was started, and isn't listening yet.
    pub(crate) fn flow_starting(&self) -> bool {
        self.flow.starting
    }

    /// Whether the daemon was found not running, and not started since.
    pub(crate) fn flow_is_down(&self) -> bool {
        self.flow.told
    }

    /// Say the daemon isn't running: with a toast unless one is shown, and
    /// in the problems until it runs again.
    pub(crate) fn flow_down(&mut self) {
        self.flow_rejoin();
        if !std::mem::replace(&mut self.flow.told, true) {
            crate::problems::report(
                PROBLEM,
                "The flow daemon isn't running: features and projects aren't saved, and git isn't read or run, until it runs again",
            );
        }
        if self.ui.toasts.iter().any(|t| t.text == NOT_RUNNING) {
            return;
        }
        self.toast_with(
            NOT_RUNNING.into(),
            Level::Error,
            Some(("Restart".into(), MenuAction::RestartFlow)),
        );
    }

    /// While the daemon isn't running, look for it every `REJOIN_EVERY`:
    /// another machine's starts it too (`machines::flow_link`), and this
    /// desktop joins it as if restarted.
    fn flow_rejoin(&mut self) {
        if std::mem::replace(&mut self.flow.rejoining, true) {
            return;
        }
        let timer = Timer::from_duration(REJOIN_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, gerdr| {
            if !gerdr.flow.told || gerdr.flow.starting {
                gerdr.flow.rejoining = false;
                return TimeoutAction::Drop;
            }
            match Conn::open(gerdr.flow.display.as_ref()) {
                Ok((conn, Ok(()))) => {
                    tracing::info!("flow: a daemon runs again: joined");
                    gerdr.flow.drop_links();
                    gerdr.flow.conn = Some(conn);
                    gerdr.flow.told = false;
                    gerdr.flow.rejoining = false;
                    gerdr.drop_toasts(|t| t.text == NOT_RUNNING);
                    gerdr.flow_restarted();
                    TimeoutAction::Drop
                }
                _ => TimeoutAction::ToDuration(REJOIN_EVERY),
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("flow: {err}");
            self.flow.rejoining = false;
        }
    }

    /// Start the daemon again, off the event loop: the versions here
    /// become its own, and what it didn't take is saved again.
    pub(crate) fn restart_flow(&mut self) {
        if self.flow.starting {
            return;
        }
        self.flow.drop_links();
        self.flow.told = false;
        self.flow.display = Some(self.flow_display());
        match self.flow.connect_or_spawn() {
            Ok(true) => return self.flow_restarted(),
            Ok(false) => {}
            Err(err) => {
                tracing::warn!("flow: {err}");
                return self.flow_down();
            }
        }
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, gerdr| {
            let channel::Event::Msg(conn) = event else {
                return;
            };
            gerdr.flow.starting = false;
            gerdr.drop_toasts(|t| t.text == STARTING);
            match conn {
                Ok(conn) => {
                    gerdr.flow.conn = Some(conn);
                    gerdr.flow_restarted();
                }
                Err(err) => {
                    tracing::warn!("flow: {err}");
                    gerdr.flow_down();
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("flow: {err}");
            return self.flow_down();
        }
        self.flow.starting = true;
        self.show_notice(STARTING.into());
        let display = self.flow.display.clone();
        std::thread::spawn(move || {
            let _ = tx.send(started(display.as_ref(), super::super::ClientKind::Desktop));
        });
    }

    /// Restarted, the daemon takes what this desktop holds.
    fn flow_restarted(&mut self) {
        let projects: Vec<String> = self.view.features.all.keys().cloned().collect();
        for project in projects {
            // Only the versions: what is here was never taken, and goes on.
            let load = ask::Load {
                project: project.clone(),
            };
            if let Ok(loaded) = ask::ask(load, |request| self.flow.call(request, LOAD_TIME)) {
                told(&project, loaded.problems, loaded.moved);
                self.view.know_versions(loaded.features);
            }
        }
        self.flow_subscribe();
        // Others may have changed them while this desktop didn't hear of it.
        for project in self.projects.ids_anywhere() {
            self.project_file_came(&project);
        }
        self.projects.daemon_back();
        self.projects.save();
        self.home_setups_again();
        self.flow_take_settings();
        // Hand edits read while it didn't run.
        self.projects.settings_all_out();
        self.flow_put_hand_edits();
        if !self.flow.told {
            crate::problems::clear(PROBLEM);
            self.show_success("Flow running again".into());
        }
    }
}

/// Project `project`'s settings file doesn't read, as `why` says: the
/// problems show it until its settings come (`project_settings_came`).
fn settings_unread(project: &str, why: &str) {
    crate::problems::report_at(
        SETTINGS_READ_PROBLEM,
        project,
        format!("Couldn't read a project's settings: {why}"),
    );
}
