//! The Build and Verify stages of features, run by gerdr.
//!
//! Setup: once a feature's worktrees are made, the store file's setup
//! commands run off the thread (see `feature::setup`), shown in the tasks
//! panel. The Build agent, Verify's checks and the sandbox wait for it
//! (see `feature::setup_waits`).
//!
//! Build: its agent (see `feature_agents`) builds the plan's milestones
//! right through in the touched worktrees, commits each and ticks it in
//! `build.md`, marking `[~]` what it is at work on. One resting with some left
//! is told to go on; only one that gets no further waits at a milestone gate
//! for the user (`continue_stage_agent`). With a fresh agent per milestone
//! each stops at its milestone and gerdr starts the next. With every milestone
//! ticked and the agent done, gerdr reads the code: nothing uncommitted,
//! no change in an untouched repository, at least one commit. Then gerdr
//! marks Build done on that code and runs Verify.
//!
//! Verify: the store file's checks (see `feature::verify`) run in terminals
//! (see `feature_checks`), and are waited for off the
//! thread; `evidence.md` is written either way. Passing marks Verify done
//! on the code the checks ran on. Failing waits for the user, who runs the
//! checks again or plans the fixes (see `feature_fix`); the fixes' commits
//! send the feature back to Build (the patch watch), and the loop goes
//! round. A project without checks keeps Verify a manual mark.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use crate::{
    chrome::Dot,
    feature::{
        self, Feature, Stage, Status,
        patch::Reading,
        setup::{self, SetupRun},
        verify::{self, Evidence, Scope},
    },
    features::stages::{checks::checks_running, code_check::Refusal},
    flow::button::{Button, Target},
    panes::herdr::AgentStatus,
};

/// A feature: its project and slug.
type Key = (String, String);

/// Why a line couldn't reach a stage's agent, its tab closed.
pub(crate) const TAB_GONE: &str = "its tab is gone";
/// Why a line couldn't reach a stage's agent, its CLI gone from its tab.
pub(crate) const AGENT_QUIT: &str = "its agent has quit";
/// Who gets fixes when the last Build agent can't.
pub(crate) const FRESH_BUILD_AGENT: &str = "a fresh Build agent";

/// What Build and Verify keep while gerdr runs; not saved.
#[derive(Debug, Default)]
pub(crate) struct BuildState {
    /// Features being set up now.
    pub(crate) setting_up: BTreeSet<Key>,
    /// Features whose Verify checks run now.
    pub(crate) verifying: BTreeSet<Key>,
    /// Which checks the next run of a feature's runs, while its code is read.
    pub(crate) scopes: BTreeMap<Key, Scope>,
    /// The code Build was marked done on as a feature's running checks
    /// started: `None` for no mark, or one not bound to code.
    pub(crate) marked: BTreeMap<Key, Option<String>>,
    /// What stops the running checks of a feature, by their index.
    pub(crate) stops: BTreeMap<Key, Arc<Vec<AtomicBool>>>,
    /// What stops a feature's sandbox being started; there too while it is
    /// being stopped, so one thing happens to it at a time.
    pub(crate) sandbox_stops: BTreeMap<Key, Arc<AtomicBool>>,
}

/// Whether work waits for the feature's setup (see `setup_waits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetupFirst {
    /// Start it now.
    No,
    /// A setup runs: it starts once that is done.
    Wait,
    /// Run the setup, then start it.
    Run,
}

/// A feature's setup as work about to start on a machine finds it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SetupNow<'a> {
    /// It has a worktree to set up.
    pub(crate) has_work: bool,
    /// Where the last run on that machine stands.
    pub(crate) run: Option<&'a SetupRun>,
    /// It runs now, on that machine.
    pub(crate) running: bool,
    /// One runs now on another machine: one runs at a time.
    pub(crate) elsewhere: bool,
}

