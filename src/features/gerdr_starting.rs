//! `Gerdr`'s side of a feature being made (`starting`): its workspace and
//! page open at once, the work's news moves its steps on, and once its
//! worktrees are made the workspace becomes the feature's own, its page the
//! feature's in place. Stop, Retry and Discard act on it from its page, the
//! phone, or by closing its workspace.

use super::starting::{Act, Claimed, Starting, Step, Then, Work};
use super::*;
use crate::ui::toast::Level;

impl Gerdr {
    /// The workspace of feature `slug` being made, if it is open.
    pub(crate) fn starting_workspace(&self, slug: &str) -> Option<usize> {
        (self.workspaces.iter()).position(|ws| ws.starting.as_deref() == Some(slug))
    }

    /// Feature `slug`'s start began (`Effect::OpenStarting`): it goes back
    /// to the workspace shown now when it ends, and its own opens.
    pub(crate) fn open_starting(&mut self, project: &str, slug: &str, title: &str, focus: bool) {
        let back = (self.workspaces.get(self.active_workspace)).map(|ws| ws.record.clone());
        if let Some(back) = back {
            self.desktop.starting_back.insert(slug.to_owned(), back);
        }
        self.open_starting_workspace(project, slug, title, focus);
    }

    /// Open feature `slug`'s workspace, being made, on its Starting page: in
    /// the shown project only, as workspaces are its.
    fn open_starting_workspace(&mut self, project: &str, slug: &str, title: &str, focus: bool) {
        if self.project.as_deref() != Some(project) {
            return;
        }
        // Opened already, as the daemon's view came first: shown if asked.
        if let Some(w) = self.starting_workspace(slug) {
            if focus {
                self.switch_workspace(w);
                self.switch_tab(0);
                self.sync_feature_panel();
            }
            return;
        }
        // Its folder isn't there yet: where it is made, in the first
        // workspace's folder, till it is.
        let home = (self.projects.project(project))
            .and_then(|p| p.workspaces.first())
            .map(|w| w.dir.clone());
        let Some(home) = home else {
            return;
        };
        let dir = home.join(layout::FEATURES_DIR).join(slug);
        let mut ws = crate::Workspace::new(dir, crate::WorkspaceKind::Terminal);
        ws.name = title.to_owned();
        ws.starting = Some(slug.to_owned());
        // No record is kept of it till its folder is there; an id of its own
        // still, as closing marks its record, and one shared would mark the
        // next start's closing too.
        let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
            .map_or(0, |d| d.as_nanos());
        ws.record = format!("starting:{slug}:{n}");
        self.workspaces.push(ws);
        self.pin_feature_tabs();
        if focus {
            self.switch_workspace(self.workspaces.len() - 1);
            self.switch_tab(0);
        }
        self.sync_feature_panel();
    }

    /// The starts the flow daemon sent: one of the shown project begun
    /// elsewhere (another desktop, the phone, a web client) gets its
    /// workspace here too, behind what shows.
    pub(crate) fn starts_came(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let new: Vec<(String, String)> = (self.view.mirror.starting.iter())
            .filter(|((p, s), _)| *p == project && self.starting_workspace(s).is_none())
            .filter(|((p, s), _)| self.feature(p, s).is_none())
            .map(|((_, s), start)| (s.clone(), start.title.clone()))
            .collect();
        for (slug, title) in new {
            self.open_starting_workspace(&project, &slug, &title, false);
        }
        self.starts_cut_off(&project);
        // Made as its daemon was killed: no one said so.
        let made: Vec<String> = (self.workspaces.iter())
            .filter_map(|ws| ws.starting.clone())
            .filter(|s| self.view.starting(&project, s).is_none())
            .collect();
        for slug in made {
            self.starting_made(&project, &slug);
        }
    }

