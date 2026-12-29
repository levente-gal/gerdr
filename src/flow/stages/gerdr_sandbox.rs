//! The stage flow of `features::stages::gerdr_sandbox`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::features::stages::gerdr_sandbox::*;
use crate::features::stages::sandbox_change::SandboxChange;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use crate::{
    feature::{
        self, Feature, Stage, sandbox_pages,
        sandbox_run::{self, Host, SandboxRun},
        setup_waits::Work,
        store,
    },
    features::{
        Busy, Job,
        stages::sandbox_model::{StartRefusal, sandbox_start_refusal},
    },
    machines::work::Placed,
    panes::{
        desktop::shell_quote,
        prepare::{Prep, Tools, background_command, spawn_prepare},
    },
};

impl crate::flow::engine::Engine {
    /// Why `feature`'s sandbox can't start now, if it can't.
    fn start_refusal(&self, feature: &Feature) -> Option<String> {
        let key = (feature.project.clone(), feature.slug.clone());
        let stopping = self.jobs.build.sandbox_stops.contains_key(&key);
        let runs = self.projects.workflows(feature, |w| w.run.clone());
        let title = &feature.title;
        Some(
            match sandbox_start_refusal(feature, stopping, has_commands(&runs))? {
                StartRefusal::Busy => {
                    format!("The sandbox of \u{201c}{title}\u{201d} is being started or stopped")
                }
                StartRefusal::Running => {
                    format!("The sandbox of \u{201c}{title}\u{201d} is already running")
                }
                StartRefusal::NoCommands => {
                    "Say what the sandbox runs: Edit commands on its page".into()
                }
            },
        )
    }

    /// `feature`'s sandbox stopped or starts again: what it couldn't reach
    /// goes from the problems list. A new run reports its own.
    fn forget_out_of_reach(&mut self, feature: &Feature) {
        if let Some(run) = (feature.sandbox.as_ref()).filter(|r| !r.out_of_reach.is_empty()) {
            let text = out_of_reach_problem(&feature.title, &run.out_of_reach);
            self.problem_over(RUN_PROBLEMS, &text);
        }
    }

    /// Close pane `pane` of `project`'s session now, no desktop needed.
    fn close_pane_now(&mut self, project: &str, pane: &str) {
        let Some(session) = self.session(project) else {
            return;
        };
        if let Err(why) = self.herdr.close(&session, pane) {
            tracing::warn!("closing {pane}: {why}");
        }
    }

    /// The labels of `feature`'s tabs, as herdr has them.
    fn feature_tab_labels(&mut self, feature: &Feature) -> Vec<String> {
        let Ok((session, workspace, _)) = self.panes_of(feature) else {
            return Vec::new();
        };
        let at = crate::flow::engine::Place {
            session: &session,
            workspace: workspace.as_deref(),
            dir: &feature.dir,
            title: &feature.title,
            tab: "",
        };
        (self.herdr.tabs(&at))
            .map_or_else(|_| Vec::new(), |t| t.into_iter().map(|(l, _)| l).collect())
    }

    /// Start feature `slug`'s sandbox, off the thread, with the commands its
    /// record says.
    pub(in crate::flow) fn start_sandbox(&mut self, project: &str, slug: &str) {
        // Why not was told the user.
        let _ = self.begin_sandbox(project, slug);
    }