/// Whether work starting waits for the setup, as it is `now`. One never run,
/// or cut short by gerdr quitting, runs first; a failed one runs again for
/// work that is `fresh`: just asked for, and wanting a setup that works.
pub(crate) fn setup_first(now: SetupNow, fresh: bool) -> SetupFirst {
    if !now.has_work {
        return SetupFirst::No;
    }
    if now.running {
        return SetupFirst::Wait;
    }
    let wanted = now.run.is_none_or(|run| {
        run.finished.is_none() || run.rest_lacks || (run.failed.is_some() && fresh)
    });
    match (wanted, now.elsewhere) {
        (false, _) => SetupFirst::No,
        (true, true) => SetupFirst::Wait,
        (true, false) => SetupFirst::Run,
    }
}

/// What reading the code says of a Build agent done with every
/// milestone.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BuildCheck {
    /// Touched repositories with uncommitted changes.
    Dirty(Vec<String>),
    /// Untouched repositories with changes.
    Stray(Vec<String>),
    /// No touched repository has a commit.
    NoCommits,
    Holds,
}

impl BuildCheck {
    fn of(reading: &Reading) -> Self {
        if !reading.dirty.is_empty() {
            Self::Dirty(reading.dirty.clone())
        } else if !reading.stray.is_empty() {
            Self::Stray(reading.stray.clone())
        } else if reading.commits.values().all(|n| *n == 0) {
            Self::NoCommits
        } else {
            Self::Holds
        }
    }

    /// Why Build isn't done, for the agent's line: "not ready: …".
    fn why(&self) -> String {
        match self {
            Self::Dirty(repos) => format!("uncommitted changes in {}", repos.join(", ")),
            Self::Stray(repos) => format!(
                "Build changed {}, which the feature doesn't touch",
                repos.join(", ")
            ),
            Self::NoCommits => "no commits yet".into(),
            Self::Holds => String::new(),
        }
    }

    /// What the agent is told, if it can mend it itself.
    fn nudge(&self, branch: &str) -> Option<String> {
        match self {
            Self::Dirty(repos) => Some(format!(
                "gerdr found uncommitted changes in {}. Please commit them on {branch}, then stop.",
                repos.join(", ")
            )),
            Self::NoCommits => Some(format!(
                "gerdr found no commits on {branch}. Please commit each milestone's work, then stop."
            )),
            Self::Stray(_) | Self::Holds => None,
        }
    }
}

/// How many milestones the plan a prompt's `values` point at has: none if
/// it can't be read or has none, as nothing can be said from it then.
pub(crate) fn planned_milestones(values: &crate::features::prompts::render::Vars) -> Option<usize> {
    let plan = std::fs::read_to_string(values.get("plan.path")?).ok()?;
    let (_, total) = feature::artifacts::milestones(&plan);
    (total > 0).then_some(total)
}

/// The toast's button that opens the checks of feature `slug`.
pub(crate) fn set_checks(project: &str, slug: &str) -> (String, Button) {
    let target = Target::Checks {
        project: project.to_owned(),
        slug: slug.to_owned(),
    };
    ("Set checks".to_owned(), Button::Open(target))
}

/// Write `evidence` of `feature` to its file in `data`; a file that can't be
/// written is one more thing that failed.
pub(crate) fn write_evidence(feature: &Feature, data: &Path, mut evidence: Evidence) -> Evidence {
    let path = data.join(verify::EVIDENCE);
    let written =
        crate::projects::write_atomic(&path, verify::markdown(feature, &evidence).as_bytes());
    if let Err(err) = written {
        tracing::warn!("writing {}: {err}", path.display());
        evidence
            .problems
            .push(format!("couldn't write {}: {err}", verify::EVIDENCE));
    }
    evidence
}

