//! The stage flow of `features::stages::build`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::features::stages::build::*;
use crate::machines::work::Placed;
use crate::{
    ai_work::SendKind,
    feature::{
        self, Stage, Status,
        setup::{self, SetupRun},
        store,
        verify::{self, Evidence, Scope, VerifyRun},
    },
    features::{
        Busy, Job,
        stages::agents::{self, Watch},
    },
    flow::button::{Button, Target},
    panes::herdr::AgentStatus,
    ui::toast::Level,
};

impl crate::flow::engine::Engine {
    /// Why `stage`'s agent of feature `slug` can't be told its prompt now:
    /// `checks_refusal`, except for a fix plan, which reads the code and
    /// changes none (`plan_verify_fixes_early`).
    pub(in crate::flow) fn prompt_refusal(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> Option<String> {
        let plans = stage == Stage::Build
            && (self.feature(project, slug)?.fix_round.as_ref())
                .is_some_and(|r| r.phase() == feature::fix_round::FixPhase::Planning);
        self.checks_refusal(project, slug).filter(|_| !plans)
    }

    /// The fixes Manual test asked for made feature `slug`'s code `patch`'s,
    /// its marks kept (see `Feature::keep_marks`): the user goes on trying
    /// it, and marking Manual test passed takes it back to Verify (see
    /// `back_to_verify`).
    pub(in crate::flow) fn fixes_landed(&mut self, project: &str, slug: &str, patch: &str) {
        let config = match self.feature(project, slug) {
            Some(feature) => self.projects.workflows(feature, |w| w.verify.clone()),
            None => return,
        };
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let checks = verify::checks(feature, &config).len();
        let first = feature.unverified.is_none();
        feature.unverified = (checks > 0).then(|| patch.to_owned());
        let title = feature.title.clone();
        self.save_feature(project, slug);
        if checks > 0 && first {
            self.show_notice(format!(
                "\u{201c}{title}\u{201d} changed by its fixes; marking Manual test passed takes it back to Verify"
            ));
        }
    }
}

impl crate::flow::engine::Engine {
    /// Whether the Build agent of feature `slug` waits for its setup (run
    /// now, or running): then it starts once the setup is done, and the
    /// user is told.
    pub(in crate::flow) fn setup_before_build(
        &mut self,
        project: &str,
        slug: &str,
        fresh: bool,
    ) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            return false;
        };
        // A machine that isn't up says so where the agent starts.
        let place = match self.placed(feature, Stage::Build) {
            Placed::Here => None,
            Placed::There(id) => Some(id),
            Placed::Away(_) => return false,
        };
        let key = (project.to_owned(), slug.to_owned());
        let now = SetupNow {
            has_commands: setup::has_work(feature),
            run: setup::standing(feature, place.as_deref()),
            running: self.jobs.build.setting_up.contains(&key),
        };
        let first = setup_first(now, fresh);
        let title = feature.title.clone();
        if first == SetupFirst::No {
            return false;
        }
        self.jobs.build.pending.insert(key);
        // A fresh agent takes over once the setup ends, carrying on from
        // build.md: the old agent's milestone stop is over, so the row
        // stops offering Continue meanwhile.
        if let Some(run) = self
            .feature_mut(project, slug)
            .and_then(|f| f.runs.get_mut(&Stage::Build))
            .filter(|r| r.stop().is_some())
        {
            run.go_on();
            self.save_feature(project, slug);
        }
        if first == SetupFirst::Run {
            self.start_setup_on(project, slug, None, place);
        }
        self.show_warning(format!(
            "Setting up \u{201c}{title}\u{201d}; the Build agent starts once it is done"
        ));
        true
    }

    /// The user asks to set feature `slug` up again: it copies what is
    /// missing and runs the commands. It says so when it can't start.
    pub(in crate::flow) fn set_up_again(&mut self, project: &str, slug: &str) {
        if self.checks_under_way(project, slug)
            && let Some(why) = self.checks_refusal(project, slug)
        {
            return self.show_warning(why);
        }
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let place = match self.setup_place(feature) {
            Ok(place) => place,
            Err(name) => {
                return self.show_warning(format!(
                    "{name} can't be reached: connect it to set this feature up there"
                ));
            }
        };
        if self.start_setup_on(project, slug, None, place) {
            return;
        }
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let key = (project.to_owned(), slug.to_owned());
        self.show_warning(if self.jobs.build.setting_up.contains(&key) {
            format!("\u{201c}{title}\u{201d} is being set up")
        } else {
            format!("\u{201c}{title}\u{201d} has no worktree to set up")
        });
    }

    /// `start_setup` of its repositories `only` (`Repo::key`), one that
    /// joined later, or all. Whether a setup started.
    // Called from outside flow: features::{gerdr_dialog, gerdr_starting}.
    pub(crate) fn start_setup_of(
        &mut self,
        project: &str,
        slug: &str,
        only: Option<Vec<String>>,
    ) -> bool {
        self.start_setup_on(project, slug, only, None)
    }

    /// `start_setup_of`, on machine `place` (`None`: this one).
    // Called from outside flow: machines::remote_sandbox.
    pub(crate) fn start_setup_on(
        &mut self,
        project: &str,
        slug: &str,
        only: Option<Vec<String>>,
        place: Option<String>,
    ) -> bool {
        if self.projects.project(project).is_none() {
            return false;
        }
        let Some(mut feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let remote = match &place {
            Some(id) => match self.machine_remote(id, &feature) {
                Some(remote) => Some(remote),
                None => {
                    let name = self.machine_name(id);
                    self.show_warning(format!(
                        "{name} can't be reached: connect it to set this feature up there"
                    ));
                    return false;
                }
            },
            None => None,
        };
        // A repository that joined isn't set up on the machines that ran the
        // rest: they set it up again before they next run something.
        if only.is_some()
            && let Some(f) = self.feature_mut(project, slug)
        {
            f.setups_elsewhere.retain(|s| s.machine.is_none());
            if f.setup.as_ref().is_some_and(|s| s.machine.is_some()) {
                f.setup = None;
            }
        }
        if let Some(only) = only {
            feature.repos.retain(|r| only.contains(&r.key()));
        }
        if !setup::has_work(&feature) {
            return false;
        }
        let old_pane = (feature.setup_at(place.as_deref())).and_then(|s| s.pane.clone());
        let commands = self.projects.workflows(&feature, |w| w.setup.clone());
        let extras = self.projects.workflows(&feature, |w| w.copy.clone());
        let broken = self.projects.shared_error(&feature);
        let venv = self.feature_venv(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        if !self.jobs.build.setting_up.insert(key) {
            return false;
        }
        self.publish();
        let now = feature::now();
        if let Some(f) = self.feature_mut(project, slug) {
            // A failure an earlier setup put in the problems list goes: this
            // run fixes it or reports its own.
            if let Some(old) = f.setup_at(place.as_deref()) {
                if let Some(why) = old.failed.as_deref() {
                    crate::problems::forget("features", &setup_failed_text(&f.title, why));
                }
                if !old.not_copied.is_empty() {
                    let text = setup_copies_text(&f.title, &old.not_copied);
                    crate::problems::forget("features", &text);
                }
            }
            f.begin_setup(SetupRun {
                machine: place,
                started: now,
                ..SetupRun::default()
            });
            f.log(now, "Setup started");
            self.save_feature(project, slug);
        }
        let title = feature.title.clone();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Setup,
            repo: None,
            what: format!("Setting up \u{201c}{title}\u{201d}"),
        };
        let log = setup::log_path(&store::dir(None, project, slug));
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |tx| {
            let progress = |what: String| {
                // It fails only once gerdr quits: nothing is left to show
                // the progress in.
                let _ = tx.send(Done::Progress {
                    project: project.clone(),
                    slug: slug.clone(),
                    job: Job::Setup,
                    what: format!("Setting up \u{201c}{title}\u{201d}: {what}"),
                });
            };
            let report = match &remote {
                // Its commands are the shared file's: none run on a guess,
                // but main's copies don't need it. Here only: shortcut, a
                // machine gets none, until its setup can copy alone.
                _ if broken.is_some() => {
                    let failed = broken.map(|why| format!("the shared file doesn't read: {why}"));
                    let mut report = match remote {
                        Some(_) => feature::setup::Report::default(),
                        None => {
                            let mut progress = progress;
                            setup::run(&feature, None, &extras, &venv, &log, &mut progress)
                        }
                    };
                    report.failed = failed.or(report.failed);
                    report
                }
                Some(remote) => {
                    let on_pane = |pane: String| {
                        // As for the progress.
                        let _ = tx.send(Done::SetupPane {
                            project: project.clone(),
                            slug: slug.clone(),
                            pane,
                        });
                    };
                    remote.set_up(&crate::machines::checks::SetupAsked {
                        feature: &feature,
                        commands: &commands,
                        extras: &extras,
                        old: old_pane.as_deref(),
                        log: &log,
                        progress: &progress,
                        on_pane: &on_pane,
                    })
                }
                None => {
                    let mut progress = progress;
                    setup::run(
                        &feature,
                        Some(&commands),
                        &extras,
                        &venv,
                        &log,
                        &mut progress,
                    )
                }
            };
            Done::SetUp {
                project,
                slug,
                report,
            }
        });
        true
    }
}

