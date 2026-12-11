//! What a gerdr with a window adds to `services`.

use super::*;
use crate::{
    Gerdr, Tab,
    agents::{cli, test_runs},
    inbox::{Section, sources},
    panes::herdr,
    projects::{lock, services::watch::Report},
};
use calloop::{
    channel,
    timer::{TimeoutAction, Timer},
};
use std::path::PathBuf;

impl Gerdr {
    /// Start looking for the sessions of the projects out of sight.
    pub fn start_services(&mut self) {
        let timer = Timer::immediate();
        let tick = |_, _: &mut (), state: &mut Gerdr| {
            state.discover_services();
            TimeoutAction::ToDuration(DISCOVER_EVERY)
        };
        if let Err(err) = self.loop_handle.insert_source(timer, tick) {
            tracing::warn!("service errors: {err}");
        }
    }

    /// Watch the services of project `project`'s herdr session, on
    /// `socket`. A server just started (`fresh`) has new panes under the
    /// old ids: what was found and saved of them is let go.
    pub fn watch_project_services(&mut self, project: &str, socket: PathBuf, fresh: bool) {
        let Some(session) = self.projects.project(project).map(|p| p.session.clone()) else {
            return;
        };
        let prefix = anchor_key(&session, "");
        if fresh {
            self.drop_service_watcher(project);
            self.projects
                .service_anchors
                .retain(|key, _| !key.starts_with(&prefix));
            self.projects
                .service_errors
                .retain(|g| g.project != project);
            self.projects.save();
        }
        if self.service_errors.watchers.contains_key(project) {
            return;
        }
        let anchors = self
            .projects
            .service_anchors
            .iter()
            .filter_map(|(key, a)| Some((key.strip_prefix(&prefix)?.to_owned(), *a)))
            .collect();
        let (tx, rx) = channel::channel::<Report>();
        let id = project.to_owned();
        let inserted = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let channel::Event::Msg(report) = event {
                state.on_service_report(&id, report);
            }
        });
        let token = match inserted {
            Ok(token) => token,
            Err(err) => return tracing::warn!("service errors: {err}"),
        };
        let patterns = self.service_errors.settings.patterns.clone();
        let feed = watch::spawn(socket, patterns, anchors, move |report| {
            tx.send(report).is_ok()
        });
        tracing::debug!("watching the services of {project}");
        let watcher = Watcher {
            session,
            tx: feed,
            token,
            sent: Vec::new(),
        };
        self.service_errors
            .watchers
            .insert(project.to_owned(), watcher);
    }

    /// Stop watching project `project`'s services.
    pub fn drop_service_watcher(&mut self, project: &str) {
        if let Some(watcher) = self.service_errors.watchers.remove(project) {
            self.loop_handle.remove(watcher.token);
        }
    }

    /// Take `settings`, the `[services]` table read again: new patterns
    /// start every watcher over with them, from where each left off.
    pub fn set_service_settings(&mut self, settings: Services) {
        let restart = settings.patterns != self.service_errors.settings.patterns;
        self.service_errors.settings = settings;
        if !restart {
            return;
        }
        let ids: Vec<String> = self.service_errors.watchers.keys().cloned().collect();
        for id in &ids {
            self.drop_service_watcher(id);
        }
        // The shown project's at once; the others' as they are found.
        if let Some(project) = self.project.clone().filter(|p| ids.contains(p))
            && let Some(socket) = self
                .session
                .herdr
                .as_ref()
                .map(|h| h.socket().to_path_buf())
        {
            self.watch_project_services(&project, socket, false);
            self.feed_services();
        }
        self.discover_services();
    }

    /// The herdr server of the project shown went away: its watcher with it.
    pub fn services_server_gone(&mut self) {
        if let Some(id) = self.project.clone() {
            self.drop_service_watcher(&id);
        }
    }

    /// Whether `command` can be a service. A test run isn't, however long it
    /// runs: it ends by itself, and its card tells how it went. Nor is an
    /// agent: its card tells of it too, and what it prints isn't a service's
    /// log (the commands it runs, its talk of errors).
    pub(crate) fn may_be_service(&self, command: &str) -> bool {
        !test_runs::runs_tests(command)
            && !crate::feature::verify::runs_check(command)
            && !cli::runs_agent(command, &self.settings.agent_config)
    }

    /// The services project `project`'s records keep: the commands its
    /// panes run again after a reboot, those that can be one.
    fn recorded_services(&self, project: &str) -> Vec<Service> {
        let Some(p) = self.projects.project(project) else {
            return Vec::new();
        };
        p.workspaces
            .iter()
            .filter(|r| r.herdr_id.is_some())
            .flat_map(|r| &r.panes)
            .filter_map(|pane| {
                let command = pane.restart_command()?;
                self.may_be_service(command).then(|| Service {
                    pane_id: pane.pane_id.clone(),
                    command: command.to_owned(),
                })
            })
            .collect()
    }

    /// Send project `project`'s watcher `list` if it changed, and let go
    /// of the errors of the panes no longer in it.
    fn feed_watcher(&mut self, project: &str, mut list: Vec<Service>) {
        list.sort_by(|a, b| a.pane_id.cmp(&b.pane_id));
        let Some(watcher) = self.service_errors.watchers.get_mut(project) else {
            return;
        };
        if list == watcher.sent {
            return;
        }
        if watcher.tx.send(list.clone()).is_err() {
            return self.drop_service_watcher(project);
        }
        watcher.sent = list;
        let live: Vec<String> = watcher.sent.iter().map(|s| s.pane_id.clone()).collect();
        let before = self.projects.service_errors.len();
        self.projects
            .service_errors
            .retain(|g| g.project != project || live.contains(&g.pane_id));
        let gone = mark_panes_gone(&mut self.projects.ignored_errors, project, |pane| {
            !live.iter().any(|l| l == pane)
        });
        if self.projects.service_errors.len() != before || gone {
            self.projects.save();
        }
    }

    /// Tell the watcher of the project shown which panes run services now:
    /// those that ran long enough or that gerdr runs again (see
    /// `Remembered::long`), and those its records keep, if it can be a
    /// service and herdr sees no agent in the pane. Show an error asked for in
    /// another project once it does.
    pub fn feed_services(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let mut list: Vec<Service> = self
            .session
            .last_commands
            .iter()
            .filter(|(_, r)| r.long)
            .map(|(pane_id, r)| Service {
                pane_id: pane_id.clone(),
                command: r.captured.command.clone(),
            })
            .collect();
        for service in self.recorded_services(&project) {
            if list.iter().all(|s| s.pane_id != service.pane_id) {
                list.push(service);
            }
        }
        list.retain(|s| self.may_be_service(&s.command));
        // Only the panes there: a record may outlive its pane a while.
        let panes: Vec<&herdr::PaneState> =
            self.session.tabs.values().flat_map(|d| &d.panes).collect();
        if !panes.is_empty() {
            list.retain(|s| {
                panes
                    .iter()
                    .any(|p| p.pane_id == s.pane_id && p.agent.is_none())
            });
        }
        self.feed_watcher(&project, list);
        self.show_pending_service_error();
    }

    /// Look for the projects out of sight whose session runs, off the
    /// event loop, then watch them (see `on_discovered`).
    fn discover_services(&mut self) {
        if self.service_errors.discovering {
            return;
        }
        let lock_dir = lock::dir();
        let candidates: Vec<(String, String)> = self
            .projects
            .projects
            .iter()
            .filter(|p| self.project.as_deref() != Some(p.id.as_str()))
            .filter(|p| {
                !lock_dir
                    .as_ref()
                    .is_some_and(|dir| lock::is_open_elsewhere(dir, &p.id))
            })
            .filter(|p| !self.recorded_services(&p.id).is_empty())
            .map(|p| (p.id.clone(), p.session.clone()))
            .collect();
        let (tx, rx) = channel::channel::<Vec<(String, bool)>>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(found) = event {
                state.on_discovered(found);
            }
        });
        let Ok(token) = inserted else {
            return;
        };
        self.service_errors.discovering = true;
        std::thread::spawn(move || {
            let found = candidates
                .into_iter()
                .map(|(id, session)| {
                    let running = herdr::is_running(&session);
                    (id, running)
                })
                .collect();
            let _ = tx.send(found);
        });
        // The channel's source goes once it has answered.
        self.service_errors.discovery = Some(token);
    }

    /// The projects out of sight, each with whether its session runs:
    /// watch those that do (by their records), let go of the rest.
    fn on_discovered(&mut self, found: Vec<(String, bool)>) {
        self.service_errors.discovering = false;
        if let Some(token) = self.service_errors.discovery.take() {
            self.loop_handle.remove(token);
        }
        let shown = self.project.clone();
        // Watchers of projects no longer looked at (closed elsewhere,
        // removed): gone.
        let stale: Vec<String> = self
            .service_errors
            .watchers
            .keys()
            .filter(|id| Some(id.as_str()) != shown.as_deref())
            .filter(|id| found.iter().all(|(f, running)| f != *id || !running))
            .cloned()
            .collect();
        for id in stale {
            self.drop_service_watcher(&id);
        }
        // Those of projects removed.
        let before = self.projects.service_errors.len();
        let store = &self.projects;
        let kept: Vec<_> = store
            .service_errors
            .iter()
            .filter(|g| store.project(&g.project).is_some())
            .cloned()
            .collect();
        self.projects.service_errors = kept;
        let mut changed = self.projects.service_errors.len() != before;
        let before = self.projects.ignored_errors.len();
        let store = &mut self.projects;
        let ids: Vec<String> = store.projects.iter().map(|p| p.id.clone()).collect();
        store.ignored_errors.retain(|g| ids.contains(&g.project));
        changed |= store.ignored_errors.len() != before;
        for (id, running) in found {
            if Some(id.as_str()) == shown.as_deref() {
                continue;
            }
            if !running {
                let before = self.projects.service_errors.len();
                self.projects.service_errors.retain(|g| g.project != id);
                changed |= self.projects.service_errors.len() != before;
                continue;
            }
            let Some(session) = self.projects.project(&id).map(|p| p.session.clone()) else {
                continue;
            };
            self.watch_project_services(&id, herdr::socket_path(&session), false);
            let list = self.recorded_services(&id);
            self.feed_watcher(&id, list);
        }
        if changed {
            self.projects.save();
        }
    }

    /// What project `project`'s service in pane `pane_id` is called.
    fn service_label(&self, project: &str, pane_id: &str) -> String {
        if self.project.as_deref() == Some(project) {
            return self.pane_bar_content(pane_id).label;
        }
        self.service_errors
            .watchers
            .get(project)
            .and_then(|w| w.sent.iter().find(|s| s.pane_id == pane_id))
            .map(|s| command_label(&s.command))
            .unwrap_or_else(|| "service".to_owned())
    }

    /// What project `project`'s watcher found.
    fn on_service_report(&mut self, project: &str, report: Report) {
        match report {
            Report::Read {
                pane_id,
                errors,
                anchor,
            } => {
                if let Some(watcher) = self.service_errors.watchers.get(project) {
                    let key = anchor_key(&watcher.session, &pane_id);
                    self.projects.service_anchors.insert(key, anchor);
                }
                if errors.is_empty() {
                    return;
                }
                let label = self.service_label(project, &pane_id);
                for error in errors {
                    self.add_service_error(project, &pane_id, &label, error, None);
                }
                // Saved with the errors: a restart takes up after them.
                self.projects.save();
            }
            Report::Stopped {
                pane_id,
                lines,
                error,
                interrupted,
            } => {
                if !self.service_errors.settings.stopped
                    || interrupted
                    || self.stopped_on_purpose(project, &pane_id)
                {
                    return;
                }
                let label = self.service_label(project, &pane_id);
                let said = error
                    .map(|e| e.title)
                    .or_else(|| lines.last().cloned())
                    .unwrap_or_default();
                let stop = ServiceError {
                    fingerprint: STOPPED.to_owned(),
                    title: format!("Stopped: {label}"),
                    lines,
                };
                self.add_service_error(project, &pane_id, &label, stop, Some(said));
                self.projects.save();
            }
            Report::Started { pane_id } => {
                let before = self.projects.service_errors.len();
                self.projects
                    .service_errors
                    .retain(|g| !(g.project == project && g.pane_id == pane_id && g.is_stop()));
                if self.projects.service_errors.len() != before {
                    self.projects.save();
                }
            }
        }
    }

    /// Whether project `project`'s service in pane `pane_id` was stopped on
    /// purpose: by gerdr (stopping or restarting it) or by a Ctrl+C typed
    /// into its pane a moment before.
    fn stopped_on_purpose(&self, project: &str, pane_id: &str) -> bool {
        if self.project.as_deref() != Some(project) {
            return false;
        }
        self.session.pane_jobs.contains_key(pane_id)
            || self
                .service_errors
                .interrupts
                .get(pane_id)
                .is_some_and(|at| at.elapsed() < INTERRUPT_GRACE)
    }

    /// Count `error` of project `project`'s pane `pane_id` (service
    /// `label`) and tell of it: the same one again counts on the last. A
    /// stop's notification says `said`, what the service said last.
    fn add_service_error(
        &mut self,
        project: &str,
        pane_id: &str,
        label: &str,
        error: ServiceError,
        said: Option<String>,
    ) {
        let now = crate::sys::clock::now_secs();
        // An error ignored is only counted on its record: no group, no
        // notification.
        if record_ignored(
            &mut self.projects.ignored_errors,
            project,
            pane_id,
            label,
            &error,
            now,
        ) {
            return;
        }
        let ServiceError {
            fingerprint,
            title,
            lines,
        } = error;
        let groups = &mut self.projects.service_errors;
        let at = groups.iter().position(|g| {
            g.project == project && g.pane_id == pane_id && g.fingerprint == fingerprint
        });
        let mut group = match at {
            Some(at) => {
                let mut group = groups.remove(at);
                group.count += 1;
                group
            }
            None => ErrorGroup {
                project: project.to_owned(),
                pane_id: pane_id.to_owned(),
                fingerprint: fingerprint.clone(),
                title: String::new(),
                lines: Vec::new(),
                service: String::new(),
                count: 1,
                first_secs: now,
                last_secs: now,
                seen: false,
                pane_gone: false,
            },
        };
        group.title = title.clone();
        group.lines = lines;
        group.service = label.to_owned();
        group.last_secs = now;
        group.seen = false;
        let count = group.count;
        let stop = group.is_stop();
        groups.insert(0, group);
        groups.truncate(MAX_GROUPS);
        // As an agent's: none while its pane is in sight.
        if !self.service_errors.settings.notify || self.service_in_sight(project, pane_id) {
            return;
        }
        let elsewhere = (self.project.as_deref() != Some(project))
            .then(|| self.projects.project(project).map(|p| p.name.clone()))
            .flatten();
        let summary = match (stop, elsewhere) {
            (true, None) => format!("{label} stopped"),
            (true, Some(name)) => format!("{name} · {label} stopped"),
            (false, None) => format!("{label} printed an error"),
            (false, Some(name)) => format!("{name} · {label} printed an error"),
        };
        let body = match (said, count) {
            (Some(said), _) => said,
            (None, 1) => title,
            (None, n) => format!("{title} (×{n})"),
        };
        // `[notifications] enabled` turns every notification off.
        if let Some(notifier) = self
            .notices
            .notifier
            .as_mut()
            .filter(|_| self.settings.notify)
        {
            let key = format!("{NOTIFY_PREFIX}{project}|{pane_id}|{fingerprint}");
            notifier.send(&key, &summary, &body);
        }
    }

    /// Whether project `project`'s pane `pane_id` is in sight: the project
    /// and the pane's tab shown, gerdr's window with the keyboard.
    fn service_in_sight(&self, project: &str, pane_id: &str) -> bool {
        self.notices.host_focused
            && self.project.as_deref() == Some(project)
            && self
                .herdr_pane_place(pane_id)
                .is_some_and(|(w, t)| self.is_visible(w, t))
    }

    /// Show the error `fingerprint` of project `project`'s pane `pane_id`:
    /// its pane, its output open over it where the error is. One of
    /// another project switches to it first, then shows once it is there.
    pub fn show_service_error(&mut self, project: &str, pane_id: &str, fingerprint: &str) {
        let at = |g: &&ErrorGroup| {
            g.project == project && g.pane_id == pane_id && g.fingerprint == fingerprint
        };
        let found = (self.projects.service_errors.iter())
            .chain(&self.projects.ignored_errors)
            .find(|g| at(g));
        let Some(found) = found else {
            return self.show_warning("That error is gone".into());
        };
        // Its pane is closed: nothing to switch to, nor to wait for.
        let closed = found.pane_gone;
        if closed && !self.show_herdr_pane(pane_id) {
            return self.show_warning("Its pane is closed".into());
        }
        if self.project.as_deref() != Some(project) {
            self.service_errors.pending = Some((
                project.to_owned(),
                pane_id.to_owned(),
                fingerprint.to_owned(),
                Instant::now() + SHOW_WAIT,
            ));
            return self.switch_project(project);
        }
        self.service_errors.pending = None;
        let group =
            self.projects.service_errors.iter_mut().find(|g| {
                g.project == project && g.pane_id == pane_id && g.fingerprint == fingerprint
            });
        let first = match group {
            Some(group) => {
                group.seen = true;
                // A stopped service's last lines end its output: shown at
                // the end.
                let first = (!group.is_stop())
                    .then(|| group.lines.first().cloned())
                    .flatten();
                self.projects.save();
                first
            }
            // One ignored: its record's last time.
            None => match self.projects.ignored_errors.iter().find(|g| at(g)) {
                Some(record) => record.lines.first().cloned(),
                None => return,
            },
        };
        if !self.show_herdr_pane(pane_id) {
            let why = if closed {
                "Its pane is closed"
            } else {
                "Its pane isn't shown"
            };
            return self.show_warning(why.into());
        }
        let Some(id) = self.tab().and_then(|tab| tab.focused_id()) else {
            return;
        };
        self.open_scrollback(id);
        let fit = self.scrollback_fit_for(id);
        if let (Some(viewer), Some(fit), Some(first)) =
            (self.ui.overlays.scrollback.as_mut(), fit, first)
        {
            viewer.reveal_last(&first, fit);
        }
    }

    /// Show the error asked for in another project, once that project is
    /// shown with its pane; given up on after `SHOW_WAIT`.
    fn show_pending_service_error(&mut self) {
        let Some((project, pane_id, fingerprint, until)) = self.service_errors.pending.clone()
        else {
            return;
        };
        if Instant::now() > until {
            self.service_errors.pending = None;
            return;
        }
        // Its window up, not just the pane known.
        let shown = self.workspaces.iter().flat_map(|ws| &ws.tabs).any(|tab| {
            tab.panes
                .iter()
                .any(|p| p.herdr.as_ref().is_some_and(|h| h.pane_id == pane_id))
        });
        if self.project.as_deref() != Some(project.as_str()) || !shown {
            return;
        }
        self.show_service_error(&project, &pane_id, &fingerprint);
    }

    /// A notification of a service's error was clicked: `key` without its
    /// prefix.
    pub fn service_notification_clicked(&mut self, key: &str) {
        let mut parts = key.splitn(3, '|');
        if let (Some(project), Some(pane_id), Some(fingerprint)) =
            (parts.next(), parts.next(), parts.next())
        {
            let (project, pane_id, fingerprint) = (
                project.to_owned(),
                pane_id.to_owned(),
                fingerprint.to_owned(),
            );
            self.show_service_error(&project, &pane_id, &fingerprint);
        }
    }

    /// Mark the shown project's pane `pane_id`'s errors as looked at.
    pub fn see_service_errors(&mut self, pane_id: &str) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let mut changed = false;
        for g in &mut self.projects.service_errors {
            if g.project == project && g.pane_id == pane_id && !g.seen {
                g.seen = true;
                changed = true;
            }
        }
        if changed {
            self.projects.save();
        }
    }

    /// Mark project `project`'s error `fingerprint` of pane `pane_id` as
    /// looked at.
    pub fn see_service_error(&mut self, project: &str, pane_id: &str, fingerprint: &str) {
        let found =
            self.projects.service_errors.iter_mut().find(|g| {
                g.project == project && g.pane_id == pane_id && g.fingerprint == fingerprint
            });
        if let Some(g) = found.filter(|g| !g.seen) {
            g.seen = true;
            self.projects.save();
        }
    }

    /// Mark errors `keys` as not looked at again (an Undo of looking): those
    /// still there.
    pub fn unsee_service_errors(&mut self, keys: &[ServiceErrorKey]) {
        let mut changed = false;
        for g in &mut self.projects.service_errors {
            let key = keys.iter().any(|k| {
                k.project == g.project && k.pane_id == g.pane_id && k.fingerprint == g.fingerprint
            });
            if key && g.seen {
                g.seen = false;
                changed = true;
            }
        }
        if changed {
            self.projects.save();
        }
    }

    /// The shown project's herdr pane `pane_id` is gone: so are its errors
    /// (an ignored one's record is kept, its pane marked gone), and where
    /// its output was read to.
    pub fn forget_service_pane(&mut self, pane_id: &str) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let before = self.projects.service_errors.len();
        self.projects
            .service_errors
            .retain(|g| !(g.project == project && g.pane_id == pane_id));
        // An ignored error's record stays, its pane known to be closed.
        let gone = mark_panes_gone(&mut self.projects.ignored_errors, &project, |pane| {
            pane == pane_id
        });
        if let Some(watcher) = self.service_errors.watchers.get(&project) {
            let key = anchor_key(&watcher.session, pane_id);
            self.projects.service_anchors.remove(&key);
        }
        if self.projects.service_errors.len() != before || gone {
            self.projects.save();
        }
    }

    /// Ctrl+C (or Ctrl+\) was typed into the focused window: if it is a
    /// terminal pane, its service stopping next is the user's doing.
    pub fn note_interrupt(&mut self) {
        let pane_id = self.tab().and_then(|tab| {
            let id = tab.focused_id()?;
            tab.herdr_pane(id).map(|p| p.pane_id.clone())
        });
        if let Some(pane_id) = pane_id {
            self.service_errors
                .interrupts
                .insert(pane_id, Instant::now());
        }
    }

    /// The shown project's errors in workspace `w`'s panes, the newest
    /// first.
    pub fn workspace_service_errors(&self, w: usize) -> Vec<&ErrorGroup> {
        let (Some(project), Some(ws)) = (self.project.as_deref(), self.workspaces.get(w)) else {
            return Vec::new();
        };
        let panes: Vec<&str> = ws
            .tabs
            .iter()
            .flat_map(Tab::herdr_panes)
            .map(|p| p.pane_id.as_str())
            .collect();
        self.projects
            .service_errors
            .iter()
            .filter(|g| g.project == project && panes.contains(&g.pane_id.as_str()))
            .collect()
    }

    /// Open the inbox on workspace `w`'s newest error not looked at, else
    /// its newest; on its Services section if that one is hidden. The error
    /// counts as looked at, so the workspace's badge counts one less.
    pub fn show_workspace_service_error(&mut self, w: usize) {
        let errors = self.workspace_service_errors(w);
        let picked = errors
            .iter()
            .find(|g| !g.seen)
            .or(errors.first())
            .map(|g| (g.project.clone(), g.pane_id.clone(), g.fingerprint.clone()));
        let item = picked.as_ref().map(|(project, pane_id, fingerprint)| {
            self.see_service_error(project, pane_id, fingerprint);
            sources::service_item_id(project, pane_id, fingerprint)
        });
        self.open_inbox_on(Some(Section::Services), item);
    }

    /// What a project's service in pane `pane_id` is called, for the inbox.
    pub fn service_item_label(&self, project: &str, pane_id: &str) -> String {
        self.service_label(project, pane_id)
    }
}