    /// Tell the user of each start of `project` found cut off, once: its
    /// page waits on them.
    fn starts_cut_off(&mut self, project: &str) {
        let cut: BTreeSet<(String, String)> = (self.view.mirror.starting.iter())
            .filter(|(_, s)| s.cut)
            .map(|(key, _)| key.clone())
            .collect();
        (self.desktop.cut_told).retain(|key| cut.contains(key));
        for (p, slug) in cut.into_iter().filter(|(p, _)| p == project) {
            let told = !(self.desktop.cut_told).insert((p.clone(), slug.clone()));
            if told || self.starting_shown(&slug) {
                continue;
            }
            let title = (self.view.starting(&p, &slug)).map_or(String::new(), |s| s.title.clone());
            let text = format!("Making \u{201c}{title}\u{201d} was cut off");
            let go = MenuAction::OpenStarting(p, slug);
            self.toast_with(text, Level::Warning, Some(("Show".into(), go)));
        }
    }

    /// Feature `old`'s start, begun before its slug was known (an issue's,
    /// before its dialog), goes on as feature `new` (`Effect::StartingRekeyed`).
    pub(crate) fn rekey_starting(&mut self, old: &str, new: &str, title: &str) {
        if let Some(back) = self.desktop.starting_back.remove(old) {
            self.desktop.starting_back.insert(new.to_owned(), back);
        }
        if let Some(w) = self.starting_workspace(old) {
            let ws = &mut self.workspaces[w];
            ws.starting = Some(new.to_owned());
            ws.name = title.to_owned();
            if let Some(dir) = ws.dir.parent().map(|p| p.join(new)) {
                ws.dir = dir;
            }
        }
        self.sync_feature_panel();
    }

    /// Show feature `slug`'s Starting page, or the feature once made.
    pub(crate) fn show_starting(&mut self, project: &str, slug: &str) {
        if self.feature(project, slug).is_some() {
            return self.open_feature(project, slug);
        }
        let Some(w) = self
            .starting_workspace(slug)
            .filter(|_| self.view.starting(project, slug).is_some())
        else {
            return self.show_warning("That feature is gone".into());
        };
        self.switch_workspace(w);
        self.switch_tab(0);
        self.sync_feature_panel();
    }

    /// Whether feature `slug`'s Starting page shows now.
    fn starting_shown(&self, slug: &str) -> bool {
        self.starting_workspace(slug).is_some_and(|w| {
            w == self.active_workspace && self.tab().is_some_and(crate::Tab::is_feature)
        })
    }

    /// Feature `slug` of `project` is made: its Starting workspace becomes
    /// its own, on its folder, and its page the feature's where it showed.
    /// Whether it showed: gerdr never takes the user back to it.
    pub(crate) fn starting_made(&mut self, project: &str, slug: &str) -> bool {
        let Some(w) = self.starting_workspace(slug) else {
            return false;
        };
        let shown = self.starting_shown(slug);
        let Some(f) = self.feature(project, slug) else {
            return false;
        };
        let (dir, title) = (f.dir.clone(), f.title.clone());
        let dir = dir.canonicalize().unwrap_or(dir);
        let kind = crate::WorkspaceKind::Terminal;
        let record = self.remember_workspace(&title, kind, &dir, None);
        let ws = &mut self.workspaces[w];
        ws.dir = dir;
        ws.name = title;
        ws.starting = None;
        ws.record = record;
        self.link_feature_docs();
        if shown {
            self.open_feature(project, slug);
        } else {
            self.sync_feature_panel();
        }
        shown
    }

    /// Feature `slug` was made and kept (`Effect::StartingMade`): its
    /// Starting page turns into its own where it shows, else a toast's Go
    /// takes the user there.
    pub(crate) fn feature_started(&mut self, project: &str, slug: &str, text: String) {
        if self.starting_made(project, slug) {
            self.show_success(text);
        } else {
            let go = MenuAction::OpenFeature(project.to_owned(), slug.to_owned());
            self.toast_with(text, Level::Success, Some(("Go".into(), go)));
        }
    }

    /// Feature `slug`'s start ended (`Effect::EndStarting`): its workspace
    /// goes, and the user is back on `back`'s if they were on its page.
    pub(crate) fn starting_ended(&mut self, slug: &str) {
        let back = self.desktop.starting_back.remove(slug);
        let back = back.as_deref();
        let shown = self.starting_shown(slug);
        if let Some(w) = self.starting_workspace(slug) {
            self.close_workspace_now(w);
        }
        let back = back.and_then(|r| self.workspaces.iter().position(|ws| ws.record == r));
        if shown && let Some(w) = back {
            self.switch_workspace(w);
        }
    }

