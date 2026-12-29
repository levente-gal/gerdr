//! The stage flow of `features::stages::checks`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::features::stages::checks::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use crate::{
    feature::{
        Feature, Status,
        setup_waits::Work,
        store,
        verify::{self, Begun, CheckRun, Outcome, Scope, Turn, Waited},
    },
    features::{Busy, Job, workspace::same_dir},
    flow::engine::Place,
    panes::{herdr::Herdr, layout::Dir, prepare::Prep},
    projects::VenvSetting,
};

impl crate::flow::engine::Engine {
    /// Machine `id` went before run `run` of feature `slug` could start there:
    /// its checks end now, having said nothing of the code.
    fn checks_never_opened(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        feature: &Feature,
        run: &verify::VerifyRun,
    ) {
        let name = self.machine_name(id);
        let why = format!("couldn't run on {name}: it can't be reached");
        tracing::warn!("{project}/{slug}: {why}");
        let (feature, run) = (feature.clone(), run.clone());
        let data = store::dir(None, project, slug);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(None, move |_| {
            let begun = Begun {
                patch: run.patch.clone().unwrap_or_default(),
                heads: run.heads.clone(),
            };
            let outcomes = (run.checks.iter())
                .map(|row| (row.outcome.clone()).unwrap_or_else(|| not_started(row, why.clone())))
                .collect();
            let mut evidence = verify::finish(&feature, &begun, run.started, outcomes);
            evidence.ran_on = Some(name);
            Done::Verified {
                project,
                slug,
                n: run.n,
                evidence: crate::features::stages::build::write_evidence(&feature, &data, evidence),
            }
        });
    }
}

impl crate::flow::engine::Engine {
    /// The venv setting of feature `slug`'s workspace, as its terminals have
    /// it: the one found, with no workspace yet to say otherwise.
    pub(in crate::flow) fn feature_venv(&self, project: &str, slug: &str) -> VenvSetting {
        let dir = self.feature(project, slug).map(|f| f.dir.as_path());
        let records = self
            .projects
            .project(project)
            .map(|p| p.workspaces.as_slice());
        (dir.zip(records))
            .and_then(|(dir, records)| records.iter().find(|r| same_dir(&r.dir, dir)))
            .map(|record| record.venv.clone())
            .unwrap_or_default()
    }
}