    /// `start_sandbox`: `Err` why it doesn't start, as the user was told.
    fn begin_sandbox(&mut self, project: &str, slug: &str) -> Result<(), String> {
        let feature = (self.feature(project, slug).cloned()).ok_or("the feature is gone")?;
        if let Some(why) = self.start_refusal(&feature) {
            self.show_warning(why.clone());
            return Err(why);
        }
        let machine =
            (self.sandbox_place(&feature)).ok_or("the machine it goes on can't be reached")?;
        if self.waits_for_setup(project, slug, Work::Sandbox, machine.as_deref(), false) {
            return Ok(());
        }
        if let Some(why) = self.projects.shared_error(&feature) {
            // Its preparation is the shared file's: none runs on a guess.
            let why = format!("The shared file doesn't read: {why}");
            self.show_error(why.clone());
            return Err(why);
        }
        let key = (project.to_owned(), slug.to_owned());
        let prepares = self.projects.workflows(&feature, |w| w.prepare.clone());
        let runs = self.projects.workflows(&feature, |w| w.run.clone());
        let (set_pages, set_url) = (self.projects.project(project))
            .map(|p| {
                (
                    p.workflow.sandbox_pages.clone(),
                    p.workflow.sandbox_url.clone(),
                )
            })
            .unwrap_or_default();
        let venv = self.feature_venv(project, slug);
        let mut env: BTreeMap<String, String> = BTreeMap::new();
        let envs = self.projects.workflows(&feature, |w| w.sandbox_env.clone());
        for link in envs.links.values() {
            env.extend(link.clone());
        }
        env.extend(envs.home.clone());
        let ip = crate::phone::sandbox_lan::lan_ip();
        for value in env.values_mut() {
            *value = crate::phone::sandbox_lan::with_lan_ip(value, ip);
        }
        let outside = self.sandbox_outside(&feature);
        // A port is only taken on the machine that holds it.
        let taken: Vec<u16> = (self.view.features.all.values().flatten())
            .filter(|f| !(f.project == project && f.slug == slug))
            .filter_map(|f| f.sandbox.as_ref())
            .filter(|run| run.machine == machine)
            .flat_map(|run| run.forwards.iter().map(|f| f.host_port))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        self.jobs.build.sandbox_stops.insert(key, Arc::clone(&stop));
        let title = feature.title.clone();
        // A failure an earlier start put in the problems list goes: this run
        // fixes it or reports its own.
        if let Some(why) = feature.sandbox.as_ref().and_then(|r| r.failed.as_deref()) {
            self.problem_over(RUN_PROBLEMS, &failed_text(&title, why));
        }
        self.forget_out_of_reach(&feature);
        let change = SandboxChange::Starting {
            machine: machine.clone(),
        };
        self.change_sandbox(project, slug, change);
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Sandbox,
            repo: None,
            what: format!("Starting the sandbox of \u{201c}{title}\u{201d}"),
        };
        let there = machine.as_ref().and_then(|id| {
            self.sandbox_there_job(&feature, id, &env, taken.clone(), outside.clone())
        });
        if machine.is_some() && there.is_none() {
            // The link went this moment: what it would have said comes next.
            self.sandbox_started(
                project,
                slug,
                SandboxRun {
                    machine,
                    started: feature::now(),
                    finished: Some(feature::now()),
                    failed: Some("that machine can't be reached".to_owned()),
                    ..SandboxRun::default()
                },
                false,
                Some(Vec::new()),
            );
            return Ok(());
        }
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |tx| {
            let mut progress = |what: String| {
                // It fails only once gerdr quits: nothing is left to show it.
                let _ = tx.send(Done::Progress {
                    project: project.clone(),
                    slug: slug.clone(),
                    job: Job::Sandbox,
                    what: format!("Sandbox of \u{201c}{title}\u{201d}: {what}"),
                });
            };
            // Read from the worktrees here, which a machine running it has a copy of.
            let guessed = {
                let lines: Vec<SandboxLine> = (lines_of(&feature, &runs, false).into_iter())
                    .filter(|l| l.on)
                    .collect();
                let ran: Vec<sandbox_pages::Ran> = (lines.iter())
                    .map(|l| sandbox_pages::Ran {
                        dir: &l.dir,
                        command: &l.command,
                    })
                    .collect();
                sandbox_pages::pages(&[], None, &ran)
            };
            let pages = sandbox_pages::settled(&set_pages, set_url.as_deref(), &guessed);
            if let Some(there) = there {
                let (mut run, missing) = there.run(&stop, &pages, &mut progress);
                run.pages = pages;
                run.guessed = guessed;
                return Done::Sandbox {
                    stopped: stop.load(Ordering::Relaxed),
                    project,
                    slug,
                    run,
                    opened: Some(missing),
                };
            }
            // A desktop looks before it asks for commands; an agent's ask
            // finds out here.
            let missing = sandbox_run::tools_missing(&Host::Here)
                .or_else(|| sandbox_run::engines(&Host::Here).err());
            if let Some(why) = missing {
                let now = feature::now();
                return Done::Sandbox {
                    stopped: false,
                    project,
                    slug,
                    run: SandboxRun {
                        started: now,
                        finished: Some(now),
                        failed: Some(why),
                        ..SandboxRun::default()
                    },
                    opened: None,
                };
            }
            let tools = Tools::detect();
            let first = lines_of(&feature, &prepares, true);
            let later = lines_of(&feature, &runs, false);
            let main_folders = main_folders(first.iter().chain(&later));
            let prepare: Vec<sandbox_run::PrepareStep> = (first.into_iter())
                .filter(|line| line.on)
                .map(|line| sandbox_run::PrepareStep {
                    line: background_command(&line.command, &line.dir, &feature.dir, &venv, &tools),
                    dir: line.dir,
                    shown: line.command,
                })
                .collect();
            let mut roots = vec![feature.root.clone()];
            roots.extend(feature.links.iter().map(|l| l.root.clone()));
            let env: Vec<(String, String)> = env.into_iter().collect();
            let dir = sandbox_dir(&project, &slug);
            let job = sandbox_run::Job {
                host: &Host::Here,
                project: &project,
                slug: &slug,
                owner: &crate::machines::lease::own_id_made().unwrap_or_default(),
                repos: &feature.repos,
                main_folders: &main_folders,
                roots: &roots,
                dir: &dir,
                prepare: &prepare,
                env: &env,
                taken: &taken,
                pages: &pages,
                outside: &outside,
                stop: &stop,
            };
            let mut run = sandbox_run::start(&job, &mut progress);
            run.pages = pages;
            run.guessed = guessed;
            Done::Sandbox {
                stopped: stop.load(Ordering::Relaxed),
                project,
                slug,
                run,
                opened: None,
            }
        });
        Ok(())
    }

    /// What a stage agent asked of feature `slug`'s sandbox, through
    /// `sandbox-run start` or `restart` (`crate::flow::sandbox_ask`): it
    /// starts at once, with the commands picked last, else all of them.
    /// `Err` why not, which the agent prints.
    pub(in crate::flow) fn agent_sandbox(
        &mut self,
        project: &str,
        slug: &str,
        act: SandboxAct,
    ) -> Result<Asked, String> {
        let feature = (self.feature(project, slug).cloned())
            .ok_or("the feature isn't written on this machine")?;
        let elsewhere = match &feature.sandbox {
            Some(run) => run.machine.is_some(),
            None => !matches!(
                self.place_shown(project, slug, Stage::ManualTest),
                Placed::Here
            ),
        };
        if elsewhere {
            return Err(
                "the sandbox goes on another machine: start it from gerdr's feature page".into(),
            );
        }
        let alive = feature.sandbox.as_ref().is_some_and(SandboxRun::alive);
        let key = (project.to_owned(), slug.to_owned());
        let title = &feature.title;
        let starting = (feature.sandbox.as_ref())
            .filter(|run| run.finished.is_none())
            .filter(|_| self.jobs.build.sandbox_stops.contains_key(&key))
            .map(|run| run.started);
        let did = match act {
            SandboxAct::Start if alive => return Ok(Asked::Running),
            // Asked again while it starts: the agent waits on.
            SandboxAct::Start if let Some(since) = starting => {
                return Ok(Asked::Started { since });
            }
            SandboxAct::Stop {
                what: StopFor::Restart,
            } if alive => {
                if self.jobs.build.sandbox_stops.contains_key(&key) {
                    return Err(format!(
                        "The sandbox of \u{201c}{title}\u{201d} is being started or stopped"
                    ));
                }
                self.finish_stop(project, slug, StopFor::Restart);
                "restarted"
            }
            // Not running, a restart starts it.
            SandboxAct::Start
            | SandboxAct::Stop {
                what: StopFor::Restart,
            } => {
                self.begin_sandbox(project, slug)?;
                "started"
            }
            _ => return Err("an agent may only start or restart the sandbox".into()),
        };
        let since = feature::now();
        // The user was told what it waits for.
        if (self.feature(project, slug)).is_some_and(|f| f.setup_waits.sandbox) {
            return Ok(Asked::Started { since });
        }
        let who = feature.current().map_or("An", Stage::label);
        self.show_notice(format!(
            "{who} agent {did} the sandbox of \u{201c}{title}\u{201d}"
        ));
        Ok(Asked::Started { since })
    }

    /// The ports feature's sandbox leads out to its machine: its projects'
    /// `workflow.sandbox_outside`.
    fn sandbox_outside(&self, feature: &Feature) -> Vec<u16> {
        let set = self
            .projects
            .workflows(feature, |w| w.sandbox_outside.clone());
        let mut ports: Vec<u16> = (set.links.into_values().flatten())
            .chain(set.home)
            .collect();
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    /// Where feature's sandbox starts: `None` for here, in the outer `None` when
    /// it can't, which the user has heard.
    fn sandbox_place(&mut self, feature: &Feature) -> Option<Option<String>> {
        match self.sandbox_placed(feature) {
            Placed::Here => Some(None),
            Placed::There(id) => Some(Some(id)),
            Placed::Away(name) => {
                self.show_warning(match feature.sandbox {
                    Some(_) => format!(
                        "Its sandbox's data is on {name}: connect it, or remove the sandbox to start one elsewhere"
                    ),
                    None => format!(
                        "{name} can't be reached: connect it, or pick another place for the sandbox"
                    ),
                });
                None
            }
        }
    }

    /// Where `feature`'s sandbox goes. One that has a record stays on its
    /// machine, for its data is there; removed, it goes where its page says.
    pub(in crate::flow) fn sandbox_placed(&self, feature: &Feature) -> Placed {
        match feature.sandbox.as_ref().map(|run| &run.machine) {
            Some(None) => Placed::Here,
            Some(Some(id)) if self.machines.work_of(id).is_some() => Placed::There(id.clone()),
            Some(Some(id)) => Placed::Away(self.machines.machine_name(id)),
            None => self.place_shown(&feature.project, &feature.slug, Stage::ManualTest),
        }
    }

    /// Starting feature `slug`'s sandbox ended: its commands open, or what
    /// went wrong is said and what it had started goes. `opened`: its commands
    /// opened where it runs, all but those named.
    pub(in crate::flow) fn sandbox_started(
        &mut self,
        project: &str,
        slug: &str,
        run: SandboxRun,
        stopped: bool,
        opened: Option<Vec<String>>,
    ) {
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.sandbox_stops.remove(&key);
        let host = self.machines.sandbox_host(&run);
        let Some(feature) = self.feature(project, slug) else {
            // The feature went meanwhile, and nothing else knows of these.
            let dir = self.machines.sandbox_dir_of(project, slug, &run);
            let (Ok(host), Some(dir)) = (host, dir) else {
                return tracing::error!("the sandbox of a removed feature stays where it runs");
            };
            std::thread::spawn(move || {
                if let Err(why) = sandbox_run::stop(&run, &dir, true, &host) {
                    tracing::error!("removing the sandbox of a removed feature: {why}");
                }
            });
            return;
        };
        let title = feature.title.clone();
        if let Some(why) = run.failed.clone() {
            let (has_step, elsewhere) = (run.failed_step.is_some(), run.machine.is_some());
            // Off the thread: it waits for what ran inside to end.
            let pieces = run.clone();
            if let Ok(host) = host {
                std::thread::spawn(move || {
                    if let Err(why) = pieces.kill_network(&host) {
                        tracing::warn!("a sandbox that failed to start: {why}");
                    }
                });
            }
            self.change_sandbox(
                project,
                slug,
                SandboxChange::Started {
                    run: Box::new(run),
                    stopped,
                },
            );
            if stopped {
                // What it got started goes too: asked for, it isn't a failure.
                return self.finish_stop(project, slug, StopFor::Stop);
            }
            let text = failed_text(&title, &why);
            self.problem(RUN_PROBLEMS, text.clone());
            // Its log is on the machine it ran on.
            let log = (has_step && !elsewhere).then(|| {
                let target = crate::flow::button::Target::SandboxLog {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                };
                (
                    "Show log".to_owned(),
                    crate::flow::button::Button::Open(target),
                )
            });
            return self.toast_with(text, crate::ui::toast::Level::Error, log);
        }
        if !run.outward.is_empty() {
            self.show_warning(format!(
                "This sandbox can reach real services: {}. Set its variables on the Sandbox page of the project settings to change that",
                run.outward.join(", ")
            ));
        }
        if !run.out_of_reach.is_empty() {
            let text = out_of_reach_problem(&title, &run.out_of_reach);
            self.problem(RUN_PROBLEMS, text.clone());
            self.show_warning(text);
        }
        if !run.not_there.is_empty() {
            let name = run
                .machine
                .as_deref()
                .map_or_else(String::new, |id| self.machines.machine_name(id));
            self.show_warning(format!(
                "{} doesn't run on {name}, so the sandbox has no copy of it: start it there first",
                run.not_there.join(", ")
            ));
        }
        let holder = run.holder.as_ref().map(|h| h.pid);
        self.machines.note_sandbox_there(project, slug, &run);
        self.change_sandbox(
            project,
            slug,
            SandboxChange::Started {
                run: Box::new(run),
                stopped,
            },
        );
        if let Some(missing) = opened {
            return self.say_sandbox_opened(&title, &missing);
        }
        let (Some(holder), Some(feature)) = (holder, self.feature(project, slug).cloned()) else {
            return;
        };
        self.open_sandbox_terminals(project, slug, &feature, holder);
    }

    /// Open a terminal inside the sandbox for each of the project's run
    /// commands, together in a tab of their own, as Verify's checks are. It
    /// stays behind what the user is at: starting takes a while.
    fn open_sandbox_terminals(
        &mut self,
        project: &str,
        slug: &str,
        feature: &Feature,
        holder: i32,
    ) {
        let runs = self.projects.workflows(feature, |w| w.run.clone());
        let envs = self.projects.workflows(feature, |w| w.sandbox_env.clone());
        let mut env: Vec<(String, String)> = envs
            .links
            .values()
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        env.extend(envs.home.iter().map(|(k, v)| (k.clone(), v.clone())));
        let ip = crate::phone::sandbox_lan::lan_ip();
        for (_, value) in &mut env {
            *value = crate::phone::sandbox_lan::with_lan_ip(value, ip);
        }
        let lines: Vec<_> = lines_of(feature, &runs, false)
            .into_iter()
            .filter(|line| line.on)
            .collect();
        let dirs: Vec<PathBuf> = lines.iter().map(|line| line.dir.clone()).collect();
        let panes = if lines.is_empty() {
            Vec::new()
        } else {
            self.open_terminal_tabs(feature, TAB_LABEL, &dirs)
        };
        let venv = self.feature_venv(project, slug);
        let preps = (panes.iter().zip(&lines)).map(|(pane, line)| {
            let command = sandbox_run::enter_line(holder, slug, &env, &line.command);
            let run = Some((line.dir.clone(), Some(command)));
            Prep::new_pane(
                pane.clone(),
                line.dir.clone(),
                feature.dir.clone(),
                venv.clone(),
                run,
            )
        });
        let preps: Vec<Prep> = preps.collect();
        if let Some(socket) = (self.session(project)).map(|s| crate::panes::herdr::socket_path(&s))
        {
            spawn_prepare(socket, preps);
        }
        let missing: Vec<String> = (lines.iter().skip(panes.len()))
            .map(|line| format!("`{}`", line.command))
            .collect();
        self.change_sandbox(project, slug, SandboxChange::Panes { panes });
        self.say_sandbox_opened(&feature.title, &missing);
    }

    /// Open a shell inside feature `slug`'s running sandbox, in a tab of its
    /// own in front, in the feature's folder: `RUN_SCRIPT` with nothing to
    /// run. Each opens one more; they close as the sandbox stops.
    pub(in crate::flow) fn open_sandbox_shell(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if !feature.sandbox.as_ref().is_some_and(|run| run.alive()) {
            return self.show_warning("The sandbox isn't running: start it first".to_owned());
        }
        if let Some(id) = feature.sandbox.as_ref().and_then(|run| run.machine.clone()) {
            return self.open_sandbox_shell_there(&feature, &id);
        }
        let data = store::dir(None, project, slug);
        if let Err(why) = sandbox_run::write_script(&data, project, slug) {
            return self.show_error(format!("Couldn't open a shell in the sandbox: {why}"));
        }
        let n = 1
            + (self.feature_tab_labels(&feature).iter())
                .filter_map(|t| t.strip_prefix(SHELL_LABEL)?.trim().parse::<u32>().ok())
                .max()
                .unwrap_or(0);
        let label = format!("{SHELL_LABEL} {n}");
        let opened = self.open_terminal_tabs(&feature, &label, std::slice::from_ref(&feature.dir));
        let Some(pane) = opened.into_iter().next() else {
            return self.show_error("Couldn't open a shell in the sandbox".to_owned());
        };
        let script = data.join(sandbox_run::RUN_SCRIPT);
        let command = format!("exec {}", shell_quote(&script.to_string_lossy()));
        let prep = Prep::new_pane(
            pane.clone(),
            feature.dir.clone(),
            feature.dir.clone(),
            self.feature_venv(project, slug),
            Some((feature.dir.clone(), Some(command))),
        );
        if let Some(socket) = (self.session(project)).map(|s| crate::panes::herdr::socket_path(&s))
        {
            spawn_prepare(socket, vec![prep]);
        }
        let change = SandboxChange::Shell { pane: pane.clone() };
        self.change_sandbox(project, slug, change);
        self.out.push(crate::flow::engine::Effect::Focus(
            crate::agents::AgentKey::Herdr(pane),
        ));
    }

    /// A sandbox is up, with all its terminals but those for `missing`.
    fn say_sandbox_opened(&mut self, title: &str, missing: &[String]) {
        if missing.is_empty() {
            self.show_success(format!("The sandbox of \u{201c}{title}\u{201d} is running"));
        } else {
            self.show_error(format!(
                "Couldn't open a terminal for {}",
                missing.join(", ")
            ));
        }
    }

    /// Stop feature `slug`'s sandbox for `what`, as asked: its terminals close, then
    /// the rest goes off the thread.
    // Called from outside flow: machines::remote_sandbox.
    pub(crate) fn finish_stop(&mut self, project: &str, slug: &str, what: StopFor) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let writer = feature.writer.clone();
        let sandbox = feature.sandbox.clone();
        let key = (project.to_owned(), slug.to_owned());
        // It waits no more, whatever is wanted of it: starting again asks anew.
        if self.end_setup_wait(project, slug, &Work::Sandbox) && matches!(what, StopFor::Stop) {
            return self.show_notice(format!(
                "The sandbox of \u{201c}{title}\u{201d} no longer waits for its setup"
            ));
        }
        if let Some(stop) = self.jobs.build.sandbox_stops.get(&key) {
            // Stop ends at once what is still starting.
            if matches!(what, StopFor::Stop) {
                stop.store(true, Ordering::Relaxed);
                return;
            }
            return self.show_warning(format!(
                "The sandbox of \u{201c}{title}\u{201d} is being started or stopped"
            ));
        }
        let Some(run) = sandbox else {
            return self.sandbox_stopped(project, slug, what, Ok(()));
        };
        if writer.is_some() {
            return self.stop_from_afar(project, slug, what);
        }
        let host = match self.machines.sandbox_host(&run) {
            Ok(host) => host,
            Err(name) => {
                return self.show_warning(format!(
                    "{name} can't be reached: the sandbox keeps running there"
                ));
            }
        };
        let Some(dir) = self.machines.sandbox_dir_of(project, slug, &run) else {
            return;
        };
        self.jobs
            .build
            .sandbox_stops
            .insert(key, Arc::new(AtomicBool::new(false)));
        // The tabs of one kept on its old writer are that gerdr's: it closes them
        // once the sandbox is gone.
        for pane in run.panes.iter().filter(|_| !run.kept) {
            self.close_pane_now(project, pane);
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Sandbox,
            repo: None,
            what: format!("Stopping the sandbox of \u{201c}{title}\u{201d}"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::SandboxStopped {
            result: sandbox_run::stop(&run, &dir, what.removes(), &host),
            project,
            slug,
            what,
        });
    }

    /// Stopping feature `slug`'s sandbox ended.
    pub(in crate::flow) fn sandbox_stopped(
        &mut self,
        project: &str,
        slug: &str,
        what: StopFor,
        result: Result<(), String>,
    ) {
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.sandbox_stops.remove(&key);
        if let Err(why) = result {
            tracing::warn!("stopping the sandbox of {slug}: {why}");
            // On its page too, as the one who asked may be on another machine.
            let change = SandboxChange::StopFailed { why: why.clone() };
            self.change_sandbox(project, slug, change);
            return self.show_error(format!("The sandbox didn't stop cleanly: {why}"));
        }
        if let Some(feature) = self.feature(project, slug).cloned() {
            self.forget_out_of_reach(&feature);
        }
        self.change_sandbox(project, slug, SandboxChange::Stopped { what });
        if what.starts_again() {
            self.start_sandbox(project, slug);
        } else if what.removes() {
            self.show_success("Sandbox removed".into());
        } else {
            self.show_success("Sandbox stopped, its data kept".into());
        }
    }
}

