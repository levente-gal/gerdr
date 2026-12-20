//! What a gerdr with a window adds to `shared_sync`.

use super::super::shared::SharedTab;
use super::*;
use crate::ui::{menu::MenuAction, toast::Level};

impl crate::Gerdr {
    /// The shown project beside its shared file, if it has one; an error
    /// says what in the file is wrong.
    fn shared_now(&mut self) -> Option<Result<Now, String>> {
        let id = self.project.clone()?;
        let home = self.sides_home()?;
        if self.record_tabs() {
            self.projects.save();
        }
        let agents = self.settings.agent_config.clone();
        let read = Now::read(self.projects.project_mut(&id)?, home, &agents)?;
        if read.as_ref().is_ok_and(|(_, pinned)| *pinned) {
            self.projects.save();
        }
        Some(read.map(|(now, _)| now))
    }

    /// Project `id` beside its shared file: the shown one as `shared_now`
    /// reads it, with `life.shared`; any other as a page reads it
    /// (`beside`), with a sync state of its own.
    fn shared_of(&mut self, id: &str) -> Option<Result<(Now, Option<SharedSync>), String>> {
        if self.project.as_deref() == Some(id) {
            return self.shared_now().map(|read| read.map(|now| (now, None)));
        }
        let project = self.projects.project(id)?;
        let read = beside(project, &self.settings.agent_config)?;
        Some(read.map(|(now, sync)| (now, Some(sync))))
    }

    /// What of project `id` differs from its shared file may have changed:
    /// mark it again where it shows.
    fn shared_changed(&mut self, id: &str) {
        if self.project.as_deref() == Some(id) {
            self.refresh_shared_marks();
        }
        self.settings_shared_read();
    }

    /// Set the shown project against its shared file once it shows, and
    /// again each time the file changes: every `RECORDS_INTERVAL`.
    pub(crate) fn watch_shared_file(&mut self) {
        let Some(id) = self.project.clone() else {
            return;
        };
        let home = self.shown_home();
        let file = (home.as_ref()).and_then(|(home, _)| home.join(FILE).metadata().ok());
        let file = file.filter(|m| m.is_file());
        // A file a pull brought, or took away: the sides change with it.
        if home.is_some_and(|(_, had)| had != file.is_some()) {
            self.forget_sides_home();
            self.prune();
        }
        let stamp = file.and_then(|m| m.modified().ok());
        if self.life.shared.due(&id, stamp) {
            self.sync_shared();
        }
    }

    /// Take what only the team changed in the shown project's shared
    /// file, quietly; mark what both changed, and say so.
    fn sync_shared(&mut self) {
        let now = match self.shared_now() {
            None => return self.life.shared.clear(),
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
            Some(Ok(now)) => now,
        };
        let Some(mut project) = self.projects.project(&now.id).cloned() else {
            return;
        };
        let effects = self.life.shared.sync(&mut project, &now);
        if let Err(why) = self.save_settings(&project) {
            tracing::warn!("{why}");
            return self.show_error(why);
        }
        self.run_shared(&now.home, effects, false);
        self.refresh_shared_marks();
        let new = self.life.shared.news();
        if !new.is_empty() {
            let text = format!(
                "{}'s shared file has changes to {} you haven't taken: yours stay until you take them",
                now.name,
                new.join(", ")
            );
            tracing::info!("{text}");
            let review = ("Review".to_owned(), MenuAction::SharedReview);
            self.toast_with(text, Level::Info, Some(review));
        }
    }

    /// Run what a sync step of the project whose home is `home` returned;
    /// `take`: the user took it, so a workspace loses their own tabs too.
    fn run_shared(&mut self, home: &Path, effects: Vec<Effect>, take: bool) {
        for effect in effects {
            match effect {
                Effect::Workspace { key, shared, base } => {
                    self.take_workspace(home, &key, shared.map(|s| *s), base.map(|b| *b), take);
                }
                Effect::Notice(text) => {
                    tracing::info!("{text}");
                    self.show_notice(text);
                }
                Effect::Error(text) => {
                    tracing::warn!("{text}");
                    self.show_error(text);
                }
            }
        }
    }

