//! The agent stages of features, run by gerdr: start a stage's agent on
//! its rendered prompt, watch it until it is done and its file is good
//! (nudging it once when it isn't), then wait at the gate for the user to
//! approve the file or send it back with comments (see `doc_review`).
//!
//! The watch runs after each read of herdr's agents, over the shown
//! project's features (the others' panes are in sessions gerdr doesn't
//! read). An agent is done once herdr saw it working and then idle or
//! done; one herdr doesn't recognise is done once its file stays good and
//! unchanged for `STABLE`. Its file only counts when written since the run
//! started (or was sent back). A Plan agent's run is ready only once the
//! code reads unchanged: no uncommitted changes and no commits.
//!
//! A Build agent has no review gate: its `build.md` may be older than the
//! run (a fresh agent goes on from it), it stops after each milestone (the
//! milestone gate, `continue_stage_agent`), and once every milestone is
//! ticked gerdr reads the code and marks Build done itself (see
//! `feature_build`).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use crate::{
    Gerdr, agents,
    agents::cli::CliAgent,
    agents::icons::AgentIcon,
    agents::integrations::by_command,
    ai_work::SendKind,
    chrome::{AgentChip, Standing},
    feature::{
        self, Feature, PerProject, Stage, Status,
        agents::{
            StageRun, Stop, command_line, needs, resume_line, run_needs, session_file, with_effort,
            with_model, with_prompt,
        },
        artifacts,
        fix_round::FixPhase,
        graph, layout, plan_review,
        review_import::FindingState,
        run::{Agent, Next, Phase},
        store, verify,
        watch::{AgentWatch, Presence, REST, STABLE, Seen, Work},
    },
    features::prompts::{self, render::Vars},
    features::stages::code_check::CodeCheck,
    machines::work::{Placed, StartKind},
    panes::herdr::AgentStatus,
    projects::Workflow,
};

/// A gate waiting for the user: an agent stage's file is ready to review,
/// a Build agent stopped after a milestone, Verify failed more often than
/// gerdr sends to the Build agent, AI review's findings wait to be decided
/// or sent, or Code review waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    pub project: String,
    pub slug: String,
    /// The feature's title.
    pub title: String,
    pub stage: Stage,
    /// When it got ready (unix seconds).
    pub since: u64,
    pub kind: GateKind,
}

/// What a gate waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GateKind {
    /// The stage's file is ready: Approve or Send back.
    #[default]
    Review,
    /// The Build agent stopped with `done` of `total` milestones ticked, and
    /// being told to go on didn't get it further: Continue.
    Milestone { done: u32, total: u32 },
    /// The Build agent stopped because the plan doesn't hold, and says what
    /// it needs: the user settles it with the agent.
    Blocked,
    /// A fix round's agent stopped with fixes left: the user makes the fixes
    /// again or settles it with the agent (any stage: the one that asked).
    FixesStopped,
    /// Verify failed: the user runs the checks again or plans the fixes
    /// (stage: Verify).
    VerifyFailed,
    /// A fix plan waits to be read (any stage: the one that asked).
    FixPlan,
    /// AI review found `open` findings to decide (Fix or Dismiss), and
    /// `fix` the user wants fixed, not sent to Build yet (stage: AI
    /// review).
    Findings { open: u32, fix: u32 },
    /// Plan review's suggestions wait: `open` of them to decide, then the
    /// final plan to start (stage: Plan review).
    Suggestions { open: u32 },
    /// Code review waits for the user to review the diff.
    CodeReview,
    /// Manual test waits for the user to try the brief's criteria:
    /// `passed` of `total` passed on the code as it is.
    ManualTest { passed: u32, total: u32 },
    /// The stage's agent is open, waiting for its model to be picked and
    /// its prompt sent. Started by gerdr, it would sit there unseen.
    SendPrompt,
    /// A pull request's review: GitHub has new commits on it, or another
    /// base, than its worktree is on (any stage: the current one).
    NewHead,
    /// A pull request's review: it was merged (or closed) on GitHub, and the
    /// review can be finished.
    PrEnded { merged: bool },
}

/// How long a build log with milestones left must stay unchanged to count as
/// its agent stopped when herdr can't say what it does.
const MILESTONE_QUIET: Duration = Work::Stage.quiet();

pub(crate) use crate::feature::watch::Stamp;

/// What gerdr keeps of an agent's run while it watches it, a stage's or a
/// fix round's (`feature::watch`); not saved: a run seen first after a
/// restart starts afresh.
#[derive(Clone, Debug, Default)]
pub(crate) struct Watch {
    /// The agent over time, and the work it was given: new work starts the
    /// watch again.
    pub(crate) agent: AgentWatch,
    /// The run watched: a new one starts the watch again.
    pub(crate) n: u32,
    /// Unix seconds its file must be written at or after to count.
    pub(crate) after: u64,
    /// Its file's stamp, good, and since when unchanged.
    stable: Option<(Stamp, Instant)>,
    /// What its file lacks, as last read.
    pub(crate) missing: Vec<String>,
    /// The code read for its Plan, Build or review file, or refused.
    pub(crate) check: CodeCheck,
    /// The Build agent was told to go on with this many milestones ticked.
    /// Resting with no more than that, telling it again won't help: the
    /// milestone gate is the user's.
    pub(crate) went_on: Option<u32>,
    /// The build log as last seen, whatever it says.
    pub(crate) log: Option<Stamp>,
    /// When it first looked done, for an agent on another machine: what it
    /// did by then has to come back first.
    seen_done: Option<Instant>,
    /// The file the user was told can't be read: told once until it changes.
    told_bad: Option<Stamp>,
    /// Since when herdr sees no agent in its tab, past its start.
    left: Option<Instant>,
    /// Writing a fix plan: its stamp when its check last refused it.
    pub(crate) refused: Option<Stamp>,
    /// Making fixes: how many were left when it was last told, or first seen.
    pub(crate) fixes_left: Option<usize>,
    /// Making fixes: its code was read once it rested, or showed no work in
    /// time.
    pub(crate) probed: bool,
}

impl Watch {
    /// A watch of run `n` from its start: it waits for the agent to work,
    /// and any file counts.
    pub(crate) fn of(n: u32) -> Self {
        Self {
            n,
            ..Self::default()
        }
    }

    /// A watch of an agent given `work` at `now`.
    pub(crate) fn for_work(work: Work, now: Instant) -> Self {
        Self {
            agent: AgentWatch::new(work, now),
            ..Self::default()
        }
    }

    /// gerdr, not the user, is what the agent's work waits on: its file is
    /// written and left to settle before it is read, or the code is read
    /// for it.
    pub(crate) fn reads(&self) -> bool {
        self.check.checking() || (self.stable.is_some() && self.check.refused_why().is_none())
    }

    /// What a desktop shows of it: the daemon watches, desktops show.
    pub(crate) fn view(&self) -> WatchView {
        WatchView {
            checking: self.check.checking(),
            refused: self.check.refused_why().map(str::to_owned),
            missing: self.missing.clone(),
            reads: self.reads(),
            fixing: self.fixing(),
        }
    }

    /// Its agent was just sent fixes, or was seen at them, and wasn't
    /// probed since (`Gerdr::build_agent_fixing`).
    pub(crate) fn fixing(&self) -> bool {
        self.agent.work() == Work::Fixes
            && !self.probed
            && (self.agent.worked() || self.agent.since(Instant::now()) < Work::Fixes.starts())
    }
}

/// What the stage agent's card and line say of its watch (`Watch::view`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WatchView {
    /// The code is being read.
    pub(crate) checking: bool,
    /// Why its file was refused.
    pub(crate) refused: Option<String>,
    /// What its file lacks, as last read.
    pub(crate) missing: Vec<String>,
    /// gerdr, not the user, is what its work waits on (`Watch::reads`).
    pub(crate) reads: bool,
    /// `Watch::fixing`.
    #[serde(default)]
    pub(crate) fixing: bool,
}

/// What's left of `watch` once its agent stops waiting for its prompt: a
/// fresh Build agent's log still says where it went on from until it ticks
/// more (see `Watch::went_on`). Nothing else is worth keeping.
fn after_waiting(watch: Watch) -> Option<Watch> {
    watch.went_on.map(|went_on| Watch {
        went_on: Some(went_on),
        ..Watch::of(watch.n)
    })
}

/// The watch's key: project, slug and stage.
pub(crate) type WatchKey = (String, String, Stage);

/// The stage's file as the watch found it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum File {
    Absent,
    /// Written before the run started: not its work.
    Old,
    Bad(Stamp, Vec<String>),
    /// A build log with `done` of `total` milestones ticked, some but not
    /// all: the Build agent isn't through.
    Partial(Stamp, u32, u32),
    /// A build log whose agent stops because the plan doesn't hold: why.
    Blocked(Stamp, String),
    Good(Stamp),
}

impl File {
    /// Its stamp, when it counts as the run's work so far.
    fn finished(&self) -> Option<Stamp> {
        match self {
            Self::Good(stamp) | Self::Partial(stamp, ..) | Self::Blocked(stamp, _) => Some(*stamp),
            _ => None,
        }
    }

    /// What a done agent with this file comes to, if it is enough.
    fn verdict(&self) -> Option<Verdict> {
        match self {
            Self::Good(stamp) => Some(Verdict::Ready(*stamp)),
            Self::Partial(_, done, total) => Some(Verdict::Stop {
                done: *done,
                total: *total,
            }),
            Self::Blocked(_, why) => Some(Verdict::Blocked(why.clone())),
            _ => None,
        }
    }
}

/// What the watch makes of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    Wait,
    /// Done with a good file (this stamp).
    Ready(Stamp),
    /// Done without a good file: tell it once. `absent`: there is none.
    Nudge {
        absent: bool,
    },
    /// Done with a file that still can't be read after that: for the user.
    StillBad,
    /// Its pane is gone, and with it the agent.
    Gone,
    /// A Build agent stopped with `done` of `total` milestones ticked.
    Stop {
        done: u32,
        total: u32,
    },
    /// A Build agent stopped because the plan doesn't hold: why.
    Blocked(String),
}

/// What a run was asked, as `judge` needs it.
#[derive(Clone, Copy, Debug, Default)]
struct Asked {
    /// A chat: its file comes when the user and it agree, not as it rests.
    chat: bool,
    /// It was told once already that its file isn't right.
    nudged: bool,
}

/// Judge a run: `status` is herdr's for its pane (`None`: herdr doesn't
/// list it), `alive` whether its pane is still there.
fn judge(
    watch: &mut Watch,
    status: Option<AgentStatus>,
    alive: bool,
    file: &File,
    asked: Asked,
    now: Instant,
) -> Verdict {
    let Asked { chat, nudged } = asked;
    let look = watch.agent.look(Seen { status, alive }, now);
    match file {
        File::Bad(_, lacks) => watch.missing = lacks.clone(),
        _ => watch.missing.clear(),
    }
    if file.finished().is_none() {
        watch.stable = None;
    }
    if look.working() {
        watch.stable = None;
        return Verdict::Wait;
    }
    match look.presence {
        Presence::Here => {}
        Presence::Leaving => return Verdict::Wait,
        Presence::Gone => return file.verdict().unwrap_or(Verdict::Gone),
    }
    if look.resting() && look.worked {
        if let Some(verdict) = file.verdict() {
            return verdict;
        }
        if !look.rested_after_work() {
            return Verdict::Wait;
        }
        let verdict = match file {
            File::Good(_) | File::Partial(..) | File::Blocked(..) => Verdict::Wait,
            // A chat: the brief comes when the user and it agree.
            File::Absent | File::Old if chat => Verdict::Wait,
            File::Bad(..) if nudged => Verdict::StillBad,
            _ if nudged => Verdict::Wait,
            File::Absent | File::Old => Verdict::Nudge { absent: true },
            File::Bad(..) => Verdict::Nudge { absent: false },
        };
        if matches!(verdict, Verdict::Nudge { .. }) {
            // Its rest starts over: it reads as done until it takes the nudge up.
            watch.agent.tell(now);
        }
        return verdict;
    }
    // herdr doesn't say, or the agent rests never seen at work (done too
    // fast for it): its file is read once it stays as it is.
    if let Some(stamp) = file.finished() {
        let quiet = match file {
            File::Partial(..) => MILESTONE_QUIET,
            _ => STABLE,
        };
        match watch.stable {
            Some((seen, since)) if seen == stamp => {
                if now.duration_since(since) >= quiet {
                    return file.verdict().unwrap_or(Verdict::Wait);
                }
            }
            _ => watch.stable = Some((stamp, now)),
        }
    }
    Verdict::Wait
}

/// Whether the agent taking on conflicts `r`, its files in data dir `data`,
/// is through: planning, its plan or questions are written; resolving, its
/// questions are, or every merge is committed (`took_in`).
fn conflicts_done(r: &feature::Resolving, data: &Path, took_in: bool) -> bool {
    let written = if r.planning {
        r.plan(data).exists()
    } else {
        took_in
    };
    written || r.questions(data).exists()
}

/// What comes of a Build agent resting with `done` of `total` milestones
/// ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtRest {
    /// It goes on by itself: nobody checks between milestones.
    GoOn,
    /// It won't: the milestone gate is the user's.
    Gate,
    /// The gate waits for this already.
    Waits,
}

/// `alive`: its tab is there. `stop`: the gate open now, `went_on`: how many
/// were ticked when it was last told to go on.
fn at_rest(alive: bool, stop: Option<Stop>, went_on: Option<u32>, done: u32, total: u32) -> AtRest {
    match () {
        () if !stop_is_new(stop, done, total) => AtRest::Waits,
        () if !alive || went_on == Some(done) => AtRest::Gate,
        () => AtRest::GoOn,
    }
}

/// Whether a Build agent stopped with milestones left (`status` as herdr says)
/// has rested long enough to be told to go on. One herdr sees resting gets
/// `REST` from then: it may be waiting on something. One herdr can't read was
/// quiet `MILESTONE_QUIET` already, and one told to do a milestone and stop
/// (`fresh`) is through.
fn rested_enough(
    watch: &mut Watch,
    fresh: bool,
    status: Option<AgentStatus>,
    now: Instant,
) -> bool {
    if fresh || !matches!(status, Some(AgentStatus::Done | AgentStatus::Idle)) {
        return true;
    }
    let look = watch.agent.look(
        Seen {
            status,
            alive: true,
        },
        now,
    );
    look.rested.is_some_and(|r| r >= REST)
}

/// Whether `text` is a good `stage` file of `feature`, in feature data dir
/// `data`; else what it lacks. A multi-repository plan must name the
/// touched repositories; a brief's cited decisions must be in its decision
/// log, and its cited research answered (`artifacts::citation_lacks`).
pub(crate) fn validate(
    feature: &Feature,
    stage: Stage,
    text: &str,
    data: &Path,
) -> Result<(), Vec<String>> {
    let review = feature
        .plan_review
        .as_ref()
        .filter(|_| stage == Stage::PlanReview);
    if stage == Stage::PlanReview && !review.is_some_and(|r| r.writing) {
        return plan_review::parse(text).map(drop);
    }
    let mut lacks = artifacts::check(stage, text).err().unwrap_or_default();
    if stage == Stage::Discover {
        lacks.extend(artifacts::citation_lacks(text, data));
    }
    if stage == Stage::Build && lacks.is_empty() {
        let log = std::fs::read_to_string(data.join(artifacts::DECISIONS)).unwrap_or_default();
        let mut dirs: Vec<PathBuf> = (feature.touched())
            .flat_map(|r| feature::memory::adr_dirs(&r.worktree))
            .collect();
        dirs.push(data.join(feature::memory::DIR).join("adr"));
        lacks.extend(feature::memory::adr_lacks(&log, &feature.slug, &dirs));
    }
    if let Some(review) = review {
        for id in plan_review::unmapped(review, text) {
            lacks.push(format!("Review changes doesn't name {id}"));
        }
    }
    if matches!(stage, Stage::Plan | Stage::PlanReview) && feature.many_repos() {
        // By plain name: a plan's `web:api` names `api` too. The home
        // repository is in every feature, so a plan need not name it.
        let mut touched: Vec<&str> = (feature.touched())
            .filter(|r| !feature.is_home(r))
            .map(|r| r.name.as_str())
            .collect();
        touched.sort_unstable();
        touched.dedup();
        for repo in artifacts::unnamed_repos(text, &touched) {
            lacks.push(format!("Repositories doesn't name {repo}"));
        }
    }
    if lacks.is_empty() { Ok(()) } else { Err(lacks) }
}

/// Whether `stage` of `feature` can be approved with its file reading
/// `text` (`None`: there is none); else why not.
pub(crate) fn approval(
    feature: &Feature,
    stage: Stage,
    text: Option<&str>,
    data: &Path,
) -> Result<(), String> {
    let title = &feature.title;
    if feature.status != Status::Open {
        return Err(format!("\u{201c}{title}\u{201d} isn't open"));
    }
    if feature.is_done(stage) {
        return Err(format!("{} is approved already", stage.label()));
    }
    if feature.current() != Some(stage) {
        let first = feature.current().map_or("", Stage::label);
        return Err(format!("Mark {first} done first"));
    }
    // These pass by their own checks, not by their file alone.
    match stage {
        Stage::AiReview => return Err("AI review is done once its findings are decided".into()),
        Stage::CodeReview => return Err("Approve Code review from the feature's diff".into()),
        Stage::ManualTest => return Err("Mark Manual test passed from its page".into()),
        _ => {}
    }
    // The brief waits for the facts it asked for.
    if stage == Stage::Discover
        && let Some(why) = crate::features::stages::research::unanswered(feature)
    {
        return Err(why);
    }
    let name = artifacts::name(stage).unwrap_or("its file");
    let Some(text) = text else {
        return Err(format!("There's no {name} yet"));
    };
    validate(feature, stage, text, data)
        .map_err(|lacks| format!("{name} isn't ready: {}", lacks.join("; ")))
}

/// The gate `f` waits at, if any: its stage, since when, and what for.
/// A file to review (Discover, Plan), a Build agent stopped after a
/// milestone, or Verify failed once gerdr stopped sending its failures
/// to the Build agent; AI review's findings once read in, while any wait
/// to be decided or sent to Build; Code review, from AI review's mark. A
/// Build run's `ready` says Build was marked done, not that anything waits
/// for review.
/// Manual test, while its brief has criteria (`manual` says how many
/// passed of how many), from Code review's mark.
pub(crate) fn gate_of(
    f: &Feature,
    manual: impl Fn(&Feature) -> Option<(u32, u32)>,
) -> Option<(Stage, u64, GateKind)> {
    if f.status != Status::Open {
        return None;
    }
    // A pull request's review goes by its pull request first: new code is
    // to be reviewed, and one that ended has nothing to review.
    if f.pull().is_some() {
        let at = f.current().unwrap_or(Stage::Ship);
        if let Some(ended) = f.pr_ended() {
            return Some((
                at,
                ended.at,
                GateKind::PrEnded {
                    merged: ended.merged(),
                },
            ));
        }
        if let Some((_, moved)) = f.pr_moved() {
            return Some((at, moved.at, GateKind::NewHead));
        }
    }
    // Any stage's: a fresh Build agent for fixes waits on a done Build.
    if let Some((stage, run)) = f.runs.iter().find(|(_, run)| run.waits_to_send()) {
        return Some((*stage, run.started, GateKind::SendPrompt));
    }
    // A round open holds what its stage waited for.
    if let Some(round) = &f.fix_round {
        if round.fixes_stopped() {
            let since = round.ready.unwrap_or(round.asked);
            return Some((round.stage, since, GateKind::FixesStopped));
        }
        let since = round.ready.filter(|_| round.phase == FixPhase::Ready)?;
        return Some((round.stage, since, GateKind::FixPlan));
    }
    let stage = f.current()?;
    match stage {
        Stage::Discover | Stage::Plan => {
            let since = f.runs.get(&stage)?.ready()?;
            Some((stage, since, GateKind::Review))
        }
        Stage::PlanReview => {
            if let Some(review) = crate::features::stages::plan_review::deciding(f) {
                let open = u32::try_from(review.open()).unwrap_or(u32::MAX);
                let since = review.stamp.map_or(f.created, |s| s.0);
                return Some((stage, since, GateKind::Suggestions { open }));
            }
            let since = f.runs.get(&stage)?.ready()?;
            Some((stage, since, GateKind::Review))
        }
        Stage::Build => match f.runs.get(&stage)?.phase() {
            Phase::Blocked(blocked) => Some((stage, blocked.at, GateKind::Blocked)),
            Phase::Milestone(stop) => {
                let kind = GateKind::Milestone {
                    done: stop.done,
                    total: stop.total,
                };
                Some((stage, stop.at, kind))
            }
            _ => None,
        },
        Stage::Verify => {
            let run = f.verify.as_ref()?;
            let since = run.finished.filter(|_| run.passed == Some(false))?;
            Some((stage, since, GateKind::VerifyFailed))
        }
        Stage::AiReview => {
            let since = f.runs.get(&stage)?.ready()?;
            let review = f.review.as_ref()?;
            let count = |state| u32::try_from(review.count(state)).unwrap_or(u32::MAX);
            let open = count(FindingState::Open);
            // Those to comment on GitHub wait for the review, not for AI review.
            let fix = if review.posts {
                0
            } else {
                count(FindingState::Fix)
            };
            (open > 0 || fix > 0).then_some((stage, since, GateKind::Findings { open, fix }))
        }
        Stage::CodeReview => {
            let since = f.marks.get(&Stage::AiReview).map_or(f.created, |m| m.at);
            Some((stage, since, GateKind::CodeReview))
        }
        Stage::ManualTest => {
            let (passed, total) = manual(f).filter(|(_, total)| *total > 0)?;
            let since = f.marks.get(&Stage::CodeReview).map_or(f.created, |m| m.at);
            Some((stage, since, GateKind::ManualTest { passed, total }))
        }
        _ => None,
    }
}

/// The gates waiting in `all` (features by project), oldest first;
/// `manual` says how far a feature's manual test went (see `gate_of`).
fn gates(
    all: &BTreeMap<String, Vec<Feature>>,
    manual: impl Fn(&Feature) -> Option<(u32, u32)> + Copy,
) -> Vec<Gate> {
    let mut gates: Vec<Gate> = all
        .iter()
        .flat_map(|(project, features)| {
            features.iter().filter_map(move |f| {
                let (stage, since, kind) = gate_of(f, manual)?;
                Some(Gate {
                    project: project.clone(),
                    slug: f.slug.clone(),
                    title: f.title.clone(),
                    stage,
                    since,
                    kind,
                })
            })
        })
        .collect();
    gates.sort_by(|a, b| (a.since, &a.project, &a.slug).cmp(&(b.since, &b.project, &b.slug)));
    gates
}

/// The agent to run a stage with: `configured` (a picker name, or else a
/// command) if set, else the first installed CLI agent with a command.
/// Its name and command.
fn pick_agent(configured: Option<&str>, installed: &[CliAgent]) -> Option<(String, String)> {
    let configured = configured.map(str::trim).filter(|c| !c.is_empty());
    if let Some(want) = configured {
        let named = installed
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(want))
            .map(|a| (a.name.clone(), a.command.clone()));
        return named.or_else(|| {
            let program = want.split_whitespace().next().unwrap_or(want);
            let name = program.rsplit('/').next().unwrap_or(program);
            Some((name.to_owned(), want.to_owned()))
        });
    }
    (installed.first()).map(|a| (a.name.clone(), a.command.clone()))
}

/// Who reviews the code at AI review.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    /// This agent: its name and command.
    Agent(String, String),
    /// No CLI agent is installed at all.
    NoCli,
    /// None that may: why not, for a warning.
    Refused(String),
}

/// Where the user picks AI review's agent, or lets Build's review itself.
const REVIEWER_SETTING: &str =
    "pick another agent on AI review's page, or allow it on the Flow tab of the project settings";

/// The program a command line runs, without its folder: `claude` for
/// `/usr/bin/claude --yes`.
fn program(command: &str) -> &str {
    let first = command.split_whitespace().next().unwrap_or("");
    first.rsplit('/').next().unwrap_or(first)
}

/// Whether `name`, run by `command`, is `builder` (an agent's name and
/// command): the same name, or the same program.
fn same_agent(name: &str, command: &str, builder: Option<(&str, &str)>) -> bool {
    builder.is_some_and(|(b_name, b_command)| {
        let (prog, b_prog) = (program(command), program(b_command));
        b_name.eq_ignore_ascii_case(name) || (!prog.is_empty() && prog.eq_ignore_ascii_case(b_prog))
    })
}

/// The agent to review the code built by `builder` (Build's agent: its
/// name and command): `configured` if set, else the first installed CLI
/// agent other than the builder. The same agent is the same name, or the
/// same program, so `claude` set as a command is Claude Code. The builder
/// reviewing its own code is refused unless `allow_same`: a model misses
/// what it missed.
fn pick_reviewer(
    configured: Option<&str>,
    builder: Option<(&str, &str)>,
    installed: &[CliAgent],
    allow_same: bool,
) -> Pick {
    let same = |name: &str, command: &str| same_agent(name, command, builder);
    let configured = configured.map(str::trim).filter(|c| !c.is_empty());
    if configured.is_some() {
        let Some((name, command)) = pick_agent(configured, installed) else {
            return Pick::NoCli;
        };
        if same(&name, &command) && !allow_same {
            return Pick::Refused(format!(
                "AI review is set to {name}, which built the code; {REVIEWER_SETTING}"
            ));
        }
        return Pick::Agent(name, command);
    }
    let other = installed
        .iter()
        .map(|a| (a.name.clone(), a.command.clone()))
        .find(|(name, command)| !same(name, command));
    if let Some((name, command)) = other {
        return Pick::Agent(name, command);
    }
    match pick_agent(None, installed) {
        None => Pick::NoCli,
        Some((name, command)) if allow_same => Pick::Agent(name, command),
        Some((name, _)) => Pick::Refused(format!(
            "No agent but {name}, which built the code, is installed to review it; install another, or {REVIEWER_SETTING}"
        )),
    }
}