/// Whether Verify's checks can run on `feature` now (`running`: they run
/// already, `checks`: how many are set); else why not.
pub(crate) fn verify_refusal(
    feature: &Feature,
    running: bool,
    checks: usize,
) -> Result<(), String> {
    let title = &feature.title;
    if feature.status != Status::Open {
        return Err(format!("\u{201c}{title}\u{201d} isn't open"));
    }
    match feature.current() {
        Some(Stage::Verify) => {}
        _ if feature.is_done(Stage::Verify) => {
            return Err(format!("Verify of \u{201c}{title}\u{201d} is done"));
        }
        Some(current) => return Err(format!("Mark {} done first", current.label())),
        None => return Err("Nothing left to do".into()),
    }
    if running {
        return Err(format!("Verify of \u{201c}{title}\u{201d} runs already"));
    }
    if checks == 0 {
        return Err(format!(
            "No checks for the repositories of \u{201c}{title}\u{201d}: set some, or mark Verify done"
        ));
    }
    Ok(())
}

/// What `feature`, with Verify's checks due (see `Feature::checks_due`),
/// does with them now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DueChecks {
    /// An agent still fixes it.
    Wait,
    Run,
    /// A pull request's review with no checks set: nothing to run here, it
    /// passes (ADR 0031).
    Pass,
    /// Not at Verify any more, run already, or no checks to run.
    Drop,
}

/// What `feature` does with its due checks (`checks` set, `running`
/// now); `fixing`: an agent fixes it.
pub(crate) fn due_checks(
    feature: &Feature,
    fixing: bool,
    running: bool,
    checks: usize,
) -> DueChecks {
    if feature.fix_round.is_some() || fixing {
        DueChecks::Wait
    } else if feature.writer.is_some() {
        DueChecks::Drop
    } else if verify_refusal(feature, running, checks).is_ok() {
        DueChecks::Run
    } else if feature.pull().is_some() && checks == 0 && verify_refusal(feature, running, 1).is_ok()
    {
        DueChecks::Pass
    } else {
        DueChecks::Drop
    }
}

/// Whether `evidence` marks Verify of `feature` done: it passed, Verify is
/// current, and the checks ran on the code Build was marked done on.
pub(crate) fn verify_holds(feature: &Feature, evidence: &Evidence) -> bool {
    feature.status == Status::Open
        && feature.current() == Some(Stage::Verify)
        && evidence.passed()
        && !evidence.patch.is_empty()
        && feature
            .marks
            .get(&Stage::Build)
            .and_then(|m| m.patch.as_deref())
            == Some(evidence.patch.as_str())
}

/// Whether Verify's `evidence` of `feature` is on other code than Build
/// was marked done on, with Verify current: it says nothing of that code.
pub(crate) fn outdated(feature: &Feature, evidence: &Evidence) -> bool {
    let build = feature
        .marks
        .get(&Stage::Build)
        .and_then(|m| m.patch.as_deref());
    feature.status == Status::Open
        && feature.current() == Some(Stage::Verify)
        && !evidence.patch.is_empty()
        && build.is_some_and(|b| b != evidence.patch)
}

/// What couldn't be copied, in words for a toast: "Setup of “T” couldn't
/// copy api: .venv (exited with 1) (see setup.log)".
pub(crate) fn setup_copies_text(title: &str, not_copied: &[String]) -> String {
    format!(
        "Setup of \u{201c}{title}\u{201d} couldn't copy {} (see {})",
        not_copied.join("; "),
        setup::LOG
    )
}

/// The setup failure's words for a toast: "Setup of “T” failed: why (see
/// setup.log)".
pub(crate) fn setup_failed_text(title: &str, why: &str) -> String {
    format!(
        "Setup of \u{201c}{title}\u{201d} failed: {why} (see {})",
        setup::LOG
    )
}

/// What a setup that ended well says it did, in words for a toast: a command
/// that ran counts even when it changed nothing.
pub(crate) fn setup_done_text(title: &str, report: &setup::Report) -> String {
    let what = match report.ran.len() {
        0 if report.copied.is_empty() => ": nothing was missing".to_owned(),
        0 => String::new(),
        1 => ": ran 1 command".to_owned(),
        n => format!(": ran {n} commands"),
    };
    format!("\u{201c}{title}\u{201d} is set up{what}")
}