impl crate::flow::engine::Engine {
    /// The Build of feature `slug` holds on the code `patch`: marked done
    /// by gerdr, and Verify runs.
    pub(in crate::flow) fn build_done(&mut self, project: &str, slug: &str, patch: &str) {
        let now = feature::now();
        let config = match self.feature(project, slug) {
            Some(feature) => self.projects.workflows(feature, |w| w.verify.clone()),
            None => return,
        };
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.status != Status::Open || feature.current() != Some(Stage::Build) {
            return;
        }
        let said = "done: every milestone ticked and committed";
        feature.tick_said(now, "gerdr", Some(patch), said);
        if let Some(run) = feature.runs.get_mut(&Stage::Build) {
            run.at_gate(now);
        }
        let title = feature.title.clone();
        let checks = verify::checks(feature, &config).len();
        self.save_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        if checks == 0 {
            return self.toast_with(
                format!(
                    "Build of \u{201c}{title}\u{201d} is done; no checks for its repositories: set some, or mark Verify done"
                ),
                Level::Warning,
                Some(set_checks(project, slug)),
            );
        }
        self.show_success(format!(
            "Build of \u{201c}{title}\u{201d} is done; verifying"
        ));
        // Checks running already run again on this code once they end.
        let key = (project.to_owned(), slug.to_owned());
        if !self.jobs.build.verifying.contains(&key) {
            self.recheck(project, slug);
        }
    }