    /// Making feature `slug` failed (`Effect::StartFailed`): behind, the
    /// user hears of it.
    pub(crate) fn start_failed(&mut self, project: &str, slug: &str) {
        if self.starting_shown(slug) {
            return;
        }
        let title = self.view.starting(project, slug).map(|s| s.title.clone());
        let text = format!(
            "Couldn't create \u{201c}{}\u{201d}",
            title.unwrap_or_default()
        );
        let go = MenuAction::OpenStarting(project.to_owned(), slug.to_owned());
        self.toast_with(text, Level::Error, Some(("Show".into(), go)));
    }

    /// Do `act` on feature `slug`'s start: Stop and Discard ask first.
    pub(crate) fn starting_act(&mut self, project: &str, slug: &str, act: Act) {
        let Some(s) = self.view.starting(project, slug) else {
            return;
        };
        let then = crate::ui::confirm::Then::EndStarting {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        match s.asks(act) {
            None => self.flow_act::<()>(project, slug, crate::flow::Act::Starting { act }),
            Some((title, body, go)) => self.ask(title, body, go, then),
        }
    }

    /// What the feature tab shows for feature `slug` being made.
    pub(crate) fn starting_view(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<chrome::FeatureTabView> {
        Some(self.view.starting(project, slug)?.view(Instant::now()))
    }

    /// The Starting page shown, if the feature tab shows one: its project
    /// and slug.
    fn starting_on_tab(&self) -> Option<(String, String)> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        self.view.starting(&panel.project, &panel.slug)?;
        Some((panel.project.clone(), panel.slug.clone()))
    }

    /// A key on a Starting page: Enter retries, Ctrl+Shift+Q stops or
    /// discards. Whether it was the page's; Esc does nothing there.
    pub(crate) fn starting_key(
        &mut self,
        mods: &smithay::input::keyboard::ModifiersState,
        sym: smithay::input::keyboard::Keysym,
    ) -> Option<Option<(String, String, Act)>> {
        use smithay::input::keyboard::Keysym;
        let (project, slug) = self.starting_on_tab()?;
        let s = self.view.starting(&project, &slug)?;
        let plain = !mods.ctrl && !mods.alt && !mods.shift && !mods.logo;
        let stop = mods.ctrl && mods.shift && !mods.alt && matches!(sym, Keysym::q | Keysym::Q);
        let act = match sym {
            Keysym::Return | Keysym::KP_Enter if plain => s.act_of(true),
            _ if stop => s.act_of(false),
            _ => None,
        };
        Some(act.map(|a| (project, slug, a)))
    }

    /// A press on a Starting page's button. Whether it was on one.
    pub(crate) fn starting_press(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some((project, slug)) = self.starting_on_tab() else {
            return false;
        };
        let hit = self.feature_tab_drawn().and_then(|(view, layout)| {
            let (pos, view) = (pos.to_i32_round(), &view);
            layout.hit(view, pos)
        });
        if let Some(chrome::FeatureTabHit::PageButton(i)) = hit
            && let Some(act) = self
                .view
                .starting(&project, &slug)
                .and_then(|s| s.acts().get(i).copied())
        {
            self.starting_act(&project, &slug, act);
        }
        true
    }
}

impl crate::flow::engine::Engine {
    pub(super) fn starting_mut(&mut self, project: &str, slug: &str) -> Option<&mut Starting> {
        (self.jobs.starting).get_mut(&(project.to_owned(), slug.to_owned()))
    }

    /// Begin a start of feature `slug` of `project` named `title`, its first
    /// step `steps`' first: its workspace opens on its Starting page, shown
    /// when `focus`, else behind what shows.
    pub(crate) fn begin_starting(
        &mut self,
        project: &str,
        slug: &str,
        title: &str,
        steps: &[Step],
        then: Then,
        focus: bool,
    ) {
        let starting = Starting::new(title.to_owned(), steps, then, Instant::now());
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.starting.insert(key, starting);
        self.publish();
        self.out.push(crate::flow::engine::Effect::OpenStarting {
            project: project.to_owned(),
            slug: slug.to_owned(),
            title: title.to_owned(),
            focus,
        });
    }