/// Whether Build holds on `reading` of `feature`'s code: every milestone
/// committed, nothing stray. Else why not, and what to tell its agent.
pub(super) fn judge(feature: &Feature, reading: &Reading) -> Result<(), Refusal> {
    let check = BuildCheck::of(reading);
    if check == BuildCheck::Holds {
        return Ok(());
    }
    let title = &feature.title;
    let why = check.why();
    let text = match &check {
        BuildCheck::Stray(repos) => format!(
            "Build of \u{201c}{title}\u{201d} changed {}, which the feature doesn't touch; undo it",
            repos.join(", ")
        ),
        _ => format!("Build of \u{201c}{title}\u{201d} isn't done: {why}"),
    };
    Err(Refusal::new(why, text).telling(check.nudge(&feature.branch())))
}

/// `verify::begin` of `feature`, unless a shared file of its doesn't read
/// (`broken`): its checks are the file's, so none run on a guess.
pub(crate) fn broken_or_begin(
    feature: &Feature,
    broken: Option<String>,
) -> Result<verify::Begun, Box<Evidence>> {
    match broken {
        Some(why) => Err(Box::new(Evidence {
            at: feature::now(),
            problems: vec![format!("the shared file doesn't read: {why}")],
            ..Evidence::default()
        })),
        None => verify::begin(feature),
    }
}

impl crate::flow::view::View {
    /// Whether feature `slug` is being set up.
    pub(crate) fn setting_up(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.mirror.setting_up.contains(&key)
    }

    /// Whether feature `slug`'s checks are being started or run.
    pub(crate) fn checks_under_way(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.mirror.verifying.contains(&key)
            || (self.feature(project, slug)).is_some_and(checks_running)
    }

    /// Whether feature `slug`'s checks are being started or run, or wait for
    /// its setup to end.
    pub(crate) fn checks_busy(&self, project: &str, slug: &str) -> bool {
        (self.feature(project, slug)).is_some_and(|f| f.setup_waits.checks_wait())
            || self.checks_under_way(project, slug)
    }

    /// Whether feature `slug`'s sandbox is being started or stopped, or waits
    /// for its setup to end.
    pub(crate) fn sandbox_moves(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.mirror.sandbox_stops.contains(&key)
            || (self.feature(project, slug)).is_some_and(|f| f.setup_waits.sandbox)
    }

    /// Why the code of feature `slug` can't be changed now: its checks run on
    /// it. A key can still ask, with no button showing.
    pub(crate) fn checks_refusal(&self, project: &str, slug: &str) -> Option<String> {
        let title = &self.feature(project, slug)?.title;
        if self.checks_under_way(project, slug) {
            return Some(format!(
                "The checks of \u{201c}{title}\u{201d} are running: stop them first"
            ));
        }
        self.checks_busy(project, slug).then(|| {
            format!("The checks of \u{201c}{title}\u{201d} run once its setup ends: wait for them")
        })
    }