    /// Manual test of feature `slug` passed, but fixes it asked for changed
    /// the code since Verify passed: Verify runs on it again, then AI review
    /// and Code review look at what changed, and Manual test comes back with
    /// what was found kept.
    pub(in crate::flow) fn back_to_verify(&mut self, project: &str, slug: &str) {
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if !feature.untick(Stage::Verify, now) {
            return;
        }
        // The fixes it carried are over: what comes now is the usual way.
        feature.carry = None;
        // The rail shows the turn, as it does for fixes sent back to Build.
        feature.back_from = Some(Stage::ManualTest);
        feature.log(now, "Manual test fixes changed the code: back to Verify");
        let title = feature.title.clone();
        self.save_feature(project, slug);
        tracing::info!("feature {project}/{slug}: Manual test fixes go back to Verify");
        // Short: its page says the rest, for as long as the loop goes.
        self.show_notice(format!(
            "Fixes changed \u{201c}{title}\u{201d}: back to Verify"
        ));
        self.feature_cursor_to_current_of(project, slug);
        self.show_stage_page(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        if !self.jobs.build.verifying.contains(&key) {
            self.recheck(project, slug);
        }
    }

    /// Run all of Verify's checks on feature `slug`.
    pub(in crate::flow) fn run_verify(&mut self, project: &str, slug: &str) {
        self.run_checks(project, slug, Scope::All);
    }

    /// Run Verify's checks on feature `slug` as its code changed: only where
    /// that can say something new (`Scope::after_changes`). All of them if
    /// none ran yet.
    pub(in crate::flow) fn recheck(&mut self, project: &str, slug: &str) {
        let scope =
            Scope::after_changes(self.feature(project, slug).and_then(|f| f.verify.as_ref()));
        self.run_checks(project, slug, scope);
    }

    /// The code of feature `slug` was read, a pull request review's
    /// `changed` here since Verify last passed (fixes landed, or a commit):
    /// Verify's checks due on it run once no agent is fixing it, as
    /// `build_done` starts them for a feature gerdr built; with none set it
    /// passes. One sent back to Build by its code drops them: `build_done`
    /// runs them in time.
    pub(in crate::flow) fn due_checks_read(&mut self, project: &str, slug: &str, changed: bool) {
        let key = (project.to_owned(), slug.to_owned());
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if changed && !feature.checks_due {
            feature.checks_due = true;
            self.save_feature(project, slug);
        }
        let Some(feature) = self.feature(project, slug).filter(|f| f.checks_due) else {
            return;
        };
        let config = self.projects.workflows(feature, |w| w.verify.clone());
        let now = due_checks(
            feature,
            self.fixing(project, slug),
            self.jobs.build.verifying.contains(&key),
            verify::checks(feature, &config).len(),
        );
        if now == DueChecks::Wait {
            return;
        }
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        f.checks_due = false;
        match now {
            DueChecks::Run => {
                self.save_feature(project, slug);
                self.recheck(project, slug);
            }
            DueChecks::Pass => {
                let patch = (f.marks.get(&Stage::Build)).and_then(|m| m.patch.clone());
                f.tick_said(
                    feature::now(),
                    "gerdr",
                    patch.as_deref(),
                    "done: no checks set",
                );
                let title = f.title.clone();
                self.save_feature(project, slug);
                self.feature_cursor_to_current_of(project, slug);
                self.start_reviewer(project, slug, &title);
            }
            DueChecks::Wait | DueChecks::Drop => self.save_feature(project, slug),
        }
    }

    /// Run `scope`'s checks of Verify on feature `slug`, in terminals.
    pub(in crate::flow) fn run_checks(&mut self, project: &str, slug: &str, scope: Scope) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let config = self.projects.workflows(&feature, |w| w.verify.clone());
        let checks = verify::checks(&feature, &config);
        let skipped: Vec<String> = (verify::skipped(&feature, &config).iter())
            .map(verify::Check::skipped_line)
            .collect();
        let key = (project.to_owned(), slug.to_owned());
        let running = self.jobs.build.verifying.contains(&key);
        if let Err(why) = verify_refusal(&feature, running, checks.len()) {
            // Fine with a check to run: setting some is the way on.
            let fix = verify_refusal(&feature, running, 1).is_ok();
            let action = fix.then(|| set_checks(project, slug));
            return self.toast_with(why, Level::Warning, action);
        }
        let machine = match self.placed(&feature, Stage::Verify) {
            Placed::Here => None,
            Placed::There(id) => Some(id),
            Placed::Away(name) => {
                return self.show_warning(format!(
                    "{name} can't be reached: connect it, or pick another place for Verify"
                ));
            }
        };
        if machine.is_none() && self.session(project).is_none() {
            return self.show_error(
                "The checks run in herdr's terminals, and herdr isn't connected".into(),
            );
        }
        // The checks need what the setup copies. A feature made before it
        // copied anything hasn't had one, and a failed one runs again: checks
        // on a half-set-up worktree fail for it, and send fixers after it.
        // Each machine has its own worktrees.
        let now = SetupNow {
            has_commands: setup::has_work(&feature),
            run: setup::standing(&feature, machine.as_deref()),
            running: self.jobs.build.setting_up.contains(&key),
        };
        let first = setup_first(now, true);
        let waits = match first {
            SetupFirst::No => false,
            SetupFirst::Wait => true,
            SetupFirst::Run => self.start_setup_on(project, slug, None, machine.clone()),
        };
        if waits {
            self.jobs.build.pending_verify.insert(key);
            self.publish();
            let title = &feature.title;
            return self.show_warning(format!(
                "Setting up \u{201c}{title}\u{201d}; its checks run once it is done"
            ));
        }
        let now = feature::now();
        let last = feature.verify.as_ref();
        let n = last.map_or(1, |v| v.n + 1);
        // What the last run said stays until its code is read: then the
        // checks that are not run again keep it, where the code is the same.
        let (checks, patch, heads) = last.map_or((Vec::new(), None, Vec::new()), |v| {
            (v.checks.clone(), v.patch.clone(), v.heads.clone())
        });
        if let Some(f) = self.feature_mut(project, slug) {
            f.verify = Some(VerifyRun {
                n,
                started: now,
                checks,
                patch,
                skipped,
                heads,
                machine,
                ..VerifyRun::default()
            });
            f.log(now, format!("Verify run {n} started"));
            self.save_feature(project, slug);
        }
        // A head start: AI review's agent comes next.
        self.ensure_feature_graphs(project, slug);
        self.jobs.build.scopes.insert(key.clone(), scope);
        let marked = (feature.marks.get(&Stage::Build)).and_then(|m| m.patch.clone());
        self.jobs.build.marked.insert(key.clone(), marked);
        self.jobs.build.verifying.insert(key);
        self.publish();
        let title = feature.title.clone();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Verify,
            repo: None,
            what: format!("Verifying \u{201c}{title}\u{201d}"),
        };
        let data = store::dir(None, project, slug);
        let broken = self.projects.shared_error(&feature);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            match broken_or_begin(&feature, broken) {
                Ok(begun) => Done::ChecksBegun {
                    project,
                    slug,
                    n,
                    begun,
                },
                Err(evidence) => Done::Verified {
                    project,
                    slug,
                    n,
                    evidence: write_evidence(&feature, &data, *evidence),
                },
            }
        });
    }
}

