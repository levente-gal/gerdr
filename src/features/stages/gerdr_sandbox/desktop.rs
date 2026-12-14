//! What a gerdr with a window adds to `gerdr_sandbox`.

use super::*;
use crate::{Gerdr, projects::settings_panel::List, ui::menu::MenuAction};

impl Gerdr {
    /// Have the flow daemon do `act` to feature `slug`'s sandbox.
    pub(crate) fn sandbox_act(&mut self, project: &str, slug: &str, act: SandboxAct) {
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::SandboxRun {
                run: act,
                by_agent: false,
            },
        );
    }
}

impl Gerdr {
    /// The sandbox running for a page `command` opened from folder `dir`: the
    /// namespace to open it in and the browser profile for it.
    pub(crate) fn sandbox_for(&self, command: &str, dir: &Path) -> Option<(i32, PathBuf)> {
        if !is_local_page(command) {
            return None;
        }
        let same = |a: &Path, b: &Path| {
            a == b || crate::sys::fs::canonical(a).ok() == crate::sys::fs::canonical(b).ok()
        };
        // Seen from a machine that runs it for another's feature, it is here too.
        let feature = (self.view.features.all.values().flatten())
            .chain(self.view.features.viewed.values().flatten())
            .find(|f| {
                same(&f.dir, dir)
                    && (f.sandbox.as_ref())
                        .is_some_and(|run| !run.on_another_machine() && run.alive())
            })?;
        let holder = feature.sandbox.as_ref()?.holder.as_ref()?.pid;
        let home = crate::home_dir()?;
        let profile =
            crate::panes::launch::sandbox_profiles(&home, &feature.project, &feature.slug);
        Some((holder, profile))
    }

    /// Whether `feature`'s sandbox can start now; if not, the user hears why.
    /// With no run commands the dialog for them opens: nothing would run.
    fn can_start_sandbox(&mut self, feature: &Feature) -> bool {
        let key = (feature.project.clone(), feature.slug.clone());
        let stopping = self.view.mirror.sandbox_stops.contains(&key);
        let runs = self.projects.workflows(feature, |w| w.run.clone());
        match sandbox_start_refusal(feature, stopping, has_commands(&runs)) {
            None => return true,
            Some(why @ (StartRefusal::Busy | StartRefusal::Running)) => {
                self.show_warning(start_refusal_text(why, &feature.title));
            }
            Some(StartRefusal::NoCommands) => {
                self.show_warning(start_refusal_text(StartRefusal::NoCommands, &feature.title));
                let run = Place::Lines(List::Run);
                self.open_project_commands(&key.0, Some(&key.1), run);
                self.sandbox_after_settings(&key.1);
            }
        }
        false
    }

    /// Whether feature `slug`'s sandbox has commands to run.
    pub(crate) fn sandbox_has_commands(&self, project: &str, slug: &str) -> bool {
        self.feature(project, slug)
            .is_some_and(|f| has_commands(&self.projects.workflows(f, |w| w.run.clone())))
    }