    /// Mark again what of the shown project differs from its shared file.
    pub(crate) fn refresh_shared_marks(&mut self) {
        let Some(Ok(now)) = self.shared_now() else {
            return self.life.shared.clear();
        };
        if let Some(project) = self.projects.project(&now.id) {
            self.life.shared.mark(project, &now);
        }
    }

    /// The mark of workspace `record` of the shown project, if it has one.
    pub(crate) fn shared_mark(&self, record: &str) -> Option<&SharedMark> {
        self.life.shared.mark_of(record)
    }

    /// Make the shown project's workspace `key` as `shared` says (`base`:
    /// as it said before): opened, closed (asked first if something runs
    /// in it), or its tabs changed. Of its tabs, those the team dropped
    /// close and those it added open; the user's own stay, unless `take`.
    /// A tab something runs in always stays.
    fn take_workspace(
        &mut self,
        home: &Path,
        key: &str,
        shared: Option<SharedWorkspace>,
        base: Option<SharedWorkspace>,
        take: bool,
    ) {
        let find = |g: &Self| {
            g.workspaces.iter().position(|ws| {
                g.record(&ws.record)
                    .is_some_and(|r| item_key(r, home).as_deref() == Some(key))
            })
        };
        let Some(shared) = shared else {
            if let Some(w) = find(self) {
                self.close_workspace(w);
            }
            return;
        };
        let Some(w) = find(self) else {
            return self.open_shared_workspace(home.join(&shared.dir), &shared);
        };
        let id = self.workspaces[w].record.clone();
        let Some(record) = self.record(&id).cloned() else {
            return;
        };
        if let Some(r) = (self.project.clone()).and_then(|p| self.projects.record_mut(&p, &id)) {
            r.label = shared.label.clone();
            r.venv = shared.venv.clone();
        }
        if !shared.label.is_empty() {
            self.workspaces[w].name = shared.label.clone();
        }
        let agents = self.settings.agent_config.clone();
        let forms: Vec<Option<SharedTab>> = shared::with_look(&agents, false, |look| {
            (self.workspaces[w].tabs.iter())
                .map(|t| shared::shared_tab(&t.save()?, &record, home, look, &mut Vec::new()))
                .collect()
        });
        let dropped = base.map(|b| b.tabs).unwrap_or_default();
        for (t, form) in forms.iter().enumerate().rev() {
            if form
                .as_ref()
                .is_some_and(|f| (take || dropped.contains(f)) && !shared.tabs.contains(f))
            {
                let Some(w) = find(self) else { return };
                // What runs in it stays: the tab is the user's then.
                let tab = &self.workspaces[w].tabs[t];
                if tab.panes.iter().all(|p| self.running_in(p).is_none()) {
                    self.close_tab_in(w, t);
                }
            }
        }
        let Some(w) = find(self) else { return };
        let dir = self.workspaces[w].dir.clone();
        let mut zed = false;
        for tab in &shared.tabs {
            if !forms.iter().flatten().any(|f| f == tab) {
                zed |= self.open_shared_tab(w, &dir, tab, true);
            }
        }
        if zed {
            self.launch_next_zed();
        }
        if take {
            self.order_shared_tabs(w, &record, home, &shared);
        }
        self.prune();
        self.projects.save();
    }

    /// Put workspace `w`'s tabs that are one of `shared`'s in the file's
    /// order; the user's own keep their places.
    fn order_shared_tabs(
        &mut self,
        w: usize,
        record: &crate::projects::WorkspaceRecord,
        home: &Path,
        shared: &SharedWorkspace,
    ) {
        let agents = self.settings.agent_config.clone();
        let ranks: Vec<Option<usize>> = shared::with_look(&agents, false, |look| {
            (self.workspaces[w].tabs.iter())
                .map(|t| {
                    let form = shared::shared_tab(&t.save()?, record, home, look, &mut Vec::new())?;
                    shared.tabs.iter().position(|f| *f == form)
                })
                .collect()
        });
        for (from, to) in order_moves(ranks) {
            let ws = &mut self.workspaces[w];
            let tab = ws.tabs.remove(from);
            ws.tabs.insert(to, tab);
            let a = ws.active_tab;
            ws.active_tab = match a {
                _ if a == from => to,
                _ if to <= a && a < from => a + 1,
                _ => a,
            };
            let ws = &self.workspaces[w];
            let ids = ws.herdr_id().zip(ws.tabs[to].herdr_tab_id());
            let before = ws.tabs[to + 1..].iter().find_map(|t| t.herdr_tab_id());
            if let (Some((ws_id, id)), Some(herdr)) = (ids, self.session.herdr.as_mut())
                && let Err(err) = herdr.tab_move(ws_id, id, before)
            {
                tracing::warn!("herdr: {err}");
            }
        }
    }