impl crate::flow::engine::Engine {
    /// Start the AI review agent of feature `slug` (`title`), Verify passed,
    /// and say so.
    pub(in crate::flow) fn launch_reviewer(&mut self, project: &str, slug: &str, title: &str) {
        if !self.launch_stage_agent(project, slug, Stage::AiReview, &[]) {
            return;
        }
        let run = (self.feature(project, slug)).and_then(|f| f.runs.get(&Stage::AiReview));
        let agent = run.map_or("an agent", |r| r.agent.as_str());
        let what = match run.is_some_and(|r| r.unsent()) {
            true => format!("{agent} waits for its prompt"),
            false => format!("{agent} is reviewing it"),
        };
        self.show_success(format!("\u{201c}{title}\u{201d} passed Verify; {what}"));
    }
}

impl crate::flow::engine::Engine {
    /// The setup of feature `slug` ended: kept, and a Build agent waiting
    /// on it starts.
    pub(in crate::flow) fn setup_done(&mut self, project: &str, slug: &str, report: setup::Report) {
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.setting_up.remove(&key);
        let pending = self.jobs.build.pending.remove(&key);
        let mut checks = self.jobs.build.pending_verify.remove(&key);
        // Checks a failed setup held back run once one works.
        if report.failed.is_none() && self.jobs.build.blocked_verify.remove(&key) {
            let at_verify = self.feature(project, slug).and_then(|f| f.current());
            checks |= at_verify == Some(Stage::Verify);
        }
        let sandbox = self.jobs.build.pending_sandbox.remove(&key);
        self.publish();
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let run = feature.setup.get_or_insert_with(|| SetupRun {
            started: now,
            ..SetupRun::default()
        });
        run.finished = Some(now);
        run.pane = None;
        run.failed = report.failed.clone();
        run.copied = report.copied.clone();
        run.not_copied = report.not_copied.clone();
        run.ran = report.ran.clone();
        match &report.failed {
            None => feature.log(now, "Setup done"),
            Some(why) => feature.log(now, format!("Setup failed: {why}")),
        }
        self.save_feature(project, slug);
        let log = || {
            let target = Target::SetupLog {
                project: project.to_owned(),
                slug: slug.to_owned(),
            };
            Some(("Show log".to_owned(), Button::Open(target)))
        };
        if !report.not_copied.is_empty() {
            let text = setup_copies_text(&title, &report.not_copied);
            crate::problems::report("features", text.clone());
            self.toast_with(text, Level::Warning, log());
        }
        match &report.failed {
            None if report.not_copied.is_empty() => {
                self.show_success(setup_done_text(&title, &report));
            }
            None => {}
            Some(why) => {
                let mut text = setup_failed_text(&title, why);
                crate::problems::report("features", text.clone());
                if pending {
                    text.push_str("; starting the Build agent anyway");
                }
                if checks {
                    text.push_str(
                        "; its checks didn't run: fix it, then Set up again, and they run",
                    );
                }
                self.toast_with(text, Level::Warning, log());
            }
        }
        if checks && report.failed.is_some() {
            self.jobs.build.blocked_verify.insert(key);
            if let Some(f) = self.feature_mut(project, slug) {
                f.log(feature::now(), "Verify didn't run: Setup failed");
                self.save_feature(project, slug);
            }
        } else if checks {
            self.run_verify(project, slug);
        }
        if sandbox {
            self.start_sandbox(project, slug);
        }
        if !pending {
            return;
        }
        let startable = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(Stage::Build));
        if startable {
            self.launch_stage_agent(project, slug, Stage::Build, &[]);
        }
    }

    /// Let `stage`'s agent of feature `slug` go on after a milestone stop.
    pub(in crate::flow) fn continue_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let run = feature
            .runs
            .get(&stage)
            .filter(|_| feature.status == Status::Open && feature.current() == Some(stage));
        let Some(stop) = run.and_then(|r| r.stop()) else {
            // As its page asks now (ADR 0004).
            if let Some(run) = run {
                let at = self.next_in(feature, stage);
                let next = run.next(at.agent, at.locked, crate::features::rows::gate_doc(stage));
                return self.say_next(project, slug, stage, next);
            }
            let title = &feature.title;
            return self.show_warning(format!(
                "The {} agent of \u{201c}{title}\u{201d} isn't stopped at a milestone",
                stage.label()
            ));
        };
        // Its agent can't be told, and a fresh one would build beside it.
        let away = |r: &&feature::agents::StageRun| {
            r.pane.as_deref().is_some_and(|p| self.pane_out_of_reach(p))
        };
        if let Some(run) = run.filter(away) {
            let name = run.machine.as_deref().map(|id| self.machine_name(id));
            let name = name.unwrap_or_else(|| "Its machine".to_owned());
            return self.show_warning(format!("{name} can't be reached: Continue once it is back"));
        }
        self.go_on_from(project, slug, stage, stop, true);
    }

    /// `stage`'s agent of feature `slug` goes on from `stop`. `asked`: the user
    /// said so, and hears it did.
    pub(in crate::flow) fn go_on_from(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        stop: feature::agents::Stop,
        asked: bool,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = &feature.title;
        let Some(run) = feature.runs.get(&stage).cloned() else {
            return;
        };
        // Past the plan's milestones what's left is fixes an agent wrote in as
        // milestones: they go as the round they came from, not one by one.
        let names = self.projects.names(&feature);
        let values = agents::vars(&feature, &names, &store::dir(None, project, slug), stage);
        if feature.fix_round.is_none()
            && feature.last_fix_round.is_some()
            && planned_milestones(&values).is_some_and(|n| stop.done as usize >= n)
        {
            self.continue_fixes(project, slug, asked);
            return;
        }
        let alive = run.agent_key().is_some() && self.stage_run_state(project, &run).1;
        let fresh = feature.fresh_milestones;
        let mut sent = Err(String::from(TAB_GONE));
        if fresh {
            sent = Err(String::from("each milestone gets a fresh agent"));
        } else if alive {
            sent = crate::features::prompts::render_builtin("continue", &values)
                .map_err(|e| e.to_string())
                .and_then(|line| self.tell_build_agent(&feature, SendKind::Continue, line.trim()));
        }
        if let Err(why) = sent {
            if alive && !fresh {
                tracing::warn!("letting the Build agent of {project}/{slug} go on: {why}");
            }
            // A fresh agent goes on from build.md.
            if !self.launch_stage_agent(project, slug, stage, &[]) {
                return;
            }
            // Until it ticks more, the log still says the stop it went on from.
            let n = self
                .feature(project, slug)
                .and_then(|f| f.runs.get(&stage))
                .map_or(0, |r| r.n);
            let mut watch = Watch::of(n);
            watch.went_on = Some(stop.done);
            let key = (project.to_owned(), slug.to_owned(), stage);
            self.watching.fresh(key, watch);
            // The one before has done its milestone: its idle chat goes,
            // or a tab would pile up per milestone. One at work stays.
            let working = matches!(
                self.stage_run_state(project, &run).0,
                Some(AgentStatus::Working | AgentStatus::Blocked)
            );
            if fresh
                && alive
                && !working
                && let Some(pane) = run.pane.as_deref()
            {
                self.close_herdr_pane(pane);
            }
            return;
        }
        let now = feature::now();
        if let Some(r) = self
            .feature_mut(project, slug)
            .and_then(|f| f.runs.get_mut(&stage))
        {
            r.went_on();
        }
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(
                now,
                format!(
                    "{} goes on after milestone {} of {}",
                    stage.label(),
                    stop.done,
                    stop.total
                ),
            );
            self.save_feature(project, slug);
        }
        // It waits for the agent to work again.
        let key = (project.to_owned(), slug.to_owned(), stage);
        let mut watch = Watch::of(run.n);
        watch.went_on = Some(stop.done);
        self.watching.fresh(key, watch);
        if asked {
            self.show_success(format!(
                "{} of \u{201c}{title}\u{201d} goes on with milestone {} of {}",
                stage.label(),
                stop.done + 1,
                stop.total
            ));
        }
    }

    /// Run `n` of Verify's checks of feature `slug` came back with
    /// `evidence`: written, then marked done, or the failures sent to the
    /// Build agent.
    pub(in crate::flow) fn verify_done(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        evidence: Evidence,
    ) {
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.verifying.remove(&key);
        self.jobs.build.stops.remove(&key);
        self.jobs.build.scopes.remove(&key);
        let marked = self.jobs.build.marked.remove(&key);
        self.publish();
        let now = feature::now();
        let passed = evidence.passed();
        let failures = evidence.failures();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(run) = feature.verify.as_mut().filter(|v| v.n == n) else {
            return;
        };
        run.finished = Some(now);
        run.patch = Some(evidence.patch.clone()).filter(|p| !p.is_empty());
        run.passed = Some(passed);
        run.failures = failures.clone();
        // Nothing ran on this code: the last run's say nothing of it.
        if evidence.outcomes.is_empty() {
            for check in &mut run.checks {
                check.outcome = None;
            }
        }
        // A run on older code goes again: that one will say.
        if !outdated(feature, &evidence) {
            feature::fix_round::verify_ended(&mut feature.verify_fixes, n, &evidence);
            feature.verify_failed.extend(failures.iter().cloned());
        }
        // A round asked while it ran keeps what it failed in the end.
        let ran = feature.verify.clone().unwrap_or_default();
        if let Some(fix) = feature.verify_fixes.last_mut().filter(|f| f.run == n) {
            let ended = feature::fix_round::VerifyFix::new(fix.round, &ran, fix.agent.clone());
            (fix.failures, fix.why, fix.at) = (ended.failures, ended.why, ended.at);
        }
        let first = failures
            .first()
            .cloned()
            .unwrap_or_else(|| "see evidence.md".into());
        if passed {
            feature.log(now, format!("Verify run {n} passed"));
        } else {
            feature.log(now, format!("Verify run {n} failed: {first}"));
        }
        let title = feature.title.clone();
        let snapshot = feature.clone();
        self.save_feature(project, slug);
        if outdated(&snapshot, &evidence) {
            // Build's mark is as it was when they started: they read newer
            // code than it, which another run would only read again. The
            // code changed, as the next probe would say.
            let build = (snapshot.marks.get(&Stage::Build)).and_then(|m| m.patch.clone());
            if marked == Some(build) {
                tracing::info!("feature {project}/{slug}: Verify ran on newer code than Build's");
                return self.feature_code_is(project, slug, &evidence.patch);
            }
            // Build was marked done on other code while the checks ran:
            // they run again on it.
            tracing::info!("feature {project}/{slug}: Verify ran on older code; again");
            return self.recheck(project, slug);
        }
        if passed {
            if !verify_holds(&snapshot, &evidence) {
                return self.show_warning(format!(
                    "\u{201c}{title}\u{201d} passed Verify, but its code couldn't be read; run the checks again"
                ));
            }
            if let Some(f) = self.feature_mut(project, slug) {
                f.tick(now, "gerdr", Some(&evidence.patch));
                self.save_feature(project, slug);
            }
            // A round Verify asked is done with once it passes, its fixes
            // ticked or not: nothing it was for is left.
            let asker = (snapshot.fix_round.as_ref()).and_then(|r| {
                feature::fix_round::asker(r.n, &snapshot.verify_fixes, &snapshot.fix_asked)
            });
            if asker == Some(Stage::Verify) {
                self.end_fix_round(project, slug, false);
            }
            self.feature_cursor_to_current_of(project, slug);
            return self.start_reviewer(project, slug, &title);
        }
        if snapshot.status != Status::Open || snapshot.current() != Some(Stage::Verify) {
            return self.show_warning(format!("Verify of \u{201c}{title}\u{201d} failed: {first}"));
        }
        // A plan asked while the checks ran takes what failed after; one still
        // being written takes it once written (`fix_plan_read`).
        let ready = (snapshot.fix_round.as_ref())
            .is_some_and(|r| r.phase() == feature::fix_round::FixPhase::Ready);
        if ready && self.send_late_verify_failures(project, slug) {
            return;
        }
        // A check cut short says nothing of the code: no fix to ask for.
        if let Some(cut) = evidence.outcomes.iter().find(|o| o.interrupted) {
            let (command, how) = (&cut.command, cut.how());
            return self.show_warning(format!(
                "The checks of \u{201c}{title}\u{201d} didn't all run: `{command}` {how}"
            ));
        }
        // Nor does the machine failing them: they run again, with no agent.
        if let Some(error) = (snapshot.verify.as_ref()).and_then(feature::verify::machine_failure) {
            let again = Button::act(project, slug, crate::flow::Act::RerunFailedChecks);
            return self.toast_with(
                format!(
                    "Verify of \u{201c}{title}\u{201d} failed because of the machine, not its code: {error}"
                ),
                Level::Warning,
                Some(("Run failed".into(), again)),
            );
        }
        self.show_warning(format!("Verify of \u{201c}{title}\u{201d} failed: {first}"));
    }

    /// Verify of feature `slug` (`title`) passed: AI review's page shows and
    /// its agent starts on it behind that, and the toast says so. A reviewer
    /// that can't start says why itself, and the panel's Enter starts it
    /// later.
    /// A later review with nothing left to check reads what changed first:
    /// only tests, and it passes with no agent (`review_scope`).
    pub(in crate::flow) fn start_reviewer(&mut self, project: &str, slug: &str, title: &str) {
        let reviewing = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(Stage::AiReview));
        if !reviewing {
            return self.show_success(format!("\u{201c}{title}\u{201d} passed Verify"));
        }
        self.show_stage_page(project, slug);
        if let Some(reviewed) = self.review_may_skip(project, slug) {
            return self.read_review_scope(project, slug, title, reviewed);
        }
        self.launch_reviewer(project, slug, title);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_setup_shows_once_published() {
        let mut engine =
            crate::flow::engine::Engine::new(Box::new(crate::flow::engine::Fake::default()));
        let key = |slug: &str| ("p".to_owned(), slug.to_owned());
        engine.jobs.build.setting_up.insert(key("s"));
        assert!(
            !engine.setting_up("p", "s"),
            "the view only, until published"
        );
        engine.publish();
        assert!(engine.setting_up("p", "s"));
        assert!(!engine.setting_up("p", "t"));
    }

    /// An engine whose feature `a` of project `p`, Build marked done on
    /// `p1`, has Verify's run 1 going, started with Build marked on `started`.
    fn verifying(started: &str) -> crate::flow::engine::Engine {
        use crate::feature::{Stage, verify::VerifyRun};
        let mut engine =
            crate::flow::engine::Engine::new(Box::new(crate::flow::engine::Fake::default()));
        let mut f = crate::features::fixtures::feature("a", Vec::new(), 4);
        f.project = "p".into();
        f.marks.get_mut(&Stage::Build).unwrap().patch = Some("p1".into());
        f.verify = Some(VerifyRun {
            n: 1,
            ..VerifyRun::default()
        });
        engine.view.features.all.insert("p".into(), vec![f]);
        let key = ("p".to_owned(), "a".to_owned());
        engine.jobs.build.verifying.insert(key.clone());
        engine.jobs.build.marked.insert(key, Some(started.into()));
        engine
    }

    /// Run 1 of `engine`'s feature `a` ends, having run on code `patch`: the
    /// stage it is at then.
    fn ended_on(
        engine: &mut crate::flow::engine::Engine,
        patch: &str,
    ) -> Option<crate::feature::Stage> {
        let evidence = crate::feature::verify::Evidence {
            patch: patch.into(),
            ..Default::default()
        };
        engine.verify_done("p", "a", 1, evidence);
        engine.feature("p", "a").unwrap().current()
    }

    #[test]
    fn checks_on_code_newer_than_builds_send_it_back_and_never_loop() {
        use crate::feature::Stage;
        let mut engine = verifying("p1");
        assert_eq!(ended_on(&mut engine, "p2"), Some(Stage::Build));
    }

    #[test]
    fn checks_on_code_older_than_builds_leave_builds_mark() {
        use crate::feature::Stage;
        let mut engine = verifying("p0");
        assert_eq!(ended_on(&mut engine, "p0"), Some(Stage::Verify));
    }
}