impl Gerdr {
    /// Ignore project `project`'s error `fingerprint` (see `ignore_in`),
    /// saved; what an Undo puts back.
    pub fn ignore_service_error(
        &mut self,
        project: &str,
        fingerprint: &str,
    ) -> Option<ErrorsSnapshot> {
        let store = &mut self.projects;
        let before = ignore_in(
            &mut store.service_errors,
            &mut store.ignored_errors,
            project,
            fingerprint,
        )?;
        store.save();
        Some(before)
    }

    /// Stop ignoring project `project`'s error `fingerprint` (see
    /// `unignore_in`), saved; what an Undo puts back.
    pub fn unignore_service_error(
        &mut self,
        project: &str,
        fingerprint: &str,
    ) -> Option<ErrorsSnapshot> {
        let store = &mut self.projects;
        let before = unignore_in(
            &mut store.service_errors,
            &mut store.ignored_errors,
            project,
            fingerprint,
        )?;
        store.save();
        Some(before)
    }

    /// Forget project `project`'s ignored error `fingerprint` (see
    /// `forget_in`), saved; what an Undo puts back.
    pub fn forget_ignored_error(
        &mut self,
        project: &str,
        fingerprint: &str,
    ) -> Option<ErrorsSnapshot> {
        let store = &mut self.projects;
        let before = forget_in(
            &store.service_errors,
            &mut store.ignored_errors,
            project,
            fingerprint,
        )?;
        store.save();
        Some(before)
    }

    /// Put an error back as `snap` holds it, with what came of it since:
    /// an Undo of ignoring it, of ignoring it no more, or of forgetting it.
    pub fn restore_service_errors(&mut self, snap: ErrorsSnapshot) {
        let store = &mut self.projects;
        restore_in(&mut store.service_errors, &mut store.ignored_errors, snap);
        store.save();
    }
}
