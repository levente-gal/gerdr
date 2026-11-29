//! The Build and Verify stages of features, run by gerdr.
//!
//! Setup: once a feature's worktrees are made, the store file's setup
//! commands run off the thread (see `feature::setup`), shown in the tasks
//! panel. Starting the Build agent while the setup failed or never ran
//! runs it first, and starts the agent once it is done.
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

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use crate::machines::work::Placed;
use crate::{
    Gerdr,
    agents::AgentKey,
    ai_work::SendKind,
    chrome::{CommandsTab, Dot},
    feature::{
        self, Feature, Stage, Status,
        fix_round::Seen,
        patch::{self, Reading},
        setup::{self, SetupRun},
        store,
        verify::{self, Evidence, Scope, VerifyRun},
    },
    features::stages::agents::{self, Stamp, Watch},
    features::stages::checks::checks_running,
    features::{Busy, Done, Job},
    panes::herdr::AgentStatus,
    ui::menu::MenuAction,
    ui::toast::Level,
};

/// A feature: its project and slug.
type Key = (String, String);

/// Why a line couldn't reach a stage's agent, its tab closed.
pub(crate) const TAB_GONE: &str = "its tab is gone";
/// Why a line couldn't reach a stage's agent, its CLI gone from its tab.
pub(crate) const AGENT_QUIT: &str = "its agent has quit";
/// Who gets fixes when the last Build agent can't.
pub(crate) const FRESH_BUILD_AGENT: &str = "a fresh Build agent";

/// How long an agent just sent work counts as running before herdr sees it
/// at work.
const FIXING_STARTS: Duration = Duration::from_secs(30);

/// What Build and Verify keep while gerdr runs; not saved.
#[derive(Debug, Default)]
pub(crate) struct BuildState {
    /// Features whose Build agent starts once their setup ends.
    pub(crate) pending: BTreeSet<Key>,
    /// Features whose Verify checks run once their setup ends.
    pending_verify: BTreeSet<Key>,
    /// Features whose sandbox starts on another machine once its setup there ended.
    pub(crate) pending_sandbox: BTreeSet<Key>,
    /// Features being set up now.
    setting_up: BTreeSet<Key>,
    /// Features whose Verify checks run now.
    pub(crate) verifying: BTreeSet<Key>,
    /// Which checks the next run of a feature's runs, while its code is read.
    pub(crate) scopes: BTreeMap<Key, Scope>,
    /// What stops the running checks of a feature, by their index.
    pub(crate) stops: BTreeMap<Key, Arc<Vec<AtomicBool>>>,
    /// What stops a feature's sandbox being started; there too while it is
    /// being stopped, so one thing happens to it at a time.
    pub(crate) sandbox_stops: BTreeMap<Key, Arc<AtomicBool>>,
    /// The page of each feature's sandbox last opened, by its index in
    /// `SandboxRun::pages`: where Alt+Y goes on from.
    pub(crate) sandbox_pages: BTreeMap<Key, usize>,
    /// Sandboxes open to the network, for a phone (see `sandbox_lan`).
    pub(crate) sandbox_lan: BTreeMap<Key, crate::phone::sandbox_lan::LanOpen>,
    /// Features whose Build agent was sent Verify's failures to fix: the
    /// code is probed once it rests, not at the patch watch's next round.
    fixing: BTreeMap<Key, Fixing>,
    /// The open fix rounds' watches (see `feature_fix`).
    pub(crate) fix_watches: BTreeMap<Key, crate::features::stages::fix::FixWatch>,
    /// The user just picked the agent of the fix round starting again: it
    /// isn't asked once more (see `Gerdr::fix_agent_picked`).
    pub(crate) fix_agent_picked: bool,
}

impl BuildState {
    /// Whether feature `slug` is being set up.
    pub(crate) fn setting_up(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.setting_up.contains(&key)
    }

    /// Watch the Build agent in `pane` of feature `slug`, sent findings or
    /// comments to fix: once it worked and rests, its code is probed (see
    /// `fixing_tick`).
    pub(crate) fn watch_fixing(&mut self, project: &str, slug: &str, agent: AgentKey) {
        self.fixing.insert(
            (project.to_owned(), slug.to_owned()),
            Fixing {
                agent,
                worked: false,
                since: Instant::now(),
            },
        );
    }