    /// The dot of `feature`'s Build agent while it runs again with Build
    /// done: just sent work, or seen at work (what was sent isn't known
    /// after a restart). A line it never acted on stops counting.
    pub(crate) fn build_agent_fixing(&self, feature: &Feature) -> Option<Dot> {
        let run = feature.runs.get(&Stage::Build).filter(|r| !r.unsent())?;
        if !feature.is_done(Stage::Build) || !run.live() {
            return None;
        }
        let key = (feature.project.clone(), feature.slug.clone(), Stage::Build);
        let sent = self.watch_view(&key).is_some_and(|w| w.fixing);
        match self.stage_run_state(&feature.project, run).0 {
            Some(status @ (AgentStatus::Working | AgentStatus::Blocked)) => {
                Some(Dot::of_status(status))
            }
            _ => sent.then_some(Dot::Working),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        feature::Mark,
        features::fixtures::{feature, repo},
    };

    #[test]
    fn a_setup_says_it_ran_its_commands_even_when_nothing_was_copied() {
        let text = |copied: &[&str], ran: &[&str]| {
            let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
            let report = setup::Report {
                copied: list(copied),
                ran: list(ran),
                ..setup::Report::default()
            };
            setup_done_text("T", &report)
        };
        let t = "\u{201c}T\u{201d} is set up";
        assert_eq!(text(&[], &[]), format!("{t}: nothing was missing"));
        assert_eq!(text(&["api: .env"], &[]), t);
        assert_eq!(text(&[], &["api: true"]), format!("{t}: ran 1 command"));
        assert_eq!(
            text(&["api: .env"], &["api: true", "api: false"]),
            format!("{t}: ran 2 commands")
        );
    }

    #[test]
    fn the_setup_runs_first_when_it_never_ended_or_failed_on_a_fresh_start() {
        let started = SetupRun {
            started: 1,
            ..SetupRun::default()
        };
        let done = SetupRun {
            finished: Some(2),
            ..started.clone()
        };
        let failed = SetupRun {
            failed: Some("api: `npm ci` exited with 1".into()),
            ..done.clone()
        };
        // A feature with worktrees, its setup run `run` and `running`.
        let with = |run, running| SetupNow {
            has_work: true,
            run,
            running,
            elsewhere: false,
        };
        let without = SetupNow {
            has_work: false,
            ..with(None, false)
        };
        assert_eq!(setup_first(without, false), SetupFirst::No);
        assert_eq!(setup_first(with(None, false), false), SetupFirst::Run);
        // Cut short by gerdr quitting.
        let started = Some(&started);
        assert_eq!(setup_first(with(started, false), false), SetupFirst::Run);
        assert_eq!(setup_first(with(started, true), false), SetupFirst::Wait);
        assert_eq!(setup_first(with(Some(&done), false), true), SetupFirst::No);
        let failed = with(Some(&failed), false);
        assert_eq!(setup_first(failed, false), SetupFirst::No);
        assert_eq!(setup_first(failed, true), SetupFirst::Run);
        // One on another machine is waited for only by what needs its own.
        let there = |now| SetupNow {
            elsewhere: true,
            ..now
        };
        assert_eq!(setup_first(there(failed), true), SetupFirst::Wait);
        assert_eq!(setup_first(there(failed), false), SetupFirst::No);
        // Only a repository that joined was ever set up.
        let part = SetupRun {
            rest_lacks: true,
            ..done.clone()
        };
        assert_eq!(
            setup_first(with(Some(&part), false), false),
            SetupFirst::Run
        );
    }

    fn reading(dirty: &[&str], stray: &[&str], commits: &[(&str, usize)]) -> Reading {
        Reading {
            patch: "p1".into(),
            dirty: dirty.iter().map(|s| (*s).to_owned()).collect(),
            stray: stray.iter().map(|s| (*s).to_owned()).collect(),
            commits: commits.iter().map(|(r, n)| ((*r).to_owned(), *n)).collect(),
            ..Reading::default()
        }
    }

    #[test]
    fn build_holds_with_commits_and_nothing_uncommitted_or_stray() {
        let check = BuildCheck::of(&reading(&["api"], &["web"], &[("api", 0)]));
        assert_eq!(check, BuildCheck::Dirty(vec!["api".into()]));
        assert_eq!(check.why(), "uncommitted changes in api");
        assert!(
            check
                .nudge("feature/a")
                .unwrap()
                .contains("commit them on feature/a")
        );
        let check = BuildCheck::of(&reading(&[], &["web"], &[("api", 2)]));
        assert_eq!(
            check.why(),
            "Build changed web, which the feature doesn't touch"
        );
        // The user undoes it, not the agent.
        assert_eq!(check.nudge("feature/a"), None);
        let check = BuildCheck::of(&reading(&[], &[], &[("api", 0), ("db", 0)]));
        assert_eq!(check, BuildCheck::NoCommits);
        assert_eq!(check.why(), "no commits yet");
        assert!(check.nudge("feature/a").is_some());
        assert_eq!(
            BuildCheck::of(&reading(&[], &[], &[("api", 0), ("db", 1)])),
            BuildCheck::Holds
        );
    }

    fn mark(patch: &str) -> Mark {
        Mark {
            at: 5,
            by: "gerdr".into(),
            note: String::new(),
            patch: Some(patch.into()),
        }
    }

    #[test]
    fn verify_runs_only_when_current_with_checks() {
        let building = feature("a", vec![repo("api", true)], 3);
        assert_eq!(
            verify_refusal(&building, false, 2),
            Err("Mark Build done first".into())
        );
        let f = feature("a", vec![repo("api", true)], 4);
        assert_eq!(verify_refusal(&f, false, 2), Ok(()));
        assert_eq!(
            verify_refusal(&f, true, 2),
            Err("Verify of \u{201c}Feature a\u{201d} runs already".into())
        );
        assert!(
            verify_refusal(&f, false, 0)
                .unwrap_err()
                .starts_with("No checks for the repositories of \u{201c}Feature a\u{201d}")
        );
        let verified = feature("a", vec![repo("api", true)], 5);
        assert_eq!(
            verify_refusal(&verified, false, 2),
            Err("Verify of \u{201c}Feature a\u{201d} is done".into())
        );
    }

    #[test]
    fn due_checks_run_once_nothing_fixes_the_code() {
        let f = feature("a", vec![repo("api", true)], 4);
        assert_eq!(due_checks(&f, false, false, 2), DueChecks::Run);
        assert_eq!(due_checks(&f, true, false, 2), DueChecks::Wait);
        let fixing = crate::feature::fix_round::FixPhase::Fixing;
        let round = crate::features::fixtures::in_round(f.clone(), Stage::Verify, fixing);
        assert_eq!(due_checks(&round, false, false, 2), DueChecks::Wait);
        assert_eq!(due_checks(&f, false, true, 2), DueChecks::Drop);
        assert_eq!(due_checks(&f, false, false, 0), DueChecks::Drop);
        let reviewing = feature("a", vec![repo("api", true)], 5);
        assert_eq!(due_checks(&reviewing, false, false, 2), DueChecks::Drop);
        // Sent back to Build by its fixes' code: Build's end runs them.
        let building = feature("a", vec![repo("api", true)], 3);
        assert_eq!(due_checks(&building, false, false, 2), DueChecks::Drop);
        // A pull request's review with no checks set passes: nothing to run.
        let mut review = f.clone();
        review.kind = crate::feature::Kind::PrReview(vec![crate::feature::pr::PullRef::default()]);
        assert_eq!(due_checks(&review, false, false, 0), DueChecks::Pass);
        assert_eq!(due_checks(&review, false, true, 0), DueChecks::Drop);
        assert_eq!(due_checks(&review, false, false, 2), DueChecks::Run);
    }

    #[test]
    fn a_pass_holds_on_the_code_build_was_done_on() {
        let mut f = feature("a", vec![repo("api", true)], 4);
        f.marks.insert(Stage::Build, mark("p1"));
        let pass = Evidence {
            patch: "p1".into(),
            ..Evidence::default()
        };
        assert!(verify_holds(&f, &pass));
        assert!(!outdated(&f, &pass));
        let moved = Evidence {
            patch: "p2".into(),
            ..Evidence::default()
        };
        assert!(!verify_holds(&f, &moved));
        assert!(outdated(&f, &moved));
        let unread = Evidence::default();
        assert!(!verify_holds(&f, &unread));
        assert!(!outdated(&f, &unread));
        let failed = Evidence {
            patch: "p1".into(),
            problems: vec!["uncommitted changes in api".into()],
            ..Evidence::default()
        };
        assert!(!verify_holds(&f, &failed));
        // Back at Build: nothing to say of Verify.
        f.marks.remove(&Stage::Build);
        assert!(!verify_holds(&f, &pass) && !outdated(&f, &moved));
    }

    #[test]
    fn a_failed_setup_names_its_log() {
        assert_eq!(
            setup_failed_text("Bulk", "api: `npm ci` exited with 1"),
            "Setup of \u{201c}Bulk\u{201d} failed: api: `npm ci` exited with 1 (see setup.log)"
        );
    }
}
