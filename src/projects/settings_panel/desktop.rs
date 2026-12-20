//! What a gerdr with a window adds to `settings_panel`.

use super::*;
use crate::{
    Gerdr,
    ui::{
        menu::{MenuAction, MenuSpec},
        toast::{Level, ToastHit},
    },
};

impl Gerdr {
    /// What the open panel knows past its project.
    fn settings_known(&self) -> Known<'_> {
        let panel = self.ui.overlays.project_settings.as_ref();
        let shown = panel.is_some_and(|p| self.project.as_deref() == Some(p.project.as_str()));
        let look = panel.and_then(|p| p.repos.as_ref()?.as_ref().ok());
        Known {
            agents: &self.launcher.cli_agents,
            skills: &self.settings.skills,
            machines: self.machines.saved.keys().cloned().collect(),
            repos: look.map_or(&[], |l| &l.repos),
            pages: look.map_or(&[], |l| &l.pages),
            listening: panel.and_then(|p| rows::listening(&self.view, &p.project)),
            shown,
            marks: match shown {
                true => self.life.shared.marks(),
                false => panel.and_then(|p| p.shared.as_deref()).unwrap_or(&[]),
            },
            shared_file: match shown {
                true => self.life.shared.has_file(),
                false => panel.is_some_and(|p| p.shared.is_some()),
            },
            home: crate::home_dir(),
            file: (panel.and_then(|p| self.projects.project(&p.project)))
                .and_then(crate::projects::home::of)
                .and_then(|home| crate::projects::shared::workflow_in(&home).ok().flatten()),
        }
    }

    /// The open panel's rows, as the search leaves them, and its project's
    /// name.
    fn settings_rows(&self) -> Option<(String, Vec<Row>)> {
        let panel = self.ui.overlays.project_settings.as_ref()?;
        let project = self.projects.project(&panel.project)?;
        let rows = panel.rows(project, &self.settings_known());
        Some((project.name.clone(), rows))
    }

    /// The open panel's pages.
    fn settings_sheets(&self) -> Sheets {
        match self.settings_project() {
            Some(project) => rows::sheets(project, &self.settings_known()),
            None => Vec::new(),
        }
    }

    /// How many rows the panel's list shows.
    fn settings_page(&self) -> usize {
        chrome::stats_page(self.output_size())
    }

    /// Open the panel on the project `id`, or the shown one; or close it,
    /// open on that one already.
    pub(crate) fn toggle_project_settings(&mut self, id: Option<String>) {
        let Some(id) = id.or_else(|| self.project.clone()) else {
            return self.show_warning("Open a project to see its settings".into());
        };
        if self.projects.project(&id).is_none() {
            return self.show_error(format!("There is no project {id}"));
        }
        if (self.ui.overlays.project_settings.as_ref()).is_some_and(|p| p.project == id) {
            return self.close_project_settings();
        }
        if !self.save_project_field() {
            return;
        }
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.worktrees.close();
        self.ui.overlays.project_menu = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.ai_stats = None;
        self.ui.overlays.ai_stats_behind = None;
        self.ui.overlays.tasks_panel = None;
        self.close_machines();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.project_settings = Some(SettingsPanel::new(id.clone()));
        if self.project.as_deref() == Some(id.as_str()) {
            self.refresh_shared_marks();
        }
        self.settings_shared_read();
        self.find_settings_repos(id);
        self.refresh_pointer_focus();
    }

    /// Open the panel on project `project` at `to`, for feature `slug` of it
    /// if one is given: at its repositories first.
    pub(crate) fn open_project_commands(&mut self, project: &str, slug: Option<&str>, to: Place) {
        let panel = self.ui.overlays.project_settings.as_ref();
        if !panel.is_some_and(|p| p.project == project) {
            self.toggle_project_settings(Some(project.to_owned()));
        } else if !self.save_project_field() {
            return;
        }
        let feature = slug.and_then(|slug| self.feature(project, slug));
        let repos: Vec<String> = (feature.into_iter())
            .flat_map(|f| f.touched())
            .filter(|r| r.project.is_none())
            .map(|r| r.name.clone())
            .collect();
        if let Some(panel) = self.ui.overlays.project_settings.as_mut()
            && panel.project == project
        {
            panel.focus = StatsFocus::List;
            let section = Sheet::Section(rows::place_tab(to));
            panel.go_to(section.clone());
            panel.at = Some((to, repos, section));
        }
        self.settle_settings_place();
    }

    /// Select the row the panel was opened at.
    fn settle_settings_place(&mut self) {
        let page = self.settings_page();
        let placed = self.settings_project().and_then(|project| {
            let panel = self.ui.overlays.project_settings.as_ref()?;
            let (to, repos, at) = panel.at.as_ref()?;
            // Gone elsewhere meanwhile, the selection stays there.
            if panel.sheet != *at || panel.finding() {
                return None;
            }
            let known = self.settings_known();
            let (sheet, row) = rows::placed(*to, project, &known, repos);
            let count = rows::sheet_rows(&sheet, project, &known).len();
            Some((sheet, row, count))
        });
        if let Some((sheet, row, count)) = placed
            && let Some(panel) = self.ui.overlays.project_settings.as_mut()
        {
            if let Some((_, _, at)) = &mut panel.at {
                *at = sheet.clone();
            }
            panel.go_to(sheet);
            panel.settle(row, count, page);
        }
    }

    /// Have the sandbox of feature `slug` go on starting once the open panel
    /// closes, with commands to run then.
    pub(crate) fn sandbox_after_settings(&mut self, slug: &str) {
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.then_sandbox = Some(slug.to_owned());
        }
    }

    /// The service commands seen in the terminals of `project`, each with
    /// its folder: what its sandbox commands can be.
    fn commands_seen_running(&self, project: &str) -> Vec<(std::path::PathBuf, String)> {
        let Some(p) = self.projects.project(project) else {
            return Vec::new();
        };
        let mut seen = Vec::new();
        for record in &p.workspaces {
            for pane in &record.panes {
                let Some(command) = pane.restart_command() else {
                    continue;
                };
                if self.may_be_service(command) {
                    let dir = pane.cwd.as_ref().unwrap_or(&record.dir);
                    seen.push((dir.clone(), command.to_owned()));
                }
            }
        }
        seen
    }

    /// Run the command of the panel's row `item`, in a tab of the shown
    /// project in its repository's folder. The panel closes, to show it.
    pub(crate) fn run_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        // A run command: the flow daemon runs it, in its pane (ADR 0029).
        if let Some(id) = rows::run_command_of(project, &item) {
            let project = project.id.clone();
            self.close_project_settings();
            return self.run_start(&project, Some(id));
        }
        let Some((dir, command)) = rows::run_of(project, &item, self.settings_known().repos) else {
            return;
        };
        if self.workspaces.is_empty() {
            return self.show_warning("Open a workspace first, for the command's tab".into());
        }
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.then_sandbox = None;
        }
        self.close_project_settings();
        let w =
            (self.workspaces.iter().position(|ws| ws.dir == dir)).unwrap_or(self.active_workspace);
        self.new_tab_running(w, &dir, command);
    }

    /// The pages of `project`'s sandbox app were set: its running sandboxes
    /// open them from now, with no restart. Emptied, they open what their
    /// commands told of as they started.
    fn sandbox_pages_set(&mut self, project: &str) {
        let Some(w) = self.projects.project(project).map(|p| p.workflow.clone()) else {
            return;
        };
        for (slug, change) in rows::pages_changed(&self.view, project, &w) {
            let act = crate::flow::Act::Sandbox {
                change: Box::new(change),
            };
            if let Err(why) = self.flow_quiet(project, &slug, act) {
                tracing::warn!("the sandbox pages of {project}: {why}");
                return self.show_warning(rows::pages_kept(&why));
            }
        }
    }

    /// Look for the repositories of project `id`, off the event loop, for
    /// the panel's Repos section.
    fn find_settings_repos(&mut self, id: String) {
        let Some(project) = self.projects.project(&id) else {
            return;
        };
        let (dirs, ignore, bases) = crate::features::root_search(project);
        let search = rows::Search {
            dirs,
            others: self.projects.other_projects_dirs(&id),
            ignore,
            bases,
            seen: self.commands_seen_running(&id),
            run: project.workflow.run.clone(),
        };
        self.feature_work(None, move |_| crate::features::Done::SettingsRepos {
            result: search.look(),
            project: id,
        });
    }

    /// The repositories of `project` were looked for: dropped when its
    /// panel closed, as a new one looks again.
    pub(crate) fn settings_repos_found(&mut self, project: &str, result: Result<Look, String>) {
        if let Err(why) = &result {
            tracing::warn!("finding the repositories of {project}: {why}");
        }
        let panel = self.ui.overlays.project_settings.as_mut();
        if let Some(panel) = panel.filter(|p| p.project == project) {
            let failed = result.as_ref().err().cloned();
            panel.repos = Some(result);
            // What it was opened for shows no note saying so.
            if let Some(why) = failed
                && matches!(panel.sheet, Sheet::Section(REPOS) | Sheet::Repo(_))
            {
                self.show_error(format!("Couldn't find the repositories: {why}"));
            }
        }
        self.settle_settings_place();
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.at = None;
        }
    }

    /// Close the panel, what is typed in its field saved first; it stays
    /// open on what can't be.
    pub(crate) fn close_project_settings(&mut self) {
        if !self.save_project_field() {
            return;
        }
        let panel = self.ui.overlays.project_settings.take();
        self.refresh_pointer_focus();
        // What it was opened for goes on, if there is what to run.
        if let Some(panel) = panel
            && let Some(slug) = panel.then_sandbox
            && self.sandbox_has_commands(&panel.project, &slug)
        {
            self.ask_start_sandbox(&panel.project, &slug);
        }
    }

    /// Project `project`'s settings changed elsewhere: what the panel has
    /// open on a row of them is another's, maybe.
    pub(crate) fn settings_panel_stale(&mut self, project: &str) {
        let panel = self.ui.overlays.project_settings.as_mut();
        if let Some(panel) = panel.filter(|p| p.project == project) {
            panel.armed = None;
            self.close_menu();
            self.settings_shared_read();
        }
    }

    /// Set the open panel's project, unless it is the shown one, against
    /// its shared file again, as a page does (`shared_sync::beside`).
    pub(crate) fn settings_shared_read(&mut self) {
        let Some(panel) = self.ui.overlays.project_settings.as_ref() else {
            return;
        };
        let shown = self.project.as_deref() == Some(panel.project.as_str());
        let project = self.projects.project(&panel.project).filter(|_| !shown);
        let read = project.and_then(|p| crate::projects::shared_sync::beside(p, &self.settings.agent_config));
        let marks = read.and_then(Result::ok).map(|(_, sync)| sync.marks().to_vec());
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.shared = marks;
        }
    }

    /// The panel as the last frame drew it, while it is open.
    pub(crate) fn project_settings_drawn(&self) -> Option<&chrome::StatsLayout> {
        let drawn = self.chrome.drawn().settings.as_ref();
        drawn.filter(|_| self.ui.overlays.project_settings.is_some())
    }

    /// What the panel shows, while it is open.
    pub(crate) fn project_settings_view(&self) -> Option<StatsView> {
        let (name, rows) = self.settings_rows()?;
        let sheets = self.settings_sheets();
        Some(
            self.ui
                .overlays
                .project_settings
                .as_ref()?
                .view(&name, rows, &sheets),
        )
    }

    fn project_settings_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let page = self.settings_page();
        // Its project gone, nothing shows: any key closes it.
        let Some((_, rows)) = self.settings_rows() else {
            return Some(Outcome::Close);
        };
        let sheets = self.settings_sheets();
        let panel = self.ui.overlays.project_settings.as_mut()?;
        panel.key(mods, sym, typed, &rows, page, &sheets)
    }

    fn apply_project_settings(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Close => self.close_project_settings(),
            Outcome::Compare => self.compare_project_settings(),
            Outcome::Enter(item) => self.enter_project_setting(item),
            Outcome::Menu(item) => self.open_setting_menu(item),
            Outcome::Run(Item::Before) => {
                if let Some(id) = self.settings_project().map(|p| p.id.clone()) {
                    self.run_start_commands(&id);
                }
            }
            Outcome::Run(item) => self.run_project_setting(item),
            Outcome::Set(to) => {
                if let Some(project) = self.settings_project().map(|p| p.id.clone()) {
                    self.change_project_setting(Change {
                        project,
                        to,
                        reopen: false,
                    });
                }
            }
            // Only yours goes as the shared file has none of it.
            Outcome::Remove(Item::Shared(key)) => {
                if let Some(project) = self.settings_project().map(|p| p.id.clone()) {
                    self.take_shared_item(&project, Some(key));
                }
            }
            Outcome::Remove(item) => {
                if let Some(project) = self.settings_project()
                    && let Some(to) = rows::removed(project, &item)
                {
                    let project = project.id.clone();
                    self.change_project_setting(Change {
                        project,
                        to,
                        reopen: false,
                    });
                }
            }
            Outcome::Save => {
                self.save_project_field();
            }
        }
    }

    /// Show the open panel's project's shared file compared (see
    /// `shared_sync::compare`), once worked out off the event loop: without
    /// a file, what Share would write asks git each repository's origin.
    fn compare_project_settings(&mut self) {
        use calloop::channel;
        // The shown project's tabs as they are now go in its file.
        let shown = (self.ui.overlays.project_settings.as_ref())
            .is_some_and(|p| self.project.as_deref() == Some(p.project.as_str()));
        if shown && self.record_tabs() {
            self.projects.save();
        }
        let Some(project) = self.settings_project().cloned() else {
            return;
        };
        let agents = self.settings.agent_config.clone();
        let id = project.id.clone();
        let (tx, rx) = channel::channel::<super::Compared>();
        let inserted = self.loop_handle.insert_source(rx, move |event, _, state| {
            let channel::Event::Msg(compared) = event else {
                return;
            };
            if let Err(err) = &compared {
                tracing::warn!("comparing {id} with its shared file: {err}");
            }
            // Closed or on another project since: nothing to show it on.
            let panel = state.ui.overlays.project_settings.as_mut();
            if let Some(panel) = panel.filter(|p| p.project == id) {
                panel.show_compare(compared);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("comparing {}: {err}", project.id);
            return self.show_error(format!("Couldn't compare {}'s shared file", project.name));
        }
        std::thread::spawn(move || {
            // The loop is gone only as gerdr quits.
            let _ = tx.send(crate::projects::shared_sync::compare(&project, &agents));
        });
    }

    /// The open panel's project.
    fn settings_project(&self) -> Option<&super::super::Project> {
        let panel = self.ui.overlays.project_settings.as_ref()?;
        self.projects.project(&panel.project)
    }

    /// Change the row `item`: a switch turns, a line is edited in place,
    /// the rest is picked from its menu.
    fn enter_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        match item {
            Item::Stage(_)
            | Item::Repo(_)
            | Item::Base(_)
            | Item::AddLine(_)
            | Item::Ship
            | Item::Retro
            | Item::Shared(_)
            | Item::Share => self.open_setting_menu(item),
            Item::Heading | Item::Note => {}
            // A page found can be picked.
            Item::Page(None) if !self.settings_known().pages.is_empty() => {
                self.open_setting_menu(item)
            }
            Item::SameReviewer | Item::InFeatures(_) => {
                let w = &project.workflow;
                let to = match item {
                    Item::InFeatures(repo) => {
                        let out = w.ignore.contains(&repo);
                        Setting::Ignored(repo, !out)
                    }
                    _ => Setting::SameReviewer(!w.allow_same_reviewer),
                };
                let project = project.id.clone();
                self.change_project_setting(Change {
                    project,
                    to,
                    reopen: false,
                });
            }
            item => self.edit_project_setting(item),
        }
    }

    /// Edit the row `item` in place.
    pub(crate) fn edit_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        let Some(text) = rows::field_text(project, &item) else {
            if matches!(item, Item::Line(_, _, Some(_))) {
                self.show_warning(
                    "It takes several lines: edit it in the project's settings file".into(),
                );
            }
            return;
        };
        let at = self.settings_rows().and_then(|(_, rows)| {
            let at = rows.iter().position(|r| item.edits_at(&r.item))?;
            Some((at, rows.len()))
        });
        let page = self.settings_page();
        let Some(panel) = self.ui.overlays.project_settings.as_mut() else {
            return;
        };
        panel.searching = false;
        panel.focus = StatsFocus::List;
        if let Some((at, count)) = at {
            panel.settle(at, count, page);
            panel.edit = Some((item, TextField::from(text.clone())));
            panel.edit_was = text;
        }
    }

    /// Save what is typed in the panel's field and leave it: whether it
    /// was left. What can't be set is said, and stays to be put right.
    pub(crate) fn save_project_field(&mut self) -> bool {
        let panel = self.ui.overlays.project_settings.as_ref();
        let Some((item, text)) = panel
            .and_then(|p| p.edit.as_ref())
            .map(|(item, field)| (item.clone(), field.to_string()))
        else {
            return true;
        };
        let was = panel.map(|p| p.edit_was.clone());
        let to = match self.settings_project() {
            // Its row may be another's by now.
            Some(project) if rows::field_text(project, &item) != was => {
                Err("This setting changed elsewhere: press Esc to leave it".into())
            }
            Some(project) => rows::typed(project, &item, &text, &self.settings_known())
                .map(|to| to.map(|to| (project.id.clone(), to))),
            None => Ok(None),
        };
        let to = match to {
            Ok(to) => to,
            Err(why) => {
                self.show_error(why);
                return false;
            }
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.edit = None;
        }
        if let Some((project, to)) = to {
            self.change_project_setting(Change {
                project,
                to,
                reopen: false,
            });
        }
        true
    }

    /// Open the menu of the row `item`, under it.
    fn open_setting_menu(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        let items = rows::menu(project, &item, &self.settings_known());
        // Nothing to pick: its edit says why, if there is a why.
        if items.is_empty() {
            return self.edit_project_setting(item);
        }
        let anchor = self.settings_rows().and_then(|(_, rows)| {
            let i = rows.iter().position(|r| item.edits_at(&r.item))?;
            let layout = self.project_settings_drawn()?;
            // Under the box or the button it was opened with.
            let hover = self.ui.overlays.project_settings.as_ref()?.hover;
            let of = |spots: &[((usize, usize), chrome::Rect)]| {
                let at = |h| matches!(hover, Some(StatsHit::Button(r, k)) if r == i && (r, k) == h);
                (spots.iter()).find(|(at_, _)| at(*at_)).map(|(_, r)| *r)
            };
            let boxed = || {
                let cell = match (&item, item.of_stage()) {
                    // All of its settings: no one box's.
                    (Item::Stage(_), _) => return None,
                    (_, part) => part.map(|(_, cell)| cell),
                };
                let mut boxes = layout.controls.iter();
                (boxes.find(|((r, k), _)| *r == i && cell.is_none_or(|c| c == *k))).map(|(_, r)| *r)
            };
            let row = || layout.rows.iter().find(|(r, _)| *r == i).map(|(_, r)| *r);
            of(&layout.buttons).or_else(boxed).or_else(row)
        });
        let anchor = anchor.or_else(|| self.project_settings_drawn().map(|l| l.list));
        if let Some(anchor) = anchor {
            self.open_menu(MenuSpec { anchor, items });
        }
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.menu_of = Some(item);
        }
    }

    /// Make `change` to a project's settings, saved at once, with a toast
    /// saying so and offering it undone.
    pub(crate) fn change_project_setting(&mut self, change: Change) {
        let Change {
            project: id,
            to,
            reopen,
        } = change;
        if self.projects.file_changed(&id) {
            return self.toast_with(
                "The project file was edited outside gerdr: reload it to save here".into(),
                Level::Error,
                Some(("Reload".into(), MenuAction::ReloadProjects)),
            );
        }
        let Some(mut project) = self.projects.project(&id).cloned() else {
            return self.show_error(format!("There is no project {id}"));
        };
        let was = rows::current(&project, &to);
        if was == to {
            return;
        }
        rows::put(&mut project, to.clone());
        // Said once the flow daemon saved it (ADR 0036).
        match self.save_settings(&project) {
            Ok(true) => {}
            Ok(false) => return,
            Err(why) => return self.show_error(why),
        }
        if matches!(to, Setting::Pages(..)) {
            self.sandbox_pages_set(&id);
        }
        let undo = Change {
            project: id.clone(),
            to: was,
            reopen: false,
        };
        let undo = MenuAction::ProjectSetting(Box::new(undo));
        self.toast_with(rows::told(&to), Level::Success, Some(("Undo".into(), undo)));
        if reopen
            && let Some(panel) = self.ui.overlays.project_settings.as_ref()
            && let Setting::Skills(stage, _) = to
        {
            // The menu it was picked from.
            let alone = Item::Skills(stage);
            let item = match panel.menu_of.as_ref() == Some(&alone) {
                true => alone,
                false => Item::Stage(stage),
            };
            self.open_setting_menu(item);
        }
    }

    /// A left click while the panel is open.
    fn project_settings_click(&mut self, pos: Point<f64, Logical>) {
        let (Some(view), Some(layout)) = (
            self.project_settings_view(),
            self.project_settings_drawn().cloned(),
        ) else {
            return;
        };
        let hit = chrome::stats_hit(&view, &layout, pos);
        // A press in the field places its caret (see `field_spot`); one off
        // it leaves it, saved, but for a hint, which is its key.
        match hit {
            Some(StatsHit::Edit) => return,
            Some(StatsHit::Hint(_)) | None => {}
            Some(_) => {
                if !self.save_project_field() {
                    return;
                }
            }
        }
        let outcome = match hit {
            Some(StatsHit::Hint(i)) => {
                if let Some((keys, _)) = view.hints.get(i) {
                    self.press_hint(crate::overlay::Overlay::ProjectSettings, keys, pos);
                }
                return;
            }
            Some(hit) => {
                let page = self.settings_page();
                let Some((_, rows)) = self.settings_rows() else {
                    return;
                };
                let sheets = self.settings_sheets();
                let panel = self.ui.overlays.project_settings.as_mut();
                panel.and_then(|panel| panel.click(hit, &rows, page, &sheets))
            }
            None => match self.toast_press(pos) {
                Some(ToastHit::Action(action)) => {
                    self.menu_action(action);
                    None
                }
                Some(_) => None,
                None => Some(Outcome::Close),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_project_settings(outcome);
        }
    }

    /// The wheel or the touchpad moved the list.
    fn project_settings_scroll(&mut self, motion: crate::ui::scroll::Motion) {
        // Over the pages, theirs; the layout keeps them in their list.
        let pages = self.settings_sheets().len();
        let rail = self.project_settings_drawn();
        let rail = rail.and_then(|l| Some((l.rail_first?, pages.saturating_sub(l.tabs.1.len()))));
        let panel = self.ui.overlays.project_settings.as_ref();
        if let Some((first, last)) = rail
            && panel.is_some_and(|p| matches!(p.hover, Some(StatsHit::Tab(_))))
        {
            let by = self.motion_rows(motion, chrome::stats_row() as f64);
            if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
                panel.rail_first = Some(first.saturating_add_signed(by).min(last));
            }
            return;
        }
        let rows = self.motion_rows(motion, chrome::stats_row() as f64);
        let page = self.settings_page();
        let Some((_, all)) = self.settings_rows() else {
            return;
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.scroll_by(rows, panel.count(all.len()), page);
        }
    }

    /// Put the list where its scrollbar's thumb was dragged: `pos` rows
    /// (in pixels) down.
    pub(crate) fn project_settings_scroll_to(&mut self, pos: f64) {
        let page = self.settings_page();
        let Some((_, all)) = self.settings_rows() else {
            return;
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            let row = (pos / chrome::stats_row() as f64).round() as isize;
            let count = panel.count(all.len());
            panel.scroll_by(row - panel.first as isize, count, page);
        }
    }
}