/// Who built `feature`'s code, for AI review to differ from: Build's last
/// run, else the agent Build will start. Build marked done by hand has none.
fn builder_of(
    feature: &Feature,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Option<(String, String)> {
    if let Some(run) = feature.runs.get(&Stage::Build) {
        return Some((run.agent.clone(), run.command.clone()));
    }
    if feature.is_done(Stage::Build) {
        return None;
    }
    match stage_pick(feature, Stage::Build, workflow, installed) {
        Pick::Agent(name, command) => Some((name, command)),
        _ => None,
    }
}

/// The agent `stage` starts when nothing is picked on its page: the
/// project's `workflow.agents`, else the first installed that may.
fn default_pick(
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Pick {
    let set = workflow
        .and_then(|w| w.agents.get(&stage))
        .map(String::as_str);
    resolve_pick(set, feature, stage, workflow, installed)
}

/// The agent `stage` starts with nothing picked for it: the fixes after
/// Build go to the agent that built (its last run), Ship's summary and
/// conflicts to the one fixes go to, the rest to `default_pick`.
fn unpicked(
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Pick {
    match stage {
        Stage::Build
            if let Some(run) =
                (feature.runs.get(&Stage::Build)).filter(|r| !gone_agent(&r.agent)) =>
        {
            resolve_pick(Some(&run.agent), feature, stage, workflow, installed)
        }
        Stage::Ship => stage_pick(feature, Stage::Build, workflow, installed),
        _ => default_pick(feature, stage, workflow, installed),
    }
}

/// Whether an agent can still start on `stage` of `feature`, so its pick
/// can still change: a stage ahead with an agent; Build while fixes can go
/// to it (not for a review whose fixes are GitHub comments); AI review
/// while the feature is open, as it reviews again after fixes; Ship's
/// summary and conflicts agent till Ship is done.
pub(crate) fn fires(feature: &Feature, stage: Stage) -> bool {
    if feature.status != Status::Open {
        return false;
    }
    match stage {
        Stage::Build => !feature.is_done(stage) || !feature.posts_review(),
        Stage::AiReview => true,
        Stage::Ship => !feature.is_done(stage) && !feature.posts_review(),
        _ => needs(stage).is_some() && !feature.is_done(stage),
    }
}

/// The stages whose agent a project's settings pick: those a new feature
/// starts one on, but Ship, whose agent is Build's.
pub(crate) fn agent_stages() -> Vec<Stage> {
    let feature = Feature::default();
    (Stage::ALL.into_iter())
        .filter(|s| *s != Stage::Ship && fires(&feature, *s))
        .collect()
}

/// The agent `stage` of a new feature starts when the project's `workflow`
/// sets none for it: the project settings panel's word for a stage left
/// unset. Err: why none can.
pub(crate) fn unset_agent(
    stage: Stage,
    workflow: &Workflow,
    installed: &[CliAgent],
) -> Result<String, String> {
    let mut workflow = workflow.clone();
    workflow.agents.remove(&stage);
    project_agent(stage, &workflow, installed)
}

/// The agent `stage` of a new feature starts with the project's `workflow`.
/// Err: why none can, such as AI review set to Build's.
pub(crate) fn project_agent(
    stage: Stage,
    workflow: &Workflow,
    installed: &[CliAgent],
) -> Result<String, String> {
    let workflow = Some(workflow);
    let mut feature = Feature::default();
    // Plan review would rather not have Plan's.
    if stage == Stage::PlanReview
        && let Pick::Agent(agent, command) =
            default_pick(&feature, Stage::Plan, workflow, installed)
    {
        let run = StageRun {
            agent,
            command,
            ..StageRun::default()
        };
        feature.runs.insert(Stage::Plan, run);
    }
    match default_pick(&feature, stage, workflow, installed) {
        Pick::Agent(name, _) => Ok(name),
        Pick::NoCli => Err("No coding agent CLI is installed".into()),
        Pick::Refused(why) => Err(why),
    }
}

/// The agent `configured` (a name or a command, if any) gives `stage`.
fn resolve_pick(
    configured: Option<&str>,
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Pick {
    if stage == Stage::PlanReview {
        // Better another agent than the one that planned, but a fresh chat
        // of the same one still reads with fresh eyes.
        let planner = feature.runs.get(&Stage::Plan);
        let planner = planner.map(|r| (r.agent.as_str(), r.command.as_str()));
        return pick_reviewer(configured, planner, installed, true);
    }
    if stage == Stage::AiReview {
        let builder = builder_of(feature, workflow, installed);
        let builder = builder.as_ref().map(|(n, c)| (n.as_str(), c.as_str()));
        let allow_same = workflow.is_some_and(|w| w.allow_same_reviewer);
        return pick_reviewer(configured, builder, installed, allow_same);
    }
    pick_agent(configured, installed)
        .map_or(Pick::NoCli, |(name, command)| Pick::Agent(name, command))
}

/// The agent `stage` of `feature` starts: the one picked on its page, else
/// `default_pick`. Its page and the start both ask here, so the chip lit
/// is the agent that runs. A picked agent since uninstalled is refused: its
/// name is no command to run.
fn stage_pick(
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Pick {
    let picked = feature.stage_agents.get(&stage).filter(|p| !gone_agent(p));
    let Some(picked) = picked else {
        return unpicked(feature, stage, workflow, installed);
    };
    let there = |a: &CliAgent| a.name.eq_ignore_ascii_case(picked);
    if !installed.iter().any(there) {
        return Pick::Refused(format!(
            "{picked}, picked for {}, isn't installed: pick another agent on its page",
            stage.label()
        ));
    }
    resolve_pick(Some(picked), feature, stage, workflow, installed)
}

/// Whether `name` is an agent gerdr no longer has: T3 Code, which records
/// from before still name. Its picks and runs go to the default agent.
fn gone_agent(name: &str) -> bool {
    name.eq_ignore_ascii_case("T3 Code")
}

/// The agent whose model can be picked on `stage`'s page: the one its next
/// start runs, once gerdr can tell that CLI a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelSlot {
    /// Its name, as the picker gives it.
    pub agent: String,
    /// The `[agents]` command behind it.
    pub base: String,
    /// The model picked for it; none for its own default.
    pub picked: Option<String>,
}

/// Which of a stage's two picks per agent: its model or its effort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickKind {
    Model,
    Effort,
}

impl PickKind {
    /// The feature's picks of this kind, by stage, then agent.
    fn of(self, feature: &Feature) -> &BTreeMap<Stage, BTreeMap<String, String>> {
        match self {
            PickKind::Model => &feature.stage_models,
            PickKind::Effort => &feature.stage_efforts,
        }
    }

    fn of_mut(self, feature: &mut Feature) -> &mut BTreeMap<Stage, BTreeMap<String, String>> {
        match self {
            PickKind::Model => &mut feature.stage_models,
            PickKind::Effort => &mut feature.stage_efforts,
        }
    }
}

/// The `kind` `agent` (run by `base`) starts on for `stage`: the one
/// picked; for an effort, else gerdr's default where the feature takes them
/// and gerdr can start it on one. None for its own default.
fn picked(
    feature: &Feature,
    stage: Stage,
    agent: &str,
    base: &str,
    kind: PickKind,
) -> Option<String> {
    let pick = picked_in(kind.of(feature), stage, agent);
    if kind == PickKind::Model {
        return pick;
    }
    match pick {
        // Picked back to the agent's own, over gerdr's default.
        Some(pick) => Some(pick).filter(|p| !p.is_empty()),
        None => (feature.effort_defaults && by_command(base).takes_effort())
            .then(|| {
                let defaults = feature::agents::effort_defaults();
                defaults.of(stage, feature.fix_round.is_some()).to_owned()
            })
            .filter(|effort| !effort.is_empty()),
    }
}

/// Pick `value` of `kind` for `stage`'s `agent` on `feature` (none: its own
/// default), over any pick of another spelling of its name.
fn put_pick(
    feature: &mut Feature,
    stage: Stage,
    agent: &str,
    kind: PickKind,
    value: Option<String>,
) {
    // An effort back to its own default, over gerdr's, is an empty pick.
    let own = kind == PickKind::Effort && feature.effort_defaults;
    let value = value.or_else(|| own.then(String::new));
    let picks = kind.of_mut(feature);
    let of_stage = picks.entry(stage).or_default();
    of_stage.retain(|a, _| !a.eq_ignore_ascii_case(agent));
    if let Some(value) = value {
        of_stage.insert(agent.to_owned(), value);
    }
    if of_stage.is_empty() {
        picks.remove(&stage);
    }
}

/// What `picks` has for `agent` on `stage`.
fn picked_in(
    picks: &BTreeMap<Stage, BTreeMap<String, String>>,
    stage: Stage,
    agent: &str,
) -> Option<String> {
    let (_, pick) = (picks.get(&stage)?.iter()).find(|(a, _)| a.eq_ignore_ascii_case(agent))?;
    Some(pick.clone())
}

/// `base` of `agent` on `stage` with its picked model and effort.
fn with_picks(feature: &Feature, stage: Stage, agent: &str, base: &str) -> String {
    let model = picked(feature, stage, agent, base, PickKind::Model);
    let effort = picked(feature, stage, agent, base, PickKind::Effort);
    let line = with_model(base, model.as_deref());
    with_effort(&line, model.as_deref(), effort.as_deref())
}

impl Gerdr {}

/// `stage`'s `ModelSlot` of `kind`, where its chips show: none on a stage
/// no agent runs, one that is done, a closed feature, or an agent gerdr
/// can't start on a pick of that kind. `picked` is the model or effort.
pub(crate) fn stage_slot(
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
    kind: PickKind,
) -> Option<ModelSlot> {
    if !fires(feature, stage) {
        return None;
    }
    let Pick::Agent(agent, base) = stage_pick(feature, stage, workflow, installed) else {
        return None;
    };
    let cli = by_command(&base);
    // An effort slot sits beside a model slot only.
    let takes = cli.picks_model() && (kind == PickKind::Model || cli.takes_effort());
    takes.then(|| ModelSlot {
        picked: picked(feature, stage, &agent, &base, kind),
        agent,
        base,
    })
}

/// The chips on `stage`'s page to pick its agent with: the installed
/// agents stages are offered, and whatever the project's file gives it
/// besides. None on a stage no agent runs, one that is done, or a feature
/// that is closed.
pub(crate) fn stage_chips(
    feature: &Feature,
    stage: Stage,
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> Vec<AgentChip> {
    if !fires(feature, stage) {
        return Vec::new();
    }
    let mut agents: Vec<(String, String)> = installed
        .iter()
        .filter_map(|a| {
            let base = a.command.as_str();
            (by_command(base).runs_stages()).then(|| (a.name.clone(), base.to_owned()))
        })
        .collect();
    // One chip per program: the project's `claude` is the installed
    // "Claude Code", not a second chip of its logo.
    let same = |(n, c): &(String, String), name: &str, command: &str| {
        n.eq_ignore_ascii_case(name) || program(c) == program(command)
    };
    if let Pick::Agent(name, command) = unpicked(feature, stage, workflow, installed)
        && !agents.iter().any(|a| same(a, &name, &command))
    {
        agents.push((name, command));
    }
    let picked = feature.stage_agents.get(&stage).cloned();
    // The chip lit is the one of the agent picked, by its name or program.
    let lit = match (picked, stage_pick(feature, stage, workflow, installed)) {
        (Some(name), _) => Some((name, String::new())),
        (None, Pick::Agent(name, command)) => Some((name, command)),
        _ => None,
    };
    let allow_same = workflow.is_some_and(|w| w.allow_same_reviewer);
    let builder = (stage == Stage::AiReview && !allow_same)
        .then(|| builder_of(feature, workflow, installed))
        .flatten();
    let builder = builder.as_ref().map(|(n, c)| (n.as_str(), c.as_str()));
    agents
        .into_iter()
        .map(|(name, command)| AgentChip {
            icon: AgentIcon::from_agent(&name),
            lit: lit.as_ref().is_some_and(|(l, c)| {
                l.eq_ignore_ascii_case(&name) || !c.is_empty() && program(c) == program(&command)
            }),
            off: same_agent(&name, &command, builder),
            name,
        })
        .collect()
}

/// The chips the review dialog offers for the AI review of a review not
/// made yet, and the name of the agent it starts unless another is picked:
/// as its page will have them, with Build marked done as a review's is.
pub(crate) fn new_review_chips(
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> (Vec<AgentChip>, Option<String>) {
    let mark = feature::Mark {
        at: 0,
        by: feature::pr::BY.to_owned(),
        note: String::new(),
        patch: None,
    };
    let fresh = Feature {
        kind: feature::Kind::PrReview(Vec::new()),
        marks: (Stage::ALL.into_iter())
            .filter(|s| !feature::pr::STAGES.contains(s))
            .map(|s| (s, mark.clone()))
            .collect(),
        ..Feature::default()
    };
    let chips = stage_chips(&fresh, Stage::AiReview, workflow, installed);
    match default_pick(&fresh, Stage::AiReview, workflow, installed) {
        Pick::Agent(name, _) => (chips, Some(name)),
        _ => (chips, None),
    }
}

/// The agents a new feature's Discover may run on, by name, and the one
/// it runs unless another is picked: only those gerdr can hand its question
/// (see `Gerdr::discover_agent`).
pub(crate) fn new_discover_agents(
    workflow: Option<&Workflow>,
    installed: &[CliAgent],
) -> (Vec<String>, Option<String>) {
    let fresh = Feature::default();
    let asks = |name: &str| {
        (installed.iter()).any(|a| a.name == name && by_command(&a.command).adds_dirs())
    };
    let chips: Vec<AgentChip> = stage_chips(&fresh, Stage::Discover, workflow, installed)
        .into_iter()
        .filter(|c| !c.off && asks(&c.name))
        .collect();
    // The one lit, as the page lights it: a project's file may name it by
    // its command.
    let default = chips.iter().find(|c| c.lit).map(|c| c.name.clone());
    (chips.into_iter().map(|c| c.name).collect(), default)
}

/// The chip after the one lit among `chips` that can be picked, round the
/// ends; `None` when no other can.
fn next_chip(chips: &[AgentChip]) -> Option<&AgentChip> {
    let at = chips.iter().position(|c| c.lit);
    let start = at.map_or(0, |i| i + 1);
    (0..chips.len())
        .map(|k| &chips[(start + k) % chips.len()])
        .find(|c| !c.off && !c.lit)
}

/// The values the stage templates are rendered with. `names` holds the
/// projects' names (`Store::names`): the home one, and each link's.
pub(crate) fn vars(
    feature: &Feature,
    names: &PerProject<String>,
    data: &Path,
    stage: Stage,
) -> Vars {
    let path = |p: Option<PathBuf>| p.map(|p| p.display().to_string()).unwrap_or_default();
    let name_of = |project: Option<&str>| match project {
        None => names.home.clone(),
        Some(id) => names
            .links
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_owned()),
    };
    let linked = !feature.links.is_empty();
    let repos = if feature.many_repos() {
        feature
            .repos
            .iter()
            .map(|r| {
                let what = if r.touched {
                    "changed by this feature"
                } else {
                    "context only"
                };
                if linked {
                    format!(
                        "- {} (project {}): {} ({what})",
                        r.key(),
                        name_of(r.project.as_deref()),
                        r.worktree.display()
                    )
                } else if feature.is_home(r) {
                    let w = r.worktree.display();
                    format!("- {}: {w} ({what}; the home repository)", r.name)
                } else {
                    format!("- {}: {} ({what})", r.name, r.worktree.display())
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        feature
            .repos
            .first()
            .map(|r| r.name.clone())
            .unwrap_or_default()
    };
    let projects = if linked {
        feature
            .folders()
            .into_iter()
            .map(|(project, dir)| {
                let home = if project.is_none() { ", home" } else { "" };
                format!("- {}{home}: {}", name_of(project), dir.display())
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };
    // A pull request's review says what it is of; a feature has none.
    let pull = |of: &dyn Fn(&crate::feature::pr::PullRef) -> String| {
        feature.pull().map(of).unwrap_or_default()
    };
    let graphs = (graph::folders(feature).iter())
        .map(|folder| format!("- {}", graph::file(&folder.dir).display()))
        .collect::<Vec<_>>()
        .join("\n");
    [
        ("feature.title", feature.title.clone()),
        ("feature.slug", feature.slug.clone()),
        ("feature.dir", feature.dir.display().to_string()),
        ("feature.data", data.display().to_string()),
        ("project.name", names.home.clone()),
        (
            "artifact.path",
            path(
                run_needs(feature, stage)
                    .and_then(|need| need.artifact)
                    .map(|name| data.join(name)),
            ),
        ),
        ("brief.path", path(artifacts::path(data, Stage::Discover))),
        // The decision log's path, which Discover's agent writes; "kept"
        // only once it is there, for the stages that read it.
        (
            "decisions.path",
            data.join(artifacts::DECISIONS).display().to_string(),
        ),
        (
            "research.path",
            data.join(artifacts::RESEARCH).display().to_string(),
        ),
        // The research answered so far, for Discover's agent starting again.
        (
            "research",
            (feature.research.iter())
                .filter(|r| r.done.is_some())
                .map(|r| {
                    let path = artifacts::research_path(data, r.id);
                    format!("- R{}: {}: {}", r.id, r.question, path.display())
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        // What the user said they want when they started it (the phone's
        // new feature form), for Discover's first question.
        (
            "idea",
            std::fs::read_to_string(data.join(artifacts::IDEA))
                .map(|t| t.trim().to_owned())
                .unwrap_or_default(),
        ),
        ("research.id", String::new()),
        ("research.question", String::new()),
        ("research.why", String::new()),
        (
            "decisions.kept",
            match data.join(artifacts::DECISIONS).is_file() {
                true => "yes".to_owned(),
                false => String::new(),
            },
        ),
        ("plan.path", path(artifacts::plan_for(data, stage))),
        (
            "evidence.path",
            data.join(verify::EVIDENCE).display().to_string(),
        ),
        // Where Build keeps the memory that spans repositories, put into the
        // home folder at ship (`feature::memory`).
        (
            "memory.path",
            data.join(feature::memory::DIR).display().to_string(),
        ),
        // The home repository, whose worktree is the feature folder: Build
        // keeps the memory that spans repositories in it.
        (
            "home_repo",
            (feature.repos_of(None))
                .find(|r| feature.is_home(r))
                .map(|r| r.name.clone())
                .unwrap_or_default(),
        ),
        ("branch", feature.branch()),
        (
            "other_repos",
            layout::others_in_root(feature)
                .into_iter()
                .map(|(name, main)| format!("- {name}: {}", main.display()))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "context_repos",
            (feature.context.iter())
                .map(|c| format!("- {}: {}", c.key(), c.main.display()))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "multi_repo",
            if feature.many_repos() { "yes" } else { "" }.to_owned(),
        ),
        (
            "fresh_milestones",
            if feature.fresh_milestones { "yes" } else { "" }.to_owned(),
        ),
        ("repos", repos),
        ("projects", projects),
        ("graphs", graphs),
        (
            "changes_code",
            if stage == Stage::Build { "yes" } else { "" }.to_owned(),
        ),
        ("checks", String::new()),
        // Set where a sandbox runs the projects' commands (`sandbox_var`).
        ("sandbox.run", String::new()),
        ("comments", String::new()),
        ("comments.path", String::new()),
        ("missing", String::new()),
        ("absent", String::new()),
        ("fixes", String::new()),
        ("fixes.path", String::new()),
        ("fixes.what", String::new()),
        ("fixes.section", String::new()),
        ("fixes.left", String::new()),
        // Fixes say which acceptance criteria they change: Manual test tries
        // those again.
        (
            "fixes.criteria",
            match stage == Stage::Build
                && (!crate::features::stages::manual_test::criteria_in(data).is_empty()
                    || (feature.manual.as_ref()).is_some_and(|m| !m.comments.is_empty()))
            {
                true => "yes".to_owned(),
                false => String::new(),
            },
        ),
        ("fix_plan.path", String::new()),
        ("pr.number", pull(&|p| p.number.to_string())),
        ("pr.author", pull(&|p| p.author.clone())),
        ("pr.url", pull(&|p| p.url.clone())),
        ("pr.head", pull(&|p| p.head_ref.clone())),
        ("pr.base", pull(&|p| p.base_ref.clone())),
        ("pr.checks", pull(&pull_checks)),
        ("pr.others", pull_others(feature)),
        ("review.diffs", String::new()),
        ("review.again", String::new()),
        ("review.sent", String::new()),
        ("review.dismissed", String::new()),
        ("review.open", String::new()),
    ]
    .into_iter()
    .chain(plan_review::prompt_vars(feature.plan_review.as_ref()))
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// How many seconds after its start a stage agent herdr sees no agent in
/// reads as exited (see `agent_line`).
const GONE_AFTER: u64 = 30;

/// The name a stage agent's tab goes by, and so its sidebar row: its agent
/// and its stage ("claude · Plan"), as each stage often runs the same agent.
pub(crate) fn agent_tab_label(agent: &str, stage: Stage) -> String {
    format!("{agent} \u{b7} {}", stage.label())
}

/// What `stage`'s agent of `feature` is called in its log and toasts:
/// Plan review's agent writing the final plan is named for that work, not
/// as the reviewer.
pub(crate) fn run_name(feature: &Feature, stage: Stage) -> &'static str {
    match stage {
        Stage::PlanReview if feature.plan_review.as_ref().is_some_and(|r| r.writing) => {
            "Final plan"
        }
        stage => stage.label(),
    }
}

/// The name an own agent's tab goes by, and so its sidebar row: its agent
/// and its task ("claude · Retro"), or which of the feature's own agents it
/// is ("Claude Code · Agent 2").
pub(crate) fn own_tab_label(agent: &str, n: u32, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("{agent} \u{b7} {task}"),
        None => format!("{agent} \u{b7} Agent {n}"),
    }
}

/// The name the tab of the agent writing a feature's summary goes by:
/// "claude · Summary".
pub(crate) fn summary_tab_label(agent: &str) -> String {
    format!("{agent} \u{b7} Summary")
}

/// The name the tab of the agent taking on a feature's conflicts goes by:
/// "claude · Conflicts".
pub(crate) fn conflicts_tab_label(agent: &str) -> String {
    format!("{agent} \u{b7} Conflicts")
}

/// What the feature panel says of `run` under its stage: its agent's state,
/// as herdr has it (`status`) and the watch saw it (`watch`).
pub(crate) fn agent_line(
    run: &StageRun,
    stage: Stage,
    status: Option<AgentStatus>,
    watch: Option<&WatchView>,
    now: u64,
) -> String {
    let file = artifacts::name(stage).unwrap_or("its file");
    if let Some(start) = run.starting.as_ref().filter(|_| run.pane.is_none()) {
        return format!("starting on {}", start.on);
    }
    if stage == Stage::Build {
        // Its gate says Build was marked done: never a review.
        match run.phase() {
            Phase::Milestone(stop) => {
                return format!(
                    "your turn \u{b7} stopped after milestone {} of {}: let it go on",
                    stop.done, stop.total
                );
            }
            Phase::Blocked(blocked) => {
                let why = blocked.why.trim_end_matches('.');
                return format!("your turn \u{b7} blocked: {why}");
            }
            _ => {}
        }
        if watch.is_some_and(|w| w.checking) {
            return "checking the code".into();
        }
    } else if stage == Stage::AiReview {
        if run.ready().is_some() {
            return "done \u{b7} findings read".into();
        }
        if watch.is_some_and(|w| w.checking) {
            return "reading the findings".into();
        }
    }
    // A file ready is the file's to say: the agent is only asked about itself.
    let written = run.ready().is_some() && stage != Stage::Build;
    if let Some(why) = watch
        .and_then(|w| w.refused.as_deref())
        .filter(|_| !written)
    {
        return format!("not ready: {why}");
    }
    if run.waits_to_send() {
        // Told something in its tab: the stage's prompt is still to send.
        if status == Some(AgentStatus::Working) {
            return "working \u{b7} its prompt wasn't sent".into();
        }
        return "your turn \u{b7} send the prompt".into();
    }
    if run.unsent() {
        return format!("{} closed \u{b7} its prompt wasn't sent", run.agent);
    }
    let started = format!("started {}", crate::sys::clock::ago(now, run.started));
    if !run.live() {
        return match run.resumes() {
            true => format!("{} closed \u{b7} can be resumed", run.agent),
            false => format!("{} closed \u{b7} {started}", run.agent),
        };
    }
    let missing = watch.map(|w| w.missing.as_slice()).unwrap_or_default();
    if run.nudged() && !written {
        return match missing.first() {
            Some(lack) => format!("nudged: {lack}"),
            None => format!("nudged to write {file}"),
        };
    }
    if gerdr_reads(watch, run) && status != Some(AgentStatus::Working) {
        // gerdr's work, not the agent's: `Standing::Working`, as its dot.
        return format!("reading {file}");
    }
    // Whose turn it is, in `Standing`'s words, and why when it's the user's.
    let doing = match status {
        Some(AgentStatus::Working) if stage == Stage::AiReview => "working \u{b7} reviewing".into(),
        Some(AgentStatus::Working) => Standing::Working.word().to_owned(),
        Some(AgentStatus::Blocked) => "your turn \u{b7} it asks you something".into(),
        // Build's `ready` is Build marked done, or a fix round's to say.
        Some(AgentStatus::Idle | AgentStatus::Done) if run.ready().is_some() => {
            Standing::Done.word().to_owned()
        }
        // It rests with its work not done: say what it lacks.
        Some(AgentStatus::Idle | AgentStatus::Done) => match missing.first() {
            Some(lack) => format!("your turn \u{b7} it stopped: {lack}"),
            None if stage == Stage::Build => {
                "your turn \u{b7} it stopped before Build was done: tell it to go on".into()
            }
            // Its first move is to ask: resting before its file, it waits on that.
            None if stage.facts().asks_first => {
                "your turn \u{b7} the agent has a question: Show agent to answer".into()
            }
            None => format!("your turn \u{b7} it stopped before {file} was ready"),
        },
        // Its tab is there but herdr sees no agent in it, past the time it
        // takes one to start: it exited, its shell left.
        None if exited(run, now) => {
            let word = agent_standing(run, stage, status, now).word();
            format!("{word} \u{b7} it exited")
        }
        _ => Standing::Working.word().to_owned(),
    };
    format!("{} {doing} \u{b7} {started}", run.agent)
}

/// `run` of `stage` in `f`, its work counted done once gerdr read it:
/// Plan review's reviewer is never `ready`, but its suggestions read are
/// the user's to decide, not the agent's to write.
pub(crate) fn as_read(f: &Feature, stage: Stage, run: &StageRun) -> StageRun {
    let mut run = run.clone();
    // A fix round's agent, its commits sending the flow back to Build, is
    // through when the round says so (`fixes_tick`), not by its build log.
    let round = (f.fix_round.as_ref()).is_some_and(|r| !r.before_fixing() && !r.fixes_stopped());
    let through = (stage == Stage::PlanReview
        && crate::features::stages::plan_review::deciding(f).is_some())
        || (stage == Stage::Build && round);
    if through && run.ready().is_none() {
        run.settle(run.started);
    }
    run
}

/// Whether gerdr, not the agent, is what `run`'s work waits on (see
/// `Watch::reads`). Once read in, its file is the user's: so too at a
/// milestone stop or blocked, where the stamp it read stays in the watch.
pub(crate) fn gerdr_reads(watch: Option<&WatchView>, run: &StageRun) -> bool {
    matches!(run.phase(), Phase::Work { .. }) && watch.is_some_and(|w| w.reads)
}

/// Whether `run`'s agent left its tab: herdr sees no agent in it, past the
/// time it takes one to start (see `GONE_AFTER`).
fn exited(run: &StageRun, now: u64) -> bool {
    now >= run.started + GONE_AFTER
}

/// How `stage`'s agent in `run` stands at `status`: whose turn it is, in
/// `Standing`'s words and colours, the same on the rail, the sidebar's card
/// and the agent's card.
pub(crate) fn agent_standing(
    run: &StageRun,
    stage: Stage,
    status: Option<AgentStatus>,
    now: u64,
) -> Standing {
    if waits_on_you(run, stage, status) {
        return Standing::Yours;
    }
    if !run.live() {
        return Standing::Idle;
    }
    match status {
        // Not waiting on the user: its work is done.
        Some(AgentStatus::Idle | AgentStatus::Done) => Standing::Done,
        // Gone with its work done is done; gone without, it failed.
        None if exited(run, now) && run.ready().is_some() => Standing::Done,
        None if exited(run, now) => Standing::Failed,
        _ => Standing::Working,
    }
}

/// Whether `stage`'s agent in `run`, at `status`, waits on the user, as
/// `agent_line` says it: asked something, held for its prompt, stopped
/// at a milestone, or idle with its work not done. Its card on the
/// stage's page stands out for it.
pub(crate) fn waits_on_you(run: &StageRun, stage: Stage, status: Option<AgentStatus>) -> bool {
    if !run.live() {
        return false;
    }
    match run.phase() {
        // Told something in its tab: it is at work, its prompt still to send.
        Phase::Prompt => status != Some(AgentStatus::Working),
        Phase::Milestone(_) | Phase::Blocked(_) => stage == Stage::Build,
        // Its file ready, or Build marked done, it waits on nothing but a
        // question.
        Phase::Gate { .. } => status == Some(AgentStatus::Blocked),
        Phase::Work { .. } => matches!(
            status,
            Some(AgentStatus::Blocked | AgentStatus::Idle | AgentStatus::Done)
        ),
    }
}

/// The stamp of the file at `path`, if it is there.
pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let at = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Some((at, meta.len()))
}

/// `checks`, as a prompt lists them: where each runs and its command.
fn checks_list(checks: &[verify::Check]) -> String {
    (checks.iter())
        .map(|c| format!("- in {}: `{}`", c.dir.display(), c.command))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How the watch finds `feature`'s `stage` file at `path`, written at or
/// after `after` to count. A build log with some milestones ticked but not
/// all is `Partial`.
fn read_file(feature: &Feature, stage: Stage, path: &Path, after: u64) -> File {
    let Some(stamp) = stamp(path) else {
        return File::Absent;
    };
    if stamp.0 < after {
        return File::Old;
    }
    match std::fs::read_to_string(path) {
        Ok(text) if stage == Stage::Build && artifacts::blocked(&text).is_some() => {
            File::Blocked(stamp, artifacts::blocked(&text).unwrap_or_default())
        }
        Ok(text) => match validate(feature, stage, &text, path.parent().unwrap_or(path)) {
            Ok(()) => File::Good(stamp),
            Err(lacks) => match partial(stage, &text) {
                Some((done, total)) => File::Partial(stamp, done, total),
                None => File::Bad(stamp, lacks),
            },
        },
        Err(_) => File::Absent,
    }
}

/// The milestones ticked and in all of a `stage` file reading `text` that
/// isn't good, when it is a build log with some ticked but not all.
fn partial(stage: Stage, text: &str) -> Option<(u32, u32)> {
    if stage != Stage::Build {
        return None;
    }
    let (done, total) = artifacts::milestones(text);
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (done > 0 && done < total).then(|| (count(done), count(total)))
}

/// What the stage is called in "<Stage> of “Title”" and approvals.
fn doc_word(stage: Stage) -> &'static str {
    match stage {
        Stage::Discover => "Brief",
        Stage::Plan => "Plan",
        Stage::PlanReview => "Final plan",
        _ => stage.label(),
    }
}

impl crate::flow::engine::Engine {
    /// The tab of `stage`'s agent of feature `slug` is gone: its run
    /// forgets it.
    pub(crate) fn forget_pane(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(r) = f.runs.get_mut(&stage)
        {
            r.pane = None;
            f.log(
                feature::now(),
                format!("{} agent's tab closed", stage.label()),
            );
            self.save_feature(project, slug);
        }
    }
}

impl crate::flow::engine::Engine {
    /// Run `stage` of feature `slug` with agent `name` from its next start
    /// on; none: the one it gets anyway.
    pub(crate) fn pick_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        name: Option<String>,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        match name {
            Some(name) => feature.stage_agents.insert(stage, name),
            None => feature.stage_agents.remove(&stage),
        };
        self.save_feature(project, slug);
    }

    /// Start `stage`'s `agent` on `value` of `kind` (none: its own default)
    /// from its next start on.
    pub(crate) fn set_stage_pick(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        agent: &str,
        kind: PickKind,
        value: Option<String>,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        put_pick(feature, stage, agent, kind, value);
        self.save_feature(project, slug);
    }
}

impl crate::features::FeatureJobs {
    /// The agent that waited on `stage` of feature `slug` is at work: its
    /// watch starts again, keeping the milestone it goes on from.
    pub(crate) fn watch_its_work(&mut self, project: &str, slug: &str, stage: Stage) {
        let key = (project.to_owned(), slug.to_owned(), stage);
        match self.agents.remove(&key).and_then(after_waiting) {
            Some(watch) => self.agents.insert(key, watch),
            None => None,
        };
    }
}

/// What an own agent is started for, past knowing the feature.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OwnTask {
    /// Its built-in prompt (`prompts::builtin`), in place of `agent`.
    pub template: String,
    /// The values that prompt takes past a stage agent's.
    pub vars: Vars,
    /// Folders its agent reads past the feature's own.
    pub dirs: Vec<PathBuf>,
    /// What the feature's log calls it.
    pub called: String,
    /// The pick it comes from, in the words of the page.
    pub picked: String,
}

impl Gerdr {
    /// The chips on `stage`'s page of feature `slug` (see `stage_chips`).
    pub(crate) fn chips_of(&self, project: &str, slug: &str, stage: Stage) -> Vec<AgentChip> {
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        self.feature(project, slug).map_or_else(Vec::new, |f| {
            stage_chips(f, stage, workflow, &self.launcher.cli_agents)
        })
    }

    /// Run `stage` of feature `slug` with the agent `name`, from its next
    /// start on (`picked_now`). The one it gets anyway (`unpicked`) needs no
    /// pick, so the project's file and the builder stay what it follows.
    pub(crate) fn pick_stage_agent(&mut self, project: &str, slug: &str, stage: Stage, name: &str) {
        let Some(act) = (self.view).pick_agent_act(&self.projects, project, slug, stage, name)
        else {
            return;
        };
        self.flow_act::<()>(project, slug, act);
        self.picked_now(project, slug, stage);
    }

    /// What a new pick of `stage`'s agent or model does to the one open:
    /// AI review's reviews again with the pick (asked first if at work);
    /// fixes after Build go to a fresh agent from the next round, the open
    /// one keeping its tab; any other goes on, and is said to.
    fn picked_now(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let restarts = stage == Stage::AiReview && !feature.is_done(stage);
        if restarts && self.view.stage_agent_moved(&self.projects, feature, stage) {
            return self.start_stage_agent(project, slug, stage, true);
        }
        if let Some(text) = self
            .view
            .picked_notice(&self.projects, project, slug, stage)
        {
            self.show_notice(text);
        }
    }

    /// `stage`'s `ModelSlot` of `kind` for feature `slug` (see
    /// `stage_slot`).
    pub(crate) fn slot_of(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
        kind: PickKind,
    ) -> Option<ModelSlot> {
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let feature = self.feature(project, slug)?;
        stage_slot(feature, stage, workflow, &self.launcher.cli_agents, kind)
    }

    /// Open the picker of `stage`'s model (its card's button, Alt+Shift+A).
    /// An agent gerdr can't tell a model is said so: the key does nothing
    /// else there.
    pub(crate) fn pick_stage_model(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(slot) = self.slot_of(project, slug, stage, PickKind::Model) {
            let of = crate::nav::switcher::ModelFor::Stage {
                project: project.to_owned(),
                slug: slug.to_owned(),
                stage,
            };
            return self.open_model_picker(of, slot);
        }
        let chips = self.chips_of(project, slug, stage);
        if let Some(chip) = chips.iter().find(|c| c.lit) {
            self.show_warning(format!(
                "gerdr can't start {} on a model: pick it in its tab",
                chip.name
            ));
        }
    }

    /// Open the picker of `stage`'s effort (its card's button,
    /// Alt+Shift+E). An agent gerdr can't start on one is said so.
    pub(crate) fn pick_stage_effort(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(slot) = self.slot_of(project, slug, stage, PickKind::Effort) {
            let of = crate::nav::switcher::ModelFor::StageEffort {
                project: project.to_owned(),
                slug: slug.to_owned(),
                stage,
            };
            return self.open_model_picker(of, slot);
        }
        let chips = self.chips_of(project, slug, stage);
        let Some(chip) = chips.iter().find(|c| c.lit) else {
            return;
        };
        // Cursor's models carry it in their names.
        let in_model = self
            .slot_of(project, slug, stage, PickKind::Model)
            .is_some();
        let why = match in_model {
            true => format!("{} takes its effort with its model: pick that", chip.name),
            false => format!(
                "gerdr can't start {} on an effort: pick it in its tab",
                chip.name
            ),
        };
        self.show_warning(why);
    }

    /// Start `stage`'s `agent` on `value` of `kind` (none: its own
    /// default), from its next start on: one that runs now goes on, and is
    /// said to.
    pub(crate) fn set_stage_pick(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        agent: &str,
        kind: PickKind,
        value: Option<String>,
    ) {
        let agent = agent.to_owned();
        let act = crate::flow::Act::StagePick {
            stage,
            agent,
            kind,
            value,
        };
        self.flow_act::<()>(project, slug, act);
        self.picked_now(project, slug, stage);
    }

    /// Pick the next agent `stage`'s chips offer (Ctrl+Shift+A).
    pub(crate) fn cycle_stage_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let chips = self.chips_of(project, slug, stage);
        if let Some(next) = next_chip(&chips) {
            self.pick_stage_agent(project, slug, stage, &next.name);
            // Only its chip's tooltip names it: the key says which it lit.
            let built = self
                .feature(project, slug)
                .is_some_and(|f| f.is_done(Stage::Build));
            self.show_success(match stage == Stage::Build && built {
                true => format!("Fixes go to {}", next.name),
                false => format!("Next {} agent: {}", stage.label(), next.name),
            });
        }
    }

    /// Start `stage`'s agent for feature `slug` (`fresh`: a new one even
    /// when its last run's pane is still there).
    pub fn start_stage_agent(&mut self, project: &str, slug: &str, stage: Stage, fresh: bool) {
        if fresh && self.asks_before_fresh(project, slug, stage) {
            return;
        }
        self.flow_act::<()>(project, slug, crate::flow::Act::Start { stage, fresh });
    }

    /// The feature and stage of the active project whose agent waits for
    /// its prompt in herdr pane `pane`. Panes are named per project's
    /// session, so only the active project's can be it.
    pub(crate) fn waiting_stage(&self, pane: &str) -> Option<(String, Stage)> {
        let all = self.view.features.all.get(self.project.as_ref()?)?;
        all.iter()
            .filter(|f| f.status == Status::Open)
            .find_map(|f| {
                let (stage, _) = (f.runs.iter())
                    .find(|(_, r)| r.waits_to_send() && r.pane.as_deref() == Some(pane))?;
                Some((f.slug.clone(), *stage))
            })
    }

    /// Look at every running stage agent: done with a good file makes its
    /// gate wait (a Build agent's code is read, see `feature_build`); a
    /// Build agent done after a milestone waits at the milestone gate;
    /// done without a good file is nudged once. Called after each read of
    /// herdr's agents.
    pub fn stage_agents_tick(&mut self) {
        self.select_tick();
        if self.project.is_none() {
            return;
        }
        self.agent_lines_tick();
        self.machine_work_tick();
        // The daemon runs the flow, with what this desktop knows of the panes.
        self.flow_facts();
    }

    /// Notify `summary` of feature `slug`, unless its agent's tab (`pane`)
    /// is in sight.
    pub(crate) fn notify_feature(
        &mut self,
        project: &str,
        slug: &str,
        pane: Option<String>,
        summary: &str,
    ) {
        let in_sight = self.notices.host_focused
            && !self.away()
            && pane
                .as_deref()
                .and_then(|p| self.herdr_pane_place(p))
                .is_some_and(|(w, t)| self.is_visible(w, t));
        let body = self
            .projects
            .project(project)
            .map_or_else(String::new, |p| p.name.clone());
        if !in_sight
            && let Some(notifier) = self
                .notices
                .notifier
                .as_mut()
                .filter(|_| self.settings.notify)
        {
            let key = pane.map_or_else(
                || format!("feature:{project}/{slug}"),
                |p| agents::AgentKey::Herdr(p).to_string(),
            );
            notifier.send(&key, summary, &body);
        }
        let note = crate::phone::web_push::Note {
            title: summary.to_owned(),
            body,
            tag: format!("feature:{project}/{slug}"),
            url: format!("/#/f/{project}/{slug}"),
        };
        self.push_phone(note, false);
    }

    /// The gates waiting for the user, oldest first, over every project.
    pub fn waiting_gates(&self) -> Vec<Gate> {
        let manual = |f: &Feature| {
            let n = self.manual_counts(f)?;
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            // Criteria, as the gate says: the comments are on the page.
            let passed = n.passed - n.comments_done;
            Some((count(passed), count(n.total() - n.comments())))
        };
        gates(&self.view.features.all, manual)
    }
}

/// Write prompt `text` as `<data>/prompts/<name>`, through a temporary
/// file so an agent never reads half of it; the file, or why not as the
/// error shown to the user.
pub(crate) fn write_prompt(data: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let path = data.join("prompts").join(name);
    crate::projects::write_atomic(&path, text.as_bytes())
        .map_err(|err| format!("Couldn't write {}: {err}", path.display()))?;
    Ok(path)
}

/// `comments` sending `stage`'s file back, told too when the user edited
/// the file in the review since its agent wrote it, so it keeps those
/// edits.
fn with_edits_told(comments: String, data: &Path, stage: Stage) -> String {
    if !artifacts::edited_since_written(data, stage) {
        return comments;
    }
    let name = artifacts::name(stage).unwrap_or("the file");
    format!(
        "{}\n\nThe user also edited {name} by hand in the review since you wrote it. \
         Read it as it is now and keep those edits.\n",
        comments.trim_end()
    )
}

/// Whether a Build agent's stop after milestone `done` of `total` is new:
/// none yet, or another one.
fn stop_is_new(stop: Option<Stop>, done: u32, total: u32) -> bool {
    stop.is_none_or(|s| (s.done, s.total) != (done, total))
}

/// Whether `stage`'s agent can start for `feature`; else why not.
/// The run whose agent takes a new prompt carrying `extra` in place of a new
/// agent starting from `base`: `last` if it still waits, on that command.
/// With no `extra` the new run is a restart, which asks for a new agent.
fn takes_new_work<'a>(
    last: Option<&'a StageRun>,
    base: &str,
    (model, effort): (Option<&str>, Option<&str>),
    extra: &[(&str, String)],
) -> Option<&'a StageRun> {
    last.filter(|r| {
        !extra.is_empty()
            && r.waits_to_send()
            && r.base == base
            && r.asked_model.as_deref() == model
            && r.asked_effort.as_deref() == effort
    })
}

/// Prompt `text`, naming the one at `earlier` its agent never got.
fn with_earlier_prompt(text: &str, earlier: &Path) -> String {
    format!(
        "{}\n\nYou never got the prompt in {}: read it and do that too.\n",
        text.trim_end(),
        earlier.display()
    )
}

/// What gerdr says of `agent` opened on `stage` of feature `title`.
fn held_text(agent: &str, stage: Stage, title: &str) -> String {
    format!(
        "{agent} is open on {} of \u{201c}{title}\u{201d}: send the prompt once the checks end",
        stage.label()
    )
}

/// What gerdr says of `agent` started on `stage`, with `model` if picked, its
/// prompt sent as it starts.
fn sent_text(agent: &str, stage: Stage, model: Option<&str>) -> String {
    match model {
        Some(model) => format!("{agent} started on {} with {model}", stage.label()),
        None => format!("{agent} started on {}", stage.label()),
    }
}

/// The run of `f` the agent watch follows: its current stage's, unless it
/// is at its gate. A Build run marked done before is back: its code changed.
fn watched_run(f: &Feature) -> Option<(Stage, &StageRun)> {
    if f.status != Status::Open {
        return None;
    }
    let stage = f.current()?;
    needs(stage)?;
    let run = f.runs.get(&stage)?;
    (run.ready().is_none() || stage == Stage::Build).then_some((stage, run))
}

/// The tabs of the runs in `all` the agent watch skips, by slug and stage.
fn idle_panes(all: &[Feature]) -> Vec<(String, Stage, String)> {
    (all.iter())
        .flat_map(|f| {
            let skip = watched_run(f).map(|(stage, _)| stage);
            (f.runs.iter())
                .filter(move |(stage, _)| Some(**stage) != skip)
                .filter_map(|(stage, r)| Some((f.slug.clone(), *stage, r.pane.clone()?)))
        })
        .collect()
}

/// The runs of `features` held for their prompt in tab `pane`: project,
/// slug and stage.
fn held_in<'a>(
    features: impl Iterator<Item = &'a Feature>,
    pane: &str,
) -> Vec<(String, String, Stage)> {
    features
        .flat_map(|f| {
            (f.runs.iter())
                .filter(|(_, r)| r.unsent() && r.pane.as_deref() == Some(pane))
                .map(|(stage, _)| (f.project.clone(), f.slug.clone(), *stage))
        })
        .collect()
}

/// Whether the tab of an agent waiting for its prompt is gone: not there
/// for `STABLE`, as herdr may only be coming back.
fn held_tab_gone(watch: &mut Watch, alive: bool, now: Instant) -> bool {
    let seen = Seen {
        status: None,
        alive,
    };
    watch.agent.look(seen, now).presence == Presence::Gone
}

fn startable(feature: &Feature, stage: Stage) -> Result<(), String> {
    if feature.status != Status::Open {
        return Err(format!("\u{201c}{}\u{201d} isn't open", feature.title));
    }
    if feature.is_done(stage) {
        return Err(format!("{} is done; reopen it first", stage.label()));
    }
    match feature.current() {
        Some(current) if current == stage => Ok(()),
        Some(current) => Err(format!("Mark {} done first", current.label())),
        None => Err("Nothing left to do".into()),
    }
}

/// The pull requests of `feature` reviewed with its first, a line each,
/// for its reviewer's prompt; none for a review of one.
fn pull_others(feature: &Feature) -> String {
    (feature.pulls().iter().skip(1))
        .map(|p| {
            let repo = feature
                .repo(&p.repo)
                .map_or(p.repo.as_str(), |r| r.name.as_str());
            let by = match p.author.is_empty() {
                true => String::new(),
                false => format!(" by @{}", p.author),
            };
            let checks = match pull_checks(p) {
                checks if checks.is_empty() => String::new(),
                checks => format!("; GitHub's checks: {checks}"),
            };
            format!(
                "- {repo}: #{}{by}, `{}` into `{}`: {}{checks}",
                p.number, p.head_ref, p.base_ref, p.url
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// How GitHub's checks of a pull request's head stand, for its reviewer's
/// prompt: "4 of 5 passed, 1 failed (lint)"; none before they are read.
fn pull_checks(pull: &crate::feature::pr::PullRef) -> String {
    use crate::github::ci::CiState;
    let Some(checks) = pull.checks().filter(|c| !c.is_empty()) else {
        return String::new();
    };
    let ci = crate::feature::pr::Ci::of(checks);
    let mut text = format!("{} of {} passed", ci.passed, ci.total);
    if ci.running > 0 {
        text.push_str(&format!(", {} still running", ci.running));
    }
    let failed: Vec<&str> = (checks.iter())
        .filter(|c| matches!(c.state, CiState::Failed | CiState::Unknown))
        .map(|c| c.name.as_str())
        .collect();
    if !failed.is_empty() {
        text.push_str(&format!(
            ", {} failed ({})",
            failed.len(),
            failed.join(", ")
        ));
    }
    text
}

impl crate::flow::engine::Engine {
    /// Note in feature `slug`'s history, once, that run `n` of `stage`'s agent
    /// left its tab: where AI work's stats end the run, not when the next
    /// thing happens.
    fn log_exited(&mut self, project: &str, slug: &str, stage: Stage, n: u32) {
        let line = crate::ai_work::exited_line(stage, n);
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if f.history.iter().rev().any(|e| e.what == line) {
            return;
        }
        f.log(feature::now(), line);
        self.save_feature(project, slug);
    }

    /// Note in feature `slug`'s history that `stage`'s agent couldn't
    /// start, `why`: the toast goes, the activity keeps it.
    fn log_not_started(&mut self, project: &str, slug: &str, stage: Stage, why: &str) {
        if let Some(f) = self.feature_mut(project, slug) {
            let what = format!("{} agent couldn't start: {why}", stage.label());
            f.log(feature::now(), what);
            self.save_feature(project, slug);
        }
    }

    /// The line that tells own agent `n` of `feature` what the feature is,
    /// and `task` if it has one: its prompt written to the feature's data
    /// folder, as stage agents' are.
    fn own_agent_prompt(
        &self,
        feature: &Feature,
        project: &str,
        slug: &str,
        n: u32,
        task: Option<OwnTask>,
    ) -> Result<String, String> {
        let data = store::dir(None, project, slug);
        let stage = feature.current().unwrap_or(Stage::Ship);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert("stage".into(), stage.label().to_owned());
        let template = task
            .as_ref()
            .map_or("agent".to_owned(), |t| t.template.clone());
        values.extend(task.into_iter().flat_map(|t| t.vars));
        let text = prompts::render_builtin(&template, &values)
            .map_err(|err| format!("Couldn't write the agent's prompt: {err}"))?;
        let prompt = write_prompt(&data, &format!("agent-{n}.md"), &text)?;
        self.start_line(feature, project, slug, stage, &prompt)
            .map_err(|err| format!("Couldn't write the agent's prompt: {err}"))
    }

    /// Whether Build of feature `slug` starts a fresh agent per milestone.
    /// It applies from the next milestone on: an agent at work goes on.
    pub(crate) fn set_fresh_milestones(&mut self, project: &str, slug: &str, fresh: bool) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.fresh_milestones != fresh {
            feature.fresh_milestones = fresh;
            self.save_feature(project, slug);
        }
    }

    /// Whether the fixes of feature `slug` go to a fresh Build agent each
    /// round, or to the one open. It applies from the next fixes sent.
    pub(crate) fn set_fresh_fixes(&mut self, project: &str, slug: &str, fresh: bool) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.fresh_fixes != fresh {
            feature.fresh_fixes = fresh;
            self.save_feature(project, slug);
        }
    }

    /// The agent Discover of `feature` starts, as its page picked it, with
    /// its picked model: its name and command. Why none, for an agent gerdr
    /// can't hand a prompt as it starts (OpenCode).
    pub(crate) fn discover_agent(&self, feature: &Feature) -> Result<(String, String), String> {
        let stage = Stage::Discover;
        let workflow = self.projects.project(&feature.project).map(|p| &p.workflow);
        match stage_pick(feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) if by_command(&base).adds_dirs() => {
                let base = with_picks(feature, stage, &agent, &base);
                Ok((agent, base))
            }
            Pick::Agent(agent, _) => Err(format!(
                "gerdr can't hand {agent} its question: pick Claude Code, Codex or Cursor for Discover"
            )),
            Pick::NoCli => Err("No coding agent CLI is installed".into()),
            Pick::Refused(why) => Err(why),
        }
    }

    /// The line that tells `stage`'s agent to do what `prompt` says.
    pub(crate) fn start_line(
        &self,
        feature: &Feature,
        project: &str,
        slug: &str,
        stage: Stage,
        prompt: &Path,
    ) -> Result<String, String> {
        let data = store::dir(None, project, slug);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert("prompt.path".into(), prompt.display().to_string());
        let line = prompts::render_builtin("start", &values).map_err(|e| e.to_string())?;
        Ok(line.trim().to_owned())
    }

    /// The agent waiting on `stage` of feature `slug` wrote the stage's file,
    /// told by the user in its tab: its prompt isn't needed, and from here it
    /// is watched like any other.
    fn held_agent_wrote(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent();
        let agent = r.agent.clone();
        let what = format!(
            "{} agent wrote its file with no prompt sent: {agent}",
            stage.label()
        );
        f.log(feature::now(), what);
        self.save_feature(project, slug);
        self.jobs.watch_its_work(project, slug, stage);
    }

    /// gerdr closed tab `pane`, and herdr said so: a run held for its
    /// prompt there forgets it now, not after `STABLE` as when herdr only
    /// stops listing it.
    pub(crate) fn held_tab_closed(&mut self, pane: &str) {
        for (project, slug, stage) in held_in(self.view.features.all.values().flatten(), pane) {
            self.forget_pane(&project, &slug, stage);
        }
    }

    /// `stage`'s agent left a file that can't be read and won't be told again:
    /// the page shows nothing new, so the user is told what it lacks.
    fn tell_bad_file(&mut self, project: &str, slug: &str, stage: Stage, lacks: &[String]) {
        let label = stage.label();
        let why = lacks.join("; ");
        let title = (self.feature(project, slug)).map_or_else(String::new, |f| f.title.clone());
        tracing::warn!("feature {project}/{slug}: {label} not read: {why}");
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(feature::now(), format!("{label} not read: {why}"));
            self.save_feature(project, slug);
        }
        let lack = lacks.first().map_or("", String::as_str);
        self.show_warning(format!(
            "{label} of \u{201c}{title}\u{201d} can't be read: {lack}. Tell its agent, or edit its file"
        ));
    }
}

impl crate::flow::engine::Engine {
    /// Whether `run`'s agent is there, as the live pane lists say.
    pub(crate) fn stage_agent(&self, project: &str, run: &StageRun) -> Agent {
        if run
            .pane
            .as_deref()
            .is_some_and(|p| self.pane_out_of_reach(p))
        {
            return Agent::Unreachable;
        }
        match run
            .pane
            .as_deref()
            .is_some_and(|p| self.pane_there(project, p))
        {
            true => Agent::Here,
            false if run.starting.is_some() => Agent::Starting,
            false => Agent::Gone,
        }
    }

    /// What herdr says of `run`'s agent now, unless it is paused or on a
    /// machine out of reach: nothing it shows says anything then, and every
    /// watch waits.
    pub(crate) fn run_seen(&self, project: &str, run: &StageRun) -> Option<Seen> {
        let held =
            (run.pane.as_deref()).is_some_and(|p| self.pane_out_of_reach(p) || self.pane_paused(p));
        let (status, alive) = self.stage_run_state(project, run);
        (!held).then_some(Seen { status, alive })
    }
}

impl crate::flow::engine::Engine {
    /// Switch the effort of `run`'s agent in pane `pane` to the one asked of
    /// it, before its prompt goes (the agent lines' thread keeps them in
    /// order): for an agent that takes none as it starts (OpenCode), in a
    /// pane of this machine. A switch that fails says so; the prompt goes
    /// all the same.
    fn stage_effort_switch(&mut self, pane: &str, run: &StageRun) {
        let agent = by_command(&run.base);
        let Some(level) = run.asked_effort.clone() else {
            return;
        };
        let remote = crate::machines::work::split_pane(pane).is_some();
        if !agent.effort_args(&level).is_empty() || remote {
            return;
        }
        let act = crate::chat::drive::Act::Effort(level);
        if let Err(why) = self.drive(pane, act, crate::chat::view::LineFor::Chat) {
            tracing::warn!("switching the effort of {}: {why}", run.agent);
            self.show_error(format!("Couldn't switch {}'s effort: {why}", run.agent));
        }
    }
}

impl crate::flow::engine::Engine {
    /// Each stage of `feature` still to run with skills to name: those
    /// skills and the machine its agent runs on, for `skills::check`.
    pub(crate) fn skill_asks(&self, feature: &Feature) -> Vec<feature::skills::Ask> {
        let workflow = self.projects.project(&feature.project).map(|p| &p.workflow);
        let set = self.projects.workflows(feature, |w| w.skills.clone()).home;
        (Stage::ALL.into_iter())
            .filter(|stage| fires(feature, *stage))
            .filter_map(|stage| {
                let names =
                    feature::skills::wanted(&set, &self.view.skills, stage, &feature.skills);
                let picked = stage_pick(feature, stage, workflow, &self.view.cli_agents);
                if names.is_empty() || !matches!(picked, Pick::Agent(..)) {
                    return None;
                }
                let on = match self.placed(feature, stage) {
                    Placed::Here => feature::skills::On::Here,
                    Placed::There(id) => feature::skills::On::There(self.skills_remote(&id)?),
                    Placed::Away(name) => feature::skills::On::Away(name),
                };
                Some(feature::skills::Ask { names, on })
            })
            .collect()
    }

    /// Machine `id`, which is up, as the skills check reaches it.
    fn skills_remote(&self, id: &str) -> Option<feature::skills::Remote> {
        let work = self.machines.work_of(id)?;
        Some(feature::skills::Remote {
            id: id.to_owned(),
            name: self.machines.machine_name(id),
            target: work.target.clone(),
            control: work.info.control.clone(),
            data: work.side().data,
        })
    }
}

impl crate::flow::engine::Engine {
    /// The tabs of the features' own agents of `project` that stay gone: their
    /// records forget them, and their pages stop showing them.
    fn own_agents_tick(&mut self, project: &str) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let panes: Vec<(String, u32, String)> = (all.iter())
            .flat_map(|f| {
                (f.own_agents.iter()).filter_map(|a| Some((f.slug.clone(), a.n, a.pane.clone()?)))
            })
            .collect();
        let now = Instant::now();
        let mut gone = Vec::new();
        for (slug, n, pane) in panes {
            // Paused, or on a machine out of reach: not gone.
            if self.pane_out_of_reach(&pane) || self.pane_paused(&pane) {
                self.jobs.own_gone.remove(&pane);
                continue;
            }
            let alive = self
                .agent_key_state(project, &agents::AgentKey::Herdr(pane.clone()))
                .1;
            if alive {
                self.jobs.own_gone.remove(&pane);
                continue;
            }
            // herdr may only be coming back.
            let since = *self.jobs.own_gone.entry(pane.clone()).or_insert(now);
            if now.duration_since(since) >= STABLE {
                self.jobs.own_gone.remove(&pane);
                gone.push((slug, n));
            }
        }
        for (slug, n) in gone {
            let Some(f) = self.feature_mut(project, &slug) else {
                continue;
            };
            let Some(own) = f.own_agents.iter_mut().find(|a| a.n == n) else {
                continue;
            };
            own.pane = None;
            let what = format!("Own agent's tab closed: {} (agent {n})", own.agent);
            f.log(feature::now(), what);
            self.save_feature(project, &slug);
        }
    }

    /// The runs of `project` the agent watch skips forget their tab once it
    /// is gone for `STABLE`, so the page and the press see it gone alike.
    /// One on a machine out of reach, or paused, is left as it is.
    fn idle_runs_tick(&mut self, project: &str) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let idle = idle_panes(all);
        let now = Instant::now();
        let mut seen = BTreeMap::new();
        for (slug, stage, pane) in idle {
            if self.pane_out_of_reach(&pane)
                || self.pane_paused(&pane)
                || self.pane_there(project, &pane)
            {
                continue;
            }
            let since = self.jobs.idle_gone.get(&pane).copied().unwrap_or(now);
            if now.duration_since(since) >= STABLE {
                self.forget_pane(project, &slug, stage);
            } else {
                seen.insert(pane, since);
            }
        }
        self.jobs.idle_gone = seen;
    }

    /// The Build agent of feature `slug` (run `n`) stopped with `done` of
    /// `total` milestones ticked, and telling it to go on didn't get it
    /// further: the milestone gate waits, and the user is told. The same stop
    /// again is nothing new.
    fn milestone_stop(&mut self, project: &str, slug: &str, n: u32, done: u32, total: u32) {
        // A fresh agent waits on the setup to take over from this one: its
        // stop is over (see `setup_before_build`).
        let key = (project.to_owned(), slug.to_owned());
        if self.jobs.build.pending.contains(&key) {
            return;
        }
        let at = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(Stage::Build) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&Stage::Build).filter(|r| r.n == n) else {
            return;
        };
        if !stop_is_new(run.stop(), done, total) {
            return;
        }
        run.milestone(Stop { done, total, at });
        let pane = run.pane.clone();
        feature.log(
            at,
            format!("Build stopped after milestone {done} of {total}"),
        );
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let summary =
            format!("Build of \u{201c}{title}\u{201d} stopped after milestone {done} of {total}");
        self.notify_feature(project, slug, pane, &summary);
        self.show_success(summary);
    }

    /// The Build agent of feature `slug` (run `n`) stopped because the plan
    /// doesn't hold: the gate waits, and the user is told why. The same
    /// reason again is nothing new.
    fn milestone_blocked(&mut self, project: &str, slug: &str, n: u32, why: String) {
        let at = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(Stage::Build) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&Stage::Build).filter(|r| r.n == n) else {
            return;
        };
        if run.blocked().as_ref().is_some_and(|b| b.why == why) {
            return;
        }
        run.block(feature::agents::Blocked {
            why: why.clone(),
            at,
        });
        let pane = run.pane.clone();
        feature.log(at, format!("Build blocked: {why}"));
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let why = why.trim_end_matches('.');
        let summary = format!("Build of \u{201c}{title}\u{201d} is blocked: {why}");
        self.notify_feature(project, slug, pane, &summary);
        self.show_warning(summary);
    }

    /// Watch the agents taking on shipping features' conflicts like stage
    /// agents: one that rests with its work not done (no plan or questions
    /// written; the merge not committed) is told once (`Resolving::nudged`).
    fn conflicts_agents_tick(&mut self, project: &str) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let taking: Vec<(String, feature::Resolving)> = (all.iter())
            .filter_map(|f| {
                let r = f.shipping.resolving.as_ref()?;
                (!r.nudged && r.pane.is_some()).then(|| (f.slug.clone(), r.clone()))
            })
            .collect();
        let now = Instant::now();
        for (slug, r) in taking {
            let Some(pane) = r.pane.clone() else {
                continue;
            };
            // shortcut: only a local tab is nudged, as one on another
            // machine would need its own way in; add it if conflicts run there.
            if crate::machines::work::split_pane(&pane).is_some() {
                continue;
            }
            // Paused: nothing it shows says anything.
            if self.pane_paused(&pane) {
                continue;
            }
            let (status, alive) =
                self.agent_key_state(project, &agents::AgentKey::Herdr(pane.clone()));
            let data = store::dir(None, project, &slug);
            let found = (self.last_probe(project, &slug))
                .and_then(|p| p.resolution.clone())
                .filter(|f| f.at == r.at && f.planning == r.planning);
            let found = found.as_ref();
            let done = conflicts_done(&r, &data, found.is_some_and(|f| f.took_in()));
            let file = if done {
                File::Good((0, 0))
            } else {
                File::Absent
            };
            let key = (project.to_owned(), slug.clone(), Stage::Ship);
            let watch = self.jobs.agents.entry(key).or_default();
            if watch.n != r.n || watch.after != r.at {
                *watch = Watch {
                    n: r.n,
                    after: r.at,
                    ..Watch::default()
                };
            }
            if !matches!(
                judge(watch, status, alive, &file, Asked::default(), now),
                Verdict::Nudge { .. }
            ) {
                continue;
            }
            let text = if r.planning {
                let values = Vars::from([
                    ("absent".to_owned(), "yes".to_owned()),
                    (
                        "artifact.path".to_owned(),
                        r.plan(&data).display().to_string(),
                    ),
                ]);
                match prompts::render_builtin("nudge", &values) {
                    Ok(text) => text.trim().to_owned(),
                    Err(err) => {
                        tracing::warn!("rendering the nudge: {err}");
                        continue;
                    }
                }
            } else {
                // Those not committed yet, by their worktrees.
                let left: Vec<String> = (r.repos.iter())
                    .filter(|t| !found.and_then(|f| f.of(&t.repo)).is_some_and(|f| f.took_in))
                    .filter_map(|t| self.feature(project, &slug)?.repo(&t.repo))
                    .map(|repo| repo.worktree.display().to_string())
                    .collect();
                format!(
                    "The merge isn't committed yet in {}. Please resolve what is left and commit \
                     it, or write what the user must settle to {}.",
                    left.join(", "),
                    r.questions(&data).display()
                )
            };
            let done = match r.planning {
                true => "Conflicts agent nudged: no plan",
                false => "Conflicts agent nudged: the merge isn't committed",
            };
            // Logged once typed, or once it couldn't be.
            let then = crate::chat::LineFor::Said {
                log: Some((project.to_owned(), slug.clone())),
                done: done.to_owned(),
                failed: "Conflicts agent couldn't be nudged".to_owned(),
                success: None,
                doc: None,
            };
            let sent = self.type_to_agent(&pane, &text, then);
            let Some(f) = self.feature_mut(project, &slug) else {
                continue;
            };
            let Some(going) = f.shipping.resolving.as_mut().filter(|g| g.at == r.at) else {
                continue;
            };
            // Once, sent or not: a failure isn't tried again every round.
            going.nudged = true;
            if let Err(err) = sent {
                tracing::warn!("nudging the conflicts agent of {project}/{slug}: {err}");
                f.log(
                    feature::now(),
                    format!("Conflicts agent couldn't be nudged: {err}"),
                );
            }
            self.save_feature(project, &slug);
        }
    }

    /// `stage` of feature `slug` is done with a good file: its gate waits.
    pub(crate) fn stage_ready(&mut self, project: &str, slug: &str, stage: Stage) {
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(stage) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&stage) else {
            return;
        };
        if run.ready().is_some() {
            return;
        }
        run.at_gate(now);
        let pane = run.pane.clone();
        feature.log(now, format!("{} ready for review", doc_word(stage)));
        // As written, to tell the agent at send back whether the user
        // edited it in the review.
        let data = store::dir(None, project, slug);
        if let Err(err) = artifacts::keep_written(&data, stage) {
            tracing::warn!("keeping {project}/{slug}'s file as written: {err}");
        }
        // Each draft is kept, for its card and what the next one changed.
        if matches!(stage, Stage::Discover | Stage::Plan) {
            let k = feature::drafts::next(&feature.drafts, stage);
            let (run, agent, model) = (feature.runs.get(&stage))
                .map(|r| (r.n, r.agent.clone(), r.model.clone().unwrap_or_default()))
                .unwrap_or_default();
            if let Err(err) = feature::drafts::keep(&data, stage, k) {
                tracing::warn!("keeping {project}/{slug}'s draft {k}: {err}");
            }
            feature.drafts.push(feature::drafts::Draft {
                stage,
                k,
                run,
                agent,
                model,
                written: now,
                sent_back: None,
                comments: Vec::new(),
                approved: None,
            });
        }
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let summary = format!(
            "{} of \u{201c}{title}\u{201d} is ready for review",
            doc_word(stage)
        );
        self.notify_feature(project, slug, pane, &summary);
        // The user's turn: yellow, as the rail and the card say it; its
        // button opens the file to review.
        let review = crate::flow::button::Button::Open(crate::flow::button::Target::Doc {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file: crate::features::stages::doc_review::DocFile::Stage(stage),
        });
        let button = Some(("Review".into(), review));
        self.toast_with(summary, crate::ui::toast::Level::Warning, button);
    }
}