    /// Take item `key` of project `id`'s shared file, or each one marked
    /// Shared changed (`None`), over the user's, as its project press plan
    /// says (`press::take`).
    pub(crate) fn take_shared_item(&mut self, id: &str, key: Option<String>) {
        use crate::projects::press::{self, Press};
        if self.projects.project(id).is_none() {
            return self.show_error(format!("There is no project {id}"));
        }
        let (now, mut fresh) = match self.shared_of(id) {
            Some(Ok(read)) => read,
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_warning(err);
            }
            None => return self.show_warning(press::NO_SHARED.into()),
        };
        let Some(mut project) = self.projects.project(&now.id).cloned() else {
            return;
        };
        let undo = Undo::before(&project);
        let effects = match fresh.as_mut() {
            Some(sync) => sync.take(&mut project, &now, key),
            None => self.life.shared.take(&mut project, &now, key),
        };
        // Only the shown project's panes open here.
        if let Press::Refused(why) = press::take(&project.name, &effects, fresh.is_none()) {
            return self.show_warning(why);
        }
        let undo = undo.done(&project);
        if let Err(why) = self.save_settings(&project) {
            tracing::warn!("{why}");
            return self.show_error(why);
        }
        let (said, errors, plain) = told(&effects);
        let panes = effects.into_iter().filter(|e| matches!(e, Effect::Workspace { .. }));
        self.run_shared(&now.home, panes.collect(), true);
        for why in errors {
            tracing::warn!("{why}");
            self.show_error(why);
        }
        self.shared_changed(id);
        if said.is_empty() {
            return;
        }
        // Panes opened or closed don't come back: no Undo then.
        let undo = plain.then(|| ("Undo".to_owned(), MenuAction::UndoShared(Box::new(undo))));
        self.toast_with(said, Level::Success, undo);
    }

    /// Put back what a Take or Port changed.
    pub(crate) fn undo_shared(&mut self, undo: Undo) {
        let Some(mut project) = self.projects.project(&undo.project).cloned() else {
            return self.show_error(format!("There is no project {}", undo.project));
        };
        let ported = undo.file.clone();
        let id = undo.project.clone();
        let put = undo.put_back(&mut project);
        let saved = put.and_then(|text| match self.save_settings(&project) {
            Ok(_) => Ok(text),
            Err(why) => {
                // Settings not put back: neither is the file, so the two agree.
                if let Some((path, _, wrote)) = ported
                    && let Err(err) = std::fs::write(&path, wrote)
                {
                    tracing::warn!("Couldn't write {} again: {err}", path.display());
                }
                Err(why)
            }
        });
        match saved {
            Ok(text) => {
                self.shared_changed(&id);
                self.show_success(text.into());
            }
            Err(err) => {
                tracing::warn!("{err}");
                self.show_error(err);
            }
        }
    }

    /// Ask to write the user's item `key` into project `id`'s shared file,
    /// showing what that changes in it.
    pub(crate) fn ask_port_shared(&mut self, id: &str, key: String) {
        self.press_port(id, key, None);
    }

    /// Write the user's item `key` into project `id`'s shared file, if
    /// porting it changes what the question showed (`seen`).
    pub(crate) fn port_shared(&mut self, id: &str, key: &str, seen: &str) {
        self.press_port(id, key.to_owned(), Some(seen));
    }

    /// Port item `key` of project `id` as its project press plan says
    /// (`press::port`), `yes` the question's answer.
    fn press_port(&mut self, id: &str, key: String, yes: Option<&str>) {
        use crate::projects::press::{self, Press};
        if self.projects.project(id).is_none() {
            return self.show_error(format!("There is no project {id}"));
        }
        let now = self.shared_of(id).map(|read| read.map(|(now, _)| now));
        let porting = (now.as_ref()).map(|now| now.as_ref().map(|now| now.porting(&key)).map_err(Clone::clone));
        match press::port(porting, yes) {
            Press::Refused(why) => self.show_warning(why),
            Press::Ask {
                title, body, go, seen, ..
            } => {
                let Some(Ok(now)) = now else {
                    return;
                };
                let then = crate::ui::confirm::Then::PortShared {
                    project: now.id,
                    key,
                    seen,
                };
                self.ask(title, body, go, then);
            }
            Press::Go { .. } => {
                if let Some(Ok(now)) = now {
                    self.port_now(now, &key);
                }
            }
        }
    }

    /// Write the user's item `key` into the shared file of `now`'s project.
    fn port_now(&mut self, now: Now, key: &str) {
        let Some(mut project) = self.projects.project(&now.id).cloned() else {
            return;
        };
        let (path, name, undo) = match port(&mut project, &now, key) {
            Ok(done) => done,
            Err(err) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
        };
        let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
        if let Err(why) = self.save_settings(&project) {
            // The file is written all the same.
            let text = format!("Ported {name} to {file}, but: {why}");
            tracing::warn!("{text}");
            return self.show_error(text);
        }
        self.shared_changed(&now.id);
        let text = format!("Ported {name} to {file}: commit it for the team");
        tracing::info!("{text}");
        let undo = ("Undo".to_owned(), MenuAction::UndoShared(Box::new(undo)));
        self.toast_with(text, Level::Success, Some(undo));
    }

    /// The menu of what of the shown project differs from its shared file:
    /// Take shared or Port to shared for each, and the file to open.
    pub(crate) fn open_shared_review(&mut self) {
        use crate::ui::menu::{MenuItem, MenuSpec};
        self.refresh_shared_marks();
        let Some(home) = self.sides_home() else {
            return self.show_warning("This project has no shared file now".into());
        };
        let project = self.project.clone().unwrap_or_default();
        let marks = self.life.shared.marks().to_vec();
        let theirs: Vec<&SharedMark> = marks
            .iter()
            .filter(|m| m.mark == Mark::SharedChanged)
            .collect();
        let yours: Vec<&SharedMark> = marks
            .iter()
            .filter(|m| m.mark != Mark::SharedChanged)
            .collect();
        let mut items = Vec::new();
        if marks.is_empty() {
            items.push(MenuItem::note("Your project is as its shared file says"));
        }
        if !theirs.is_empty() {
            items.push(MenuItem::note("Shared changed, yours kept"));
            for m in &theirs {
                let take = MenuAction::TakeShared {
                    project: project.clone(),
                    key: Some(m.key.clone()),
                };
                items.push(MenuItem::new(&format!("Take shared {}", m.label), take));
            }
            if theirs.len() > 1 {
                items.push(MenuItem::new(
                    "Take all shared",
                    MenuAction::TakeShared {
                        project: project.clone(),
                        key: None,
                    },
                ));
            }
        }
        if !yours.is_empty() {
            items.push(MenuItem::note("Yours, not in the shared file"));
            for m in &yours {
                let port = MenuAction::PortShared {
                    project: project.clone(),
                    key: m.key.clone(),
                };
                let text = format!("Port {} to shared ({})", m.label, m.mark.word());
                items.push(MenuItem::new(&text, port));
            }
        }
        let missing = self.missing_repo_count();
        if missing > 0 {
            let text = format!("Clone missing repos ({missing})");
            items.push(MenuItem::new(&text, MenuAction::CloneMissing));
        }
        items.push(MenuItem::new(
            "Open the shared file",
            MenuAction::OpenSharedFile(home.join(FILE)),
        ));
        let area = self.content_rect();
        let anchor = crate::geometry::Rectangle::new(
            (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 3).into(),
            (0, 0).into(),
        );
        self.open_menu(MenuSpec { anchor, items });
    }
}
