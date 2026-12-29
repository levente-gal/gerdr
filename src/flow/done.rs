//! What the flow daemon's work off the thread came to. The desktop's own
//! work comes back as `features::Done`: each side takes only its own.

use std::path::PathBuf;

use crate::feature::{
    self, Feature, Pr, ShipStep, Stage, graph,
    layout::{self, Created, Root},
    patch::Reading,
    ship::{self, Action, Probe},
};

use crate::features::*;

/// What the flow daemon's work off the thread came to.
pub(crate) enum Done {
    /// An issue's text was read and, on the team's tracker, the issue
    /// taken, to start a feature from (see `from_issue`); or not.
    IssueTaken {
        project: String,
        /// The slug its Starting page has for now.
        slug: String,
        from: Option<PathBuf>,
        issue: Box<crate::inbox::issues::Issue>,
        result: Result<
            (
                crate::inbox::tracker::Text,
                Option<crate::inbox::tracker::Before>,
            ),
            String,
        >,
    },
    /// An issue taken for a start that ended went back, or not.
    GivenBack {
        key: String,
        result: Result<(), String>,
    },
    /// What a stopped or discarded start made was taken down, `all` of it
    /// or the log says what stayed.
    Undone {
        project: String,
        slug: String,
        all: bool,
    },
    /// A GitHub round of a project read what it reads (ADR 0033).
    Github(Box<crate::flow::github::Round>),
    /// A pull request's review was submitted to GitHub, or not.
    ReviewPosted {
        project: String,
        slug: String,
        results: Vec<(
            u64,
            Result<Box<crate::features::shipping::pr_post::Submitted>, String>,
        )>,
    },
    /// A pull request's failed runs were asked to run again on GitHub:
    /// how many went, and why the others didn't.
    CiRerun {
        project: String,
        slug: String,
        number: String,
        ran: usize,
        failed: Vec<String>,
    },
    /// A pull request's review moved to its new head, or not.
    PrMoved {
        project: String,
        slug: String,
        results: Vec<(String, Result<feature::layout::MovedPr, String>)>,
    },
    /// Pull requests were added to a review, or not; `drops` go next.
    ReviewAdded {
        project: String,
        slug: String,
        drops: Vec<String>,
        result: Result<Box<crate::features::pr::review::Added>, String>,
    },
    /// A pull request's review was made, or not (see `pr_review`).
    PrReview {
        project: String,
        slug: String,
        numbers: String,
        result: Result<Box<(Feature, Vec<PathBuf>)>, String>,
    },
    /// Asking the machine a feature came from to take it back ended.
    HandBack {
        project: String,
        slug: String,
        result: Result<(), String>,
    },
    /// What was asked of a sandbox another machine's gerdr writes of ended.
    SandboxAsked {
        project: String,
        slug: String,
        result: Result<crate::machines::remote_sandbox::StopAfar, String>,
    },
    /// Starting a feature's sandbox ended; `stopped`: because it was asked to.
    Sandbox {
        project: String,
        slug: String,
        run: feature::sandbox_run::SandboxRun,
        /// It opened its terminals on the machine it runs on: those it couldn't.
        opened: Option<Vec<String>>,
        stopped: bool,
    },
    /// Stopping a feature's sandbox ended.
    SandboxStopped {
        project: String,
        slug: String,
        what: crate::features::stages::gerdr_sandbox::StopFor,
        result: Result<(), String>,
    },
    /// A shell inside a sandbox on another machine opened there, as that
    /// machine's pane; or why not.
    SandboxShellThere {
        project: String,
        slug: String,
        result: Result<String, String>,
    },
    Created {
        project: String,
        title: String,
        slug: String,
        root: Root,
        result: Result<(Created, Vec<(feature::Link, Created)>), String>,
    },
    /// A build of feature `slug`'s code graphs ended.
    Graphed {
        project: String,
        slug: String,
        title: String,
        folders: Vec<graph::Folder>,
        built: graph::Built,
    },
    /// Projects linked to open feature `slug`, or not.
    Linked {
        project: String,
        slug: String,
        names: Vec<String>,
        result: Result<layout::MoreLinked, String>,
    },
    Touched {
        project: String,
        slug: String,
        repo: String,
        result: Result<feature::Repo, String>,
    },
    Removed {
        project: String,
        slug: String,
        abandon: bool,
        result: Result<(), String>,
        /// Its worktrees' commits before they went, and its workspace's
        /// tabs: what restoring them takes.
        heads: Vec<feature::KeptHead>,
        tabs: Vec<serde_json::Value>,
        /// What `workflow.cleanup` failed at, a line each.
        cleanup: Vec<String>,
        /// Its sandbox ran before it stopped for the removal.
        sandbox_ran: bool,
    },
    /// Restoring feature `slug`'s worktrees, removed after it shipped, ended.
    WorktreesRestored {
        project: String,
        slug: String,
        result: Result<(), String>,
    },
    /// Repositories taken out of feature `slug`, or not: per `Repo::key`.
    ReposRemoved {
        project: String,
        slug: String,
        results: Vec<(String, Result<(), String>)>,
        to_context: bool,
    },
    Probed {
        project: String,
        slug: String,
        probe: Box<Probe>,
    },
    /// The patch-id read to mark `stage` done.
    Read {
        project: String,
        slug: String,
        stage: Stage,
        result: Result<Reading, String>,
    },
    /// The code read once run `n` of the `stage` agent was done, its file
    /// at `stamp` (see `Gerdr::code_checked`).
    Checked {
        project: String,
        slug: String,
        stage: Stage,
        n: u32,
        stamp: crate::features::stages::agents::Stamp,
        result: Result<crate::features::stages::code_check::Read, String>,
    },
    /// The code and `review.json` read once run `n` of the AI review
    /// agent was done, its file at `stamp` (see `feature_review`).
    PlanReviewBaseline {
        project: String,
        slug: String,
        /// The code's patch-id as a plan review's agent starts.
        result: Result<String, String>,
    },
    /// What changed since the last AI review, read before its agent starts
    /// (see `Gerdr::review_scope`).
    ReviewScope {
        project: String,
        slug: String,
        title: String,
        /// AI review's last run then: one started meanwhile has it.
        n: Option<u32>,
        result: Result<crate::feature::review_import::SinceReview, String>,
    },
    Shipped {
        project: String,
        slug: String,
        /// The patch-id the Ship check was on.
        patch: Option<String>,
        /// The squash steps, to run once the code is found unchanged:
        /// then done once merged, not now.
        squash: Vec<Action>,
        /// The squash's commit message, as the user left it.
        message: String,
        /// The repositories whose branch the steps push.
        pushed: Vec<String>,
        /// Each step that ran, however it ended, and the decision records
        /// renamed before a push (`ship::Ran`).
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    },
    /// Taking a base into a feature's branch ended.
    BaseUpdated {
        project: String,
        slug: String,
        results: Vec<Result<(feature::BaseUpdate, Option<String>), String>>,
    },
    /// A repository's base moved on to origin's, by that many commits, or
    /// didn't (see `ship::pull_base`).
    BasePulled {
        project: String,
        slug: String,
        repo: String,
        result: Result<usize, String>,
    },
    /// The merges for an agent to resolve began, or the plan of them is to
    /// be written: each repository's that did, and why the rest didn't.
    ConflictsBegun {
        project: String,
        slug: String,
        planning: bool,
        begun: Vec<(String, ship::MergeBegun)>,
        failed: Option<String>,
    },
    /// The merges an agent resolved were stopped: the repositories whose
    /// merge was committed already; or why not.
    ResolvingStopped {
        project: String,
        slug: String,
        result: Result<Vec<String>, String>,
    },
    /// Undoing steps shipping ran ended: those undone, and why it stopped.
    ShipUndone {
        project: String,
        slug: String,
        undone: Vec<(String, ShipStep)>,
        failed: Option<String>,
    },
    /// A feature's squash ran (`ship::squash`): its `squash` steps, and
    /// how far it went.
    Squashed {
        project: String,
        slug: String,
        squash: Vec<Action>,
        /// The commit message, kept for the next try when it fails.
        message: String,
        done: crate::feature::ship::Squashed,
    },
    /// The bases a merged feature ticked to push, each by its
    /// `Repo::key`, its name and how it went.
    BasesPushed {
        project: String,
        slug: String,
        results: Vec<(String, String, Result<String, String>)>,
        /// They are what finishes Ship: what follows it runs after.
        finishing: bool,
    },
    /// What putting a shipped feature's memory into the home folder did
    /// (`feature::memory::apply`).
    MemoryKept {
        project: String,
        slug: String,
        result: Result<Option<String>, String>,
    },
    /// What removing a shipped feature's worktrees loses, as ticked.
    ShippedLosses {
        project: String,
        slug: String,
        losses: Vec<String>,
    },
    /// Work under way waits for `what` ("waiting for a fetch"); "" once it
    /// goes on.
    Waiting {
        project: String,
        slug: String,
        job: Job,
        what: String,
    },
    /// Work under way says what it does now, for the tasks panel.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    Progress {
        project: String,
        slug: String,
        job: Job,
        what: String,
    },
    /// The setup of feature `slug`'s worktrees ended.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    SetUp {
        project: String,
        slug: String,
        report: feature::setup::Report,
    },
    /// A setup on this machine runs this command now.
    SetupCommand {
        project: String,
        slug: String,
        command: feature::sandbox_run::Proc,
    },
    /// A setup on another machine has this terminal there.
    SetupPane {
        project: String,
        slug: String,
        pane: String,
    },
    /// The terminals of run `n` of feature `slug`'s checks on another machine
    /// were told to run: each one's qualified pane, or why it has none.
    ChecksOpened {
        project: String,
        slug: String,
        n: u32,
        panes: Vec<(usize, Result<String, String>)>,
    },
    /// The code run `n` of feature `slug`'s checks is to run on was read.
    ChecksBegun {
        project: String,
        slug: String,
        n: u32,
        begun: feature::verify::Begun,
    },
    /// Check `index` of run `n` of feature `slug` ended.
    CheckEnded {
        project: String,
        slug: String,
        n: u32,
        index: usize,
        outcome: feature::verify::Outcome,
    },
    /// Check `index` of run `n` of feature `slug` has to wait, or started.
    CheckTurn {
        project: String,
        slug: String,
        n: u32,
        index: usize,
        turn: feature::verify::Turn,
    },
    /// Verify's checks of feature `slug` ran: run `n`.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    Verified {
        project: String,
        slug: String,
        n: u32,
        evidence: feature::verify::Evidence,
    },
    /// What the AI work's thread came to.
    AiWork(crate::ai_work::Report),
}