impl crate::flow::engine::Engine {
    /// Give each of `rows` yet to run a terminal in feature `slug`'s
    /// workspace, one it has at its prompt or a new one, and tell it to run.
    /// One that can't start gets its outcome now.
    fn open_check_terminals(
        &mut self,
        project: &str,
        slug: &str,
        feature: &Feature,
        rows: &mut [CheckRun],
        dir: &Path,
    ) {
        let mut pending: Vec<usize> = (0..rows.len())
            .filter(|i| rows[*i].outcome.is_none())
            .collect();
        if pending.is_empty() {
            return;
        }
        let refuse = |rows: &mut [CheckRun], at: &[usize], why: String| {
            tracing::warn!("checks of {slug}: {why}");
            for i in at {
                rows[*i].outcome = Some(not_started(&rows[*i], why.clone()));
            }
        };
        if let Err(err) = verify::fresh_run_dir(dir) {
            return refuse(
                rows,
                &pending,
                format!("couldn't make {}: {err}", dir.display()),
            );
        }
        for i in std::mem::take(&mut pending) {
            let script = verify::script(dir, i, &rows[i], slug);
            match crate::projects::write_atomic(&verify::script_path(dir, i), script.as_bytes()) {
                Ok(()) => pending.push(i),
                Err(err) => refuse(rows, &[i], format!("couldn't write its script: {err}")),
            }
        }
        let Some(session) = self.session(project) else {
            return refuse(rows, &pending, "its project is gone".to_owned());
        };
        let venv = self.feature_venv(project, slug);
        // A terminal at its prompt runs it again; any other gets a new one,
        // as the user may be at work in it.
        let mut fresh = Vec::new();
        let mut used: Vec<String> = Vec::new();
        for i in pending {
            let pane = rows[i]
                .pane
                .take()
                .filter(|pane| !used.contains(pane) && self.herdr.at_prompt(&session, pane));
            match pane {
                Some(pane) => {
                    used.push(pane.clone());
                    rows[i].pane = Some(pane);
                }
                None => fresh.push(i),
            }
        }
        self.open_new_check_panes(feature, rows, &mut fresh);
        for i in fresh {
            let why = "couldn't open a terminal".to_owned();
            rows[i].outcome = Some(not_started(&rows[i], why));
        }
        let mut preps = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let Some(pane) = row.pane.clone().filter(|_| row.outcome.is_none()) else {
                continue;
            };
            let script = verify::script_path(dir, i);
            let script = crate::panes::desktop::shell_quote(&script.to_string_lossy());
            preps.push(Prep {
                pane_id: pane,
                pane_cwd: row.dir.clone(),
                ws_dir: feature.dir.clone(),
                venv: venv.clone(),
                captured_env: Vec::new(),
                cd: Some(row.dir.clone()),
                command: Some(format!("sh {script}")),
            });
        }
        self.herdr.prepare(&session, preps);
    }

    /// New terminals for `rows` at the indices `fresh`, in the checks' tab
    /// of `feature`'s workspace as far as it has room, else in new tabs,
    /// which don't take the screen. `fresh` keeps those that got none.
    fn open_new_check_panes(
        &mut self,
        feature: &Feature,
        rows: &mut [CheckRun],
        fresh: &mut Vec<usize>,
    ) {
        if let Ok((session, workspace, display)) = self.panes_of(feature) {
            let at = Place {
                session: &session,
                workspace: workspace.as_deref(),
                dir: &feature.dir,
                title: &feature.title,
                tab: TAB_LABEL,
            };
            let tabs = self.herdr.tabs(&at).unwrap_or_else(|err| {
                tracing::warn!("herdr: {err}");
                Vec::new()
            });
            let held = (tabs.into_iter().rev())
                .find(|(label, _)| label == TAB_LABEL)
                .and_then(|(_, panes)| Some((panes.len(), panes.last()?.clone())))
                .filter(|(count, _)| *count < TAB_PANES);
            if let Some((count, mut last)) = held {
                let room = (TAB_PANES - count).min(fresh.len());
                let mut opened = 0;
                for &i in &fresh[..room] {
                    let beside = Some((last.as_str(), Dir::Right, 0.5));
                    match self.herdr.pane(&at, beside, &rows[i].dir, &display) {
                        Ok(pane) => {
                            rows[i].pane = Some(pane.clone());
                            last = pane;
                            opened += 1;
                        }
                        Err(err) => {
                            tracing::warn!("herdr didn't open a terminal for {TAB_LABEL}: {err}");
                            break;
                        }
                    }
                }
                fresh.drain(..opened);
                if opened < room {
                    return;
                }
            }
        }
        let dirs: Vec<PathBuf> = fresh.iter().map(|i| rows[*i].dir.clone()).collect();
        let panes = self.open_terminal_tabs(feature, TAB_LABEL, &dirs);
        for (i, pane) in fresh.iter().zip(&panes) {
            rows[*i].pane = Some(pane.clone());
        }
        fresh.drain(..panes.len());
    }

    /// New tabs of `feature`'s workspace called `label`, as many as
    /// `TAB_PANES` asks for, with a terminal in each of `dirs`, in a grid.
    /// They don't take the screen. The herdr panes in `dirs`' order, up to
    /// the first that couldn't open.
    pub(in crate::flow) fn open_terminal_tabs(
        &mut self,
        feature: &Feature,
        label: &str,
        dirs: &[PathBuf],
    ) -> Vec<String> {
        let (session, workspace, display) = match self.panes_of(feature) {
            Ok(place) => place,
            Err(err) => {
                tracing::warn!("no terminal for {label}: {err}");
                return Vec::new();
            }
        };
        let at = Place {
            session: &session,
            workspace: workspace.as_deref(),
            dir: &feature.dir,
            title: &feature.title,
            tab: label,
        };
        let mut panes = Vec::with_capacity(dirs.len());
        for dirs in dirs.chunks(TAB_PANES) {
            let opened = open_terminal_tab(self.herdr.as_mut(), &at, dirs, &display);
            let all = opened.len() == dirs.len();
            panes.extend(opened);
            if !all {
                break;
            }
        }
        panes
    }
}

