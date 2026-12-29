//! Work that waits for a feature's setup (`feature::setup_waits`): the Build
//! agent's start, Verify's checks, the sandbox's start, and repositories that
//! joined while a setup ran. Each asks `waits_for_setup` before it starts, and
//! `setup_done` lets it go on. What a failed setup means (ADR 0045):
//!
//! | work    | asked for         | the setup it waited for failed    |
//! |---------|-------------------|-----------------------------------|
//! | Build   | runs it again     | starts: its agent can fix why     |
//! | checks  | runs it again     | held until a setup works          |
//! | sandbox | starts            | starts, and the user is told      |

use crate::{
    feature::{
        self, Stage, Status,
        sandbox_run::Proc,
        setup::{self, SetupRun},
        setup_waits::Work,
    },
    features::stages::build::{
        SetupFirst, SetupNow, setup_copies_text, setup_done_text, setup_failed_text, setup_first,
    },
    flow::button::{Button, Target},
    machines::work::Placed,
    ui::toast::Level,
};

/// Why a setup that the flow daemon was stopped in the middle of failed.
const CUT_OFF: &str = "cut off: gerdr's flow daemon stopped";

impl crate::flow::engine::Engine {
    /// Whether `work` of feature `slug` on machine `place` (`None`: this one)
    /// has to wait for the setup there, which starts if it doesn't run: then
    /// it starts by itself once that is done, and the user is told. `fresh`:
    /// a setup that failed runs again for it.
    pub(in crate::flow) fn waits_for_setup(
        &mut self,
        project: &str,
        slug: &str,
        work: Work,
        place: Option<&str>,
        fresh: bool,
    ) -> bool {
        if !self.setup_comes_first(project, slug, place, fresh) {
            // Started some other way than by the setup's end: it waits no more.
            self.end_setup_wait(project, slug, &work);
            return false;
        }
        let what = match work {
            Work::Build => "the Build agent starts",
            Work::Checks(_) => "its checks run",
            Work::Sandbox => "its sandbox starts",
        };
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.setup_waits.add(work);
        let title = feature.title.clone();
        self.save_feature(project, slug);
        self.show_warning(format!(
            "Setting up \u{201c}{title}\u{201d}; {what} once it is done"
        ));
        true
    }