impl crate::flow::engine::Engine {
    /// Have an agent of feature `slug`'s own fix what failed its sandbox's
    /// Prepare step: told the step and what it printed, in a tab of the
    /// feature's workspace, its card on the page. It is the fix agent picked
    /// on the page, apart from any fix round: Start sandbox is the user's to
    /// press again.
    pub(in crate::flow) fn fix_sandbox(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.posts_review() {
            return self.show_warning(
                "On someone else's pull request, nothing goes to an agent: fix it here first"
                    .into(),
            );
        }
        let Some(run) = feature.sandbox.as_ref() else {
            return;
        };
        let Some(step) = run.failed_step.as_deref().cloned() else {
            return self.show_warning(
                "The sandbox failed before its Prepare steps: no agent can fix that".into(),
            );
        };
        let (_, command) =
            match self
                .view
                .picked_cli(&self.projects, &feature, feature::Stage::Build)
            {
                Ok(picked) => picked,
                Err(why) => return self.show_warning(why),
            };
        let log = match run.machine.as_deref() {
            Some(id) => format!("{} on {}", step.log.display(), self.view.machine_name(id)),
            None => step.log.display().to_string(),
        };
        let vars = [
            ("sandbox.step", step.shown),
            ("sandbox.dir", step.dir.display().to_string()),
            ("sandbox.line", step.line),
            ("sandbox.excerpt", step.excerpt.join("\n")),
            ("sandbox.log", log),
        ];
        let task = crate::features::stages::agents::OwnTask {
            template: "sandbox-fix".into(),
            dirs: Vec::new(),
            vars: vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            called: "Sandbox fix agent".into(),
            picked: "fix agent".into(),
            behind: false,
        };
        // Its tab opens in front, the feature's log saying so.
        self.start_own_agent(project, slug, &command, Some(task));
    }
}