impl crate::flow::engine::Engine {
    /// The code of run `n` of feature `slug`'s checks was read as `begun`:
    /// they start, in their terminals.
    pub(in crate::flow) fn checks_begun(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        begun: Begun,
    ) {
        let key = (project.to_owned(), slug.to_owned());
        let scope = self.jobs.build.scopes.remove(&key).unwrap_or_default();
        let feature = self.feature(project, slug).cloned();
        let run = (feature.as_ref())
            .and_then(|f| f.verify.as_ref())
            .filter(|v| v.n == n);
        let (Some(feature), Some(run)) = (feature.as_ref(), run) else {
            // The feature or the run went meanwhile: nothing to run.
            self.jobs.build.verifying.remove(&key);
            return self.unbusy(project, slug, Job::Verify);
        };
        let config = self.projects.workflows(feature, |w| w.verify.clone());
        let checks = verify::checks(feature, &config);
        let holds = |repo: &str| run.holds(&begun, repo);
        let mut rows = verify::plan(&checks, &run.checks, &holds, &scope, n);
        // On the same code the user asked for just these: on changed code,
        // why the others don't run is worth a word.
        let same = run.patch.as_deref() == Some(begun.patch.as_str());
        let stands = rows.iter().filter(|row| row.outcome.is_some()).count();
        let total = rows.len();
        let dir = verify::run_dir(&store::dir(None, project, slug), n);
        // On another machine what opens them can't wait: it is told in the
        // thread that waits for them (`checks_there`).
        let there = run.machine.is_some();
        if !there {
            self.open_check_terminals(project, slug, feature, &mut rows, &dir);
        }
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(run) = f.verify.as_mut()
        {
            run.checks = rows;
            run.patch = Some(begun.patch).filter(|p| !p.is_empty());
            run.heads = begun.heads;
            run.opened = !there;
        }
        if stands > 0 && !same {
            let why = "keep their results: their code didn't change";
            let title = &feature.title;
            self.show_notice(format!(
                "{stands} of {total} checks of \u{201c}{title}\u{201d} {why}"
            ));
            if let Some(f) = self.feature_mut(project, slug) {
                let line = format!("Verify run {n}: {stands} of {total} checks {why}");
                f.log(crate::feature::now(), line);
            }
        }
        self.save_feature(project, slug);
        self.watch_checks(project, slug, None);
        self.sync_check_cards();
    }