impl crate::overlay::Popup for SettingsPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the project settings", crate::Action::ProjectSettings, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.project_settings.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.project_settings_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.project_settings_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        let (Some(view), Some(layout)) = (g.project_settings_view(), g.project_settings_drawn())
        else {
            return false;
        };
        control(&view, layout, pos)
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        let hit = (g.project_settings_view())
            .zip(g.project_settings_drawn())
            .and_then(|(view, layout)| chrome::stats_hit(&view, layout, pos));
        if let Some(panel) = g.ui.overlays.project_settings.as_mut() {
            panel.hover = hit;
        }
        None
    }

    fn unhover(&self, g: &mut Gerdr) {
        if let Some(panel) = g.ui.overlays.project_settings.as_mut() {
            panel.hover = None;
        }
    }

    fn scroll(&self, g: &mut Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.project_settings_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.project_settings_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_project_settings(outcome)
        }))
    }

    fn close(&self, g: &mut Gerdr) {
        g.close_project_settings();
    }

    // Over the others, it makes way for the panel asked for.
    fn makes_way(&self, g: &mut Gerdr, action: &crate::Action) {
        if crate::overlay::opens_panel(action) || *action == crate::Action::Tasks {
            g.close_project_settings();
        }
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::stats_field(
            &g.project_settings_view()?,
            g.project_settings_drawn()?,
            g.scale(),
        )
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        let panel = g.ui.overlays.project_settings.as_mut()?;
        match &mut panel.edit {
            Some((_, field)) => Some(field),
            None => Some(&mut panel.query),
        }
    }
}

/// Whether the pointer at `pos` is a hand over the panel.
pub(crate) fn control(
    view: &StatsView,
    layout: &chrome::StatsLayout,
    pos: Point<f64, Logical>,
) -> bool {
    matches!(
        chrome::stats_hit(view, layout, pos),
        Some(
            StatsHit::Tab(_)
                | StatsHit::Row(_)
                | StatsHit::Button(..)
                | StatsHit::Control(..)
                | StatsHit::Hint(_)
        )
    )
}