    /// Feature `slug`'s start ends, nothing made kept: its page and
    /// workspace go, an issue taken goes back, and the user is back where
    /// they started it from if they were on it.
    fn end_starting(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let Some(s) = self.jobs.starting.remove(&key) else {
            return;
        };
        self.publish();
        if let Some(c) = s.claimed {
            self.give_issue_back(c);
        }
        self.out.push(crate::flow::engine::Effect::EndStarting {
            slug: slug.to_owned(),
        });
        let ended = match s.failed {
            Some(_) => "Discarded",
            None => "Stopped making",
        };
        self.show_success(format!("{ended} \u{201c}{}\u{201d}", s.title));
    }

    /// Git waits for `what` for a start, or goes on ("").
    pub(crate) fn starting_waits(&mut self, project: &str, slug: &str, what: String) {
        if let Some(s) = self.starting_mut(project, slug) {
            s.wait(what, Instant::now());
        }
    }

    /// A start begins the worktree of repository `repo`.
    pub(crate) fn starting_repo(&mut self, project: &str, slug: &str, repo: &str) {
        if let Some(s) = self.starting_mut(project, slug) {
            s.repo(repo, Instant::now());
        }
    }

    /// Give back issue `c` taken for a start, off the thread.
    fn give_issue_back(&mut self, c: Claimed) {
        let linear = self.view.linear.clone();
        self.feature_work(None, move |_| Done::GivenBack {
            result: super::from_issue::give_back(&c, linear.as_ref()),
            key: c.issue.key.clone(),
        });
    }

    /// An issue taken for a start went back, or not: then it stays taken.
    pub(crate) fn given_back(&mut self, key: &str, result: Result<(), String>) {
        if let Err(why) = result {
            tracing::warn!("giving {key} back: {why}");
            self.show_error(format!("Couldn't give {key} back, it stays yours: {why}"));
        }
    }