    /// The Build agent watched as fixing feature `slug`, if any, is now
    /// `agent`.
    pub(crate) fn fixing_moved(&mut self, project: &str, slug: &str, agent: AgentKey) {
        let key = (project.to_owned(), slug.to_owned());
        if let Some(fixing) = self.fixing.get_mut(&key) {
            fixing.agent = agent;
        }
    }
}

/// A Build agent fixing Verify's failures.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fixing {
    agent: AgentKey,
    /// It was seen working since it was sent the failures.
    worked: bool,
    /// When it was sent them, or last still waited for its prompt.
    since: Instant,
}

/// Whether the Build agent's start waits for the feature's setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SetupFirst {
    /// Start it now.
    No,
    /// The setup runs: the agent starts once it is done.
    Wait,
    /// Run the setup, then start it.
    Run,
}

/// A feature's setup as a Build agent starting finds it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SetupNow<'a> {
    /// The project gives the feature setup commands.
    pub(crate) has_commands: bool,
    /// Where its last run stands.
    pub(crate) run: Option<&'a SetupRun>,
    /// It runs now.
    pub(crate) running: bool,
}

/// Whether a Build agent starting (`fresh`: Ctrl+R, or the first) waits
/// for the setup, as it is `now`. One never run, or cut short by gerdr
/// quitting, runs first; a failed one runs again on a fresh start.
pub(crate) fn setup_first(now: SetupNow, fresh: bool) -> SetupFirst {
    let SetupNow {
        has_commands,
        run: setup,
        running,
    } = now;
    if !has_commands {
        return SetupFirst::No;
    }
    if running {
        return SetupFirst::Wait;
    }
    match setup {
        None => SetupFirst::Run,
        Some(run) if run.finished.is_none() => SetupFirst::Run,
        Some(run) if run.failed.is_some() && fresh => SetupFirst::Run,
        Some(_) => SetupFirst::No,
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

/// What a Build agent fixing Verify's failures comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FixingNext {
    Wait,
    /// It works on them.
    Worked,
    /// It is done, or gone: probe the code.
    Probe,
}

/// What the fixing agent comes to as `seen` since it was sent them.
fn fixing_next(seen: Seen) -> FixingNext {
    let Seen {
        worked,
        status,
        alive,
    } = seen;
    match status {
        Some(AgentStatus::Working | AgentStatus::Blocked) => FixingNext::Worked,
        Some(AgentStatus::Idle | AgentStatus::Done) if worked => FixingNext::Probe,
        _ if !alive => FixingNext::Probe,
        _ => FixingNext::Wait,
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
fn set_checks(project: &str, slug: &str) -> (String, MenuAction) {
    let action = MenuAction::EditCommands {
        project: project.to_owned(),
        slug: Some(slug.to_owned()),
        tab: CommandsTab::Checks,
    };
    ("Set checks".to_owned(), action)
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
fn verify_refusal(feature: &Feature, running: bool, checks: usize) -> Result<(), String> {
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
enum DueChecks {
    /// An agent still fixes it, or its project isn't shown.
    Wait,
    Run,
    /// Not at Verify any more, run already, or no checks to run.
    Drop,
}

/// What `feature` does with its due checks (`checks` set, `running`
/// now); `fixing`: an agent fixes it, `here`: its project is shown.
fn due_checks(
    feature: &Feature,
    fixing: bool,
    here: bool,
    running: bool,
    checks: usize,
) -> DueChecks {
    if feature.fix_round.is_some() || fixing || !here {
        DueChecks::Wait
    } else if feature.writer.is_none() && verify_refusal(feature, running, checks).is_ok() {
        DueChecks::Run
    } else {
        DueChecks::Drop
    }
}

/// Whether `evidence` marks Verify of `feature` done: it passed, Verify is
/// current, and the checks ran on the code Build was marked done on.
fn verify_holds(feature: &Feature, evidence: &Evidence) -> bool {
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
fn outdated(feature: &Feature, evidence: &Evidence) -> bool {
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
fn setup_copies_text(title: &str, not_copied: &[String]) -> String {
    format!(
        "Setup of \u{201c}{title}\u{201d} couldn't copy {} (see {})",
        not_copied.join("; "),
        setup::LOG
    )
}

/// The setup failure's words for a toast: "Setup of “T” failed: why (see
/// setup.log)".
fn setup_failed_text(title: &str, why: &str) -> String {
    format!(
        "Setup of \u{201c}{title}\u{201d} failed: {why} (see {})",
        setup::LOG
    )
}

/// What a setup that ended well says it did, in words for a toast: a command
/// that ran counts even when it changed nothing.
fn setup_done_text(title: &str, report: &setup::Report) -> String {
    let what = match report.ran.len() {
        0 if report.copied.is_empty() => ": nothing was missing".to_owned(),
        0 => String::new(),
        1 => ": ran 1 command".to_owned(),
        n => format!(": ran {n} commands"),
    };
    format!("\u{201c}{title}\u{201d} is set up{what}")
}

impl Gerdr {
    // ------------------------------------------------------------ setup

    /// Whether the Build agent of feature `slug` waits for its setup (run
    /// now, or running): then it starts once the setup is done, and the
    /// user is told.
    pub(crate) fn setup_before_build(&mut self, project: &str, slug: &str, fresh: bool) -> bool {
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
            running: self.features.build.setting_up.contains(&key),
        };
        let first = setup_first(now, fresh);
        let title = feature.title.clone();
        if first == SetupFirst::No {
            return false;
        }
        self.features.build.pending.insert(key);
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

    /// Whether feature `slug` is being set up.
    pub(crate) fn setting_up(&self, project: &str, slug: &str) -> bool {
        self.features.build.setting_up(project, slug)
    }

    /// Set up feature `slug`'s worktrees off the thread, unless it is being
    /// set up.
    pub fn start_setup(&mut self, project: &str, slug: &str) -> bool {
        self.start_setup_of(project, slug, None)
    }

    /// Whether feature `slug`'s checks are being started or run.
    pub(crate) fn checks_under_way(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.features.build.verifying.contains(&key)
            || (self.feature(project, slug)).is_some_and(checks_running)
    }

    /// Whether feature `slug`'s checks are being started or run, or wait for
    /// its setup to end.
    pub(crate) fn checks_busy(&self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.features.build.pending_verify.contains(&key) || self.checks_under_way(project, slug)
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

    /// Why `stage`'s agent of feature `slug` can't be told its prompt now:
    /// `checks_refusal`, except for a fix plan, which reads the code and
    /// changes none (`plan_verify_fixes_early`).
    pub(crate) fn prompt_refusal(&self, project: &str, slug: &str, stage: Stage) -> Option<String> {
        let plans = stage == Stage::Build
            && (self.feature(project, slug)?.fix_round.as_ref())
                .is_some_and(|r| r.phase == feature::fix_round::FixPhase::Planning);
        self.checks_refusal(project, slug).filter(|_| !plans)
    }

    /// The user asks to set feature `slug` up again: it copies what is
    /// missing and runs the commands. It says so when it can't start.
    pub(crate) fn set_up_again(&mut self, project: &str, slug: &str) {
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
        self.show_warning(if self.features.build.setting_up.contains(&key) {
            format!("\u{201c}{title}\u{201d} is being set up")
        } else {
            format!("\u{201c}{title}\u{201d} has no worktree to set up")
        });
    }

    /// `start_setup` of its repositories `only` (`Repo::key`), one that
    /// joined later, or all. Whether a setup started.
    pub fn start_setup_of(&mut self, project: &str, slug: &str, only: Option<Vec<String>>) -> bool {
        self.start_setup_on(project, slug, only, None)
    }

    /// `start_setup_of`, on machine `place` (`None`: this one).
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
        let venv = self.feature_venv(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        if !self.features.build.setting_up.insert(key) {
            return false;
        }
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
                    setup::run(&feature, &commands, &extras, &venv, &log, &mut progress)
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

    /// The setup of feature `slug` ended: kept, and a Build agent waiting
    /// on it starts.
    pub(crate) fn setup_done(&mut self, project: &str, slug: &str, report: setup::Report) {
        let key = (project.to_owned(), slug.to_owned());
        self.features.build.setting_up.remove(&key);
        let pending = self.features.build.pending.remove(&key);
        let checks = self.features.build.pending_verify.remove(&key);
        let sandbox = self.features.build.pending_sandbox.remove(&key);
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
            let action = MenuAction::SetupLog(project.to_owned(), slug.to_owned());
            Some(("Show log".to_owned(), action))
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
                self.toast_with(text, Level::Warning, log());
            }
        }
        if checks {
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

    // ------------------------------------------------------------ build

    /// Read the code of feature `slug` off the thread for run `n` of its
    /// Build agent, whose `build.md` has `stamp` (see
    /// `build_code_checked`).
    pub(crate) fn check_build_code(&mut self, project: &str, slug: &str, n: u32, stamp: Stamp) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let there = self.machine_dirt(&project, &slug);
        self.feature_work(None, move |_| Done::BuildChecked {
            result: patch::read(&feature).map(|mut reading| {
                crate::machines::work::with_dirt(&feature, &mut reading, &there);
                reading
            }),
            project,
            slug,
            n,
            stamp,
        });
    }

    /// The code of feature `slug` was read for run `n` of its Build agent,
    /// whose `build.md` had `stamp`: Build is marked done on it if it
    /// holds, and Verify runs; else the agent is told what is missing.
    pub(crate) fn build_code_checked(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        stamp: Stamp,
        result: Result<Reading, String>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let key = (project.to_owned(), slug.to_owned(), Stage::Build);
        let Some(watch) = self.features.agents.get_mut(&key).filter(|w| w.n == n) else {
            return;
        };
        watch.checking = None;
        watch.refused_at = Some(std::time::Instant::now());
        if feature.status != Status::Open || feature.current() != Some(Stage::Build) {
            return;
        }
        let reading = match result {
            Ok(reading) => reading,
            Err(why) => {
                // Read again now and then; said once until it changes.
                let line = format!("couldn't read the code: {why}");
                if !refuse(watch, stamp, line) {
                    return;
                }
                tracing::warn!("reading the code of feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't check the Build agent's code: {why}"));
            }
        };
        let check = BuildCheck::of(&reading);
        if check == BuildCheck::Holds {
            watch.refused = None;
            return self.build_done(project, slug, &reading.patch);
        }
        let why = check.why();
        if !refuse(watch, stamp, why.clone()) {
            return;
        }
        let title = &feature.title;
        tracing::warn!("feature {project}/{slug}: Build isn't done: {why}");
        let told = check
            .nudge(&feature.branch())
            .map(|line| self.tell_build_agent(&feature, SendKind::BuildCheck, &line));
        let text = match (&check, told) {
            (BuildCheck::Stray(repos), _) => format!(
                "Build of \u{201c}{title}\u{201d} changed {}, which the feature doesn't touch; undo it",
                repos.join(", ")
            ),
            (_, Some(Ok(()))) => {
                format!("Build of \u{201c}{title}\u{201d} isn't done: {why}; told the agent")
            }
            (_, Some(Err(err))) => {
                tracing::warn!("telling the Build agent of {project}/{slug}: {err}");
                format!(
                    "Build of \u{201c}{title}\u{201d} isn't done: {why}; the agent couldn't be told ({err})"
                )
            }
            (_, None) => format!("Build of \u{201c}{title}\u{201d} isn't done: {why}"),
        };
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(feature::now(), format!("Build not done: {why}"));
            self.save_feature(project, slug);
        }
        self.show_warning(text);
    }

    /// The Build of feature `slug` holds on the code `patch`: marked done
    /// by gerdr, and Verify runs.
    fn build_done(&mut self, project: &str, slug: &str, patch: &str) {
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
        if !self.features.build.verifying.contains(&key) {
            self.recheck(project, slug);
        }
    }

    /// The fixes Manual test asked for made feature `slug`'s code `patch`'s,
    /// its marks kept (see `Feature::keep_marks`): the user goes on trying
    /// it, and marking Manual test passed takes it back to Verify (see
    /// `back_to_verify`).
    pub(crate) fn fixes_landed(&mut self, project: &str, slug: &str, patch: &str) {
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

    /// Manual test of feature `slug` passed, but fixes it asked for changed
    /// the code since Verify passed: Verify runs on it again, then AI review
    /// and Code review look at what changed, and Manual test comes back with
    /// what was found kept.
    pub(crate) fn back_to_verify(&mut self, project: &str, slug: &str) {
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
        if !self.features.build.verifying.contains(&key) {
            self.recheck(project, slug);
        }
    }

    /// Let `stage`'s agent of feature `slug` go on after a milestone stop.
    pub fn continue_stage_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let run = feature
            .runs
            .get(&stage)
            .filter(|_| feature.status == Status::Open && feature.current() == Some(stage));
        let Some(stop) = run.and_then(|r| r.stop()) else {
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
    pub(crate) fn go_on_from(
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
            self.continue_fixes(project, slug);
            return;
        }
        let alive = run.agent_key().is_some() && self.stage_run_state(&run).1;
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
            self.features.agents.insert(key, watch);
            // The one before has done its milestone: its idle chat goes,
            // or a tab would pile up per milestone. One at work stays.
            let working = matches!(
                self.stage_run_state(&run).0,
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
        self.features.agents.insert(key, watch);
        if asked {
            self.show_success(format!(
                "{} of \u{201c}{title}\u{201d} goes on with milestone {} of {}",
                stage.label(),
                stop.done + 1,
                stop.total
            ));
        }
    }

    // ----------------------------------------------------------- verify

    /// Run all of Verify's checks on feature `slug`.
    pub fn run_verify(&mut self, project: &str, slug: &str) {
        self.run_checks(project, slug, Scope::All);
    }

    /// Run Verify's checks on feature `slug` as its code changed: only where
    /// that can say something new (`Scope::after_changes`). All of them if
    /// none ran yet.
    pub(crate) fn recheck(&mut self, project: &str, slug: &str) {
        let scope =
            Scope::after_changes(self.feature(project, slug).and_then(|f| f.verify.as_ref()));
        self.run_checks(project, slug, scope);
    }

    /// The code of feature `slug` was read, a pull request review's
    /// `changed` since Verify last ran (its author pushed, or fixes landed):
    /// Verify's checks due on it run once no agent is fixing it, as
    /// `build_done` starts them for a feature gerdr built. One sent back to
    /// Build by its code drops them: `build_done` runs them in time.
    pub(crate) fn due_checks_read(&mut self, project: &str, slug: &str, changed: bool) {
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
            self.features.build.fixing.contains_key(&key),
            self.project.as_deref() == Some(project),
            self.features.build.verifying.contains(&key),
            verify::checks(feature, &config).len(),
        );
        if now == DueChecks::Wait {
            return;
        }
        if let Some(f) = self.feature_mut(project, slug) {
            f.checks_due = false;
        }
        self.save_feature(project, slug);
        if now == DueChecks::Run {
            self.recheck(project, slug);
        }
    }

    /// Run `scope`'s checks of Verify on feature `slug`, in terminals.
    pub(crate) fn run_checks(&mut self, project: &str, slug: &str, scope: Scope) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let config = self.projects.workflows(&feature, |w| w.verify.clone());
        let checks = verify::checks(&feature, &config);
        let skipped: Vec<String> = (verify::skipped(&feature, &config).iter())
            .map(verify::Check::skipped_line)
            .collect();
        let key = (project.to_owned(), slug.to_owned());
        let running = self.features.build.verifying.contains(&key);
        if let Err(why) = verify_refusal(&feature, running, checks.len()) {
            // Fine with a check to run: setting some is the way on.
            let fix = verify_refusal(&feature, running, 1).is_ok();
            let action = fix.then(|| set_checks(project, slug));
            return self.toast_with(why, Level::Warning, action);
        }
        // They run in terminals, of the project shown.
        if self.project.as_deref() != Some(project) {
            let title = &feature.title;
            return self.show_error(format!(
                "\u{201c}{title}\u{201d} is a feature of another project: switch to it to run its checks"
            ));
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
        if machine.is_none() && self.session.herdr.is_none() {
            return self.show_error(
                "The checks run in herdr's terminals, and herdr isn't connected".into(),
            );
        }
        // The checks need what the setup copies. A feature made before it
        // copied anything hasn't had one. Each machine has its own worktrees.
        let now = SetupNow {
            has_commands: setup::has_work(&feature),
            run: setup::standing(&feature, machine.as_deref()),
            running: self.features.build.setting_up.contains(&key),
        };
        let first = setup_first(now, false);
        let waits = match first {
            SetupFirst::No => false,
            SetupFirst::Wait => true,
            SetupFirst::Run => self.start_setup_on(project, slug, None, machine.clone()),
        };
        if waits {
            self.features.build.pending_verify.insert(key);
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
        self.features.build.scopes.insert(key.clone(), scope);
        self.features.build.verifying.insert(key);
        let title = feature.title.clone();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Verify,
            repo: None,
            what: format!("Verifying \u{201c}{title}\u{201d}"),
        };
        let data = store::dir(None, project, slug);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| match verify::begin(&feature) {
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
        });
    }

    /// Run `n` of Verify's checks of feature `slug` came back with
    /// `evidence`: written, then marked done, or the failures sent to the
    /// Build agent.
    pub(crate) fn verify_done(&mut self, project: &str, slug: &str, n: u32, evidence: Evidence) {
        let key = (project.to_owned(), slug.to_owned());
        self.features.build.verifying.remove(&key);
        self.features.build.stops.remove(&key);
        self.features.build.scopes.remove(&key);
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
            self.features.build.fixing.remove(&key);
            self.feature_cursor_to_current_of(project, slug);
            return self.start_reviewer(project, slug, &title);
        }
        if snapshot.status != Status::Open || snapshot.current() != Some(Stage::Verify) {
            return self.show_warning(format!("Verify of \u{201c}{title}\u{201d} failed: {first}"));
        }
        // A plan asked while the checks ran takes what failed after; one still
        // being written takes it once written (`fix_plan_read`).
        let ready = (snapshot.fix_round.as_ref())
            .is_some_and(|r| r.phase == feature::fix_round::FixPhase::Ready);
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
            let again = MenuAction::RunFailedChecks {
                project: project.to_owned(),
                slug: slug.to_owned(),
            };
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
    pub(crate) fn start_reviewer(&mut self, project: &str, slug: &str, title: &str) {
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

    /// Start the AI review agent of feature `slug` (`title`), Verify passed,
    /// and say so.
    pub(crate) fn launch_reviewer(&mut self, project: &str, slug: &str, title: &str) {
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

    /// The dot of `feature`'s Build agent while it runs again with Build
    /// done: just sent work, or seen at work (what was sent isn't known
    /// after a restart). A line it never acted on stops counting.
    pub(crate) fn build_agent_fixing(&self, feature: &Feature) -> Option<Dot> {
        let run = feature.runs.get(&Stage::Build).filter(|r| !r.unsent())?;
        if !feature.is_done(Stage::Build) || !run.live() {
            return None;
        }
        let key = (feature.project.clone(), feature.slug.clone());
        let sent = (self.features.build.fixing.get(&key))
            .is_some_and(|f| f.worked || f.since.elapsed() < FIXING_STARTS);
        match self.stage_run_state(run).0 {
            Some(status @ (AgentStatus::Working | AgentStatus::Blocked)) => {
                Some(Dot::of_status(status))
            }
            _ => sent.then_some(Dot::Working),
        }
    }

    /// The Build agent watched as fixing feature `slug`, if any, is now
    /// `agent`.
    pub(crate) fn fixing_moved(&mut self, project: &str, slug: &str, agent: AgentKey) {
        self.features.build.fixing_moved(project, slug, agent);
    }

    /// Look at the Build agents of `project` fixing what Verify or a review
    /// found: one that worked and rests has its code probed now. Watched
    /// while Build is done and a later stage is current.
    pub(crate) fn fixing_tick(&mut self, project: &str) {
        let keys: Vec<Key> = self
            .features
            .build
            .fixing
            .keys()
            .filter(|(p, _)| p == project)
            .cloned()
            .collect();
        for key in keys {
            let (project, slug) = (&key.0, &key.1);
            let verifying = self.feature(project, slug).is_some_and(|f| {
                f.status == Status::Open
                    && f.is_done(Stage::Build)
                    && f.current().is_some_and(|c| c > Stage::Build)
            });
            let Some(fixing) = self.features.build.fixing.get(&key).cloned() else {
                continue;
            };
            let (status, alive) = self.agent_key_state(&fixing.agent);
            if !verifying {
                self.features.build.fixing.remove(&key);
                continue;
            }
            // Not fixing yet: picking its model isn't work, nor its tab
            // closing, as Start agent opens one again.
            let held = (self.feature(project, slug))
                .and_then(|f| f.runs.get(&Stage::Build))
                .is_some_and(|r| r.unsent());
            if held {
                // Its work starts once its prompt goes.
                if let Some(f) = self.features.build.fixing.get_mut(&key) {
                    f.since = Instant::now();
                }
                continue;
            }
            // Not seen at work in time: it was too quick to see, or it never
            // took the line. Reading its code tells either way, and a fix
            // round must not wait on it for good.
            let lost = !fixing.worked && fixing.since.elapsed() >= FIXING_STARTS;
            let seen = Seen {
                worked: fixing.worked,
                status,
                alive,
            };
            match fixing_next(seen) {
                FixingNext::Wait if lost => {
                    self.features.build.fixing.remove(&key);
                    self.probe_feature(project, slug);
                }
                FixingNext::Wait => {}
                FixingNext::Worked => {
                    if let Some(f) = self.features.build.fixing.get_mut(&key) {
                        f.worked = true;
                    }
                }
                FixingNext::Probe => {
                    self.features.build.fixing.remove(&key);
                    self.probe_feature(project, slug);
                }
            }
        }
    }
}

/// Keep `why` as what `watch` refused the file with `stamp` for; whether
/// it is new (said once until it changes).
fn refuse(watch: &mut Watch, stamp: Stamp, why: String) -> bool {
    let again = watch.refused.as_ref() == Some(&(stamp, why.clone()));
    watch.refused = Some((stamp, why));
    !again
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        feature::Mark,
        features::tests::{feature, repo},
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
        // A project with setup commands, its setup run `run` and `running`.
        let with = |run, running| SetupNow {
            has_commands: true,
            run,
            running,
        };
        let without = SetupNow {
            has_commands: false,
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

    #[test]
    fn the_same_refusal_is_said_once() {
        let mut w = Watch::of(1);
        assert!(refuse(&mut w, (1, 1), "no commits yet".into()));
        assert!(!refuse(&mut w, (1, 1), "no commits yet".into()));
        assert!(refuse(&mut w, (1, 1), "uncommitted changes in api".into()));
        assert!(refuse(&mut w, (2, 1), "uncommitted changes in api".into()));
    }

    fn seen(worked: bool, status: Option<AgentStatus>, alive: bool) -> Seen {
        Seen {
            worked,
            status,
            alive,
        }
    }

    #[test]
    fn a_fixing_agent_is_probed_once_it_worked_and_rests() {
        let idle = Some(AgentStatus::Idle);
        assert_eq!(fixing_next(seen(false, idle, true)), FixingNext::Wait);
        assert_eq!(
            fixing_next(seen(false, Some(AgentStatus::Working), true)),
            FixingNext::Worked
        );
        assert_eq!(fixing_next(seen(true, idle, true)), FixingNext::Probe);
        assert_eq!(fixing_next(seen(true, None, true)), FixingNext::Wait);
        assert_eq!(fixing_next(seen(false, None, false)), FixingNext::Probe);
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
        assert_eq!(due_checks(&f, false, true, false, 2), DueChecks::Run);
        assert_eq!(due_checks(&f, true, true, false, 2), DueChecks::Wait);
        assert_eq!(due_checks(&f, false, false, false, 2), DueChecks::Wait);
        let fixing = crate::feature::fix_round::FixPhase::Fixing;
        let round = crate::features::tests::in_round(f.clone(), Stage::Verify, fixing);
        assert_eq!(due_checks(&round, false, true, false, 2), DueChecks::Wait);
        assert_eq!(due_checks(&f, false, true, true, 2), DueChecks::Drop);
        assert_eq!(due_checks(&f, false, true, false, 0), DueChecks::Drop);
        let reviewing = feature("a", vec![repo("api", true)], 5);
        assert_eq!(
            due_checks(&reviewing, false, true, false, 2),
            DueChecks::Drop
        );
        // Sent back to Build by its fixes' code: Build's end runs them.
        let building = feature("a", vec![repo("api", true)], 3);
        assert_eq!(
            due_checks(&building, false, true, false, 2),
            DueChecks::Drop
        );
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

    #[test]
    fn build_state_watches_a_fixing_agent_until_it_moves() {
        let mut build = BuildState::default();
        let key = ("p".to_owned(), "s".to_owned());
        assert!(!build.setting_up("p", "s"));
        build.setting_up.insert(key.clone());
        assert!(build.setting_up("p", "s") && !build.setting_up("p", "t"));

        // Moving an agent nobody watches watches nothing.
        build.fixing_moved("p", "s", AgentKey::Herdr("2".into()));
        assert!(build.fixing.is_empty());
        build.watch_fixing("p", "s", AgentKey::Herdr("1".into()));
        assert!(!build.fixing[&key].worked);
        build.fixing.get_mut(&key).unwrap().worked = true;
        build.fixing_moved("p", "s", AgentKey::Herdr("2".into()));
        assert_eq!(build.fixing[&key].agent, AgentKey::Herdr("2".into()));
        assert!(build.fixing[&key].worked, "a move keeps what was seen");
        // Watched again, it starts over.
        build.watch_fixing("p", "s", AgentKey::Herdr("3".into()));
        assert!(!build.fixing[&key].worked);
    }
}