impl crate::flow::engine::Engine {
    /// Approve `stage` of feature `slug`: its file as it is now. Marks
    /// the stage done. False when it isn't approved, the user told why.
    ///
    /// Build isn't approved: with its `build.md` good, its code is read now
    /// as if the agent were done, and gerdr marks it done if it holds (see
    /// `code_checked`); false.
    pub fn approve_stage(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
        if let Some(why) = self.approve_refusal(project, slug, stage) {
            self.show_warning(why);
            return false;
        }
        let Some(feature) = self.feature(project, slug) else {
            return false;
        };
        let data = store::dir(None, project, slug);
        let path = artifacts::path(&data, stage);
        if stage == Stage::Build {
            let n = feature.runs.get(&stage).map_or(0, |r| r.n);
            let title = feature.title.clone();
            let stamp = path.as_deref().and_then(stamp).unwrap_or_default();
            let key = (project.to_owned(), slug.to_owned(), stage);
            let watch = self.jobs.agents.entry(key).or_default();
            if watch.n != n {
                *watch = Watch::of(n);
            }
            // Asked for: what it finds is said again.
            if !watch.check.ask(stamp) {
                self.show_warning(format!(
                    "Checking the code of \u{201c}{title}\u{201d} already"
                ));
                return false;
            }
            self.check_code(project, slug, stage, n, stamp);
            return false;
        }
        // A copy that can't be kept only costs saying it changed later.
        if let Err(why) = artifacts::keep_approved(&data, stage) {
            tracing::warn!("keeping {project}/{slug}'s file as approved: {why}");
            let text = format!("Approved, but later edits to this file won't show: {why}");
            self.show_warning(text);
        }
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.tick(now, "you", None);
        if let Some(draft) = feature::drafts::latest(&mut feature.drafts, stage) {
            draft.approved = Some(now);
        }
        // One line in the activity, the toast saying it as every approval's.
        let done = crate::features::done_toast(feature, stage);
        self.save_feature(project, slug);
        self.jobs
            .agents
            .remove(&(project.to_owned(), slug.to_owned(), stage));
        self.feature_cursor_to_current_of(project, slug);
        self.close_done_docs(project, slug, stage);
        self.drop_doc_comments(project, slug, stage);
        self.show_success(done);
        true
    }
}