    /// Start feature `slug`'s sandbox, asking for its commands, once what it
    /// needs here (pasta, Docker or Podman with compose) is there: missing,
    /// that is said before any command is asked for. One on another machine
    /// finds out there.
    pub(crate) fn ask_start_sandbox(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let here = match &feature.sandbox {
            Some(run) => run.machine.is_none(),
            None => matches!(
                (self.view).place_shown(project, slug, Stage::ManualTest),
                Placed::Here
            ),
        };
        let busy_now = self.busy_with(project, slug, Job::Sandbox).is_some();
        if !here || busy_now {
            return self.ask_sandbox_commands(project, slug, &BTreeMap::new());
        }
        let outside: BTreeSet<PathBuf> = (self.sandbox_lines(&feature).into_iter())
            .filter(|line| !line.held)
            .map(|line| line.dir)
            .collect();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Sandbox,
            repo: None,
            what: format!(
                "Checking what the sandbox of \u{201c}{}\u{201d} needs",
                feature.title
            ),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let missing = sandbox_run::tools_missing(&Host::Here)
                .or_else(|| sandbox_run::engines(&Host::Here).err());
            // None on a detached HEAD.
            let branch = |dir: &Path| {
                crate::git::runner::read(dir, &["symbolic-ref", "-q", "--short", "HEAD"])
            };
            let branches = (outside.into_iter())
                .filter_map(|dir| branch(&dir).map(|b| (dir, b.trim().to_owned())))
                .collect();
            Done::SandboxTools {
                project,
                slug,
                missing,
                branches,
            }
        });
    }

    /// What feature `slug`'s sandbox needs here was looked for: missing, it
    /// says so and stays on the problems list until a later look finds it;
    /// there, its commands are asked for.
    pub(crate) fn sandbox_tools_found(
        &mut self,
        project: &str,
        slug: &str,
        missing: Option<String>,
        branches: &BTreeMap<PathBuf, String>,
    ) {
        let title = (self.feature(project, slug)).map_or_else(String::new, |f| f.title.clone());
        let Some(why) = missing else {
            crate::problems::clear(TOOLS_PROBLEMS);
            return self.ask_sandbox_commands(project, slug, branches);
        };
        let text = failed_text(&title, &why);
        crate::problems::report(TOOLS_PROBLEMS, text.clone());
        self.show_error(text);
    }

    /// The commands `feature`'s sandbox can run. What runs first is listed
    /// first, as it runs.
    fn sandbox_lines(&self, feature: &Feature) -> Vec<SandboxLine> {
        let prepares = self.projects.workflows(feature, |w| w.prepare.clone());
        let runs = self.projects.workflows(feature, |w| w.run.clone());
        let mut lines = lines_of(feature, &prepares, true);
        lines.extend(lines_of(feature, &runs, false));
        lines
    }

    /// Ask which commands feature `slug`'s sandbox runs, then start it, saying
    /// which of `branches` each main worktree is on.
    pub(crate) fn ask_sandbox_commands(
        &mut self,
        project: &str,
        slug: &str,
        branches: &BTreeMap<PathBuf, String>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if !self.can_start_sandbox(&feature) {
            return;
        }
        let mut lines = self.sandbox_lines(&feature);
        for line in lines.iter_mut().filter(|line| !line.held) {
            line.branch = branches.get(&line.dir).cloned();
        }
        if lines.is_empty() {
            return self.sandbox_act(project, slug, SandboxAct::Start);
        }
        self.open_sandbox_picks(project, slug, lines);
    }

    /// The commands of feature `slug`'s sandbox were checked or not: keep
    /// that with the feature, and start it. A pick of a command not listed
    /// now stays: that command may come back.
    pub(crate) fn sandbox_picked(
        &mut self,
        project: &str,
        slug: &str,
        picks: &[(SandboxLine, bool)],
    ) {
        let picks = (picks.iter())
            .map(|(line, on)| (line.repo.clone(), line.words.clone(), *on))
            .collect();
        self.sandbox_change::<()>(project, slug, SandboxChange::Picked { picks });
        self.sandbox_act(project, slug, SandboxAct::Start);
    }

    /// Open page `page` of the sandbox's app (see `SandboxRun::pages`), in the
    /// feature's workspace. `None` opens the one after the last opened.
    pub(crate) fn open_sandbox_app(&mut self, project: &str, slug: &str, page: Option<usize>) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let key = (project.to_owned(), slug.to_owned());
        let count = (feature.sandbox.as_ref()).map_or(0, |run| run.pages.len());
        let page = page.unwrap_or_else(|| {
            let last = self.desktop.sandbox_pages.get(&key).copied();
            last.map_or(1, |last| last + 1) % count.max(1)
        });
        let run = feature.sandbox.clone();
        self.desktop.sandbox_pages.insert(key, page);
        if let Some(id) = (run.as_ref()).and_then(|run| run.machine.clone()) {
            return self.open_seen_sandbox_app(project, slug, &id, page);
        }
        let Some(run) = run.filter(SandboxRun::alive) else {
            return self.show_warning("The sandbox isn't running".into());
        };
        let ports = run.listening();
        match sandbox_url(&run, page, &ports, self.set_sandbox_url(project).as_deref()) {
            Some(url) => {
                self.sandbox_shown(project, slug);
                self.open_feature_page(project, slug, url);
            }
            None => self.warn_nothing_listens(project, slug, &run, page),
        }
    }

    /// Say nothing listens yet for page `page` of the app of `slug`'s sandbox
    /// `run`, offering to set where its pages are, should gerdr guess wrong.
    pub(crate) fn warn_nothing_listens(
        &mut self,
        project: &str,
        slug: &str,
        run: &SandboxRun,
        page: usize,
    ) {
        let edit = MenuAction::EditCommands {
            project: project.to_owned(),
            slug: Some(slug.to_owned()),
            to: Place::Pages,
        };
        self.toast_with(
            nothing_listens(run, page),
            crate::ui::toast::Level::Warning,
            Some(("Edit pages".to_owned(), edit)),
        );
    }

    /// The page the settings of `project` name for its sandbox's app.
    pub(crate) fn set_sandbox_url(&self, project: &str) -> Option<String> {
        (self.projects.project(project)).and_then(|p| p.workflow.sandbox_url.clone())
    }

    fn ask_sandbox(
        &mut self,
        title: String,
        body: String,
        go: &'static str,
        project: &str,
        slug: &str,
        what: StopFor,
    ) {
        let then = crate::ui::confirm::Then::StopSandbox {
            project: project.to_owned(),
            slug: slug.to_owned(),
            what,
        };
        self.ask(title, body, go, then);
    }

    /// Ask before removing what sandboxes of gone features left.
    pub(crate) fn ask_remove_sandbox_leftovers(&mut self, stacks: Vec<LeftStack>) {
        let mut body = format!(
            "{}\nTheir containers and data are lost.",
            self.left_stacks_text(&stacks, "\n")
        );
        if stacks.iter().any(|left| left.from.is_some()) {
            body.push_str(
                "\nAnother gerdr started it: if that gerdr still uses it, its sandbox is gone.",
            );
        }
        self.ask(
            "Remove what these sandboxes left?".into(),
            body,
            "Remove",
            crate::ui::confirm::Then::RemoveSandboxLeftovers(stacks),
        );
    }

    /// The Stop button: stops at once what is still starting, else asks, as
    /// it ends what runs.
    pub(crate) fn ask_stop_sandbox(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        if self.view.mirror.sandbox_stops.contains(&key) {
            let act = SandboxAct::Stop {
                what: StopFor::Stop,
            };
            return self.sandbox_act(project, slug, act);
        }
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let (question, body, go) = stop_words(StopFor::Stop, &title);
        self.ask_sandbox(question, body, go, project, slug, StopFor::Stop);
    }

    /// The Reset data button: all that was done on the copy goes.
    pub(crate) fn ask_reset_sandbox(&mut self, project: &str, slug: &str) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let (question, body, go) = stop_words(StopFor::Reset, &title);
        self.ask_sandbox(question, body, go, project, slug, StopFor::Reset);
    }

    /// The Remove button: its containers and data go.
    /// Have an agent of feature `slug`'s own fix what failed its sandbox's
    /// Prepare step (see the flow's own): its tab opens in the feature's
    /// workspace.
    pub(crate) fn fix_sandbox(&mut self, project: &str, slug: &str) {
        if self.ensure_feature_workspace(project, slug).is_none() {
            return;
        }
        self.sandbox_act(project, slug, SandboxAct::Fix);
    }

    pub(crate) fn ask_remove_sandbox(&mut self, project: &str, slug: &str) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let (question, body, go) = stop_words(StopFor::Remove, &title);
        self.ask_sandbox(question, body, go, project, slug, StopFor::Remove);
    }

    /// Look for containers of sandboxes whose feature is gone, off the thread.
    pub(crate) fn look_for_sandbox_leftovers(&mut self) {
        self.report_left_there();
        // A gerdr that died copying left main's containers paused.
        let paused_in = (self.view.features.all.values().flatten())
            .filter(|f| (f.sandbox.as_ref()).is_none_or(|run| run.machine.is_none()))
            .map(|f| sandbox_dir(&f.project, &f.slug))
            .collect();
        self.look_for_left(None, Host::Here, paused_in);
    }

    /// Machine `id` is back: look there too.
    pub(crate) fn look_for_sandbox_leftovers_there(&mut self, id: &str) {
        if let Some(work) = self.work_of(id) {
            let host = Host::There(work.reach());
            self.look_for_left(Some(id.to_owned()), host, Vec::new());
        }
    }

    fn look_for_left(&mut self, machine: Option<String>, host: Host, paused_in: Vec<PathBuf>) {
        // A gerdr connected here answers for its own sandboxes.
        let up: Vec<String> = (self.machines.links.values())
            .filter_map(|link| link.work.as_ref().map(|work| work.id.clone()))
            .collect();
        let gerdr_there = (machine.as_deref())
            .and_then(|id| self.work_of(id))
            .map(|work| format!("{}/gerdr", work.info.site.data));
        self.feature_work(None, move |_| {
            let still_paused: Vec<String> = (paused_in.iter())
                .filter_map(|dir| sandbox_run::unpause_left(&host, dir).err())
                .collect();
            let never = AtomicBool::new(false);
            let found = sandbox_run::labelled(&host, &never).unwrap_or_else(|why| {
                // Mostly neither Docker nor Podman running: nothing to say to
                // one who uses neither.
                tracing::debug!("looking for sandboxes left behind: {why}");
                Vec::new()
            });
            // Not knowing who was there lately, no other gerdr's is offered.
            let reached = match (&host, gerdr_there) {
                (Host::There(reach), Some(gerdr)) => {
                    let script = crate::machines::reach::list_script(&gerdr);
                    match reach.script(&script, &never) {
                        Ok(listed) => Some(crate::machines::reach::parse_list(&listed)),
                        Err(why) => {
                            tracing::warn!("reading which gerdrs reached a machine: {why:?}");
                            None
                        }
                    }
                }
                (Host::There(_), None) => None,
                (Host::Here, _) => Some(
                    (crate::machines::reach::read_dir(&crate::machines::reach::dir_here())
                        .into_iter())
                    .map(|(reached, _)| reached)
                    .collect(),
                ),
            };
            // With no id yet, nothing started here said it was this gerdr's.
            let own = crate::machines::views::own_id();
            let others = Others {
                up: &up,
                reached: reached.as_deref(),
                now: crate::sys::clock::now_secs(),
            };
            let at = machine.as_deref();
            let stacks = left_behind(found, at, own.as_deref(), &others, |project, slug| {
                feature_known(project, slug, at)
            });
            Done::SandboxLeftovers {
                machine,
                stacks,
                still_paused,
            }
        });
    }

    /// What a launch's look `here` couldn't unpause, of what gerdrs that died
    /// copying left paused: main's app waits on it meanwhile.
    pub(crate) fn sandbox_still_paused(&mut self, here: bool, still_paused: Vec<String>) {
        if !here {
            return;
        }
        if still_paused.is_empty() {
            crate::problems::clear(PAUSED_PROBLEMS);
            return;
        }
        let text = format!(
            "Containers of your main app stay paused after a sandbox copy was cut short: {}",
            still_paused.join("; ")
        );
        crate::problems::report(PAUSED_PROBLEMS, text.clone());
        self.show_warning(text);
    }

    /// What sandboxes of gone features left, as tasks: a row each, while its
    /// machine is connected, with Remove.
    pub(crate) fn sandbox_left_tasks(&self) -> Vec<crate::ui::tasks::Task> {
        let shown = (self.machines.left.iter()).filter(|(machine, _)| match machine {
            Some(id) => self.work_of(id).is_some(),
            None => true,
        });
        let now = crate::sys::clock::now_secs();
        (shown.flat_map(|(_, stacks)| stacks))
            .map(|left| {
                let slug = (left.feature.split_once('/')).map_or(&*left.feature, |(_, slug)| slug);
                let mut detail = vec![match &left.machine {
                    Some(id) => format!("on {}", self.machine_name(id)),
                    None => "here".to_owned(),
                }];
                detail.push(left.stack.clone());
                let started = match &left.started {
                    day if day.is_empty() => "started".to_owned(),
                    day => format!("started {day}"),
                };
                detail.push(match &left.from {
                    Some(from) => {
                        format!("{started} by {}", self.machines.left_from_text(from, now))
                    }
                    None => started,
                });
                crate::ui::tasks::Task {
                    title: format!("Sandbox left: {slug}"),
                    chip: "sandbox left".to_owned(),
                    detail: detail.join(" \u{b7} "),
                    dot: crate::chrome::Dot::Idle,
                    actions: vec![(
                        "Remove\u{2026}",
                        MenuAction::AskRemoveSandboxLeftovers(vec![left.clone()]),
                    )],
                }
            })
            .collect()
    }

    /// `stacks`, each saying where it is if that's not here.
    fn left_stacks_text(&self, stacks: &[LeftStack], between: &str) -> String {
        (stacks.iter())
            .map(|left| match &left.machine {
                Some(id) => format!("{} on {}", left.stack, self.machine_name(id)),
                None => left.stack.clone(),
            })
            .collect::<Vec<_>>()
            .join(between)
    }

    /// What `look_for_sandbox_leftovers` found on `machine` (none: here): each
    /// stays in the tasks panel to be removed. A toast offers this gerdr's own,
    /// once while it runs, however often a machine comes back.
    pub(crate) fn sandbox_leftovers(&mut self, machine: Option<String>, stacks: Vec<LeftStack>) {
        if stacks.is_empty() {
            self.machines.left.remove(&machine);
        } else {
            self.machines.left.insert(machine, stacks.clone());
        }
        let mut stacks: Vec<LeftStack> = stacks
            .into_iter()
            .filter(|left| left.from.is_none())
            .collect();
        stacks.retain(|left| self.machines.left_told.insert(left.clone()));
        if stacks.is_empty() {
            return;
        }
        let text = format!(
            "{} left from features that are gone: {}",
            crate::features::plural(stacks.len(), "sandbox"),
            self.left_stacks_text(&stacks, ", ")
        );
        tracing::warn!("{text}");
        self.toast_with(
            text,
            crate::ui::toast::Level::Warning,
            Some((
                "Remove…".to_owned(),
                MenuAction::AskRemoveSandboxLeftovers(stacks),
            )),
        );
    }

    /// Remove what sandboxes of gone features left, as asked.
    pub(crate) fn remove_sandbox_leftovers(&mut self, stacks: Vec<LeftStack>) {
        let jobs: Vec<_> = (stacks.into_iter())
            .map(|left| {
                // If it can't be removed, it is said again when next found.
                self.machines.left_told.remove(&left);
                let (host, dir) = self.left_stack_place(&left);
                // Another gerdr's folder there is its own: only its containers go.
                let dir = dir.filter(|_| left.from.is_none());
                (left, host, dir)
            })
            .collect();
        self.feature_work(None, move |_| {
            let mut problems = Vec::new();
            let mut removed = Vec::new();
            for (left, host, dir) in jobs {
                let result = (host.as_ref())
                    .map_err(|name| format!("{name} can't be reached"))
                    .and_then(|host| {
                        sandbox_run::remove_stack(&left.stack, left.engine, dir.as_deref(), host)
                    });
                match result {
                    Ok(()) => removed.push(left),
                    Err(why) => problems.push(format!("{}: {why}", left.stack)),
                }
            }
            Done::SandboxLeftoversRemoved { removed, problems }
        });
    }

    /// `remove_sandbox_leftovers` ended: what went leaves the tasks panel.
    pub(crate) fn sandbox_leftovers_removed(
        &mut self,
        removed: Vec<LeftStack>,
        problems: Vec<String>,
    ) {
        for stacks in self.machines.left.values_mut() {
            stacks.retain(|left| !removed.contains(left));
        }
        self.machines.left.retain(|_, stacks| !stacks.is_empty());
        if problems.is_empty() {
            self.show_success("Removed what sandboxes left".into());
        } else {
            self.show_error(format!("Couldn't remove: {}", problems.join("; ")));
        }
    }
}