    /// Wait off the thread for the checks of feature `slug`'s run that have
    /// not ended, and end it.
    fn watch_checks(&mut self, project: &str, slug: &str, busy: Option<Busy>) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(run) = feature.verify.clone() else {
            return;
        };
        let timeout = (self.projects.workflows(&feature, |w| w.verify_timeout).home)
            .map_or(verify::TIMEOUT, std::time::Duration::from_secs);
        let there = match &run.machine {
            Some(id) => match self.machine_remote(id, &feature) {
                Some(remote) => Some(remote),
                // It goes on there: `adopt_checks` waits for it once it is back.
                None if run.opened => {
                    return tracing::info!(
                        "feature {project}/{slug}: its checks' machine isn't up"
                    );
                }
                // Gone before anything started there: nothing will start.
                None => {
                    return self.checks_never_opened(project, slug, id, &feature, &run);
                }
            },
            None => None,
        };
        let socket = (self.session(project)).map(|s| crate::panes::herdr::socket_path(&s));
        if there.is_none() && socket.is_none() {
            return;
        }
        let stops: Arc<Vec<AtomicBool>> =
            Arc::new(run.checks.iter().map(|_| AtomicBool::new(false)).collect());
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.stops.insert(key, Arc::clone(&stops));
        let data = store::dir(None, project, slug);
        let kept = self.ai_work.dir(project, slug);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(busy, move |tx| {
            let mut run = run;
            let n = run.n;
            let run_key = crate::ai_work::observe::verify_key(&run);
            verify::prune_runs(&data, n);
            let dir = verify::run_dir(&data, n);
            let begun = Begun {
                patch: run.patch.clone().unwrap_or_default(),
                heads: run.heads.clone(),
            };
            let at = (project.as_str(), slug.as_str(), n);
            let mut ran_on = None;
            if let Some(remote) = &there {
                ran_on = Some(remote.name.clone());
                if !run.opened
                    && let Some(evidence) = remote.open_checks(&feature, at, &mut run, &begun, &tx)
                {
                    let evidence =
                        crate::features::stages::build::write_evidence(&feature, &data, evidence);
                    return Done::Verified {
                        project,
                        slug,
                        n,
                        evidence,
                    };
                }
            }
            let mut outcomes: Vec<Option<Outcome>> =
                run.checks.iter().map(|c| c.outcome.clone()).collect();
            let waited: Vec<Waited> = (run.checks.iter().enumerate())
                .filter(|(_, c)| c.outcome.is_none())
                .map(|(index, c)| Waited {
                    index,
                    repo: c.repo.clone(),
                    command: c.command.clone(),
                    pane: c
                        .pane
                        .as_deref()
                        .map(|p| crate::machines::work::split_pane(p).map_or(p, |(_, bare)| bare))
                        .unwrap_or_default()
                        .to_owned(),
                })
                .collect();
            let mut panes = HerdrPanes {
                herdr: Herdr::on_socket(match &there {
                    Some(remote) => remote.socket.clone(),
                    None => socket.unwrap_or_default(),
                }),
                missed: HashMap::new(),
                busy: false,
                over_link: there.is_some(),
                keep_logs: kept.is_some(),
            };
            let title = feature.title.clone();
            let total = outcomes.len();
            let turn_tx = tx.clone();
            let (turn_project, turn_slug) = (project.clone(), slug.clone());
            let mut turn = |index, turn: Turn| {
                // As for `CheckEnded` below.
                let _ = turn_tx.send(Done::CheckTurn {
                    project: turn_project.clone(),
                    slug: turn_slug.clone(),
                    n,
                    index,
                    turn,
                });
            };
            let back = there.as_ref().map(|remote| remote.paths.back());
            let mut ended = |index, mut outcome: Outcome| {
                let log = outcome.log.take();
                // What comes from there reads as it does here.
                if let Some(back) = &back {
                    outcome.tail = back.text(&outcome.tail);
                    outcome.excerpt = (outcome.excerpt.iter()).map(|l| back.text(l)).collect();
                }
                if let (Some(dir), Some(log)) = (&kept, log) {
                    let log = match &back {
                        Some(back) => back.text(&log),
                        None => log,
                    };
                    keep_check_log(dir, &run_key, index, &outcome, &log);
                }
                outcomes[index] = Some(outcome.clone());
                let done = outcomes.iter().flatten().count();
                // They fail only once gerdr quits: nothing is left to
                // show them in, and a new gerdr reads what the files say.
                let _ = tx.send(Done::CheckEnded {
                    project: project.clone(),
                    slug: slug.clone(),
                    n,
                    index,
                    outcome,
                });
                let _ = tx.send(Done::Progress {
                    project: project.clone(),
                    slug: slug.clone(),
                    job: Job::Verify,
                    what: format!("Verifying \u{201c}{title}\u{201d}: {done} of {total} done"),
                });
            };
            match &there {
                Some(remote) => {
                    let mut files = remote.files(n);
                    verify::watch_files(
                        waited, &mut files, timeout, &stops, &mut panes, &mut turn, &mut ended,
                    );
                }
                None => verify::watch(
                    waited, &dir, timeout, &stops, &mut panes, &mut turn, &mut ended,
                ),
            }
            let ended = outcomes.into_iter().flatten().collect();
            let mut evidence = verify::finish(&feature, &begun, run.started, ended);
            evidence.ran_on = ran_on;
            if let Some(remote) = &there {
                remote.after_checks(&feature, &begun, &mut evidence);
            }
            let evidence =
                crate::features::stages::build::write_evidence(&feature, &data, evidence);
            Done::Verified {
                project,
                slug,
                n,
                evidence,
            }
        });
    }

    /// The panes of run `n` of feature `slug`'s checks on another machine
    /// opened, or why not: they can be shown, and a gerdr started later waits
    /// for them.
    pub(in crate::flow) fn checks_opened(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        panes: Vec<(usize, Result<String, String>)>,
    ) {
        let run = (self.feature_mut(project, slug))
            .and_then(|f| f.verify.as_mut())
            .filter(|v| v.n == n);
        let Some(run) = run else {
            return;
        };
        run.opened = true;
        for (i, pane) in panes {
            if let (Some(row), Ok(pane)) = (run.checks.get_mut(i), pane) {
                row.pane = Some(pane);
            }
        }
        self.save_feature(project, slug);
        self.sync_check_cards();
    }

    /// Check `index` of run `n` of feature `slug` has to wait for its folder,
    /// or started.
    pub(in crate::flow) fn check_turn(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        index: usize,
        turn: Turn,
    ) {
        let row = (self.feature_mut(project, slug))
            .and_then(|f| f.verify.as_mut())
            .filter(|v| v.n == n)
            .and_then(|v| v.checks.get_mut(index));
        let Some(row) = row else {
            return;
        };
        match turn {
            Turn::Queued => row.queued = true,
            Turn::Began(at) => {
                row.queued = false;
                row.began = Some(at);
            }
        }
        self.save_feature(project, slug);
        self.sync_check_cards();
    }

    /// Wait again for project `project`'s checks under way when the daemon
    /// last stopped, here or on a machine linked: their terminals went on.
    // Called from outside flow: machines::lease.
    pub(crate) fn adopt_checks_of(&mut self, project: &str) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let lost: Vec<(String, String)> = all
            .iter()
            .filter(|f| f.status == Status::Open)
            .filter(|f| {
                (f.verify.as_ref()).is_some_and(|v| {
                    let place = match &v.machine {
                        Some(id) => self.machines.work_of(id).is_some(),
                        None => true,
                    };
                    place && v.opened && v.finished.is_none()
                }) && !(self.jobs.build.verifying).contains(&(project.to_owned(), f.slug.clone()))
            })
            .map(|f| (f.slug.clone(), f.title.clone()))
            .collect();
        for (slug, title) in lost {
            tracing::info!("feature {project}/{slug}: waiting for its checks again");
            let key = (project.to_owned(), slug.clone());
            self.jobs.build.verifying.insert(key);
            self.publish();
            let busy = Busy {
                project: project.to_owned(),
                slug: slug.clone(),
                job: Job::Verify,
                repo: None,
                what: format!("Verifying \u{201c}{title}\u{201d}"),
            };
            self.watch_checks(project, &slug, Some(busy));
        }
    }

    /// Run again feature `slug`'s check `index`. What the others said stands,
    /// where their code is the same.
    pub(in crate::flow) fn rerun_check(&mut self, project: &str, slug: &str, index: usize) {
        let row = (self.feature(project, slug))
            .and_then(|f| f.verify.as_ref())
            .and_then(|v| v.checks.get(index))
            .map(CheckRun::key);
        if let Some(key) = row {
            self.run_checks(project, slug, Scope::Only(vec![key]));
        }
    }

    /// Run again the checks of feature `slug` that didn't pass, and those
    /// of a repository that changed since they did.
    pub(in crate::flow) fn rerun_failed_checks(&mut self, project: &str, slug: &str) {
        let keys = (self.feature(project, slug))
            .and_then(|f| f.verify.as_ref())
            .map(verify::VerifyRun::not_passed)
            .unwrap_or_default();
        if keys.is_empty() {
            return self.show_warning("No check failed".into());
        }
        self.run_checks(project, slug, Scope::Only(keys));
    }

    /// Stop feature `slug`'s check `index`, or all of them, what they ran
    /// ended as Ctrl+C ends it. They can run again: nothing is lost.
    pub(in crate::flow) fn stop_checks(&mut self, project: &str, slug: &str, index: Option<usize>) {
        if self.halt_checks(project, slug, index) {
            return;
        }
        if index.is_none() && self.end_setup_wait(project, slug, &Work::Checks(Scope::All)) {
            let title = (self.feature(project, slug)).map_or("", |f| f.title.as_str());
            let text = format!("The checks of \u{201c}{title}\u{201d} no longer wait for its setup");
            return self.show_notice(text);
        }
        self.show_warning("No check runs now".into());
    }

    /// `stop_checks` that says nothing: whether a run was under way. Its
    /// checks go when what asked for this no longer wants them.
    pub(in crate::flow) fn halt_checks(
        &mut self,
        project: &str,
        slug: &str,
        index: Option<usize>,
    ) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        let Some(stops) = self.jobs.build.stops.get(&key) else {
            return false;
        };
        for (i, stop) in stops.iter().enumerate() {
            if index.is_none_or(|index| index == i) {
                stop.store(true, Ordering::Relaxed);
            }
        }
        // It may take a moment to end: its card says so meanwhile.
        if let Some(run) = self
            .feature_mut(project, slug)
            .and_then(|f| f.verify.as_mut())
        {
            for (i, row) in run.checks.iter_mut().enumerate() {
                if index.is_none_or(|index| index == i) && row.outcome.is_none() {
                    row.stopping = true;
                }
            }
        }
        true
    }
}

impl crate::flow::engine::Engine {
    /// Check `index` of run `n` of feature `slug` ended.
    pub(in crate::flow) fn check_ended(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        index: usize,
        outcome: Outcome,
    ) {
        let row = (self.feature_mut(project, slug))
            .and_then(|f| f.verify.as_mut())
            .filter(|v| v.n == n)
            .and_then(|v| v.checks.get_mut(index));
        let Some(row) = row else {
            return;
        };
        row.outcome = Some(outcome);
        row.queued = false;
        row.stopping = false;
        self.save_feature(project, slug);
        self.sync_check_cards();
        self.plan_verify_fixes_early(project, slug);
    }
}