impl crate::flow::engine::Engine {
    /// Start agent CLI `command` for feature `slug` in a new tab of its
    /// workspace, shown: told what the feature is (`agent.md`) where gerdr knows
    /// how to give it a prompt, then left to the user. The feature keeps it
    /// (`Feature::own_agents`), its log says so and its page shows it. Whether
    /// it started one: not for a feature that isn't written here.
    pub(crate) fn start_own_agent(
        &mut self,
        project: &str,
        slug: &str,
        command: &str,
        task: Option<OwnTask>,
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let data = store::dir(None, project, slug);
        let mut dirs = feature.agent_dirs_for(command, &data);
        dirs.extend(task.iter().flat_map(|t| t.dirs.iter().cloned()));
        let line = feature::agents::allowed_into(command, &dirs);
        let n = feature.own_agents.last().map_or(1, |a| a.n + 1);
        let agent = (self.view.cli_agents.iter())
            .find(|a| command == a.command || command.starts_with(&format!("{} ", a.command)))
            .map_or_else(
                || feature::agents::program(command).to_owned(),
                |a| a.name.clone(),
            );
        // Another CLI may read a bare argument as something else (OpenCode,
        // as a folder): it starts untold.
        let told = by_command(command).adds_dirs();
        if !told && let Some(task) = &task {
            self.show_warning(format!(
                "{agent} can't be told what to do: pick Claude Code, Codex or Cursor as the {}",
                task.picked
            ));
            return true;
        }
        let called = task
            .as_ref()
            .map_or("Own agent".to_owned(), |t| t.called.clone());
        let template = task.as_ref().map(|t| t.template.clone());
        let run = feature::agents::OwnRun {
            n,
            agent: agent.clone(),
            pane: None,
            started: feature::now(),
            task: template,
            written: None,
        };
        let line = match told {
            true => match self.own_agent_prompt(&feature, project, slug, n, task) {
                Ok(start) => with_prompt(&line, &start),
                Err(why) => {
                    tracing::warn!("{why}");
                    self.show_error(why);
                    return true;
                }
            },
            false => line,
        };
        // No pane to follow (herdr gone, or the tab didn't open): nothing
        // to keep.
        let label = own_tab_label(&agent, n, run.task_label().as_deref());
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &line) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent} of {project}/{slug}: {why}");
                self.show_error(format!("Couldn't open a tab for {agent}: {why}"));
                return true;
            }
        };
        self.focus_agent(&agents::AgentKey::Herdr(pane.clone()));
        let now = run.started;
        let Some(f) = self.feature_mut(project, slug) else {
            return true;
        };
        f.own_agents.push(feature::agents::OwnRun {
            pane: Some(pane),
            ..run
        });
        f.log(now, format!("{called} started: {agent} (agent {n})"));
        self.save_feature(project, slug);
        true
    }

    /// Show the agent waiting for `stage`'s prompt of feature `slug`. With
    /// its tab closed one opens behind what shows, its agent told the prompt
    /// as it starts. The run stays, so the prompt isn't lost, whatever it was
    /// rendered with. Its chat id is a new one: the last never got a message.
    fn reopen_held_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        let Some(run) = feature.runs.get(&stage) else {
            return;
        };
        // Its agent and model may have been picked since: nothing has run
        // on the old, which keeps its tab (`picked_now`).
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let (agent, base) = match stage_pick(&feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) => (agent, base),
            _ => (run.agent.clone(), run.base.clone()),
        };
        let model = picked(&feature, stage, &agent, &base, PickKind::Model);
        let effort = picked(&feature, stage, &agent, &base, PickKind::Effort);
        let moved = run.base != base || run.asked_model != model || run.asked_effort != effort;
        if !moved && let Some(pane) = (run.pane.clone()).filter(|p| self.pane_there(project, p)) {
            return self.focus_agent(&agents::AgentKey::Herdr(pane));
        }
        if let Some(why) = self.prompt_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        let line = command_line(
            &with_picks(&feature, stage, &agent, &base),
            &run.prompt,
            &feature.agent_dirs_for(&base, &store::dir(None, project, slug)),
        );
        let command = match self.start_line(&feature, project, slug, stage, &run.prompt) {
            Ok(text) => with_prompt(&line, &text),
            Err(err) => {
                tracing::warn!("rendering the start of {}: {err}", stage.label());
                return self.show_error(format!(
                    "Couldn't write the {} prompt: {err}",
                    stage.label()
                ));
            }
        };
        if let Some(id) = &run.machine {
            let job = (stage, run.n, StartKind::Sent);
            let Some(job) = self.machine_start_job(id, &feature, job, &base, &command) else {
                let name = self.machine_name(id);
                return self.show_warning(format!(
                    "{name} can't be reached: try again once it is back"
                ));
            };
            let stored = job.command.clone();
            if let Some(r) = self
                .feature_mut(project, slug)
                .and_then(|f| f.runs.get_mut(&stage))
            {
                r.pane = None;
                r.command = stored;
                r.agent.clone_from(&agent);
                r.base.clone_from(&base);
                r.model.clone_from(&model);
                r.asked_model.clone_from(&model);
                r.asked_effort.clone_from(&effort);
                r.nudge_owed();
            }
            self.save_feature(project, slug);
            return self.start_on_machine(&id.clone(), job);
        }
        let label = agent_tab_label(&agent, stage);
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent}, waiting on {}: {why}", stage.label());
                return self.show_error(format!("Couldn't open a tab for {agent}"));
            }
        };
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.pane = Some(pane.clone());
        let now = feature::now();
        r.command = command;
        r.agent.clone_from(&agent);
        r.base = base;
        r.model.clone_from(&model);
        r.asked_model.clone_from(&model);
        r.asked_effort = effort;
        r.took_prompt();
        // Its work starts now: what it writes is new from here.
        r.started = now;
        f.log(
            now,
            format!("{} agent's tab opened again: {agent}", stage.label()),
        );
        self.save_feature(project, slug);
        self.jobs
            .agents
            .remove(&(project.to_owned(), slug.to_owned(), stage));
        self.show_success(sent_text(&agent, stage, model.as_deref()));
    }

    /// Tell the agent waiting on `stage` of feature `slug` to read its
    /// prompt, in one line: a terminal agent would send a pasted line break
    /// as Enter. From here on its work is watched. Its tab gone, or its CLI
    /// quit, the run forgets the tab, and Start agent opens one again.
    pub(crate) fn send_stage_prompt(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(run) = feature.runs.get(&stage).filter(|r| r.unsent()).cloned() else {
            return self.show_warning(format!("{}'s prompt was sent already", stage.label()));
        };
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        if let Some(why) = self.prompt_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        let pane = (run.pane.clone()).filter(|p| self.pane_there(project, p));
        if let Some(pane) = &pane {
            self.stage_effort_switch(pane, &run);
        }
        let sent = match &pane {
            None => Err(String::from(crate::features::stages::build::TAB_GONE)),
            Some(_) => self
                .start_line(&feature, project, slug, stage, &run.prompt)
                .and_then(|line| {
                    self.tell_stage_agent(project, slug, stage, SendKind::Start, &line)
                }),
        };
        let agent = run.agent;
        if let Err(why) = sent {
            tracing::warn!(
                "sending {} prompt of {project}/{slug} to {agent}: {why}",
                stage.label()
            );
            let lost = pane.is_none() || why == crate::features::stages::build::AGENT_QUIT;
            if lost
                && let Some(r) = self
                    .feature_mut(project, slug)
                    .and_then(|f| f.runs.get_mut(&stage))
            {
                r.pane = None;
                self.save_feature(project, slug);
            }
            let then = if lost {
                "; Start agent opens it again"
            } else {
                ""
            };
            return self.show_warning(format!("Couldn't send the prompt to {agent}: {why}{then}"));
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent();
        // Its work starts now: what it writes is new from here.
        r.started = now;
        f.log(now, format!("{} prompt sent to {agent}", stage.label()));
        self.save_feature(project, slug);
        self.jobs.watch_its_work(project, slug, stage);
        self.show_success(format!("Sent the prompt to {agent}"));
    }

    /// Tell `run`'s agent once that its file isn't there (`absent`) or
    /// lacks `missing`.
    fn nudge_stage_agent(
        &mut self,
        feature: &Feature,
        stage: Stage,
        run: &StageRun,
        absent: bool,
        missing: String,
    ) {
        if run.agent_key().is_none() {
            return;
        }
        let project = feature.project.clone();
        let slug = feature.slug.clone();
        let names = self.projects.names(feature);
        let data = store::dir(None, &project, &slug);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert(
            "absent".into(),
            if absent { "yes".into() } else { String::new() },
        );
        values.insert("missing".into(), missing.clone());
        let text = match prompts::render_builtin("nudge", &values) {
            Ok(text) => text.trim().to_owned(),
            Err(err) => return tracing::warn!("rendering the nudge: {err}"),
        };
        let sent = self.tell_stage_agent(&project, &slug, stage, SendKind::Nudge, &text);
        let now = feature::now();
        let Some(f) = self.feature_mut(&project, &slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        // Once, sent or not: a failure isn't tried again every round.
        r.nudge();
        match sent {
            Ok(()) => {
                let why = if absent {
                    "no file".to_owned()
                } else {
                    missing
                };
                f.log(now, format!("{} agent nudged: {why}", stage.label()));
            }
            Err(err) => {
                tracing::warn!(
                    "nudging the {} agent of {project}/{slug}: {err}",
                    stage.label()
                );
                f.log(
                    now,
                    format!("{} agent couldn't be nudged: {err}", stage.label()),
                );
            }
        }
        self.save_feature(&project, &slug);
    }
}

impl crate::flow::engine::Engine {
    /// `start_stage_agent`, past asking.
    pub(crate) fn start_stage_agent_now(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        fresh: bool,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if needs(stage).is_none() {
            return self.show_warning(format!("No agent runs {} yet", stage.label()));
        }
        if self.starting_on_machine(project, slug, stage) {
            let name = (feature.runs.get(&stage).and_then(|r| r.machine.as_deref()))
                .map_or_else(|| "another machine".to_owned(), |id| self.machine_name(id));
            return self.show_notice(format!(
                "{}'s agent is still starting on {name}",
                stage.label()
            ));
        }
        let last = (!fresh).then(|| feature.runs.get(&stage)).flatten();
        // Before `startable`: a fresh Build agent for fixes waits while Build
        // is done, and what it was to be told is in its prompt. Held, Start
        // opens its prompt's tab again, its tab there or not: on picks made
        // since, a new tab.
        if last.is_some_and(StageRun::unsent) {
            if self.lacks_repository(project, slug, stage) {
                return;
            }
            return self.reopen_held_agent(project, slug, stage);
        }
        if let Err(why) = startable(feature, stage) {
            return self.show_warning(why);
        }
        let pane = feature.runs.get(&stage).and_then(|r| r.pane.clone());
        // The first agent gets a failed setup run again, like a fresh one.
        let first = !feature.runs.contains_key(&stage);
        let way = last.and_then(|r| r.to_agent(self.stage_agent(project, r), false));
        if way == Some(Next::Show)
            && let Some(pane) = pane.clone()
        {
            return self.focus_agent(&agents::AgentKey::Herdr(pane));
        }
        if way == Some(Next::Resume) {
            return self.resume_stage_agent(project, slug, stage);
        }
        // Out of reach, not gone: a new agent would work beside it.
        if way == Some(Next::Unreachable) {
            let id = last.and_then(|r| r.machine.as_deref());
            let name = id.map_or_else(|| "Its machine".to_owned(), |id| self.machine_name(id));
            return self.show_warning(format!(
                "{name} can't be reached: {}'s agent is still there",
                stage.label()
            ));
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        if stage == Stage::Build && self.setup_before_build(project, slug, fresh || first) {
            return;
        }
        if self.launch_stage_agent(project, slug, stage, &[]) {
            // The one it replaces goes with its tab and sidebar row: asked
            // first if it was at work (`asks_before_fresh`).
            let now = (self.feature(project, slug)).and_then(|f| f.runs.get(&stage)?.pane.clone());
            if let Some(old) =
                pane.filter(|p| fresh && Some(p) != now.as_ref() && self.pane_there(project, p))
            {
                self.close_herdr_pane(&old);
            }
        }
    }

    /// Go back to the chat of `stage`'s last agent of feature `slug`, its
    /// tab closed, in a new tab. The stage stays where it was: a done one
    /// stays done, and an open one waits for the agent to work again.
    pub(crate) fn resume_stage_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        let Some(run) = feature.runs.get(&stage).filter(|r| r.resumes()) else {
            return self.show_warning(format!("{} has no chat to resume", stage.label()));
        };
        // As the page asks: its tab back since the page was drawn only shows
        // it, and a lock keeps its chat from going on.
        let locked = self.chat_locked_now(&feature, stage);
        match run.to_agent(self.stage_agent(project, run), locked) {
            Some(Next::Resume) => {}
            Some(Next::Show) => {
                if let Some(pane) = run.pane.clone() {
                    return self.focus_agent(&agents::AgentKey::Herdr(pane));
                }
            }
            Some(Next::Starting) => {
                return self.show_notice(format!("{}'s agent is still starting", stage.label()));
            }
            _ => {
                let why = self.stage_lock_warning(project, slug, stage);
                let why = why.unwrap_or_else(|| format!("{} is locked", stage.label()));
                return self.show_warning(why);
            }
        }
        let Some(session) = run.session() else {
            tracing::warn!("no chat id in {}", session_file(&run.prompt).display());
            let fresh = match feature.current() == Some(stage) {
                true => "; Ctrl+R starts a new agent",
                false => "",
            };
            return self.show_warning(format!(
                "Couldn't find {}'s chat on {}{fresh}",
                run.agent,
                stage.label()
            ));
        };
        let data = store::dir(None, project, slug);
        let command = resume_line(
            &feature::agents::resume_base(run),
            &session,
            &feature.agent_dirs_for(&run.base, &data),
        );
        let agent = run.agent.clone();
        if let Some(id) = &run.machine {
            let job = (stage, run.n, StartKind::Resumed);
            let Some(job) = self.machine_start_job(id, &feature, job, &run.base, &command) else {
                let name = self.machine_name(id);
                return self.show_warning(format!(
                    "{name} can't be reached, and {agent}'s chat stays there: try again once it is back"
                ));
            };
            return self.start_on_machine(&id.clone(), job);
        }
        let label = agent_tab_label(&agent, stage);
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent}'s chat on {}: {why}", stage.label());
                return self.show_error(format!("Couldn't open a tab for {agent}'s chat: {why}"));
            }
        };
        self.focus_agent(&agents::AgentKey::Herdr(pane.clone()));
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.pane = Some(pane);
        f.log(
            feature::now(),
            format!("{} agent resumed: {agent}", stage.label()),
        );
        self.save_feature(project, slug);
        self.jobs
            .agents
            .remove(&(project.to_owned(), slug.to_owned(), stage));
        self.show_success(format!("Resumed {agent} on {}", stage.label()));
    }

    /// Start a new run of `stage`'s agent, its prompt rendered with `extra`
    /// over the feature's values (`comments` when it is sent back with
    /// them, `evidence` for a Build agent fixing Verify's failures). New work
    /// for an agent that still waits goes to that agent, model picked and
    /// all, not to a second tab: its new prompt names the one it never got.
    /// Whether it started. It starts on its prompt in a tab behind what
    /// shows, clicked or not; with checks running on the code its prompt
    /// waits for the user (see `send_stage_prompt`).
    pub(crate) fn launch_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        extra: &[(&str, String)],
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        if !self.starts_while_paused() {
            return false;
        }
        if self.lacks_repository(project, slug, stage) {
            return false;
        }
        if let Some(why) = crate::features::stages::lock::authors_agent(&feature, stage, extra) {
            self.show_warning(why);
            return false;
        }
        let Some(need) = run_needs(&feature, stage) else {
            return false;
        };
        self.refresh_feature_graphs(project, slug, false);
        let names = self.projects.names(&feature);
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let (agent, base) = match stage_pick(&feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) => (agent, base),
            Pick::NoCli => {
                let why = "No coding agent CLI is installed: install Claude Code, Codex or Cursor Agent, or set one under [agents] in Settings";
                crate::problems::report("features", why);
                self.show_error(why.to_owned());
                self.log_not_started(project, slug, stage, "no coding agent CLI installed");
                return false;
            }
            Pick::Refused(why) => {
                self.log_not_started(project, slug, stage, &why);
                self.show_warning(why);
                return false;
            }
        };
        let machine = match self.placed(&feature, stage) {
            Placed::Here => None,
            Placed::There(id) => Some(id),
            Placed::Away(name) => {
                let why = format!(
                    "{name} isn't connected: connect it, or run {} here",
                    stage.label()
                );
                self.log_not_started(project, slug, stage, &why);
                self.show_warning(why);
                return false;
            }
        };
        let data = store::dir(None, project, slug);
        let last = feature.runs.get(&stage);
        let n = feature.next_run(stage);
        let mut values = vars(&feature, &names, &data, stage);
        self.projects.sandbox_var(&feature, &mut values);
        if stage == Stage::AiReview {
            let heads = self.feature_reading(project, slug).map(|r| &r.heads);
            values.extend(crate::features::stages::review::review_vars(
                &feature, heads,
            ));
        }
        let config = self.projects.workflows(&feature, |w| w.verify.clone());
        values.insert(
            "checks".into(),
            checks_list(&verify::checks(&feature, &config)),
        );
        let set = self.projects.workflows(&feature, |w| w.skills.clone()).home;
        let wanted = feature::skills::wanted(&set, &self.view.skills, stage, &feature.skills);
        // Named by their files in gerdr's folder here: on another machine the
        // prompt's paths are made its own, as its data folder holds them.
        let skills_home = self.skills_home();
        let skills = match &machine {
            None => feature::skills::found(&skills_home, &wanted),
            // shortcut: another machine's are as the probe last found them,
            // none in the seconds after gerdr starts before it has asked.
            Some(id) => {
                let found = self.view.features.skills_there.get(id);
                let found = found.map_or(&[][..], Vec::as_slice);
                (wanted.iter())
                    .filter_map(|n| found.iter().find(|f| &f.name == n).cloned())
                    .collect()
            }
        };
        values.insert(
            "skills".into(),
            feature::skills::listed(&skills_home, &skills),
        );
        for (key, value) in extra {
            values.insert((*key).to_owned(), value.clone());
        }
        if stage == Stage::PlanReview {
            self.plan_review_starts(project, slug);
        }
        let version = prompts::builtin(need.template).map_or(0, |(_, v)| v);
        let stamped = feature::skills::stamp(&skills, &skills_home);
        let asked_model = (by_command(&base).picks_model())
            .then(|| picked(&feature, stage, &agent, &base, PickKind::Model))
            .flatten();
        let asked_effort = (by_command(&base).takes_effort())
            .then(|| picked(&feature, stage, &agent, &base, PickKind::Effort))
            .flatten();
        let asked = (asked_model.as_deref(), asked_effort.as_deref());
        let waiting = takes_new_work(last, &base, asked, extra)
            .filter(|r| r.machine == machine)
            .filter(|r| (r.pane.as_deref()).is_some_and(|p| self.pane_there(project, p)));
        let text = match prompts::render_builtin(need.template, &values) {
            Ok(text) => {
                waiting.map_or_else(|| text.clone(), |r| with_earlier_prompt(&text, &r.prompt))
            }
            Err(err) => {
                tracing::warn!("rendering the {} prompt: {err}", need.template);
                self.show_error(format!(
                    "Couldn't write the {} prompt: {err}",
                    stage.label()
                ));
                self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                return false;
            }
        };
        // What an agent reads names the folders of the machine it runs on.
        let text = match machine.as_deref() {
            None => text,
            Some(id) => match self.machine_paths(id, Some(&feature), Some(&feature.project)) {
                Some(paths) => paths.text(&text),
                None => text,
            },
        };
        let prompt = match write_prompt(&data, &format!("{}-{n}.md", stage.key()), &text) {
            Ok(prompt) => prompt,
            Err(why) => {
                tracing::warn!("{why}");
                self.show_error(why);
                self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                return false;
            }
        };
        // A new tab's agent is told as it starts. One already waiting is told
        // once its run is new; checks running on the code hold off both.
        let refused = self.prompt_refusal(project, slug, stage);
        let at_once = waiting.is_none() && refused.is_none();
        let started = with_picks(&feature, stage, &agent, &base);
        let mut dirs = feature.agent_dirs_for(&base, &data);
        if !skills.is_empty() {
            dirs.push(skills_home.clone());
        }
        let line = command_line(&started, &prompt, &dirs);
        let command = if at_once {
            match self.start_line(&feature, project, slug, stage, &prompt) {
                Ok(text) => with_prompt(&line, &text),
                Err(err) => {
                    tracing::warn!("rendering the start of {}: {err}", stage.label());
                    self.show_error(format!(
                        "Couldn't write the {} prompt: {err}",
                        stage.label()
                    ));
                    self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                    return false;
                }
            }
        } else {
            line
        };
        // Its chat goes on under the new prompt: `resume` looks beside that.
        if let Some(r) = waiting
            && let Err(err) = std::fs::copy(session_file(&r.prompt), session_file(&prompt))
        {
            tracing::warn!("keeping the chat id of {}: {err}", r.prompt.display());
        }
        // The agent runs in a tab of the feature's own workspace.
        let pane = match waiting {
            Some(r) => r.pane.clone(),
            // Once its run is kept: `machine_started` gives it its pane.
            None if machine.is_some() => None,
            None => {
                let label = agent_tab_label(&agent, stage);
                match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
                    Ok(pane) => Some(pane),
                    Err(why) => {
                        tracing::warn!("no tab for {agent} on {}: {why}", stage.label());
                        self.show_error(format!("Couldn't open a tab for {agent}: {why}"));
                        None
                    }
                }
            }
        };
        // Nothing here could show the one before, or end it.
        let replaced = (last.filter(|_| waiting.is_none()))
            .filter(|r| r.machine.is_some())
            .and_then(|r| r.pane.clone());
        let job = match (machine.as_deref(), waiting) {
            (Some(id), None) => {
                let kind = if at_once {
                    StartKind::Sent
                } else {
                    StartKind::Held
                };
                let job = self.machine_start_job(id, &feature, (stage, n, kind), &base, &command);
                let Some(job) = job else {
                    let why = format!("{} can't be reached", self.machine_name(id));
                    self.log_not_started(project, slug, stage, &why);
                    self.show_warning(why);
                    return false;
                };
                Some(job)
            }
            _ => None,
        };
        let told = waiting.is_some();
        let now = feature::now();
        // With no tab it never got the prompt: Start agent opens it again.
        let sent = at_once && pane.is_some();
        let sent_model = asked_model.clone();
        let run = StageRun {
            // What it was asked for, until its chat says what it used.
            model: asked_model.clone(),
            asked_model,
            asked_effort,
            n,
            agent: agent.clone(),
            command: job.as_ref().map_or(command, |job| job.command.clone()),
            base,
            pane,
            machine: machine.clone(),
            prompt,
            template: format!("builtin:{}@{version}{stamped}", need.template),
            started: now,
            phase: if sent {
                Phase::default()
            } else {
                Phase::Prompt
            },
            sent_back: last.map_or(0, |r| r.sent_back),
            ..StageRun::default()
        };
        let opened = run.pane.clone();
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.runs.insert(stage, run);
        let who = run_name(feature, stage);
        let what = match told {
            true => format!("{who} agent waiting got new work: {agent} (run {n})"),
            false => format!("{who} agent started: {agent} (run {n})"),
        };
        feature.log(now, what);
        let title = feature.title.clone();
        self.save_feature(project, slug);
        self.jobs
            .agents
            .remove(&(project.to_owned(), slug.to_owned(), stage));
        if let Some(old) = replaced {
            self.close_machine_pane(&old);
        }
        if let (Some(id), Some(job)) = (machine.as_deref(), job) {
            self.start_on_machine(id, job);
            return true;
        }
        if sent {
            self.show_success(sent_text(&agent, stage, sent_model.as_deref()));
            return true;
        }
        if told && refused.is_none() {
            self.send_stage_prompt(project, slug, stage);
            return true;
        }
        // No tab: opening it said why.
        if opened.is_some() {
            let text = held_text(&agent, stage, &title);
            self.notify_feature(project, slug, opened, &text);
            self.show_success(text);
        }
        true
    }

    /// Send `stage` of feature `slug` back to its agent with `comments`
    /// (Markdown, as `review::markdown` writes it): pasted into its pane,
    /// else a fresh agent is started with them.
    ///
    /// The comments go to a file next to the prompts, and the pane is told
    /// where in one line: a terminal agent would send a pasted line break
    /// as Enter.
    pub fn send_back_stage(&mut self, project: &str, slug: &str, stage: Stage, comments: String) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open || feature.current() != Some(stage) {
            return self.show_warning(format!("{} isn't waiting for review", stage.label()));
        }
        let Some(run) = feature.runs.get(&stage).cloned() else {
            self.drop_doc_comments(project, slug, stage);
            self.launch_stage_agent(project, slug, stage, &[("comments", comments)]);
            return;
        };
        let data = store::dir(None, project, slug);
        let comments = with_edits_told(comments, &data, stage);
        let back = run.sent_back + 1;
        let name = format!("{}-{}-back-{back}.md", stage.key(), run.n);
        let alive = run
            .pane
            .as_deref()
            .is_some_and(|p| self.pane_there(project, p));
        let mut sent = Err(String::from(crate::features::stages::build::TAB_GONE));
        if alive {
            sent = write_prompt(&data, &name, &comments)
                .and_then(|file| {
                    let names = self.projects.names(&feature);
                    let mut values = vars(&feature, &names, &data, stage);
                    self.projects.sandbox_var(&feature, &mut values);
                    values.insert("comments".into(), comments.clone());
                    values.insert("comments.path".into(), file.display().to_string());
                    prompts::render_builtin("send-back", &values).map_err(|e| e.to_string())
                })
                .and_then(|line| {
                    self.tell_stage_agent(project, slug, stage, SendKind::SendBack, line.trim())
                });
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent_back = back;
        r.go_on();
        if let Some(draft) = feature::drafts::latest(&mut f.drafts, stage) {
            draft.sent_back = Some(now);
        }
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        let agent = r.agent.clone();
        let what = doc_word(stage).to_lowercase();
        f.log(now, format!("{} sent back ({back})", doc_word(stage)));
        self.save_feature(project, slug);
        self.drop_doc_comments(project, slug, stage);
        let key = (project.to_owned(), slug.to_owned(), stage);
        match sent {
            Ok(()) => {
                let watch = self.jobs.agents.entry(key).or_default();
                *watch = Watch {
                    n: run.n,
                    after: now,
                    ..Watch::default()
                };
                self.show_success(format!("Sent the {what} back to {agent}"));
            }
            Err(why) => {
                if alive {
                    tracing::warn!("sending {project}/{slug} back to its agent: {why}");
                }
                self.jobs.agents.remove(&key);
                self.launch_stage_agent(project, slug, stage, &[("comments", comments)]);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// The Build agent of feature `slug` (run `n`) rests with `done` of
    /// `total` milestones ticked: it goes on, with nobody asked.
    fn milestone_go_on(&mut self, project: &str, slug: &str, n: u32, done: u32, total: u32) {
        // A fresh agent waits on the setup to take over from this one (see
        // `setup_before_build`).
        let key = (project.to_owned(), slug.to_owned());
        if self.jobs.build.pending.contains(&key) {
            return;
        }
        let at = feature::now();
        let current = self.feature(project, slug).filter(|feature| {
            feature.current() == Some(Stage::Build)
                && feature.runs.get(&Stage::Build).is_some_and(|r| r.n == n)
        });
        if let Some(feature) = current {
            // It would be refused at every look: it waits for the user.
            if crate::feature::layout::needs_repository(feature) {
                return self.milestone_stop(project, slug, n, done, total);
            }
            let stop = Stop { done, total, at };
            self.go_on_from(project, slug, Stage::Build, stop, false);
        }
    }
}

impl crate::flow::engine::Engine {
    /// The flow's part of the tick: fix rounds, conflicts, own and retro
    /// agents, idle runs, then every running stage agent of `project`.
    pub fn flow_tick(&mut self, project: &str) {
        let project = project.to_owned();
        self.fix_rounds_tick(&project);
        self.conflicts_agents_tick(&project);
        self.own_agents_tick(&project);
        self.retro_agents_tick(&project);
        self.research_tick(&project);
        self.idle_runs_tick(&project);
        let Some(all) = self.view.features.all.get(&project) else {
            return;
        };
        // Watches of features closed or gone, or of conflicts no longer
        // taken on (Ship runs no agent of its own), have nothing to watch.
        let open = |slug: &str| (all.iter()).find(|f| f.slug == slug && f.status == Status::Open);
        (self.jobs.agents).retain(|(p, slug, stage), _| {
            p != &project
                || open(slug)
                    .is_some_and(|f| *stage != Stage::Ship || f.shipping.resolving.is_some())
        });
        // Slugs, not features: a feature is read where it is needed, and
        // cloned only for the rare nudge.
        let runs: Vec<(String, Stage, StageRun)> = all
            .iter()
            .filter_map(|f| {
                let (stage, run) = watched_run(f)?;
                Some((f.slug.clone(), stage, run.clone()))
            })
            .collect();
        let now = Instant::now();
        for (slug, stage, run) in runs {
            let key = (project.clone(), slug.clone(), stage);
            // Nothing is known of it: what it wrote may not be here yet, and
            // it is there until a list of its machine's panes says otherwise.
            if (run.pane.as_deref()).is_some_and(|p| self.pane_out_of_reach(p)) {
                continue;
            }
            // Stopped where it was: nothing it does now says anything.
            if (run.pane.as_deref()).is_some_and(|p| self.pane_paused(p)) {
                continue;
            }
            if run.unsent() {
                // No work to judge yet, only a tab to lose, unless the user
                // told it what to do themselves and its file shows it.
                let alive = self.stage_run_state(&project, &run).1;
                let watch = self.jobs.agents.entry(key.clone()).or_default();
                if held_tab_gone(watch, alive, now) && run.live() {
                    self.forget_pane(&project, &slug, stage);
                    continue;
                }
                let Some(feature) = self.feature(&project, &slug) else {
                    continue;
                };
                let data = store::dir(None, &project, &slug);
                let wrote = artifacts::path(&data, stage)
                    .map(|path| read_file(feature, stage, &path, run.started));
                // A round's fixes are listed in the build log as this agent
                // starts: that's gerdr's writing, not its.
                let listed = stage == Stage::Build
                    && (feature.fix_round.as_ref()).is_some_and(|r| !r.before_fixing());
                if alive && !listed && wrote.is_some_and(|file| file.finished().is_some()) {
                    self.held_agent_wrote(&project, &slug, stage);
                }
                continue;
            }
            let (status, alive) = self.stage_run_state(&project, &run);
            // Its agent left its tab, herdr not just missing it for a moment.
            let left = status.is_none() && alive && exited(&run, feature::now());
            let watch = self.jobs.agents.entry(key.clone()).or_default();
            let since = match left {
                true => *watch.left.get_or_insert(now),
                false => {
                    watch.left = None;
                    now
                }
            };
            if left && now.duration_since(since) >= STABLE {
                self.log_exited(&project, &slug, stage, run.n);
            }
            let Some(feature) = self.feature(&project, &slug) else {
                continue;
            };
            let data = store::dir(None, &project, &slug);
            let need = run_needs(feature, stage);
            let Some(path) = need.and_then(|n| n.artifact).map(|name| data.join(name)) else {
                continue;
            };
            let build = stage == Stage::Build;
            let deciding = crate::features::stages::plan_review::deciding(feature).map(|r| r.stamp);
            let fixing = build && feature.fix_round.is_some();
            let fresh_milestones = feature.fresh_milestones;
            let back = build && run.ready().is_some();
            let working = crate::feature::watch::working(status);
            if back || (build && working && (run.stop().is_some() || run.blocked().is_some())) {
                // Back at Build, or going on past its stop: nothing waits.
                if let Some(r) = self
                    .feature_mut(&project, &slug)
                    .and_then(|f| f.runs.get_mut(&stage))
                {
                    r.go_on();
                    self.save_feature(&project, &slug);
                }
            }
            // While a fix round is open its watch has the Build agent: the
            // round says when it is over, however its log reads.
            if fixing {
                continue;
            }
            let watch = self.jobs.agents.entry(key.clone()).or_default();
            if watch.n != run.n || watch.agent.work() != Work::Stage {
                // Seen first now: after a restart, a file there already
                // stands for the work done. A build log of any age counts:
                // a fresh Build agent goes on from it.
                *watch = Watch {
                    n: run.n,
                    after: if build { 0 } else { run.started },
                    ..Watch::for_work(Work::Stage, now)
                };
                if stamp(&path).is_some_and(|s| s.0 >= run.started) {
                    watch.agent.set_worked();
                }
            }
            if back {
                // Its code changed after it was done: read it again once
                // the agent rests, whatever it did since.
                watch.agent.set_worked();
            }
            if build && working {
                // What it was told it lacked is its to mend: read anew.
                watch.check.clear();
            }
            // By field, not `self.feature`: `watch` holds `self.jobs.agents`.
            let Some(feature) = (self.view.features.all.get(&project))
                .and_then(|all| all.iter().find(|f| f.slug == slug))
            else {
                continue;
            };
            let file = read_file(feature, stage, &path, watch.after);
            // Build's page ticks them off as they are written.
            let log = stamp(&path);
            let log_moved = build && watch.log != log;
            watch.log = log;
            // The `Blocked:` line is gone, by the agent's hand or the user's.
            let unblocked = run.blocked().is_some() && !matches!(file, File::Blocked(..));
            let verdict = judge(
                watch,
                status,
                alive,
                &file,
                Asked {
                    // Asked about its suggestions, it may only answer: a chat.
                    chat: stage == Stage::Discover || deciding.is_some(),
                    nudged: run.nudged(),
                },
                now,
            );
            // Done on another machine, it is judged on all it did: nothing is
            // decided until what came back started after it was seen done.
            if verdict == Verdict::Wait {
                watch.seen_done = None;
            } else if let Some(id) = run.machine.as_deref() {
                let since = *watch.seen_done.get_or_insert(now);
                if !(self.machines).machine_pulled_since(id, (&project, &slug), since) {
                    continue;
                }
            }
            match verdict {
                Verdict::Wait => {}
                // Read in already: only a rewrite is news.
                Verdict::Ready(stamp) if deciding.is_some_and(|s| s == Some(stamp)) => {
                    if !alive && run.live() {
                        self.forget_pane(&project, &slug, stage);
                    }
                }
                Verdict::Ready(stamp)
                    if matches!(
                        stage,
                        Stage::Plan | Stage::PlanReview | Stage::Build | Stage::AiReview
                    ) =>
                {
                    // A refused file is read again now and then: the
                    // user may have undone the agent's changes, or
                    // committed them.
                    if watch.check.due(stamp, now) {
                        watch.check.begin(stamp);
                        self.check_code(&project, &slug, stage, run.n, stamp);
                    }
                }
                Verdict::Ready(_) => self.stage_ready(&project, &slug, stage),
                Verdict::Stop { done, total } => {
                    let long = rested_enough(watch, fresh_milestones, status, now);
                    match at_rest(alive, run.stop(), watch.went_on, done, total) {
                        AtRest::Waits => {}
                        AtRest::Gate => {
                            self.milestone_stop(&project, &slug, run.n, done, total);
                        }
                        AtRest::GoOn if long => {
                            self.milestone_go_on(&project, &slug, run.n, done, total);
                        }
                        AtRest::GoOn => {}
                    }
                    if !alive && run.live() {
                        self.forget_pane(&project, &slug, stage);
                    }
                }
                Verdict::Blocked(why) => {
                    self.milestone_blocked(&project, &slug, run.n, why);
                    if !alive && run.pane.is_some() {
                        self.forget_pane(&project, &slug, stage);
                    }
                }
                Verdict::Nudge { absent } => {
                    let missing = watch.missing.join("; ");
                    if let Some(feature) = self.feature(&project, &slug).cloned() {
                        self.nudge_stage_agent(&feature, stage, &run, absent, missing);
                    }
                }
                Verdict::StillBad | Verdict::Gone => {
                    if let File::Bad(stamp, lacks) = &file
                        && watch.told_bad != Some(*stamp)
                    {
                        watch.told_bad = Some(*stamp);
                        self.tell_bad_file(&project, &slug, stage, lacks);
                    }
                    if verdict == Verdict::Gone && run.live() {
                        self.forget_pane(&project, &slug, stage);
                    }
                }
            }
            if log_moved {
                self.probe_feature(&project, &slug);
            }
            if unblocked
                && let Some(r) = self
                    .feature_mut(&project, &slug)
                    .and_then(|f| f.runs.get_mut(&stage))
            {
                r.go_on();
                self.save_feature(&project, &slug);
            }
        }
    }
}

impl crate::projects::Store {
    /// Set `sandbox.run` in `values` for an agent of `feature`: the path of
    /// its `sandbox_run::RUN_SCRIPT`, when its projects run commands in a
    /// sandbox (`workflow.run`).
    pub(crate) fn sandbox_var(&self, feature: &Feature, values: &mut Vars) {
        let runs = self.workflows(feature, |w| w.run.clone());
        let none = |run: &BTreeMap<String, Vec<String>>| run.values().all(Vec::is_empty);
        if none(&runs.home) && runs.links.values().all(none) {
            return;
        }
        let data = feature::store::dir(None, &feature.project, &feature.slug);
        if let Err(why) = feature::sandbox_run::write_script(&data, &feature.project, &feature.slug)
        {
            // The agent is only not told of it.
            return tracing::warn!("writing {}: {why}", feature::sandbox_run::RUN_SCRIPT);
        }
        let script = data.join(feature::sandbox_run::RUN_SCRIPT);
        values.insert("sandbox.run".to_owned(), script.display().to_string());
    }
}

impl crate::flow::view::View {
    /// The folder gerdr keeps the `[skills]` source's skills in, here.
    pub(crate) fn skills_home(&self) -> PathBuf {
        feature::skills::home(&crate::projects::data_dir(), &self.skills.source)
    }

    /// Whose turn it is with the agent of the stage `f` is at, while its
    /// tab is there: what the rail, the sidebar's card and the agent's card
    /// all say of it. gerdr reading what it wrote is gerdr's work.
    pub(crate) fn agent_standing_of(&self, f: &Feature) -> Option<Standing> {
        let stage = f.current().filter(|s| needs(*s).is_some())?;
        self.stage_standing(f, stage)
    }

    /// Whose turn it is with `stage`'s agent of `f`, while its tab is there,
    /// as its card says (see `agent_standing_of`).
    pub(crate) fn stage_standing(&self, f: &Feature, stage: Stage) -> Option<Standing> {
        let run = f.runs.get(&stage).filter(|r| r.live())?;
        let run = as_read(f, stage, run);
        let key = (f.project.clone(), f.slug.clone(), stage);
        if gerdr_reads(self.watch_view(&key).as_ref(), &run) {
            return Some(Standing::Working);
        }
        let status = self.stage_run_state(&f.project, &run).0;
        Some(agent_standing(&run, stage, status, feature::now()))
    }

    /// Whether the current stage's agent of a feature runs in herdr pane
    /// `pane` and waits on the user, as its card says. At a milestone stop
    /// or blocked herdr sees it idle, so the sidebar's row, "Needs you" and
    /// its tab ask this too. A done stage's old run is not asked.
    pub(crate) fn stage_turn_at(&self, pane: &str) -> bool {
        self.features.all.values().flatten().any(|f| {
            f.current()
                .and_then(|stage| f.runs.get(&stage))
                .is_some_and(|r| r.pane.as_deref() == Some(pane))
                && self.agent_standing_of(f) == Some(Standing::Yours)
        }) || self.retro_turn_at(pane)
    }

    /// What `run`'s agent does, if known, and whether it is still there.
    pub(crate) fn stage_run_state(
        &self,
        project: &str,
        run: &StageRun,
    ) -> (Option<AgentStatus>, bool) {
        match run.agent_key() {
            Some(key) => self.agent_key_state(project, &key),
            None => (None, false),
        }
    }

    /// Whether `stage`'s agent of `feature` is open, but isn't the one its
    /// pick starts now: another agent, or another model.
    pub(crate) fn stage_agent_moved(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        stage: Stage,
    ) -> bool {
        let Some(run) = feature.runs.get(&stage).filter(|r| r.live()) else {
            return false;
        };
        let workflow = projects.project(&feature.project).map(|p| &p.workflow);
        match stage_pick(feature, stage, workflow, &self.cli_agents) {
            Pick::Agent(agent, base) => {
                run.base != base
                    || run.asked_model != picked(feature, stage, &agent, &base, PickKind::Model)
                    || run.asked_effort != picked(feature, stage, &agent, &base, PickKind::Effort)
            }
            _ => false,
        }
    }

    /// The name of the agent `stage`'s next start runs, if one can.
    pub(crate) fn next_stage_agent(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        stage: Stage,
    ) -> Option<String> {
        let workflow = projects.project(&feature.project).map(|p| &p.workflow);
        match stage_pick(feature, stage, workflow, &self.cli_agents) {
            Pick::Agent(name, _) => Some(name),
            _ => None,
        }
    }

    /// The agent that writes `feature`'s summary and resolves its conflicts:
    /// the one picked on Ship (else the one fixes go to), its name and
    /// command with its model; why none can, if so.
    pub(crate) fn summary_agent(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
    ) -> Result<(String, String), String> {
        self.picked_cli(projects, feature, Stage::Ship)
    }

    /// The CLI agent picked on `stage` of `feature` (Build's: the one fixes go
    /// to), its name and command with its model; why none can, if so.
    pub(crate) fn picked_cli(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        stage: Stage,
    ) -> Result<(String, String), String> {
        let workflow = projects.project(&feature.project).map(|p| &p.workflow);
        match stage_pick(feature, stage, workflow, &self.cli_agents) {
            Pick::Agent(agent, base) => {
                let base = with_picks(feature, stage, &agent, &base);
                Ok((agent, base))
            }
            Pick::NoCli => Err("No coding agent CLI is installed".into()),
            Pick::Refused(why) => Err(why),
        }
    }

    /// The command that runs `stage` of feature `slug` with agent `name`
    /// from its next start on, if its chips offer it: the one it gets anyway
    /// needs no pick, so the project's file and the builder stay what it
    /// follows.
    pub(crate) fn pick_agent_act(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Stage,
        name: &str,
    ) -> Option<crate::flow::Act> {
        let feature = self.feature(project, slug)?;
        let workflow = projects.project(project).map(|p| &p.workflow);
        let chips = stage_chips(feature, stage, workflow, &self.cli_agents);
        if !chips.iter().any(|c| c.name == name && !c.off && !c.lit) {
            return None;
        }
        let by_default = matches!(
            unpicked(feature, stage, workflow, &self.cli_agents),
            Pick::Agent(agent, _) if agent.eq_ignore_ascii_case(name)
        );
        let name = (!by_default).then(|| name.to_owned());
        Some(crate::flow::Act::PickAgent { stage, name })
    }

    /// The command that starts `stage`'s agent of feature `slug` on `text`
    /// of `kind` (empty: its own default); why not, in words.
    pub(crate) fn stage_pick_act(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Stage,
        kind: PickKind,
        text: &str,
    ) -> Result<crate::flow::Act, String> {
        let feature = self
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        let workflow = projects.project(project).map(|p| &p.workflow);
        let slot = |kind| stage_slot(feature, stage, workflow, &self.cli_agents, kind);
        let what = match kind {
            PickKind::Model => "a model",
            PickKind::Effort => "an effort",
        };
        let Some(s) = slot(kind) else {
            return Err(format!(
                "gerdr can't start {}'s agent on {what}",
                stage.label()
            ));
        };
        let value = match kind {
            PickKind::Model => text.to_owned(),
            PickKind::Effort => {
                let model = slot(PickKind::Model).and_then(|m| m.picked);
                let levels = by_command(&s.base).efforts(model.as_deref());
                let effort = text.to_lowercase();
                if !effort.is_empty() && !levels.contains(&effort.as_str()) {
                    return Err(format!(
                        "{} takes none of that: {}",
                        s.agent,
                        levels.join(", ")
                    ));
                }
                effort
            }
        };
        Ok(crate::flow::Act::StagePick {
            stage,
            agent: s.agent,
            kind,
            value: (!value.is_empty()).then_some(value),
        })
    }

    /// What a pick (`act`, a `PickAgent` or `StagePick`) does to the agent of
    /// `stage` open on feature `slug`, sent after it: AI review's reviews
    /// again with the pick. Any other goes on.
    pub(crate) fn after_pick(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        act: &crate::flow::Act,
    ) -> Option<crate::flow::Act> {
        use crate::flow::Act;
        let mut feature = self.feature(project, slug)?.clone();
        let stage = match act {
            Act::PickAgent { stage, name } => {
                match name {
                    Some(name) => feature.stage_agents.insert(*stage, name.clone()),
                    None => feature.stage_agents.remove(stage),
                };
                *stage
            }
            Act::StagePick {
                stage,
                agent,
                kind,
                value,
            } => {
                put_pick(&mut feature, *stage, agent, *kind, value.clone());
                *stage
            }
            _ => return None,
        };
        let restarts = stage == Stage::AiReview
            && !feature.is_done(stage)
            && self.stage_agent_moved(projects, &feature, stage);
        restarts.then_some(Act::Start { stage, fresh: true })
    }

    /// What a desktop says after a pick of `stage`'s agent, model or effort
    /// of feature `slug` that the open agent doesn't take: it goes on, or
    /// the pick waits for its next start. None when nothing is open to go
    /// on, or when AI review reviews again with it (`after_pick`).
    pub(crate) fn picked_notice(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> Option<String> {
        let feature = self.feature(project, slug)?;
        if !self.stage_agent_moved(projects, feature, stage) {
            return None;
        }
        Some(match stage {
            Stage::AiReview if !feature.is_done(stage) => return None,
            Stage::AiReview => {
                "AI review is done: the picked agent reviews when it runs again".to_owned()
            }
            Stage::Build if feature.is_done(stage) => {
                "The next fixes start the picked agent: the open one keeps its tab".to_owned()
            }
            _ => format!(
                "The {} agent already open goes on: restart it to use the pick",
                stage.label()
            ),
        })
    }

    /// What a fresh start of `stage`'s agent of feature `slug` asks first,
    /// when it would end an agent at work (`live`: its tab is there): its
    /// title and body.
    pub(crate) fn fresh_ask(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Stage,
        live: bool,
    ) -> Option<(String, String)> {
        let feature = self.feature(project, slug)?;
        let run = feature.runs.get(&stage)?;
        // Only one at work is lost by it: an idle chat's tab just goes. At
        // work as its card says, herdr not seeing it yet just after its start.
        let card = self.stage_standing(feature, stage);
        let asks = self.stage_run_state(project, run).0 == Some(AgentStatus::Blocked);
        if !live || !(asks || card == Some(Standing::Working)) {
            return None;
        }
        let body = match run.machine.as_deref() {
            Some(id) => format!(
                "The one on {} is working: the new one takes its place and it stops",
                self.machine_name(id)
            ),
            None => "The one working now stops and its tab closes: the new one takes its place"
                .to_owned(),
        };
        // Another agent picked takes its place: say which.
        let title = match self.next_stage_agent(projects, feature, stage) {
            Some(next) if !next.eq_ignore_ascii_case(&run.agent) => {
                format!("Start {next} in {}'s place?", run.agent)
            }
            _ => format!("Start {} afresh?", run.agent),
        };
        Some((title, body))
    }

    /// Why `stage` of feature `slug` can't be approved now, as
    /// `approve_stage` says it: asked first, so nothing is asked in vain.
    pub(crate) fn approve_refusal(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> Option<String> {
        let feature = self.feature(project, slug)?;
        let data = store::dir(None, project, slug);
        let path = artifacts::path(&data, stage);
        let text = path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok());
        approval(feature, stage, text.as_deref(), &data).err()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `w`, seen at work.
    fn worked(mut w: Watch) -> Watch {
        w.agent.set_worked();
        w
    }
    use crate::feature::fix_round::FixRound;

    /// A run asked nothing special, one that is a chat, one told once.
    const PLAIN: Asked = Asked {
        chat: false,
        nudged: false,
    };
    const CHAT: Asked = Asked {
        chat: true,
        nudged: false,
    };
    const NUDGED: Asked = Asked {
        chat: false,
        nudged: true,
    };

    #[test]
    fn a_blocked_build_says_why_and_waits_on_you() {
        let run = StageRun {
            pane: Some("p1".into()),
            phase: Phase::Blocked(feature::agents::Blocked {
                why: "no such table.".into(),
                at: 3,
            }),
            ..StageRun::default()
        };
        let line = agent_line(&run, Stage::Build, Some(AgentStatus::Idle), None, 9);
        assert_eq!(line, "your turn \u{b7} blocked: no such table");
        assert!(waits_on_you(&run, Stage::Build, Some(AgentStatus::Idle)));
    }

    #[test]
    fn a_tab_gerdr_closed_is_forgotten_by_the_run_held_there() {
        let mut f = crate::features::tests::feature(
            "a",
            vec![crate::features::tests::repo("api", true)],
            1,
        );
        let at = |pane: &str, phase| StageRun {
            pane: Some(pane.into()),
            phase,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Plan, at("p1", Phase::Prompt));
        f.runs.insert(Stage::Discover, at("p2", Phase::Prompt));
        f.runs.insert(Stage::Build, at("p1", Phase::default()));
        let held = held_in(std::iter::once(&f), "p1");
        // Only the held run there: one at work keeps its own watch.
        assert_eq!(held, [(f.project.clone(), f.slug.clone(), Stage::Plan)]);
    }

    #[test]
    fn gerdr_reads_only_while_its_agent_works() {
        let mut watch = Watch::of(1);
        watch.stable = Some(((5, 10), Instant::now()));
        let at = |phase| StageRun {
            pane: Some("p1".into()),
            phase,
            ..StageRun::default()
        };
        assert!(gerdr_reads(Some(&watch.view()), &at(Phase::default())));
        let stop = Stop {
            done: 1,
            total: 2,
            at: 3,
        };
        // Stopped at a milestone, its card is the user's turn, not gerdr's.
        assert!(!gerdr_reads(
            Some(&watch.view()),
            &at(Phase::Milestone(stop))
        ));
        let blocked = feature::agents::Blocked {
            why: "x".into(),
            at: 3,
        };
        assert!(!gerdr_reads(
            Some(&watch.view()),
            &at(Phase::Blocked(blocked))
        ));
        assert!(!gerdr_reads(Some(&watch.view()), &at(Phase::Prompt)));
    }

    #[test]
    fn the_runs_the_watch_skips_are_swept_for_gone_tabs() {
        use crate::features::tests::{feature, repo};
        let mut f = feature("a", vec![repo("api", true)], 1);
        let run = |pane: &str, phase| StageRun {
            pane: Some(pane.into()),
            phase,
            ..StageRun::default()
        };
        // Discover done, Plan at its gate.
        f.runs
            .insert(Stage::Discover, run("p1", Phase::Gate { at: 1 }));
        f.runs.insert(Stage::Plan, run("p2", Phase::Gate { at: 2 }));
        let idle = idle_panes(std::slice::from_ref(&f));
        let stages: Vec<_> = idle.iter().map(|(_, s, p)| (*s, p.as_str())).collect();
        assert_eq!(stages, [(Stage::Discover, "p1"), (Stage::Plan, "p2")]);
        // At work, Plan's is the watch's.
        f.runs.insert(Stage::Plan, run("p2", Phase::default()));
        let idle = idle_panes(std::slice::from_ref(&f));
        assert_eq!(idle.len(), 1);
    }

    #[test]
    fn an_agent_waiting_for_its_prompt_is_a_gate_while_its_tab_is_there() {
        let mut f = crate::features::tests::feature(
            "a",
            vec![crate::features::tests::repo("api", true)],
            1,
        );
        let held = StageRun {
            pane: Some("p1".into()),
            phase: crate::feature::run::Phase::Prompt,
            started: 7,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Plan, held.clone());
        assert_eq!(
            gate_of(&f, |_| None),
            Some((Stage::Plan, 7, GateKind::SendPrompt))
        );
        // Its tab closed: nothing waits there until it opens again.
        let closed = StageRun {
            pane: None,
            ..held.clone()
        };
        f.runs.insert(Stage::Plan, closed);
        assert_eq!(gate_of(&f, |_| None), None);
        // Fixes waiting on a done Build, past the current stage.
        let mut f = crate::features::tests::feature(
            "a",
            vec![crate::features::tests::repo("api", true)],
            4,
        );
        f.runs.insert(Stage::Build, held);
        assert_eq!(
            gate_of(&f, |_| None),
            Some((Stage::Build, 7, GateKind::SendPrompt))
        );
    }

    #[test]
    fn a_waiting_agents_tab_is_gone_only_after_it_stayed_gone() {
        let at = Instant::now();
        let mut watch = Watch::default();
        assert!(!held_tab_gone(&mut watch, false, at));
        assert!(!held_tab_gone(&mut watch, false, at + STABLE / 2));
        // Back in time: herdr only reconnected.
        assert!(!held_tab_gone(&mut watch, true, at + STABLE / 2));
        assert!(!held_tab_gone(&mut watch, false, at + STABLE));
        assert!(held_tab_gone(&mut watch, false, at + STABLE * 2));
    }

    #[test]
    fn new_work_goes_to_an_agent_that_still_waits_on_the_same_command() {
        let held = StageRun {
            base: "claude".into(),
            pane: Some("p1".into()),
            phase: crate::feature::run::Phase::Prompt,
            ..StageRun::default()
        };
        let fixes = [("fixes", String::from("x"))];
        assert_eq!(
            takes_new_work(Some(&held), "claude", (None, None), &fixes),
            Some(&held)
        );
        // A restart asks for a new agent, another command is another agent.
        assert_eq!(
            takes_new_work(Some(&held), "claude", (None, None), &[]),
            None
        );
        assert_eq!(
            takes_new_work(Some(&held), "cursor-agent", (None, None), &fixes),
            None
        );
        // Another model was picked since: a tab can't change it, so a new one.
        assert_eq!(
            takes_new_work(Some(&held), "claude", (Some("opus"), None), &fixes),
            None
        );
        // Another effort too.
        assert_eq!(
            takes_new_work(Some(&held), "claude", (None, Some("max")), &fixes),
            None
        );
        let closed = StageRun {
            pane: None,
            ..held.clone()
        };
        assert_eq!(
            takes_new_work(Some(&closed), "claude", (None, None), &fixes),
            None
        );
        let sent = StageRun {
            phase: crate::feature::run::Phase::default(),
            ..held
        };
        assert_eq!(
            takes_new_work(Some(&sent), "claude", (None, None), &fixes),
            None
        );
        assert_eq!(takes_new_work(None, "claude", (None, None), &fixes), None);
    }

    #[test]
    fn a_new_prompt_names_the_one_its_agent_never_got() {
        let text = with_earlier_prompt("Fix this.\n", Path::new("/d/build-1.md"));
        assert_eq!(
            text,
            "Fix this.\n\nYou never got the prompt in /d/build-1.md: read it and do that too.\n"
        );
    }

    #[test]
    fn a_waiting_agents_line_says_what_the_user_is_to_do() {
        let held = StageRun {
            agent: "Claude Code".into(),
            pane: Some("p1".into()),
            phase: crate::feature::run::Phase::Prompt,
            ..StageRun::default()
        };
        let line = |run: &StageRun| agent_line(run, Stage::Plan, Some(AgentStatus::Idle), None, 9);
        assert_eq!(line(&held), "your turn \u{b7} send the prompt");
        assert_eq!(
            agent_line(&held, Stage::Plan, Some(AgentStatus::Working), None, 9),
            "working \u{b7} its prompt wasn't sent"
        );
        let closed = StageRun { pane: None, ..held };
        assert_eq!(
            line(&closed),
            "Claude Code closed \u{b7} its prompt wasn't sent"
        );
    }

    #[test]
    fn a_file_sent_back_after_the_user_edited_it_says_so() {
        let dir = std::env::temp_dir().join(format!("gerdr-edits-told-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let brief = dir.join("brief.md");
        std::fs::write(&brief, "# Brief\n").unwrap();
        artifacts::keep_written(&dir, Stage::Discover).unwrap();
        let told = |dir: &Path| with_edits_told("Comments.\n".into(), dir, Stage::Discover);
        assert_eq!(told(&dir), "Comments.\n");
        std::fs::write(&brief, "# Brief, edited\n").unwrap();
        let text = told(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            text.starts_with("Comments.\n\nThe user also edited brief.md"),
            "{text}"
        );
    }
    use crate::{
        agents::icons::AgentIcon,
        features::tests::{feature, repo},
    };

    const BRIEF: &str = "## Outcome\nx\n## In scope\n- a\n## Out of scope\n- b\n## Acceptance criteria\n- Given a, when b, then c\n";
    const PLAN: &str = "## Milestones\n- [ ] one\n  Seam: none: docs\n## Repositories\n- api\n## Merge order\napi\nMigrations: none\n";

    fn run(ready: Option<u64>) -> StageRun {
        StageRun {
            n: 1,
            agent: "Claude Code".into(),
            command: "claude".into(),
            pane: Some("p1".into()),
            prompt: "/d/prompts/discover-1.md".into(),
            template: "builtin:discover@1".into(),
            started: 1_000,
            phase: crate::feature::run::Phase::gate_if(ready),
            ..StageRun::default()
        }
    }

    #[test]
    fn plan_reviews_two_files_are_checked_for_what_each_must_say() {
        use crate::feature::plan_review::{self, PlanReview};
        let mut f = crate::features::tests::feature(
            "a",
            vec![crate::features::tests::repo("api", true)],
            2,
        );
        let stage = Stage::PlanReview;
        // The reviewer's, until the final plan is due.
        assert_eq!(
            validate(&f, stage, r#"{"suggestions": []}"#, Path::new("")),
            Ok(())
        );
        assert!(validate(&f, stage, PLAN, Path::new("")).is_err());
        let names = |f: &Feature| run_needs(f, stage).map(|n| (n.artifact, n.template));
        assert_eq!(names(&f), Some((Some("plan-review.json"), "plan-review")));
        let mut review = PlanReview::default();
        plan_review::add_own(&mut review, "Add a metric").unwrap();
        review.writing = true;
        f.plan_review = Some(review);
        assert_eq!(names(&f), Some((Some("plan-final.md"), "plan-final")));
        // A plan, saying where each accepted one went.
        let lacks = validate(&f, stage, PLAN, Path::new("")).unwrap_err();
        assert!(
            lacks.iter().any(|l| l.contains("Review changes")),
            "{lacks:?}"
        );
        assert!(
            lacks.iter().any(|l| l.contains("doesn't name u1")),
            "{lacks:?}"
        );
        let good = format!("{PLAN}\n## Review changes\n- u1: Milestones\n");
        assert_eq!(validate(&f, stage, &good, Path::new("")), Ok(()));
        assert_eq!(validate(&f, Stage::Plan, PLAN, Path::new("")), Ok(()));
    }

    #[test]
    fn past_plan_review_the_final_plan_is_the_plan() {
        let names = PerProject::all("Acme".to_owned());
        let f = crate::features::tests::feature(
            "a",
            vec![crate::features::tests::repo("api", true)],
            3,
        );
        let data = std::env::temp_dir().join(format!("gerdr-final-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let plan_of = |stage| vars(&f, &names, &data, stage)["plan.path"].clone();
        let plan = data.join("plan.md").display().to_string();
        let last = data.join("plan-final.md");
        assert_eq!(plan_of(Stage::Build), plan);
        std::fs::write(&last, "final").unwrap();
        // Its own agent works from the plan it reviewed, whatever is there.
        assert_eq!(plan_of(Stage::PlanReview), plan);
        let final_path = last.display().to_string();
        assert_eq!(plan_of(Stage::Build), final_path);
        assert_eq!(plan_of(Stage::AiReview), final_path);
        // Set aside, the suggestions stay and the plan is the plan again.
        std::fs::write(data.join(plan_review::FILE), "{}").unwrap();
        artifacts::archive_final_plan(&data).unwrap();
        assert!(!last.exists());
        assert!(data.join(plan_review::FILE).is_file());
        assert!(data.join("archive/plan-final-1.md").is_file());
        assert_eq!(plan_of(Stage::Build), plan);
        // Starting over takes both.
        artifacts::archive_stage(&data, Stage::PlanReview).unwrap();
        assert!(!data.join(plan_review::FILE).exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn waiting_gates_are_oldest_first_over_projects() {
        let mut a = feature("a", vec![repo("api", true)], 0);
        a.runs.insert(Stage::Discover, run(Some(300)));
        let mut b = feature("b", vec![repo("api", true)], 1);
        b.runs.insert(Stage::Plan, run(Some(100)));
        // Not ready, or not its current stage: no gate.
        let mut c = feature("c", vec![repo("api", true)], 0);
        c.runs.insert(Stage::Discover, run(None));
        let mut d = feature("d", vec![repo("api", true)], 1);
        d.runs.insert(Stage::Discover, run(Some(50)));
        let mut e = feature("e", vec![repo("api", true)], 0);
        e.runs.insert(Stage::Discover, run(Some(200)));
        let all = BTreeMap::from([
            ("one".to_owned(), vec![a, c, d]),
            ("two".to_owned(), vec![b, e]),
        ]);
        let gates = gates(&all, |_| None);
        let got: Vec<(&str, &str, Stage, u64)> = gates
            .iter()
            .map(|g| (g.project.as_str(), g.slug.as_str(), g.stage, g.since))
            .collect();
        assert_eq!(
            got,
            vec![
                ("two", "b", Stage::Plan, 100),
                ("two", "e", Stage::Discover, 200),
                ("one", "a", Stage::Discover, 300),
            ]
        );
        assert_eq!(gates[0].title, "Feature b");
    }

    #[test]
    fn approval_refuses_and_says_why() {
        let f = feature("a", vec![repo("api", true)], 0);
        assert_eq!(
            approval(&f, Stage::Discover, Some(BRIEF), Path::new("")),
            Ok(())
        );
        let mut researching = f.clone();
        researching.research = vec![crate::feature::agents::ResearchRun {
            id: 2,
            started: Some(5),
            ..Default::default()
        }];
        assert_eq!(
            approval(&researching, Stage::Discover, Some(BRIEF), Path::new("")),
            Err("Research R2 is still running: wait for it, or close its tab".into())
        );
        let cites = format!("{BRIEF}- Saves to Downloads (D1)\n");
        assert_eq!(
            approval(&f, Stage::Discover, Some(&cites), Path::new("/nonexistent")),
            Err("brief.md isn't ready: cites D1, but there is no decisions.md".into())
        );
        assert_eq!(
            approval(&f, Stage::Discover, None, Path::new("")),
            Err("There's no brief.md yet".into())
        );
        assert_eq!(
            approval(&f, Stage::Discover, Some("## Outcome\nx\n"), Path::new("")),
            Err("brief.md isn't ready: no In scope section; no Out of scope section; no Acceptance criteria section".into())
        );
        assert_eq!(
            approval(&f, Stage::Plan, Some(PLAN), Path::new("")),
            Err("Mark Discover done first".into())
        );
        let planned = feature("a", vec![repo("api", true)], 1);
        assert_eq!(
            approval(&planned, Stage::Discover, Some(BRIEF), Path::new("")),
            Err("Discover is approved already".into())
        );
        assert_eq!(
            approval(&planned, Stage::Plan, Some(PLAN), Path::new("")),
            Ok(())
        );
        let mut gone = planned.clone();
        gone.status = Status::Abandoned;
        assert!(approval(&gone, Stage::Plan, Some(PLAN), Path::new("")).is_err());
        // AI review and Code review pass by their own checks only.
        let reviewing = feature("a", vec![repo("api", true)], 5);
        assert_eq!(reviewing.current(), Some(Stage::AiReview));
        let review = "{\"findings\": []}";
        assert_eq!(
            approval(&reviewing, Stage::AiReview, Some(review), Path::new("")),
            Err("AI review is done once its findings are decided".into())
        );
        let coding = feature("a", vec![repo("api", true)], 6);
        assert_eq!(coding.current(), Some(Stage::CodeReview));
        assert_eq!(
            approval(&coding, Stage::CodeReview, None, Path::new("")),
            Err("Approve Code review from the feature's diff".into())
        );
    }

    #[test]
    fn a_multi_repo_plan_names_its_touched_repos() {
        let f = feature(
            "a",
            vec![repo("api", true), repo("web", true), repo("docs", false)],
            1,
        );
        assert_eq!(
            validate(&f, Stage::Plan, PLAN, Path::new("")),
            Err(vec!["Repositories doesn't name web".into()])
        );
        let both = PLAN.replace("- api\n", "- api\n- web\n");
        assert_eq!(validate(&f, Stage::Plan, &both, Path::new("")), Ok(()));
    }

    #[test]
    fn a_plan_need_not_name_the_home_repository() {
        let mut app = repo("app", true);
        app.worktree = "/work/.features/a".into();
        let f = feature("a", vec![repo("api", true), app], 1);
        assert_eq!(validate(&f, Stage::Plan, PLAN, Path::new("")), Ok(()));
    }

    fn agent(name: &str, command: &str) -> CliAgent {
        CliAgent {
            name: name.into(),
            command: command.into(),
            icon: AgentIcon::Claude,
        }
    }

    #[test]
    fn the_agent_is_the_configured_one_else_the_first_cli() {
        let installed = [agent("Codex", "codex"), agent("Claude Code", "claude")];
        assert_eq!(
            pick_agent(None, &installed),
            Some(("Codex".into(), "codex".into()))
        );
        assert_eq!(
            pick_agent(Some("claude code"), &installed),
            Some(("Claude Code".into(), "claude".into()))
        );
        assert_eq!(
            pick_agent(Some("/opt/bin/aider --yes"), &installed),
            Some(("aider".into(), "/opt/bin/aider --yes".into()))
        );
        assert_eq!(pick_agent(Some(" "), &[]), None);
    }

    #[test]
    fn the_reviewer_is_not_the_builder() {
        const CODEX: (&str, &str) = ("Codex", "codex --add-dir /d -- \"$(cat /d/p.md)\"");
        let installed = [agent("Codex", "codex"), agent("Claude Code", "claude")];
        let codex = Pick::Agent("Codex".into(), "codex".into());
        let claude = Pick::Agent("Claude Code".into(), "claude".into());
        assert_eq!(pick_reviewer(None, None, &installed, false), codex);
        assert_eq!(pick_reviewer(None, Some(CODEX), &installed, false), claude);
        assert_eq!(
            pick_reviewer(Some("claude code"), Some(CODEX), &installed, false),
            claude
        );
        // Set to the builder: refused, unless allowed.
        let Pick::Refused(why) = pick_reviewer(Some("Codex"), Some(CODEX), &installed, false)
        else {
            panic!("not refused");
        };
        assert!(why.starts_with("AI review is set to Codex, which built the code"));
        assert!(why.contains("the Flow tab of the project settings"));
        assert_eq!(
            pick_reviewer(Some("Codex"), Some(CODEX), &installed, true),
            codex
        );
        // No other agent: refused, or the builder when allowed.
        let only = &installed[..1];
        let Pick::Refused(why) = pick_reviewer(None, Some(CODEX), only, false) else {
            panic!("not refused");
        };
        assert!(why.starts_with("No agent but Codex, which built the code, is installed"));
        assert!(why.contains("the Flow tab of the project settings"));
        assert_eq!(pick_reviewer(None, Some(CODEX), only, true), codex);
        assert_eq!(pick_reviewer(None, None, &[], false), Pick::NoCli);
        // Built by Claude Code set as a command: the same agent.
        let by_claude = Some((
            "claude",
            "/usr/bin/claude --add-dir /d -- \"$(cat /d/p.md)\"",
        ));
        assert_eq!(pick_reviewer(None, by_claude, &installed, false), codex);
        let Pick::Refused(why) = pick_reviewer(Some("Claude Code"), by_claude, &installed, false)
        else {
            panic!("not refused");
        };
        assert!(why.starts_with("AI review is set to Claude Code, which built the code"));
        // Set as a command, the same program as the builder's.
        assert!(matches!(
            pick_reviewer(Some("codex --yes"), Some(CODEX), &installed, false),
            Pick::Refused(_)
        ));
    }

    #[test]
    fn findings_and_code_review_wait_at_their_gates() {
        use crate::feature::review_import::{AiReview, Finding};
        let finding = |state| Finding {
            state,
            ..Finding::default()
        };
        let mut f = feature("a", vec![repo("api", true)], 5);
        f.runs.insert(Stage::AiReview, run(None));
        f.review = Some(AiReview {
            findings: vec![
                finding(FindingState::Open),
                finding(FindingState::Open),
                finding(FindingState::Fix),
                finding(FindingState::Dismissed),
            ],
            ..AiReview::default()
        });
        // Read in only once the run is ready.
        assert_eq!(gate_of(&f, |_| None), None);
        f.runs.insert(Stage::AiReview, run(Some(500)));
        assert_eq!(
            gate_of(&f, |_| None),
            Some((Stage::AiReview, 500, GateKind::Findings { open: 2, fix: 1 }))
        );
        let review = f.review.as_mut().unwrap();
        review.findings[0].state = FindingState::Dismissed;
        review.findings[1].state = FindingState::Sent;
        assert_eq!(
            gate_of(&f, |_| None),
            Some((Stage::AiReview, 500, GateKind::Findings { open: 0, fix: 1 }))
        );
        f.review.as_mut().unwrap().findings[2].state = FindingState::Sent;
        assert_eq!(gate_of(&f, |_| None), None);
        let mut code = feature("b", vec![repo("api", true)], 6);
        assert_eq!(
            gate_of(&code, |_| None),
            Some((Stage::CodeReview, 2_000, GateKind::CodeReview))
        );
        code.marks.get_mut(&Stage::AiReview).unwrap().at = 3_000;
        assert_eq!(gate_of(&code, |_| None).map(|g| g.1), Some(3_000));
        // Manual test waits only while the brief has criteria.
        let testing = feature("c", vec![repo("api", true)], 7);
        assert_eq!(gate_of(&testing, |_| None), None);
        assert_eq!(gate_of(&testing, |_| Some((0, 0))), None);
        assert_eq!(
            gate_of(&testing, |_| Some((1, 2))),
            Some((
                Stage::ManualTest,
                2_000,
                GateKind::ManualTest {
                    passed: 1,
                    total: 2
                }
            ))
        );
        assert_eq!(
            approval(&testing, Stage::ManualTest, None, Path::new("")),
            Err("Mark Manual test passed from its page".into())
        );
    }

    #[test]
    fn an_agent_herdr_no_longer_sees_reads_as_exited_once_it_had_time_to_start() {
        let r = run(None);
        let line = |now| agent_line(&r, Stage::Plan, None, None, now);
        assert_eq!(line(1_010), "Claude Code working \u{b7} started just now");
        assert_eq!(
            line(1_120),
            "Claude Code failed \u{b7} it exited \u{b7} started 2m ago"
        );
        assert_eq!(
            agent_tab_label("claude", Stage::PlanReview),
            "claude \u{b7} Plan review"
        );
    }

    #[test]
    fn the_reviewer_line_says_it_reviews_then_reads() {
        let now = 1_000 + 120;
        let mut r = run(None);
        r.agent = "Codex".into();
        assert_eq!(
            agent_line(&r, Stage::AiReview, Some(AgentStatus::Working), None, now),
            "Codex working \u{b7} reviewing \u{b7} started 2m ago"
        );
        let mut checking = Watch::default();
        checking.check.begin((1, 1));
        assert_eq!(
            agent_line(&r, Stage::AiReview, None, Some(&checking.view()), now),
            "reading the findings"
        );
        r.phase = crate::feature::run::Phase::Gate { at: 1_100 };
        assert_eq!(
            agent_line(&r, Stage::AiReview, None, None, now),
            "done \u{b7} findings read"
        );
    }

    #[test]
    fn the_review_prompt_gets_its_file_and_the_diffs() {
        let f = feature("a", vec![repo("api", true)], 5);
        let mut v = vars(
            &f,
            &PerProject::all("Acme".to_owned()),
            Path::new("/data/a"),
            Stage::AiReview,
        );
        assert_eq!(v["artifact.path"], "/data/a/review.json");
        v.extend(crate::features::stages::review::review_vars(&f, None));
        let text = prompts::render_builtin("ai-review", &v).unwrap();
        assert!(text.contains("`git diff abc123...HEAD`"));
        assert!(text.contains("/data/a/brief.md") && text.contains("/data/a/plan.md"));
    }

    fn watch() -> Watch {
        Watch {
            n: 1,
            ..Watch::default()
        }
    }

    #[test]
    fn done_after_working_with_a_good_file_is_ready() {
        let t = Instant::now();
        let good = File::Good((5, 9));
        let mut w = watch();
        // Idle before it worked: still starting.
        assert_eq!(
            judge(&mut w, Some(AgentStatus::Idle), true, &good, PLAIN, t),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, Some(AgentStatus::Working), true, &good, PLAIN, t),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, Some(AgentStatus::Done), true, &good, PLAIN, t),
            Verdict::Ready((5, 9))
        );
    }

    #[test]
    fn done_without_a_good_file_is_nudged_once() {
        let t = Instant::now();
        let mut w = watch();
        w.agent.set_worked();
        let idle = Some(AgentStatus::Idle);
        judge(&mut w, idle, true, &File::Absent, PLAIN, t);
        let t = t + REST;
        assert_eq!(
            judge(&mut w, idle, true, &File::Absent, PLAIN, t),
            Verdict::Nudge { absent: true }
        );
        assert_eq!(
            judge(&mut w, idle, true, &File::Absent, NUDGED, t),
            Verdict::Wait
        );
        let t = t + REST;
        let bad = File::Bad((1, 1), vec!["no Outcome section".into()]);
        assert_eq!(
            judge(&mut w, idle, true, &bad, CHAT, t),
            Verdict::Nudge { absent: false }
        );
        assert_eq!(w.missing, vec!["no Outcome section".to_owned()]);
        // Just told, it still reads as done: it gets its rest to take it up.
        assert_eq!(judge(&mut w, idle, true, &bad, NUDGED, t), Verdict::Wait);
        // Told once, it may rest on a file still bad: that is for the user.
        assert_eq!(
            judge(&mut w, idle, true, &bad, NUDGED, t + REST),
            Verdict::StillBad
        );
        // A Discover chat without its brief yet is left to talk.
        assert_eq!(
            judge(&mut w, idle, true, &File::Absent, CHAT, t),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, idle, true, &File::Old, CHAT, t),
            Verdict::Wait
        );
    }

    /// A conflicts agent is through once its plan or questions are written,
    /// or, resolving, once the merge is committed.
    #[test]
    fn a_conflicts_agent_is_through_by_its_files_or_commit() {
        let dir = std::env::temp_dir().join(format!("gerdr-conflicts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = crate::feature::Resolving {
            at: 1,
            repos: vec![crate::feature::Taking {
                repo: "api".into(),
                onto: "origin/main".into(),
                onto_sha: "b".into(),
                before: "a".into(),
                files: vec!["a.rs".into()],
            }],
            agent: "claude".into(),
            pane: None,
            n: 7,
            planning: true,
            nudged: false,
        };
        assert!(!conflicts_done(&r, &dir, true), "a commit isn't a plan");
        std::fs::write(r.plan(&dir), "plan").unwrap();
        assert!(conflicts_done(&r, &dir, false));
        r.planning = false;
        assert!(!conflicts_done(&r, &dir, false), "a plan isn't a merge");
        assert!(conflicts_done(&r, &dir, true));
        std::fs::write(r.questions(&dir), "?").unwrap();
        assert!(conflicts_done(&r, &dir, false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_agent_resting_a_moment_before_its_prompt_is_not_nudged() {
        let t = Instant::now();
        let mut w = watch();
        let (idle, working) = (Some(AgentStatus::Idle), Some(AgentStatus::Working));
        let mut at = |status, since| judge(&mut w, status, true, &File::Absent, PLAIN, since);
        // Starting up, it reads as working, then at rest, then gets its prompt.
        assert_eq!(at(working, t), Verdict::Wait);
        assert_eq!(at(idle, t + REST / 2), Verdict::Wait);
        assert_eq!(at(working, t + REST), Verdict::Wait);
        // Rest starts over: only a rest that lasts counts.
        assert_eq!(at(idle, t + REST * 2), Verdict::Wait);
        assert_eq!(at(idle, t + REST * 3), Verdict::Nudge { absent: true });
    }

    #[test]
    fn an_agent_done_too_fast_to_be_seen_working_is_read_once_its_file_settles() {
        let t = Instant::now();
        let mut w = watch();
        let idle = Some(AgentStatus::Idle);
        let good = File::Good((5, 9));
        assert_eq!(judge(&mut w, idle, true, &good, PLAIN, t), Verdict::Wait);
        // Meanwhile gerdr, not the user, is what it waits on.
        assert!(w.reads() && !w.agent.worked());
        let line = agent_line(&run(None), Stage::Plan, idle, Some(&w.view()), 5_000);
        assert_eq!(line, "reading plan.md");
        // Read in, its file is the user's: gerdr reads no more.
        assert!(!gerdr_reads(Some(&w.view()), &run(Some(4_000))));
        assert_eq!(
            judge(&mut w, idle, true, &good, PLAIN, t + STABLE),
            Verdict::Ready((5, 9))
        );
    }

    #[test]
    fn an_unknown_agent_is_done_once_its_file_stays_good() {
        let t = Instant::now();
        let mut w = watch();
        let good = File::Good((5, 9));
        assert_eq!(judge(&mut w, None, true, &good, PLAIN, t), Verdict::Wait);
        assert_eq!(
            judge(&mut w, None, true, &good, PLAIN, t + STABLE / 2),
            Verdict::Wait
        );
        // It changed: the wait starts again.
        let newer = File::Good((6, 9));
        assert_eq!(
            judge(&mut w, None, true, &newer, PLAIN, t + STABLE),
            Verdict::Wait
        );
        assert_eq!(
            judge(
                &mut w,
                Some(AgentStatus::Unknown),
                true,
                &newer,
                PLAIN,
                t + STABLE * 2
            ),
            Verdict::Ready((6, 9))
        );
    }

    #[test]
    fn a_gone_pane_ends_the_run() {
        let t = Instant::now();
        let mut w = watch();
        assert_eq!(
            judge(&mut w, None, false, &File::Absent, PLAIN, t),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, None, false, &File::Absent, PLAIN, t + STABLE),
            Verdict::Gone
        );
        let mut w = watch();
        let good = File::Good((1, 2));
        judge(&mut w, None, false, &good, PLAIN, t);
        assert_eq!(
            judge(&mut w, None, false, &good, PLAIN, t + STABLE),
            Verdict::Ready((1, 2))
        );
    }

    #[test]
    fn an_agent_stands_as_whose_turn_it_is() {
        let idle = Some(AgentStatus::Idle);
        let stage = Stage::Discover;
        let now = 1_010;
        let standing = |run: &StageRun, status, now| agent_standing(run, stage, status, now);
        assert_eq!(standing(&run(None), idle, now), Standing::Yours);
        assert_eq!(
            agent_standing(&run(Some(1_100)), stage, idle, now),
            Standing::Done
        );
        let working = Some(AgentStatus::Working);
        assert_eq!(
            agent_standing(&run(None), stage, working, now),
            Standing::Working
        );
        let asks = Some(AgentStatus::Blocked);
        assert_eq!(
            agent_standing(&run(Some(1_100)), stage, asks, now),
            Standing::Yours
        );
        // herdr sees no agent: at work just after its start, then gone, its
        // word and its dot the same.
        assert_eq!(standing(&run(None), None, now), Standing::Working);
        let later = 1_000 + GONE_AFTER;
        assert_eq!(standing(&run(None), None, later), Standing::Failed);
        assert_eq!(
            agent_standing(&run(Some(1_005)), stage, None, later),
            Standing::Done
        );
        assert_eq!(
            agent_line(&run(Some(1_005)), stage, None, None, later),
            "Claude Code done \u{b7} it exited \u{b7} started just now"
        );
    }

    #[test]
    fn the_agent_line_says_where_it_stands() {
        let now = 1_000 + 180;
        let r = run(None);
        assert_eq!(
            agent_line(&r, Stage::Discover, Some(AgentStatus::Working), None, now),
            "Claude Code working \u{b7} started 3m ago"
        );
        assert_eq!(
            agent_line(
                &run(Some(1_100)),
                Stage::Discover,
                Some(AgentStatus::Idle),
                None,
                now
            ),
            "Claude Code done \u{b7} started 3m ago"
        );
        let mut nudged = r.clone();
        nudged.phase = crate::feature::run::Phase::Work { nudged: true };
        let w = Watch {
            missing: vec!["no Outcome section".into()],
            ..Watch::default()
        };
        assert_eq!(
            agent_line(&nudged, Stage::Discover, None, Some(&w.view()), now),
            "nudged: no Outcome section"
        );
        let mut closed = r;
        closed.pane = None;
        assert_eq!(
            agent_line(&closed, Stage::Plan, None, None, now),
            "Claude Code closed \u{b7} started 3m ago"
        );
    }

    #[test]
    fn prompts_render_for_the_feature() {
        let f = feature("a", vec![repo("api", true), repo("web", false)], 0);
        let v = vars(
            &f,
            &PerProject::all("Acme".to_owned()),
            Path::new("/data/a"),
            Stage::Plan,
        );
        assert_eq!(v["artifact.path"], "/data/a/plan.md");
        assert_eq!(v["brief.path"], "/data/a/brief.md");
        assert_eq!(v["multi_repo"], "yes");
        assert!(v["repos"].contains("- web: /work/.features/bulk/web (context only)"));
        let text = prompts::render_builtin("plan", &v).unwrap();
        assert!(text.contains("Feature a") && text.contains("Acme"));
        assert_eq!(Stage::AiReview.key(), "ai-review");
        // An own agent is told where the feature is and to wait.
        let mut v = v;
        v.insert("stage".into(), "Plan".into());
        let text = prompts::render_builtin("agent", &v).unwrap();
        assert!(
            text.contains("\u{201c}Feature a\u{201d} in project\nAcme"),
            "{text}"
        );
        assert!(text.contains("it is at\nPlan now") && text.contains("/data/a/brief.md"));
        assert!(text.contains("wait for the user") && !text.contains("{{"));
        assert_eq!(
            own_tab_label("Claude Code", 2, None),
            "Claude Code \u{b7} Agent 2"
        );
    }

    #[test]
    fn prompts_name_every_projects_folder_and_repositories() {
        let mut f = feature("a", vec![repo("api", true)], 0);
        f.multi = false;
        let mut ui = repo("ui", false);
        ui.project = Some("admin".into());
        ui.worktree = "/admin/.features/a/ui".into();
        f.repos.push(ui);
        f.links.push(feature::Link {
            project: "admin".into(),
            root: "/admin".into(),
            dir: "/admin/.features/a".into(),
            multi: false,
        });
        let mut names = PerProject::all("Acme".to_owned());
        names.links.insert("admin".into(), "Admin".into());
        let v = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        assert_eq!(v["multi_repo"], "yes");
        assert_eq!(
            v["projects"],
            "- Acme, home: /work/.features/a\n- Admin: /admin/.features/a"
        );
        assert_eq!(
            v["repos"],
            "- api (project Acme): /work/.features/bulk/api (changed by this feature)\n\
             - admin:ui (project Admin): /admin/.features/a/ui (context only)"
        );
        let text = prompts::render_builtin("plan", &v).unwrap();
        assert!(text.contains("/admin/.features/a") && text.contains("admin:ui"));
        // One project, one repository: as before.
        let one = feature("b", vec![repo("api", true)], 0);
        let v = vars(&one, &names, Path::new("/data/b"), Stage::Plan);
        assert_eq!((v["repos"].as_str(), v["projects"].as_str()), ("api", ""));
        assert_eq!(v["multi_repo"], "");
    }

    #[test]
    fn prompts_name_the_repositories_left_out_and_that_the_graph_lacks_them() {
        let dir = std::env::temp_dir().join(format!("gerdr-prompt-others-{}", std::process::id()));
        let (api, web) = (dir.join("api"), dir.join("web"));
        std::fs::create_dir_all(api.join(".git")).unwrap();
        std::fs::create_dir_all(web.join(".git")).unwrap();
        let mut f = feature("a", vec![repo("api", true)], 0);
        f.root = dir.clone();
        f.multi = true;
        let names = PerProject::all("Acme".to_owned());
        let v = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        assert_eq!(v["other_repos"], format!("- web: {}", web.display()));
        // Said to be there to read, only Cursor is let in: Claude would ask
        // to trust it each start.
        let data = Path::new("/data/a");
        assert_eq!(f.agent_dirs_for("claude", data), [data.to_path_buf()]);
        assert_eq!(
            f.agent_dirs_for("cursor-agent", data),
            [data.to_path_buf(), web.clone()]
        );
        let text = prompts::render_builtin("plan", &v).unwrap();
        assert!(text.contains(&v["other_repos"]));
        assert!(text.contains("Ctrl+Shift+L"));
        assert!(!text.contains("The graph doesn't hold them"));
        // With a graph: it says the graph doesn't hold them.
        std::fs::create_dir_all(api.join(graph::OUT_DIR)).unwrap();
        std::fs::write(graph::file(&api), "{}").unwrap();
        f.repos[0].main = api;
        let v = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        let text = prompts::render_builtin("plan", &v).unwrap();
        assert!(text.contains("The graph doesn't hold them"));
        assert!(text.contains("still being built"));
        // Every repository in: nothing to say.
        let web_repo = feature::Repo {
            main: web,
            ..repo("web", true)
        };
        f.repos.push(web_repo);
        let v = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        assert_eq!(v["other_repos"], "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prompts_name_context_repositories_and_no_longer_as_left_out() {
        let dir = std::env::temp_dir().join(format!("gerdr-prompt-context-{}", std::process::id()));
        let docs = dir.join("docs");
        std::fs::create_dir_all(docs.join(".git")).unwrap();
        let mut f = feature("a", vec![repo("api", true)], 0);
        f.root = dir.clone();
        f.multi = true;
        f.context.push(feature::ContextRepo {
            name: "docs".into(),
            main: docs.clone(),
            project: None,
        });
        let names = PerProject::all("Acme".to_owned());
        let v = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        assert_eq!(v["context_repos"], format!("- docs: {}", docs.display()));
        assert_eq!(v["other_repos"], "");
        let text = prompts::render_builtin("plan", &v).unwrap();
        assert!(text.contains(&v["context_repos"]));
        assert!(text.contains("Don't edit them"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prompts_name_the_code_graphs_of_projects_that_keep_them() {
        let dir = std::env::temp_dir().join(format!("gerdr-prompt-graph-{}", std::process::id()));
        let main = dir.join("api");
        std::fs::create_dir_all(main.join(graph::OUT_DIR)).unwrap();
        std::fs::write(graph::file(&main), "{}").unwrap();
        let mut f = feature("a", vec![repo("api", true)], 0);
        f.multi = false;
        let names = PerProject::all("Acme".to_owned());
        let without = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        assert_eq!(without["graphs"], "");
        let text = prompts::render_builtin("plan", &without).unwrap();
        assert!(!text.contains("graphify"));
        f.repos[0].main = main;
        let with = vars(&f, &names, Path::new("/data/a"), Stage::Plan);
        let file = graph::file(&f.dir);
        assert_eq!(with["graphs"], format!("- {}", file.display()));
        let text = prompts::render_builtin("plan", &with).unwrap();
        assert!(text.contains("graphify query"));
        assert!(text.contains(&format!("The graphs:\n\n{}\n", with["graphs"])));
        // Only Build changes code, so only Build keeps the graph up to date.
        assert!(!text.contains("graphify update"));
        let build = vars(&f, &names, Path::new("/data/a"), Stage::Build);
        let text = prompts::render_builtin("build", &build).unwrap();
        assert!(text.contains("Before each commit, run `graphify update .` once"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn build_and_plan_are_told_the_checks_and_others_are_not() {
        let f = feature("a", vec![repo("api", true)], 0);
        let names = PerProject::all("Acme".to_owned());
        let checks = [verify::Check {
            repo: "api".into(),
            dir: "/w/api".into(),
            command: "npm test".into(),
            own: false,
        }];
        let list = checks_list(&checks);
        assert_eq!(list, "- in /w/api: `npm test`");
        for (template, stage) in [("build", Stage::Build), ("plan", Stage::Plan)] {
            let mut v = vars(&f, &names, Path::new("/data/a"), stage);
            assert!(
                !prompts::render_builtin(template, &v)
                    .unwrap()
                    .contains("npm test")
            );
            v.insert("checks".into(), list.clone());
            assert!(
                prompts::render_builtin(template, &v)
                    .unwrap()
                    .contains(&list)
            );
        }
        let mut v = vars(&f, &names, Path::new("/data/a"), Stage::AiReview);
        v.insert("checks".into(), list);
        assert!(
            !prompts::render_builtin("ai-review", &v)
                .unwrap()
                .contains("npm test")
        );
    }

    #[test]
    fn a_stage_set_to_a_command_keeps_its_model_flag() {
        let command = "/usr/bin/claude --model sonnet";
        assert_eq!(
            pick_agent(Some(command), &[]),
            Some(("claude".to_owned(), command.to_owned()))
        );
        let line = feature::agents::command_line(command, Path::new("/d/p.md"), &[]);
        assert!(
            line.starts_with("/usr/bin/claude --model sonnet "),
            "{line}"
        );
    }

    #[test]
    fn a_build_agent_at_rest_with_a_blocked_line_is_blocked() {
        let t = Instant::now();
        let stamp = (1, 1);
        let blocked = File::Blocked(stamp, "no such table".into());
        let mut w = Watch::of(1);
        let idle = Some(AgentStatus::Idle);
        // Not worked yet: nothing is decided.
        assert_eq!(judge(&mut w, idle, true, &blocked, PLAIN, t), Verdict::Wait);
        let working = Some(AgentStatus::Working);
        assert_eq!(
            judge(&mut w, working, true, &blocked, PLAIN, t),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, idle, true, &blocked, PLAIN, t),
            Verdict::Blocked("no such table".into())
        );
    }

    #[test]
    fn a_blocked_build_waits_at_its_own_gate_not_the_milestone_one() {
        let mut f = feature("a", vec![repo("api", true)], 3);
        let mut run = self::run(None);
        run.phase = crate::feature::run::Phase::Milestone(Stop {
            done: 1,
            total: 3,
            at: 5,
        });
        f.runs.insert(Stage::Build, run.clone());
        assert!(matches!(
            gate_of(&f, |_| None),
            Some((Stage::Build, 5, GateKind::Milestone { .. }))
        ));
        run.phase = crate::feature::run::Phase::Blocked(feature::agents::Blocked {
            why: "no such table".into(),
            at: 9,
        });
        f.runs.insert(Stage::Build, run);
        assert_eq!(
            gate_of(&f, |_| None),
            Some((Stage::Build, 9, GateKind::Blocked))
        );
    }

    #[test]
    fn a_build_agent_done_after_some_milestones_stops() {
        let t = Instant::now();
        let partial = File::Partial((5, 9), 2, 4);
        let mut w = watch();
        let idle = Some(AgentStatus::Idle);
        // Not before it worked.
        assert_eq!(judge(&mut w, idle, true, &partial, PLAIN, t), Verdict::Wait);
        assert_eq!(
            judge(&mut w, Some(AgentStatus::Working), true, &partial, PLAIN, t),
            Verdict::Wait
        );
        let stop = Verdict::Stop { done: 2, total: 4 };
        assert_eq!(judge(&mut w, idle, true, &partial, PLAIN, t), stop);
        // A stop isn't a nudge, nudged before or not.
        assert_eq!(judge(&mut w, idle, true, &partial, NUDGED, t), stop);
        assert!(w.missing.is_empty());
        // herdr doesn't know it: once the log stays as it is.
        let mut w = watch();
        assert_eq!(judge(&mut w, None, true, &partial, PLAIN, t), Verdict::Wait);
        assert_eq!(
            judge(&mut w, None, true, &partial, PLAIN, t + STABLE),
            Verdict::Wait
        );
        assert_eq!(
            judge(&mut w, None, true, &partial, PLAIN, t + MILESTONE_QUIET),
            stop
        );
        // Its tab gone: stopped there too.
        let mut w = watch();
        judge(&mut w, None, false, &partial, PLAIN, t);
        assert_eq!(
            judge(&mut w, None, false, &partial, PLAIN, t + STABLE),
            stop
        );
    }

    #[test]
    fn a_fresh_agent_sent_its_prompt_still_goes_on_from_the_stop() {
        let waiting = Watch {
            went_on: Some(2),
            ..Watch::of(3)
        };
        let after = after_waiting(waiting).unwrap();
        assert_eq!((after.n, after.went_on), (3, Some(2)));
        assert!(after_waiting(Watch::of(3)).is_none());
    }

    #[test]
    fn an_unknown_agent_is_stopped_only_by_a_long_quiet_log() {
        let t = Instant::now();
        let mut w = Watch {
            went_on: Some(2),
            ..watch()
        };
        let partial = File::Partial((5, 9), 2, 4);
        judge(&mut w, None, true, &partial, PLAIN, t);
        assert_eq!(
            judge(&mut w, None, true, &partial, PLAIN, t + STABLE * 3),
            Verdict::Wait
        );
        // The next one ticked: quiet counts from there.
        let next = File::Partial((6, 9), 3, 4);
        judge(&mut w, None, true, &next, PLAIN, t + STABLE * 3);
        assert_eq!(
            judge(&mut w, None, true, &next, PLAIN, t + MILESTONE_QUIET),
            Verdict::Wait
        );
        assert_eq!(
            judge(
                &mut w,
                None,
                true,
                &next,
                PLAIN,
                t + STABLE * 3 + MILESTONE_QUIET
            ),
            Verdict::Stop { done: 3, total: 4 }
        );
        // herdr seeing it rest after working still stops it where it is.
        let mut w = worked(Watch {
            went_on: Some(2),
            ..watch()
        });
        assert_eq!(
            judge(&mut w, Some(AgentStatus::Idle), true, &partial, PLAIN, t),
            Verdict::Stop { done: 2, total: 4 }
        );
    }

    #[test]
    fn a_stopped_build_is_told_to_go_on_once_it_has_rested() {
        let t = Instant::now();
        let partial = File::Partial((5, 9), 2, 4);
        let stop = Verdict::Stop { done: 2, total: 4 };
        let at = |w: &mut Watch, status, now| judge(w, status, true, &partial, PLAIN, now);
        // herdr can't read it: the quiet log was its rest, on every tick.
        let mut w = watch();
        at(&mut w, None, t);
        for later in [MILESTONE_QUIET, MILESTONE_QUIET + STABLE] {
            assert_eq!(at(&mut w, None, t + later), stop);
            assert!(rested_enough(&mut w, false, None, t + later));
        }
        let unknown = Some(AgentStatus::Unknown);
        assert!(rested_enough(&mut w, false, unknown, t));
        // herdr sees it rest: `REST` from the first stop, whatever ticks between.
        let idle = Some(AgentStatus::Idle);
        let mut w = worked(Watch { ..watch() });
        assert_eq!(at(&mut w, idle, t), stop);
        assert!(!rested_enough(&mut w, false, idle, t));
        assert_eq!(at(&mut w, idle, t + REST), stop);
        assert!(rested_enough(&mut w, false, idle, t + REST));
        // One told to do a milestone and stop is through at once.
        assert!(rested_enough(&mut Watch::of(1), true, idle, t));
    }

    #[test]
    fn a_resting_build_goes_on_until_telling_it_gets_it_no_further() {
        let stop = Some(Stop {
            done: 2,
            total: 4,
            at: 5,
        });
        assert_eq!(at_rest(true, None, None, 1, 4), AtRest::GoOn);
        // More ticked since it was told: told again.
        assert_eq!(at_rest(true, None, Some(1), 2, 4), AtRest::GoOn);
        assert_eq!(at_rest(true, None, Some(2), 2, 4), AtRest::Gate);
        // Its tab gone, nothing can be told.
        assert_eq!(at_rest(false, None, None, 2, 4), AtRest::Gate);
        // The gate is open already; more ticked is news.
        assert_eq!(at_rest(true, stop, Some(2), 2, 4), AtRest::Waits);
        assert_eq!(at_rest(true, stop, Some(2), 3, 4), AtRest::GoOn);
    }

    #[test]
    fn only_another_milestone_is_a_new_stop() {
        let stop = |done, total| Stop { done, total, at: 5 };
        assert!(stop_is_new(None, 1, 3));
        assert!(!stop_is_new(Some(stop(1, 3)), 1, 3));
        assert!(stop_is_new(Some(stop(1, 3)), 2, 3));
        assert!(stop_is_new(Some(stop(1, 3)), 1, 4));
        assert_eq!(
            partial(Stage::Plan, "## Milestones\n- [x] a\n- [ ] b\n"),
            None
        );
    }

    #[test]
    fn gates_wait_for_reviews_milestones_failed_checks_and_fix_plans() {
        let mut review = feature("a", vec![repo("api", true)], 1);
        review.runs.insert(Stage::Plan, run(Some(400)));
        // Build's ready says it was marked done: no review.
        let mut built = feature("b", vec![repo("api", true)], 3);
        built.runs.insert(Stage::Build, run(Some(100)));
        let mut stopped = feature("c", vec![repo("api", true)], 3);
        let mut r = run(None);
        r.phase = crate::feature::run::Phase::Milestone(Stop {
            done: 2,
            total: 4,
            at: 300,
        });
        stopped.runs.insert(Stage::Build, r);
        let failed = |slug: &str| {
            let mut f = feature(slug, vec![repo("api", true)], 4);
            f.verify = Some(verify::VerifyRun {
                n: 4,
                started: 150,
                finished: Some(200),
                passed: Some(false),
                ..verify::VerifyRun::default()
            });
            f
        };
        // A fix plan holds Verify's gate until it can be read.
        let round = |phase, ready| FixRound {
            n: 1,
            what: "Verify failures".into(),
            input: "/d/a.md".into(),
            stage: Stage::Verify,
            phase,
            sent_back: 0,
            asked: 150,
            ready,
            stalled: None,
            give_back: Default::default(),
            items: Vec::new(),
            done: 0,
            ended: None,
            trail: Default::default(),
        };
        let mut planning = failed("f");
        planning.fix_round = Some(round(FixPhase::Planning, None));
        let mut ready = failed("g");
        ready.fix_round = Some(round(FixPhase::Ready, Some(400)));
        // Approved: its agent is at it, nothing waits for the user.
        let mut fixing = failed("h");
        fixing.fix_round = Some(round(FixPhase::Fixing, Some(400)));
        // Stopped with fixes left it waits for the user, saying so.
        let mut halted = fixing.clone();
        halted.fix_round.as_mut().unwrap().stalled = Some("it stopped".into());
        assert_eq!(
            gate_of(&halted, |_| None),
            Some((Stage::Verify, 400, GateKind::FixesStopped))
        );
        let all = BTreeMap::from([(
            "one".to_owned(),
            vec![review, built, stopped, failed("d"), planning, ready, fixing],
        )]);
        let gates = gates(&all, |_| None);
        let got: Vec<(&str, Stage, u64, GateKind)> = gates
            .iter()
            .map(|g| (g.slug.as_str(), g.stage, g.since, g.kind))
            .collect();
        assert_eq!(
            got,
            vec![
                ("d", Stage::Verify, 200, GateKind::VerifyFailed),
                (
                    "c",
                    Stage::Build,
                    300,
                    GateKind::Milestone { done: 2, total: 4 }
                ),
                ("a", Stage::Plan, 400, GateKind::Review),
                ("g", Stage::Verify, 400, GateKind::FixPlan),
            ]
        );
    }

    #[test]
    fn the_build_agent_line_says_milestones_checks_and_what_is_missing() {
        let now = 1_000 + 180;
        let mut r = run(None);
        let mut checking = Watch::default();
        checking.check.begin((1, 1));
        assert_eq!(
            agent_line(&r, Stage::Build, None, Some(&checking.view()), now),
            "checking the code"
        );
        let mut refused = Watch::default();
        refused
            .check
            .refuse((1, 1), "uncommitted changes in api".into());
        assert_eq!(
            agent_line(&r, Stage::Build, None, Some(&refused.view()), now),
            "not ready: uncommitted changes in api"
        );
        assert_eq!(
            agent_line(&r, Stage::Build, Some(AgentStatus::Idle), None, now),
            "Claude Code your turn \u{b7} it stopped before Build was done: tell it to go on \u{b7} started 3m ago"
        );
        // Marked done, or a fix round's to end (`as_read`): as it stands.
        r.phase = crate::feature::run::Phase::Gate { at: 1_100 };
        assert_eq!(
            agent_line(&r, Stage::Build, Some(AgentStatus::Idle), None, now),
            "Claude Code done \u{b7} started 3m ago"
        );
        assert_eq!(
            agent_standing(&r, Stage::Build, Some(AgentStatus::Idle), now),
            Standing::Done
        );
        r.phase = crate::feature::run::Phase::Milestone(Stop {
            done: 2,
            total: 4,
            at: 1_150,
        });
        assert_eq!(
            agent_line(&r, Stage::Build, None, Some(&checking.view()), now),
            "your turn \u{b7} stopped after milestone 2 of 4: let it go on"
        );
    }

    #[test]
    fn the_build_prompt_gets_the_plan_evidence_and_branch() {
        let f = feature("a", vec![repo("api", true)], 3);
        let v = vars(
            &f,
            &PerProject::all("Acme".to_owned()),
            Path::new("/data/a"),
            Stage::Build,
        );
        assert_eq!(v["artifact.path"], "/data/a/build.md");
        assert_eq!(v["plan.path"], "/data/a/plan.md");
        assert_eq!(v["evidence.path"], "/data/a/evidence.md");
        assert_eq!(v["branch"], "feature/a");
        let text = prompts::render_builtin("build", &v).unwrap();
        assert!(text.contains("Feature a") && !text.contains("npm test"));
        let line = prompts::render_builtin("continue", &v).unwrap();
        assert!(line.contains("/data/a/build.md") && !line.trim().contains('\n'));
    }

    fn claude_and_cursor() -> [CliAgent; 2] {
        [
            agent("Claude Code", "claude"),
            agent("Cursor", "cursor-agent"),
        ]
    }

    fn with_agents(entries: &[(Stage, &str)]) -> Workflow {
        Workflow {
            agents: entries.iter().map(|(s, a)| (*s, (*a).to_owned())).collect(),
            ..Workflow::default()
        }
    }

    fn who(pick: Pick) -> String {
        match pick {
            Pick::Agent(name, _) => name,
            other => panic!("{other:?}"),
        }
    }

    fn lit(chips: &[AgentChip]) -> Vec<&str> {
        let on = chips.iter().filter(|c| c.lit);
        on.map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn a_pick_beats_the_project_file_which_beats_the_first_installed() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 0);
        let plan = Stage::Plan;
        assert_eq!(who(stage_pick(&f, plan, None, &installed)), "Claude Code");
        let set = with_agents(&[(plan, "Cursor")]);
        assert_eq!(who(stage_pick(&f, plan, Some(&set), &installed)), "Cursor");
        f.stage_agents.insert(plan, "Claude Code".into());
        let picked = stage_pick(&f, plan, Some(&set), &installed);
        assert_eq!(who(picked), "Claude Code");
    }

    #[test]
    fn a_pick_since_uninstalled_warns_and_runs_no_command() {
        let installed = [agent("Claude Code", "claude")];
        let mut f = feature("a", vec![repo("r", true)], 0);
        f.stage_agents.insert(Stage::Plan, "Cursor".into());
        let Pick::Refused(why) = stage_pick(&f, Stage::Plan, None, &installed) else {
            panic!("a name isn't a command");
        };
        assert!(
            why.contains("Cursor") && why.contains("isn't installed"),
            "{why}"
        );
        let chips = stage_chips(&f, Stage::Plan, None, &installed);
        assert!(lit(&chips).is_empty(), "{chips:?}");
    }

    #[test]
    fn the_chips_offer_claude_and_cursor_and_light_who_starts() {
        let mut installed = claude_and_cursor().to_vec();
        installed.insert(0, agent("Codex", "codex"));
        let mut f = feature("a", vec![repo("r", true)], 0);
        let names =
            |chips: &[AgentChip]| -> Vec<String> { chips.iter().map(|c| c.name.clone()).collect() };
        // Codex comes first of the commands, so it is who would start.
        let chips = stage_chips(&f, Stage::Build, None, &installed);
        assert_eq!(names(&chips), ["Claude Code", "Cursor", "Codex"]);
        assert_eq!(lit(&chips), ["Codex"]);
        f.stage_agents.insert(Stage::Build, "Cursor".into());
        let chips = stage_chips(&f, Stage::Build, None, &installed);
        assert_eq!(lit(&chips), ["Cursor"]);
    }

    #[test]
    fn a_pick_of_t3_code_from_before_goes_to_the_default_agent() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 0);
        let claude = Pick::Agent("Claude Code".into(), "claude".into());
        f.stage_agents.insert(Stage::Plan, "T3 Code".into());
        assert_eq!(stage_pick(&f, Stage::Plan, None, &installed), claude);
        // Built in it, fixes go to the default agent too.
        let run = StageRun {
            agent: "T3 Code".into(),
            base: "t3".into(),
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, run);
        assert_eq!(stage_pick(&f, Stage::Build, None, &installed), claude);
    }

    #[test]
    fn the_project_files_own_command_gets_a_chip_of_its_own() {
        let installed = claude_and_cursor();
        let f = feature("a", vec![repo("r", true)], 0);
        let set = with_agents(&[(Stage::Plan, "opencode --prompt")]);
        let chips = stage_chips(&f, Stage::Plan, Some(&set), &installed);
        assert_eq!(chips.len(), 3);
        assert_eq!(lit(&chips), ["opencode"]);
    }

    #[test]
    fn the_project_files_claude_is_the_installed_claude_codes_chip() {
        let installed = claude_and_cursor();
        let f = feature("a", vec![repo("r", true)], 0);
        let set = with_agents(&[(Stage::Plan, "/usr/bin/claude")]);
        let chips = stage_chips(&f, Stage::Plan, Some(&set), &installed);
        let names: Vec<&str> = chips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Claude Code", "Cursor"]);
        assert_eq!(lit(&chips), ["Claude Code"]);
    }

    #[test]
    fn a_stages_model_is_offered_for_an_agent_gerdr_can_tell_and_kept_per_agent() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 0);
        let slot = |f: &Feature| stage_slot(f, Stage::Plan, None, &installed, PickKind::Model);
        let lit = |f: &Feature| who(stage_pick(f, Stage::Plan, None, &installed));
        assert_eq!(slot(&f).expect("a slot").picked, None);
        let agent = lit(&f);
        (f.stage_models.entry(Stage::Plan).or_default()).insert(agent.clone(), "opus".into());
        assert_eq!(slot(&f).expect("a slot").picked.as_deref(), Some("opus"));
        // Another agent has none of its own yet, and the first keeps its own.
        let other = match agent.as_str() {
            "Cursor" => "Claude Code",
            _ => "Cursor",
        };
        f.stage_agents.insert(Stage::Plan, other.into());
        assert_eq!(lit(&f), other);
        assert_eq!(slot(&f).expect("a slot").picked, None);
        f.stage_agents.insert(Stage::Plan, agent);
        assert_eq!(slot(&f).expect("a slot").picked.as_deref(), Some("opus"));
        // A picked model is no model of another stage.
        assert_eq!(
            stage_slot(&f, Stage::Build, None, &installed, PickKind::Model).map(|s| s.picked),
            Some(None)
        );
        // A CLI gerdr knows no flag of, or a stage no agent runs: no button.
        let set = with_agents(&[(Stage::Plan, "opencode --prompt")]);
        f.stage_agents.clear();
        assert_eq!(
            stage_slot(&f, Stage::Plan, Some(&set), &installed, PickKind::Model),
            None
        );
        assert_eq!(
            stage_slot(&f, Stage::Verify, None, &installed, PickKind::Model),
            None
        );
        // Nor on a stage that is done.
        let f = feature("b", vec![repo("r", true)], 3);
        assert_eq!(
            stage_slot(&f, Stage::Discover, None, &installed, PickKind::Model),
            None
        );
    }

    #[test]
    fn a_stages_effort_is_offered_for_claude_alone_and_goes_on_its_command() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 0);
        f.stage_agents.insert(Stage::Plan, "Claude Code".into());
        let slot = |f: &Feature| stage_slot(f, Stage::Plan, None, &installed, PickKind::Effort);
        assert_eq!(slot(&f).expect("a slot").picked, None);
        assert_eq!(
            with_picks(&f, Stage::Plan, "Claude Code", "claude"),
            "claude"
        );
        (f.stage_models.entry(Stage::Plan).or_default())
            .insert("Claude Code".into(), "opus".into());
        (f.stage_efforts.entry(Stage::Plan).or_default())
            .insert("Claude Code".into(), "max".into());
        assert_eq!(slot(&f).expect("a slot").picked.as_deref(), Some("max"));
        assert_eq!(
            with_picks(&f, Stage::Plan, "Claude Code", "claude"),
            "claude --model opus --effort max"
        );
        // Cursor's effort is in its model's name: no button.
        f.stage_agents.insert(Stage::Plan, "Cursor".into());
        assert_eq!(slot(&f), None);
        assert!(stage_slot(&f, Stage::Plan, None, &installed, PickKind::Model).is_some());
    }

    #[test]
    fn a_new_feature_starts_each_stage_on_gerdrs_effort_until_one_is_picked() {
        let mut f = feature("a", vec![repo("r", true)], 0);
        f.effort_defaults = true;
        let effort =
            |f: &Feature, stage| picked(f, stage, "Claude Code", "claude", PickKind::Effort);
        assert_eq!(effort(&f, Stage::Plan).as_deref(), Some("medium"));
        assert_eq!(effort(&f, Stage::AiReview).as_deref(), Some("high"));
        assert_eq!(effort(&f, Stage::Build).as_deref(), Some("medium"));
        assert_eq!(
            with_picks(&f, Stage::PlanReview, "Claude Code", "claude"),
            "claude --effort high"
        );
        // Picked back to the agent's own: none, over gerdr's.
        (f.stage_efforts.entry(Stage::Plan).or_default()).insert("Claude Code".into(), "".into());
        assert_eq!(effort(&f, Stage::Plan), None);
        // Cursor takes none from gerdr.
        assert_eq!(
            picked(
                &f,
                Stage::AiReview,
                "Cursor",
                "cursor-agent",
                PickKind::Effort
            ),
            None
        );
        // A feature from before keeps its agents' own.
        f.effort_defaults = false;
        assert_eq!(effort(&f, Stage::AiReview), None);
    }

    #[test]
    fn a_stage_pick_of_either_kind_is_put_the_same_way() {
        for kind in [PickKind::Model, PickKind::Effort] {
            let mut f = feature("a", vec![repo("r", true)], 0);
            let of = |f: &Feature| kind.of(f).clone();
            put_pick(
                &mut f,
                Stage::Plan,
                "Claude Code",
                kind,
                Some("high".into()),
            );
            assert_eq!(
                picked_in(&of(&f), Stage::Plan, "claude code").as_deref(),
                Some("high")
            );
            // Another spelling of the agent's name replaces its pick.
            put_pick(&mut f, Stage::Plan, "claude code", kind, Some("low".into()));
            assert_eq!(of(&f)[&Stage::Plan].len(), 1, "{kind:?}");
            assert_eq!(of(&f)[&Stage::Plan]["claude code"], "low");
            // Its own default again: the stage's empty map is dropped.
            put_pick(&mut f, Stage::Plan, "Claude Code", kind, None);
            assert!(of(&f).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn an_effort_picked_back_to_the_agents_own_is_kept_over_gerdrs_default() {
        let mut f = feature("a", vec![repo("r", true)], 0);
        f.effort_defaults = true;
        let effort =
            |f: &Feature| picked(f, Stage::Plan, "Claude Code", "claude", PickKind::Effort);
        assert_eq!(effort(&f).as_deref(), Some("medium"));
        put_pick(&mut f, Stage::Plan, "Claude Code", PickKind::Effort, None);
        assert_eq!(f.stage_efforts[&Stage::Plan]["Claude Code"], "");
        assert_eq!(effort(&f), None);
        // A model back to its own leaves nothing.
        put_pick(&mut f, Stage::Plan, "Claude Code", PickKind::Model, None);
        assert!(f.stage_models.is_empty());
    }

    #[test]
    fn only_stages_still_ahead_with_an_agent_have_chips() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 3);
        assert!(stage_chips(&f, Stage::Discover, None, &installed).is_empty());
        assert_eq!(stage_chips(&f, Stage::Build, None, &installed).len(), 2);
        assert_eq!(stage_chips(&f, Stage::AiReview, None, &installed).len(), 2);
        assert!(stage_chips(&f, Stage::Verify, None, &installed).is_empty());
        f.status = Status::Abandoned;
        assert!(stage_chips(&f, Stage::Build, None, &installed).is_empty());
    }

    #[test]
    fn fixes_and_reviews_after_done_can_still_pick_their_agent() {
        let installed = claude_and_cursor();
        // Build, Verify and AI review done: fixes still go to Build, AI
        // review runs again after them, Ship's agent is ahead.
        let f = feature("a", vec![repo("r", true)], 6);
        assert_eq!(stage_chips(&f, Stage::Build, None, &installed).len(), 2);
        assert!(stage_slot(&f, Stage::Build, None, &installed, PickKind::Model).is_some());
        assert_eq!(stage_chips(&f, Stage::AiReview, None, &installed).len(), 2);
        assert_eq!(stage_chips(&f, Stage::Ship, None, &installed).len(), 2);
        assert!(stage_chips(&f, Stage::Plan, None, &installed).is_empty());
        assert!(stage_chips(&f, Stage::Verify, None, &installed).is_empty());
    }

    #[test]
    fn a_pull_request_review_picks_its_fixer_and_reviewer() {
        let installed = claude_and_cursor();
        let pull = |mine| feature::pr::PullRef {
            number: 12,
            mine,
            ..Default::default()
        };
        // Someone else's: its fixes are comments, so no fixer to pick.
        let mut f = feature("pr-12", vec![repo("r", true)], 4);
        f.kind = feature::Kind::PrReview(vec![pull(false)]);
        assert!(stage_chips(&f, Stage::Build, None, &installed).is_empty());
        assert!(stage_chips(&f, Stage::Ship, None, &installed).is_empty());
        assert_eq!(
            lit(&stage_chips(&f, Stage::AiReview, None, &installed)).len(),
            1
        );
        // The user's own: Build never ran, its default is lit and can change.
        f.kind = feature::Kind::PrReview(vec![pull(true)]);
        let chips = stage_chips(&f, Stage::Build, None, &installed);
        assert_eq!(lit(&chips), ["Claude Code"]);
        assert!(chips.iter().all(|c| !c.off), "{chips:?}");
        f.stage_agents.insert(Stage::Build, "Cursor".into());
        assert_eq!(
            who(stage_pick(&f, Stage::Build, None, &installed)),
            "Cursor"
        );
    }

    #[test]
    fn fixes_go_to_the_agent_that_built_until_another_is_picked() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 6);
        let run = StageRun {
            agent: "Cursor".into(),
            base: "cursor-agent".into(),
            command: "cursor-agent -- go".into(),
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, run);
        // The project's default is Claude Code, but Cursor built it.
        assert_eq!(
            who(stage_pick(&f, Stage::Build, None, &installed)),
            "Cursor"
        );
        let chips = stage_chips(&f, Stage::Build, None, &installed);
        assert_eq!(lit(&chips), ["Cursor"]);
        // Ship follows the fixer.
        assert_eq!(who(stage_pick(&f, Stage::Ship, None, &installed)), "Cursor");
        f.stage_agents.insert(Stage::Ship, "Claude Code".into());
        assert_eq!(
            who(stage_pick(&f, Stage::Ship, None, &installed)),
            "Claude Code"
        );
        // Built in T3 Code, from before, Ship's unpicked agent is the
        // default one.
        f.stage_agents.clear();
        let run = StageRun {
            agent: "T3 Code".into(),
            base: "t3".into(),
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, run);
        assert_eq!(
            who(stage_pick(&f, Stage::Ship, None, &installed)),
            "Claude Code"
        );
        let ship = stage_chips(&f, Stage::Ship, None, &installed);
        assert_eq!(lit(&ship), ["Claude Code"]);
    }

    #[test]
    fn the_builder_can_review_only_when_the_project_allows_it() {
        let installed = claude_and_cursor();
        let mut f = feature("a", vec![repo("r", true)], 0);
        // Build hasn't run: who it will start counts.
        f.stage_agents.insert(Stage::Build, "Cursor".into());
        let chips = stage_chips(&f, Stage::AiReview, None, &installed);
        assert_eq!(
            chips.iter().map(|c| c.off).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(lit(&chips), ["Claude Code"]);
        // Its run counts over any pick.
        let run = StageRun {
            agent: "Claude Code".into(),
            command: "claude --add-dir /d -- \"$(cat /d/p.md)\"".into(),
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, run);
        let chips = stage_chips(&f, Stage::AiReview, None, &installed);
        assert_eq!(
            chips.iter().map(|c| c.off).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(lit(&chips), ["Cursor"]);
        // Picked before Build ran, then refused at the start.
        f.stage_agents.insert(Stage::AiReview, "Claude Code".into());
        let refused = stage_pick(&f, Stage::AiReview, None, &installed);
        assert!(matches!(refused, Pick::Refused(_)), "{refused:?}");
        let allowed = Workflow {
            allow_same_reviewer: true,
            ..Workflow::default()
        };
        let chips = stage_chips(&f, Stage::AiReview, Some(&allowed), &installed);
        assert!(chips.iter().all(|c| !c.off), "{chips:?}");
        let picked = stage_pick(&f, Stage::AiReview, Some(&allowed), &installed);
        assert_eq!(who(picked), "Claude Code");
    }

    #[test]
    fn the_next_chip_skips_the_lit_and_the_off_and_goes_round() {
        let chip = |name: &str, lit, off| AgentChip {
            icon: AgentIcon::from_agent(name),
            name: name.into(),
            lit,
            off,
        };
        let name = |chips: &[AgentChip]| next_chip(chips).map(|c| c.name.clone());
        let two = [chip("a", true, false), chip("b", false, false)];
        assert_eq!(name(&two).as_deref(), Some("b"));
        let back = [chip("a", false, false), chip("b", true, false)];
        assert_eq!(name(&back).as_deref(), Some("a"));
        let none = [chip("a", true, false), chip("b", false, true)];
        assert_eq!(name(&none), None);
        let unlit = [chip("a", false, true), chip("b", false, false)];
        assert_eq!(name(&unlit).as_deref(), Some("b"));
        assert_eq!(next_chip(&[]), None);
    }

    #[test]
    fn features_keep_a_waiting_watch_only_with_where_it_went_on() {
        let mut jobs = crate::features::FeatureJobs::default();
        let key = ("p".to_owned(), "s".to_owned(), Stage::Build);
        jobs.watch_its_work("p", "s", Stage::Build);
        assert!(jobs.agents.is_empty());
        jobs.agents.insert(key.clone(), Watch::of(3));
        jobs.watch_its_work("p", "s", Stage::Build);
        assert!(jobs.agents.is_empty(), "nothing worth keeping");
        let waiting = worked(Watch {
            went_on: Some(2),
            ..Watch::of(3)
        });
        jobs.agents.insert(key.clone(), waiting);
        jobs.watch_its_work("p", "s", Stage::Build);
        let watch = &jobs.agents[&key];
        assert_eq!(
            (watch.n, watch.went_on, watch.agent.worked()),
            (3, Some(2), false)
        );
    }
}