    /// Whether a setup of feature `slug` has to end before work on machine
    /// `place` starts. It starts the one that work needs, unless another runs.
    fn setup_comes_first(
        &mut self,
        project: &str,
        slug: &str,
        place: Option<&str>,
        fresh: bool,
    ) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            return false;
        };
        let key = (project.to_owned(), slug.to_owned());
        let runs = self.jobs.build.setting_up.contains(&key);
        let there = (feature.setup.as_ref()).is_some_and(|run| run.machine.as_deref() == place);
        let now = SetupNow {
            has_work: setup::has_work(feature),
            run: setup::standing(feature, place),
            running: runs && there,
            elsewhere: runs && !there,
        };
        match setup_first(now, fresh) {
            SetupFirst::No => false,
            SetupFirst::Wait => true,
            SetupFirst::Run => self.start_setup_on(project, slug, None, place.map(str::to_owned)),
        }
    }

    /// Nothing of `work`'s kind waits for the setup of feature `slug` now:
    /// whether some did.
    pub(in crate::flow) fn end_setup_wait(
        &mut self,
        project: &str,
        slug: &str,
        work: &Work,
    ) -> bool {
        let ended = (self.feature_mut(project, slug)).is_some_and(|f| f.setup_waits.end(work));
        if ended {
            self.save_feature(project, slug);
        }
        ended
    }

    /// Repositories `keys` of feature `slug` joined while a setup runs: they
    /// are set up after it.
    pub(in crate::flow) fn set_up_later(&mut self, project: &str, slug: &str, keys: &[String]) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let joined = &mut feature.setup_waits.joined;
        joined.extend(keys.iter().cloned());
        joined.sort();
        joined.dedup();
        self.save_feature(project, slug);
    }

    /// Whether the Build agent of feature `slug` waits for its setup (see
    /// `waits_for_setup`).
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
        if !self.waits_for_setup(project, slug, Work::Build, place.as_deref(), fresh) {
            return false;
        }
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
        true
    }

    /// The setup of feature `slug` ended: kept, and what waits for it goes on.
    pub(in crate::flow) fn setup_done(&mut self, project: &str, slug: &str, report: setup::Report) {
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.build.setting_up.remove(&key);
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
        // One of repositories that joined keeps why the others failed.
        let earlier = run.failed.take().filter(|_| run.finished.is_none());
        run.finished = Some(now);
        run.pane = None;
        run.command = None;
        run.failed = report.failed.clone().or(earlier);
        run.copied = report.copied.clone();
        run.not_copied = report.not_copied.clone();
        run.ran = report.ran.clone();
        let ended = run.machine.clone();
        match &report.failed {
            None => feature.log(now, "Setup done"),
            Some(why) => feature.log(now, format!("Setup failed: {why}")),
        }
        feature.drop_stale_waits();
        let waits = feature.setup_waits.clone();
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
                // What waited for this one: another machine's is still to come.
                let its = |engine: &Self, work: &Work| {
                    waits.joined.is_empty()
                        && engine.wait_place(project, slug, work) == Some(ended.clone())
                };
                if waits.build && its(self, &Work::Build) {
                    text.push_str("; starting the Build agent anyway");
                }
                if waits.sandbox && its(self, &Work::Sandbox) {
                    text.push_str("; starting its sandbox anyway");
                }
                if waits.checks_wait() && its(self, &Work::Checks(Default::default())) {
                    text.push_str(
                        "; its checks didn't run: fix it, then Set up again, and they run",
                    );
                }
                self.toast_with(text, Level::Warning, log());
            }
        }
        self.after_setup(project, slug, Some(ended));
    }

    /// The machine `work` of feature `slug` goes on, `None` in it for this one;
    /// `None` while that can't be reached.
    fn wait_place(&self, project: &str, slug: &str, work: &Work) -> Option<Option<String>> {
        let feature = self.feature(project, slug)?;
        let placed = match work {
            Work::Build => self.placed(feature, Stage::Build),
            Work::Checks(_) => self.placed(feature, Stage::Verify),
            Work::Sandbox => self.sandbox_placed(feature),
        };
        match placed {
            Placed::Here => Some(None),
            Placed::There(id) => Some(Some(id)),
            Placed::Away(_) => None,
        }
    }

    /// What waits for the setup of feature `slug` goes on, now that the one on
    /// machine `ended` did (`None`: none ended, the daemon looks). Each looks at
    /// the setup of its own machine, and waits on if that has to run. One that
    /// just failed doesn't run again: that would never end.
    fn after_setup(&mut self, project: &str, slug: &str, ended: Option<Option<String>>) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let joined = std::mem::take(&mut feature.setup_waits.joined);
        let waits = feature.setup_waits.clone();
        if !joined.is_empty() {
            self.save_feature(project, slug);
            self.start_setup_of(project, slug, Some(joined));
        }
        let works = [
            (waits.build).then_some((Work::Build, true)),
            (waits.checks).map(|c| (Work::Checks(c.scope), !c.held)),
            (waits.sandbox).then_some((Work::Sandbox, false)),
        ];
        for (work, fresh) in works.into_iter().flatten() {
            // Its machine is away, or its project isn't open here yet: later.
            let Some(place) = self.wait_place(project, slug, &work) else {
                continue;
            };
            let fresh = fresh && ended.as_ref() != Some(&place);
            if self.setup_comes_first(project, slug, place.as_deref(), fresh)
                || (place.is_none() && !self.session_runs(project))
            {
                continue;
            }
            self.start_waiting(project, slug, work, place.as_deref());
        }
    }

    /// Start `work` of feature `slug`, the setup on its machine `place` ended.
    fn start_waiting(&mut self, project: &str, slug: &str, work: Work, place: Option<&str>) {
        if let Work::Checks(_) = work {
            let Some(feature) = self.feature_mut(project, slug) else {
                return;
            };
            if setup::standing(feature, place).is_some_and(|run| run.failed.is_some()) {
                if let Some(checks) = feature.setup_waits.checks.as_mut().filter(|c| !c.held) {
                    checks.held = true;
                    feature.log(feature::now(), "Verify didn't run: Setup failed");
                    self.save_feature(project, slug);
                }
                return;
            }
        }
        self.end_setup_wait(project, slug, &work);
        match work {
            Work::Build => {
                self.launch_stage_agent(project, slug, Stage::Build, &[]);
            }
            Work::Checks(scope) => self.run_checks(project, slug, scope),
            Work::Sandbox => self.start_sandbox(project, slug),
        }
    }

    /// The features of `project` with work waiting for a setup, or a setup the
    /// flow daemon was stopped in the middle of: the work goes on, and a setup
    /// nothing waits for ends as failed.
    pub(in crate::flow) fn setup_waits_tick(&mut self, project: &str) {
        let cut = |f: &feature::Feature| {
            f.status == Status::Open
                && (f.setup.as_ref()).is_some_and(|run| run.finished.is_none() && run.started != 0)
        };
        let found: Vec<String> = (self.view.features.all.get(project))
            .into_iter()
            .flatten()
            .filter(|f| f.writer.is_none() && (cut(f) || !f.setup_waits.is_empty()))
            .map(|f| f.slug.clone())
            .collect();
        for slug in found {
            let key = (project.to_owned(), slug.clone());
            if (self.feature_mut(project, &slug)).is_some_and(|f| f.drop_stale_waits()) {
                self.save_feature(project, &slug);
            }
            if self.jobs.build.setting_up.contains(&key) {
                continue;
            }
            // Repositories that joined wait for its end, not for it to work.
            let waits = |f: &feature::Feature| {
                let w = &f.setup_waits;
                w.build || w.sandbox || w.checks.is_some()
            };
            if (self.feature(project, &slug)).is_some_and(|f| cut(f) && !waits(f)) {
                self.setup_cut_off(project, &slug);
            }
            self.after_setup(project, &slug, None);
        }
    }

    /// The flow daemon was stopped in the middle of feature `slug`'s setup, and
    /// nothing waits for it: it failed, and what it ran here ends.
    fn setup_cut_off(&mut self, project: &str, slug: &str) {
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(run) = feature.setup.as_mut() else {
            return;
        };
        run.command.take().iter().for_each(Proc::kill_group);
        run.finished = Some(now);
        run.pane = None;
        run.failed = Some(CUT_OFF.to_owned());
        feature.log(now, format!("Setup failed: {CUT_OFF}"));
        self.save_feature(project, slug);
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        feature::{
            Feature, Stage,
            setup::{Report, SetupRun},
            verify::Scope,
        },
        features::fixtures,
        flow::engine::{Engine, tests as engines},
    };

    /// An engine whose feature `p/a`, with `done` stages done, has worktrees
    /// `api` and `web` that are there, a check each, and a sandbox to run.
    /// Its project's session runs.
    fn engine(name: &str, done: usize) -> (Engine, std::path::PathBuf) {
        let root = engines::root(name);
        let (mut engine, fake) = engines::engine(&root);
        let repos = ["api", "web"].map(|name| {
            let mut repo = fixtures::repo(name, true);
            repo.main = root.join(name);
            repo.worktree = root.join("wt").join(name);
            std::fs::create_dir_all(&repo.worktree).unwrap();
            repo
        });
        let mut f = fixtures::feature("a", repos.into(), done);
        f.project = "p".into();
        f.root.clone_from(&root);
        f.dir = root.join("wt");
        engine.view.features.all.insert("p".into(), vec![f]);
        let workflow = &mut engine.projects.projects[0].workflow;
        for repo in ["api", "web"] {
            (workflow.verify).insert(repo.into(), vec!["true".into()]);
            workflow.run.insert(repo.into(), vec!["true".into()]);
        }
        (fake.sessions.lock().unwrap()).insert("gerdr-p".into(), Default::default());
        (engine, root)
    }

    fn key() -> (String, String) {
        ("p".into(), "a".into())
    }

    fn feature(engine: &mut Engine) -> &mut Feature {
        engine.feature_mut("p", "a").unwrap()
    }

    /// Its setup is one `run` that started now on `machine`, running.
    fn running(engine: &mut Engine, machine: Option<&str>) {
        feature(engine).begin_setup(SetupRun {
            machine: machine.map(str::to_owned),
            started: crate::feature::now(),
            ..SetupRun::default()
        });
        engine.jobs.build.setting_up.insert(key());
        engine.publish();
    }

    /// Its last setup here ended a moment ago, failed for `why` if so.
    fn ended(engine: &mut Engine, why: Option<&str>) {
        feature(engine).begin_setup(SetupRun {
            started: crate::feature::now(),
            finished: Some(crate::feature::now()),
            failed: why.map(str::to_owned),
            ..SetupRun::default()
        });
    }

    fn setting_up(engine: &Engine) -> bool {
        engine.jobs.build.setting_up.contains(&key())
    }

    fn failed(why: &str) -> Report {
        Report {
            failed: Some(why.into()),
            ..Report::default()
        }
    }

    #[test]
    fn one_check_that_waited_runs_alone() {
        let (mut engine, _) = engine("wait-scope", 4);
        running(&mut engine, None);
        let one = Scope::Only(vec![("api".into(), "true".into())]);
        engine.run_checks("p", "a", one.clone());
        assert!(engine.jobs.build.verifying.is_empty());
        engine.setup_done("p", "a", Report::default());
        assert_eq!(engine.jobs.build.scopes.get(&key()), Some(&one));
    }

    #[test]
    fn checks_that_wait_go_on_after_a_restart() {
        let (mut was, root) = engine("wait-restart", 4);
        running(&mut was, None);
        was.run_checks("p", "a", Scope::All);
        let kept = serde_json::to_string(feature(&mut was)).unwrap();
        // The daemon is a new one, and the setup's thread went with the old.
        let (mut engine, _) = engine("wait-restart-2", 4);
        *feature(&mut engine) = serde_json::from_str(&kept).unwrap();
        engine.flow_tick("p", std::time::Instant::now());
        assert!(setting_up(&engine), "the setup runs again");
        engine.setup_done("p", "a", Report::default());
        assert!(engine.jobs.build.verifying.contains(&key()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_setup_cut_off_with_nothing_waiting_ends_failed() {
        let (mut engine, _) = engine("cut-off", 3);
        running(&mut engine, None);
        engine.jobs.build.setting_up.clear();
        engine.flow_tick("p", std::time::Instant::now());
        assert!(!setting_up(&engine));
        let run = feature(&mut engine).setup.clone().unwrap();
        assert!(run.finished.is_some(), "a move of the feature waits for it");
        let why = run.failed.expect("said");
        assert!(why.starts_with("cut off"), "{why}");
    }

    #[test]
    fn build_here_wants_the_setup_here() {
        let (mut engine, _) = engine("wait-machine", 3);
        running(&mut engine, Some("box"));
        engine.start_stage_agent_now("p", "a", Stage::Build, false);
        engine.setup_done("p", "a", Report::default());
        assert!(setting_up(&engine), "none ran here yet");
        assert!(!feature(&mut engine).runs.contains_key(&Stage::Build));
    }

    #[test]
    fn a_repository_that_joined_keeps_the_others_failure() {
        let (mut engine, _) = engine("wait-joined", 4);
        ended(&mut engine, Some("api: `npm ci` exited with 1"));
        assert!(engine.start_setup_of("p", "a", Some(vec!["web".into()])));
        engine.run_checks("p", "a", Scope::All);
        engine.setup_done("p", "a", Report::default());
        assert!(engine.jobs.build.verifying.is_empty());
        let run = feature(&mut engine).setup.clone().unwrap();
        assert_eq!(run.failed.as_deref(), Some("api: `npm ci` exited with 1"));
    }

    #[test]
    fn a_repository_joining_while_a_setup_runs_is_set_up_after_it() {
        let (mut engine, _) = engine("join-later", 3);
        running(&mut engine, None);
        engine.start_setup_of("p", "a", Some(vec!["web".into()]));
        engine.setup_done("p", "a", Report::default());
        assert!(setting_up(&engine), "its own setup runs now");
        engine.setup_done("p", "a", Report::default());
        assert!(!setting_up(&engine), "once");
    }

    #[test]
    fn checks_a_failed_setup_holds_run_once_one_works() {
        let (mut engine, _) = engine("wait-held", 4);
        running(&mut engine, None);
        engine.run_checks("p", "a", Scope::All);
        for _ in 0..2 {
            engine.setup_done("p", "a", failed("api: x"));
            assert!(feature(&mut engine).setup_waits.checks_held());
            // Looking again starts nothing by itself.
            engine.flow_tick("p", std::time::Instant::now());
            assert!(!setting_up(&engine));
        }
        assert!(feature(&mut engine).verify.is_none());
        engine.setup_done("p", "a", Report::default());
        assert!(feature(&mut engine).setup_waits.is_empty());
        assert!(engine.jobs.build.verifying.contains(&key()));
    }

    #[test]
    fn waiting_checks_and_sandbox_can_be_stopped() {
        use crate::features::stages::gerdr_sandbox::StopFor;
        let (mut engine, _) = engine("wait-stop", 4);
        running(&mut engine, None);
        engine.run_checks("p", "a", Scope::All);
        engine.start_sandbox("p", "a");
        engine.stop_checks("p", "a", None);
        engine.finish_stop("p", "a", StopFor::Stop);
        assert!(feature(&mut engine).setup_waits.is_empty());
        engine.setup_done("p", "a", Report::default());
        assert!(engine.jobs.build.verifying.is_empty());
        assert!(feature(&mut engine).sandbox.is_none());
    }

    #[test]
    fn work_waits_until_its_project_runs() {
        let (mut engine, _) = engine("wait-session", 4);
        running(&mut engine, None);
        engine.run_checks("p", "a", Scope::All);
        let session = engine.projects.projects[0].session.clone();
        engine.projects.projects[0].session = "closed".into();
        engine.setup_done("p", "a", Report::default());
        assert!(feature(&mut engine).setup_waits.checks_wait());
        engine.projects.projects[0].session = session;
        engine.flow_tick("p", std::time::Instant::now());
        assert!(engine.jobs.build.verifying.contains(&key()));
    }

    #[test]
    fn a_repository_that_joined_does_not_set_up_the_rest() {
        let (mut engine, _) = engine("wait-rest", 4);
        // Someone else's code: never set up. The user's own repository is.
        assert!(engine.start_setup_of("p", "a", Some(vec!["web".into()])));
        engine.setup_done("p", "a", Report::default());
        assert!(!setting_up(&engine), "not unasked");
        engine.run_checks("p", "a", Scope::All);
        assert!(setting_up(&engine), "the checks need all of it");
    }

    #[test]
    fn a_sandbox_here_waits_and_starts_even_if_the_setup_fails() {
        let (mut engine, _) = engine("wait-sandbox", 3);
        running(&mut engine, None);
        engine.start_sandbox("p", "a");
        assert!(feature(&mut engine).sandbox.is_none(), "it waits");
        engine.setup_done("p", "a", failed("api: x"));
        assert!(feature(&mut engine).sandbox.is_some());
    }
}