    /// Read and take `issue` off the thread for feature `slug`'s start.
    fn read_issue_for(&mut self, project: &str, slug: &str, issue: crate::inbox::issues::Issue) {
        let Some(home) = self
            .starting_mut(project, slug)
            .and_then(|s| s.from.clone())
        else {
            return;
        };
        let linear = self.view.linear.clone();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Create,
            repo: None,
            what: format!("Reading {}", issue.key),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let result = super::from_issue::take(&home, &issue, linear.as_ref());
            Done::IssueTaken {
                project,
                slug,
                from: Some(home),
                issue: Box::new(issue),
                result,
            }
        });
    }

    /// Run `work` making feature `busy.slug`'s worktrees, its Starting page
    /// following it: begun now unless an issue's start began it already.
    pub(crate) fn start_making(
        &mut self,
        busy: Busy,
        title: &str,
        then: Then,
        focus: bool,
        work: Work,
    ) {
        let (project, slug) = (busy.project.clone(), busy.slug.clone());
        match self.starting_mut(&project, &slug) {
            Some(s) => {
                s.then = then;
                s.title = title.to_owned();
                // Cut off at its dialog, sent after all.
                if s.failed.is_some() {
                    s.work = Some(work.clone());
                    s.retry(Instant::now());
                }
            }
            None => self.begin_starting(&project, &slug, title, &[Step::Worktrees], then, focus),
        }
        if let Some(s) = self.starting_mut(&project, &slug) {
            s.work = Some(work.clone());
        }
        self.run_start(busy, title.to_owned(), work);
    }

    /// Run `work` off the thread for feature `busy.slug`'s start, its file
    /// noting each worktree it begins.
    fn run_start(&mut self, busy: Busy, title: String, work: Work) {
        let files = self.jobs.start_files.clone();
        let (project, slug) = (busy.project.clone(), busy.slug.clone());
        self.feature_work(Some(busy), move |_| {
            let run = || work.run(&project, &title, &slug);
            match &files {
                Some(files) => files.making(&project, &slug, run),
                None => run(),
            }
        });
    }

    /// Keep each start on disk as it stands now, before its work begins.
    pub(crate) fn keep_starts(&mut self) {
        let Some(files) = &self.jobs.start_files else {
            return;
        };
        for (key, s) in &self.jobs.starting {
            if self.jobs.starts_kept.get(key) != Some(s) {
                files.keep(&key.0, &key.1, s);
                self.jobs.starts_kept.insert(key.clone(), s.clone());
            }
        }
    }

    /// Drop the files of the starts that are over: once what they came to
    /// is saved.
    pub(crate) fn drop_starts(&mut self) {
        let Some(files) = &self.jobs.start_files else {
            return;
        };
        let starting = &self.jobs.starting;
        self.jobs.starts_kept.retain(|key, _| {
            let on = starting.contains_key(key);
            if !on {
                files.remove(&key.0, &key.1);
            }
            on
        });
    }

    /// Bring back the starts a flow daemon killed in the middle of them
    /// left: cut off, to continue or discard. One that had failed is as it
    /// was; one being stopped goes on to its end.
    pub(crate) fn resume_starts(&mut self) {
        let Some(files) = &self.jobs.start_files else {
            return;
        };
        for ((project, slug), kept) in files.left() {
            let mut s = kept.start;
            (self.jobs.starts_kept).insert((project.clone(), slug.clone()), s.clone());
            let stopping = std::mem::take(&mut s.stopping);
            if s.failed.is_none() {
                s.cut_off("gerdr's flow daemon stopped while it was being made");
            }
            tracing::info!("flow: the start of {project}/{slug} was cut off");
            (self.jobs.starting).insert((project.clone(), slug.clone()), s);
            if stopping {
                self.stop_starting(&project, &slug);
            }
        }
        self.publish();
    }

    /// No desktop is there: the starts waiting for their new feature
    /// dialog are cut off, as it closed with the desktop.
    pub(crate) fn cut_starts_at_dialog(&mut self) {
        for s in self.jobs.starting.values_mut().filter(|s| s.at_dialog()) {
            s.cut_off("gerdr closed before its new feature dialog was sent");
        }
    }

    /// Take down what feature `slug`'s start made (`made`, once made, and
    /// what its file says it began) off the thread; it ends once that is
    /// gone, at once with nothing to take down.
    fn undo_starting(&mut self, project: &str, slug: &str, made: Option<SpanMade>) {
        let files = self.jobs.start_files.clone();
        let left = (files.as_ref()).is_some_and(|f| f.has_left(project, slug));
        if made.is_none() && !left {
            return self.end_starting(project, slug);
        }
        if let Some(s) = self.starting_mut(project, slug) {
            s.stopping = true;
        }
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(None, move |_| {
            if let Some((home, links)) = made {
                layout::undo_created(&slug, &home);
                for (_, made) in &links {
                    layout::undo_created(&slug, made);
                }
            }
            let all = files.is_none_or(|f| f.take_down(&project, &slug));
            Done::Undone { project, slug, all }
        });
    }

    /// What feature `slug`'s start made was taken down, `all` of it or not:
    /// it is over.
    pub(crate) fn starting_undone(&mut self, project: &str, slug: &str, all: bool) {
        let title = self.starting_mut(project, slug).map(|s| s.title.clone());
        self.end_starting(project, slug);
        if let Some(title) = title.filter(|_| !all) {
            self.show_warning(format!(
                "Some of what was made of \u{201c}{title}\u{201d} is left: the log says what"
            ));
        }
    }

    /// A start's issue was read and taken, or not: its page says so, and on
    /// with the dialog. Whether it goes on.
    pub(crate) fn starting_read(
        &mut self,
        project: &str,
        slug: &str,
        title: &str,
        claimed: Option<Claimed>,
        failed: Option<String>,
    ) -> bool {
        let Some(s) = self.starting_mut(project, slug) else {
            // Discarded meanwhile: what was taken goes back.
            if let Some(c) = claimed {
                self.give_issue_back(c);
            }
            return false;
        };
        // Read again, it is ours already: how it stood first is kept.
        s.claimed = s.claimed.take().or(claimed);
        if let Some(why) = failed {
            match s.stopping {
                true => self.end_starting(project, slug),
                false => s.fail(why),
            }
            return false;
        }
        s.title = title.to_owned();
        s.end(Step::ReadIssue, Instant::now());
        if s.stopping {
            self.end_starting(project, slug);
            return false;
        }
        self.out.push(crate::flow::engine::Effect::StartingRenamed {
            slug: slug.to_owned(),
            title: title.to_owned(),
        });
        true
    }

    /// A start's worktrees were made, or not: what follows, once they were
    /// and it goes on. On a failure its page says why; stopped, all made
    /// goes and so does the page.
    pub(crate) fn starting_created(
        &mut self,
        project: &str,
        slug: &str,
        result: &layout::Spanning,
    ) -> Option<Then> {
        let s = self.starting_mut(project, slug)?;
        if s.stopping {
            self.undo_starting(project, slug, result.as_ref().ok().cloned());
            return None;
        }
        if let Err(why) = result {
            tracing::warn!("creating feature {project}/{slug}: {why}");
            s.fail(why.clone());
            self.out.push(crate::flow::engine::Effect::StartFailed {
                project: project.to_owned(),
                slug: slug.to_owned(),
            });
            return None;
        }
        s.made(Instant::now());
        let s = (self.jobs.starting).remove(&(project.to_owned(), slug.to_owned()))?;
        self.publish();
        Some(s.then)
    }

    /// Run feature `slug`'s start again from its failed step.
    pub(crate) fn retry_starting(&mut self, project: &str, slug: &str) {
        let Some(s) = self.starting_mut(project, slug) else {
            return;
        };
        // Pressed twice, or as it is taken down.
        if s.failed.is_none() || s.stopping {
            return;
        }
        s.retry(Instant::now());
        let title = s.title.clone();
        let Some(work) = s.work.clone() else {
            // An issue's read failed: read again.
            let Some(issue) = s.issue.clone() else {
                return;
            };
            return self.read_issue_for(project, slug, issue);
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Create,
            repo: None,
            what: format!("Creating \u{201c}{title}\u{201d}"),
        };
        self.run_start(busy, title, work);
    }

    /// Stop or discard feature `slug`'s start, as asked: what runs ends
    /// first, at the end of its step.
    pub(crate) fn stop_starting(&mut self, project: &str, slug: &str) {
        let busy = (self.jobs.running.busy.iter())
            .any(|b| b.project == project && b.slug == slug && b.job == Job::Create);
        let Some(s) = self.starting_mut(project, slug) else {
            return;
        };
        // Asked already, and on its way.
        if s.stopping {
            return;
        }
        if busy && s.failed.is_none() {
            s.stopping = true;
            return;
        }
        self.undo_starting(project, slug, None);
    }

    /// An issue's start: its page opens at once on its key, and the issue
    /// is read and taken off the thread.
    pub(crate) fn start_from_issue(
        &mut self,
        project: String,
        from: Option<PathBuf>,
        issue: crate::inbox::issues::Issue,
        web: Option<Box<starting::WebIssue>>,
    ) -> String {
        let slug = self.new_feature_slug(&project, &issue.key);
        let steps = [Step::ReadIssue, Step::Worktrees];
        self.begin_starting(&project, &slug, &issue.key, &steps, Then::Plain, true);
        if let Some(s) = self.starting_mut(&project, &slug) {
            s.from = from;
            s.issue = Some(issue.clone());
            s.web = web;
        }
        self.read_issue_for(&project, &slug, issue);
        slug
    }

    /// Make a new feature of `project` titled `title` with `work`
    /// (`Act::MakeFeature`): its start begins, or goes on as the one begun
    /// as `was` (an issue's, before its dialog). Its slug, or none when one
    /// of that title is being made already.
    pub(crate) fn make_feature(
        &mut self,
        project: &str,
        title: &str,
        (then, focus): (Then, bool),
        work: Work,
        was: Option<&str>,
    ) -> Option<String> {
        let slug = self.new_feature_slug(project, title);
        let key = (project.to_owned(), slug.clone());
        if was != Some(slug.as_str()) && self.jobs.starting.contains_key(&key) {
            self.show_warning(format!("\u{201c}{title}\u{201d} is being made already"));
            return None;
        }
        if let Some(old) = was.filter(|old| *old != slug)
            && let Some(s) = (self.jobs.starting).remove(&(project.to_owned(), old.to_owned()))
        {
            self.jobs.starting.insert(key, s);
            self.out.push(crate::flow::engine::Effect::StartingRekeyed {
                project: project.to_owned(),
                old: old.to_owned(),
                new: slug.clone(),
                title: title.to_owned(),
            });
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.clone(),
            job: Job::Create,
            repo: None,
            what: format!("Creating \u{201c}{title}\u{201d}"),
        };
        self.start_making(busy, title, then, focus, work);
        self.publish();
        Some(slug)
    }

    /// Do `act` on feature `slug`'s start, asked already: Stop and Discard
    /// end it.
    pub(crate) fn starting_act(&mut self, project: &str, slug: &str, act: Act) {
        match act {
            Act::Retry | Act::Continue => self.retry_starting(project, slug),
            Act::Stop | Act::Discard => self.stop_starting(project, slug),
        }
    }

    /// Feature `slug`'s worktrees were made, or not (`Done::Created`): kept
    /// and set up, and what its start was for follows; the desktops turn its
    /// Starting page into its own.
    pub(crate) fn feature_made(
        &mut self,
        project: String,
        title: String,
        slug: String,
        root: layout::Root,
        result: layout::Spanning,
    ) {
        // Failed or stopped, its Starting page says so and nothing follows.
        let Some(then) = self.starting_created(&project, &slug, &result) else {
            return;
        };
        let (created, linked) = match result {
            Ok(made) => made,
            Err(why) => {
                tracing::warn!("creating feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't create \u{201c}{title}\u{201d}: {why}"));
            }
        };
        let seeded = match &then {
            // A run's proposal brings the skills it was written by.
            // A web client's start from an issue keeps it, as a seeded one does.
            Then::Phone {
                issue: Some(issue), ..
            } => super::gerdr_dialog::Seeded {
                from: Some(issue.key.clone()),
                issue: Some(issue.clone()),
                skills: Vec::new(),
            },
            Then::Seeded(seed) => super::gerdr_dialog::Seeded {
                from: Some(seed.from.clone()),
                issue: seed.issue.clone(),
                skills: (seed.run.and_then(|(id, _)| super::project_run::load(id)))
                    .map(|run| run.kind.kept())
                    .unwrap_or_default(),
            },
            _ => Default::default(),
        };
        let mut ignores = created.ignores.clone();
        ignores.extend(linked.iter().flat_map(|(_, c)| c.ignores.iter().cloned()));
        let text = created_text(&title, &root.path, &ignores);
        let new = super::gerdr_dialog::NewFeature {
            title: title.clone(),
            root: root.path,
            multi: root.multi,
            created,
            linked,
            seeded,
        };
        if !self.create_feature(&project, &slug, new) {
            return;
        }
        self.out.push(crate::flow::engine::Effect::StartingMade {
            project: project.clone(),
            slug: slug.clone(),
            text,
        });
        self.start_setup_of(&project, &slug, None);
        self.refresh_feature_graphs(&project, &slug, true);
        match then {
            Then::Retro(from) => self.retro_created(from, project, title, slug),
            // The phone's: its Discover agent starts on what it gave.
            Then::Phone { idea, agent, .. } => {
                let idea = idea.trim();
                if !idea.is_empty() {
                    let path = store::dir(None, &project, &slug).join(feature::artifacts::IDEA);
                    if let Err(err) = std::fs::write(&path, format!("{idea}\n")) {
                        tracing::warn!("writing {}: {err}", path.display());
                        self.show_error(format!("Couldn't keep what it is for: {err}"));
                    }
                }
                if let Some(name) = agent {
                    self.pick_stage_agent(&project, &slug, Stage::Discover, Some(name));
                }
                self.start_stage_agent_now(&project, &slug, Stage::Discover, false);
            }
            // A seeded dialog's: a desktop goes on with it, asking for
            // skills where they lack.
            Then::Seeded(seed) => self.out.push(crate::flow::engine::Effect::SeededMade {
                project,
                slug,
                seed,
            }),
            Then::Plain => {}
        }
    }
}

/// What a stopped start made: its home folder and linked ones.
type SpanMade = (Created, Vec<(feature::Link, Created)>);

impl crate::flow::view::View {
    /// Feature `slug` of `project`, being made, if it is.
    pub(crate) fn starting(&self, project: &str, slug: &str) -> Option<&Starting> {
        (self.mirror.starting.iter())
            .find(|((p, s), _)| p == project && s == slug)
            .map(|(_, s)| s)
    }
}
