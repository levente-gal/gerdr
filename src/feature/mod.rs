//! Features: a unit of work gerdr takes through nine stages, from a chat
//! about what to build to shipping it, each in its own git worktrees.
//!
//! A feature lives in two places:
//!
//! - its record, `feature.json`, and later its stage files (brief, plan,
//!   evidence), in gerdr's data folder:
//!   `~/.local/share/gerdr/features/<project>/<slug>/` (see `store`);
//! - its code, in a folder beside the project's repositories:
//!   `<root>/.features/<slug>/`, kept out of git (see `layout`). In a
//!   single repository that folder is the feature's worktree. Over several
//!   repositories it holds one worktree per repository, named like the
//!   repository: the ones the feature changes ("touched") on branch
//!   `feature/<slug>`, the others detached at their base, as context.
//!
//! Stages are manual ticks for now: the user marks one done in the feature
//! panel and gerdr records when. Later increments run the stages' agents
//! and checks, and fill the ticks themselves; the record keeps its shape.
//!
//! The ticks from Build on are bound to the code they were given on: the
//! feature's patch-id (see `patch`). When the code changes, those ticks no
//! longer hold, and the feature goes back to Build (`Feature::invalidate`).
//! Ship is never a tick: gerdr ships the feature (see `ship`) once every
//! other stage holds, by opening pull requests or by squashing it into the
//! base branch, as its page ticks them (`ShipPlan`), and a `pre-push` hook
//! (see `hook`) refuses to push a feature's branch that gerdr didn't clear.
//! With no step ticked, it finishes unshipped once the user says so.

pub mod agents;
pub mod artifacts;
pub mod drafts;
pub mod filing;
pub mod fix_round;
pub mod graph;
pub mod hook;
pub mod layout;
pub mod lease;
pub mod manual;
pub mod memory;
pub mod page;
pub mod patch;
pub mod plan_review;
pub mod pr;
pub mod pr_submit;
pub mod proposals;
pub mod record;
pub mod remote;
pub mod review_import;
pub mod review_items;
pub mod run;
pub mod sandbox;
pub mod sandbox_pages;
pub mod sandbox_run;
pub mod setup;
pub mod ship;
pub mod skills;
pub mod stage_facts;
pub mod store;
pub mod suggest;
pub mod verify;
pub mod view;
pub mod viewed;
pub mod watch;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// The record's format; bumped when a field changes meaning. 3: its history
/// and its AI review's earlier rounds are kept in files of their own beside
/// it (see `store`). 5: a finished pull request's review has Ship marked. 7:
/// a fix round keeps one state.
pub const VERSION: u32 = 7;

/// The stages, in order. Every one has to be done; only Plan review can be
/// done by skipping it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    Discover,
    Plan,
    PlanReview,
    Build,
    Verify,
    AiReview,
    CodeReview,
    ManualTest,
    Ship,
}

impl Stage {
    pub const ALL: [Self; 9] = [
        Self::Discover,
        Self::Plan,
        Self::PlanReview,
        Self::Build,
        Self::Verify,
        Self::AiReview,
        Self::CodeReview,
        Self::ManualTest,
        Self::Ship,
    ];

    /// The stage after it.
    pub fn next(self) -> Option<Self> {
        Self::ALL.into_iter().find(|s| *s > self)
    }

    /// Its name in the panel: "AI review".
    pub fn label(self) -> &'static str {
        match self {
            Self::Discover => "Discover",
            Self::Plan => "Plan",
            Self::PlanReview => "Plan review",
            Self::Build => "Build",
            Self::Verify => "Verify",
            Self::AiReview => "AI review",
            Self::CodeReview => "Code review",
            Self::ManualTest => "Manual test",
            Self::Ship => "Ship",
        }
    }

    /// One line on what is done in it, for the panel and its tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Self::Discover => "Talk it through with an agent; agree on a brief",
            Self::Plan => "An agent plans the change; you approve the plan",
            Self::PlanReview => "Another agent checks the plan; you pick what goes in",
            Self::Build => "An agent builds it in the feature's worktrees",
            Self::Verify => "Tests and checks pass on the current code",
            Self::AiReview => "Another model reviews the diff",
            Self::CodeReview => "You review every changed file",
            Self::ManualTest => "You try it and check the brief's criteria",
            Self::Ship => "Open the pull requests, or merge into the base branch",
        }
    }

    /// Whether its mark is bound to the code: holds only while the
    /// feature's patch-id is the one it was given on. Build and every
    /// stage after it.
    pub fn bound(self) -> bool {
        self >= Self::Build
    }
}

/// How a project's features ship, from its store file's
/// `"workflow": {"ship": ...}`; without it, per repository: a pull request
/// when its `origin` is on GitHub, else a squash into its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShipMode {
    /// Push `feature/<slug>` and open a pull request into the base.
    Pr,
    /// Squash `feature/<slug>` into the base in the main worktree.
    Squash,
}

/// Where a feature stands as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Being worked on: shows in the sidebar.
    #[default]
    Open,
    /// Shipped: every stage ticked.
    Done,
    /// Given up; its worktrees are gone.
    Abandoned,
}

/// A stage marked done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// Unix seconds.
    pub at: u64,
    /// Who marked it: "you" for a manual tick; later an agent or "gerdr".
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The feature's patch-id when it was marked, for a bound stage (see
    /// `Stage::bound`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

/// A pull request a feature opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    /// The repository's `Repo::key`.
    pub repo: String,
    pub url: String,
}

/// How far shipping a feature got.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shipping {
    /// The pull requests opened, in the order they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<Pr>,
    /// When a squash into the base started in a tab (unix seconds): the
    /// feature is done once its branches read as merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squash_at: Option<u64>,
    /// The repositories whose branch was pushed, by `Repo::key`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pushed: Vec<String>,
    /// The repositories that squash, by `Repo::key`: those the merge waits
    /// for. A record from before these were kept has none: then every
    /// touched repository with commits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub squash_repos: Vec<String>,
    /// The commit each of them squashed to, by `Repo::key`: its base holding
    /// it reads as merged, even when a commit hook changed what it holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub squash_shas: BTreeMap<String, String>,
    /// Those of them whose base goes to origin once merged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub push_base: Vec<String>,
    /// Every step shipping ran, in the order it did: what Ship's page shows
    /// done, and what a later ship leaves out. A record from before it was
    /// kept has none: `Feature::ship_log` reads the fields above then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ShipDone>,
    /// The agent last asked to write its summary (`SUMMARY_FILE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<SummaryRun>,
    /// Each time a repository's branch took its base in since it was
    /// shipped or waited to be, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updates: Vec<BaseUpdate>,
    /// The conflicts an agent resolves, or plans to, taking a base in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolving: Option<Resolving>,
    /// What followed shipping (its workspace closed, its worktrees
    /// removed), in the order it did: what undoing it brings back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<AfterDone>,
    /// A pull request's review: each submitted to GitHub, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<pr_submit::Posted>,
    /// Why shipping last stopped short, until it runs again: what Ship's
    /// page shows and an agent is asked to fix (`ship_fix`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<ShipProblem>,
}

/// A step of shipping that failed: when, and why in a line, as its toast
/// said it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipProblem {
    pub at: u64,
    pub why: String,
    /// GitHub won't merge a pull request ticked to merge: settled there, or
    /// unticked, not by an agent here (ADR 0032).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_github: bool,
}

/// A step that follows shipping, as Ship's "Afterwards" ticks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AfterStep {
    /// Its workspace closed.
    Close,
    /// Its tabs but the feature tab closed, its workspace kept open.
    CloseTabs,
    /// Its worktrees and branches went (its workspace with them).
    Remove,
}

/// A worktree of a feature as it was when it went: what restoring it takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptHead {
    /// The repository's `Repo::key`.
    pub repo: String,
    /// The commit its worktree was on: the branch's head, or the detached
    /// commit of a context repository.
    pub sha: String,
    /// What it had uncommitted, untracked files too, as a stash commit kept
    /// under `refs/gerdr/kept-changes/<branch>`: an abandoned feature's, put
    /// back once it is restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<String>,
}

/// A step that followed shipping a feature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AfterDone {
    /// Unix seconds.
    pub at: u64,
    pub step: AfterStep,
    /// The tabs its workspace had, as gerdr saves a workspace's
    /// (`projects::TabRecord`), kept as they were written: what undoing it
    /// opens again. The feature's record knows nothing of layouts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<serde_json::Value>,
    /// For `Remove`: each worktree that went, with its commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heads: Vec<KeptHead>,
    /// When it was undone (unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone: Option<u64>,
}

/// An agent at work on the conflicts of taking each conflicting
/// repository's base into the feature's branch, all at once: planning how
/// (no merge under way yet), or resolving the merges gerdr started in their
/// worktrees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ResolvingRecord")]
pub struct Resolving {
    /// When it was asked, unix seconds.
    pub at: u64,
    /// The repositories it takes on, in the feature's order.
    pub repos: Vec<Taking>,
    /// The agent, as a stage run names it, and its tab's pane.
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// Which time conflicts were taken on: its files are
    /// `conflicts-<n>.md` (the plan) and `conflicts-<n>-questions.md`.
    pub n: u32,
    /// It plans; no merge is under way.
    pub planning: bool,
    /// Its agent rested with its work not done and was told so, once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nudged: bool,
}

/// A repository whose conflicts with its base an agent takes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taking {
    /// The repository's `Repo::key`.
    pub repo: String,
    /// What is taken in: `origin/main`, and the commit that was.
    pub onto: String,
    pub onto_sha: String,
    /// The branch's HEAD before the merge.
    pub before: String,
    /// The files that conflict; none when it merged cleanly.
    #[serde(default)]
    pub files: Vec<String>,
}

/// `Resolving` as stored. One from before every conflicting repository was
/// taken on at once has its one repository's fields at the top.
#[derive(Deserialize)]
struct ResolvingRecord {
    at: u64,
    #[serde(default)]
    repos: Vec<Taking>,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    onto: String,
    #[serde(default)]
    onto_sha: String,
    #[serde(default)]
    before: String,
    #[serde(default)]
    files: Vec<String>,
    agent: String,
    #[serde(default)]
    pane: Option<String>,
    n: u32,
    planning: bool,
    #[serde(default)]
    nudged: bool,
}

impl From<ResolvingRecord> for Resolving {
    fn from(r: ResolvingRecord) -> Self {
        let mut repos = r.repos;
        if repos.is_empty() && !r.repo.is_empty() {
            repos.push(Taking {
                repo: r.repo,
                onto: r.onto,
                onto_sha: r.onto_sha,
                before: r.before,
                files: r.files,
            });
        }
        Self {
            at: r.at,
            repos,
            agent: r.agent,
            pane: r.pane,
            n: r.n,
            planning: r.planning,
            nudged: r.nudged,
        }
    }
}

impl Resolving {
    /// Its plan, in data dir `data`.
    pub fn plan(&self, data: &Path) -> PathBuf {
        data.join(format!("conflicts-{}.md", self.n))
    }

    /// Where its agent writes what the user must settle, in data dir `data`.
    pub fn questions(&self, data: &Path) -> PathBuf {
        data.join(format!("conflicts-{}-questions.md", self.n))
    }

    /// The repository `key` if it takes it on.
    pub fn taking(&self, key: &str) -> Option<&Taking> {
        self.repos.iter().find(|t| t.repo == key)
    }

    /// Its repositories, for words: "api, web".
    pub fn names(&self) -> String {
        (self.repos.iter())
            .map(|t| t.repo.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// What they take in: "origin/main", or "their bases" when that differs.
    pub fn onto(&self) -> String {
        match self.repos.as_slice() {
            [first, rest @ ..] if rest.iter().all(|t| t.onto == first.onto) => first.onto.clone(),
            _ => "their bases".to_owned(),
        }
    }
}

/// How a branch takes its base in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateWay {
    /// A merge commit on the branch: nothing is rewritten.
    Merge,
    /// The branch's commits replayed on the base: pushed again with lease.
    Rebase,
}

impl UpdateWay {
    /// "merged", "rebased onto".
    pub fn done_word(self) -> &'static str {
        match self {
            Self::Merge => "merged",
            Self::Rebase => "rebased onto",
        }
    }
}

/// A branch updated from its base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseUpdate {
    pub at: u64,
    /// The repository's `Repo::key`.
    pub repo: String,
    pub way: UpdateWay,
    /// What it took in: `origin/main`, and the commit that was.
    pub onto: String,
    pub onto_sha: String,
    /// The branch's HEAD before and after.
    pub before: String,
    pub after: String,
}

/// The summary of a feature, in its data dir: the body of its pull requests
/// and its squash's message, an agent's to write.
pub const SUMMARY_FILE: &str = "summary.md";

/// An agent asked to write a feature's summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRun {
    /// Unix seconds.
    pub at: u64,
    /// The agent, as a stage run names it.
    pub agent: String,
    /// Its tab's pane, while known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// Which time it is asked: its prompt is `prompts/summary-<n>.md`.
    pub n: u32,
}

impl Shipping {
    pub fn is_empty(&self) -> bool {
        self.prs.is_empty()
            && self.squash_at.is_none()
            && self.pushed.is_empty()
            && self.squash_repos.is_empty()
            && self.squash_shas.is_empty()
            && self.push_base.is_empty()
            && self.steps.is_empty()
            && self.summary.is_none()
            && self.updates.is_empty()
            && self.resolving.is_none()
            && self.after.is_empty()
            && self.reviews.is_empty()
    }
}

/// A step shipping ran for a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipDone {
    /// Unix seconds; 0 when a record from before the log doesn't say.
    pub at: u64,
    /// The repository's `Repo::key`.
    pub repo: String,
    pub step: ShipStep,
    /// The commit a push sent: the branch's for `Push`, the base's for
    /// `PushBase`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// The pull request's address, for `OpenPr`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// When it was undone (unix seconds): it counts as never run since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone: Option<u64>,
}

impl ShipDone {
    /// What it did, in words for the page's log: "pushed feature/x",
    /// "opened a pull request".
    pub fn said(&self, branch: &str, base: &str) -> String {
        match self.step {
            ShipStep::Push | ShipStep::PushBranch => format!("pushed {branch}"),
            ShipStep::OpenPr => "opened a pull request".to_owned(),
            ShipStep::Merge => format!("squashed into {base}"),
            ShipStep::PushBase => format!("pushed {base}"),
            ShipStep::PushPr => "pushed to its pull request's branch".to_owned(),
            ShipStep::MergePr => format!("merged its pull request into {base}"),
        }
    }
}

/// The way a repository goes when its feature ships, as Ship's page picks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Route {
    /// Through origin: `RepoPlan::push`, `RepoPlan::open_pr`.
    Pr,
    /// Into the base in its main worktree: `RepoPlan::push_branch`,
    /// `RepoPlan::merge`, `RepoPlan::push_base`.
    Merge,
    /// It stays as it is.
    Nothing,
}

impl Route {
    /// In the order the page's choice has them.
    pub const ALL: [Self; 3] = [Self::Pr, Self::Merge, Self::Nothing];

    /// The route a repository takes without a pick: how its project ships.
    pub fn of_mode(mode: ShipMode) -> Self {
        match mode {
            ShipMode::Pr => Self::Pr,
            ShipMode::Squash => Self::Merge,
        }
    }

    /// Its tick boxes, in the order they run.
    pub fn steps(self) -> &'static [ShipStep] {
        match self {
            Self::Pr => &[ShipStep::Push, ShipStep::OpenPr],
            Self::Merge => &[ShipStep::PushBranch, ShipStep::Merge, ShipStep::PushBase],
            Self::Nothing => &[],
        }
    }

    /// The one after it in the page's choice, round to the first.
    pub fn next(self) -> Self {
        match self {
            Self::Pr => Self::Merge,
            Self::Merge => Self::Nothing,
            Self::Nothing => Self::Pr,
        }
    }

    /// Its place in `ALL`.
    pub fn index(self) -> usize {
        match self {
            Self::Pr => 0,
            Self::Merge => 1,
            Self::Nothing => 2,
        }
    }
}

/// A tick box of a repository's steps on Ship's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShipStep {
    Push,
    OpenPr,
    /// Push `feature/<slug>` to origin on the merge route: the same push as
    /// `Push`, ticked apart from it.
    PushBranch,
    Merge,
    PushBase,
    /// Push a reviewed pull request's fixes made here to its branch on
    /// GitHub: a review's (ADR 0032). No undo: its branch is the author's.
    PushPr,
    /// Merge a reviewed pull request on GitHub: a review's (ADR 0032).
    MergePr,
}

/// What a repository does when its feature ships. Every route's ticks are
/// kept, so going back to a route finds them as they were.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPlan {
    pub route: Route,
    /// Push `feature/<slug>` to origin.
    pub push: bool,
    /// Open a pull request into the base: needs `push`.
    pub open_pr: bool,
    /// Push `feature/<slug>` to origin too when it merges.
    #[serde(default)]
    pub push_branch: bool,
    /// Squash `feature/<slug>` into the base in its main worktree.
    pub merge: bool,
    /// Push the base to origin after: needs `merge`.
    pub push_base: bool,
    /// A reviewed pull request's repository: merge it on GitHub (its push
    /// is `push`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merge_pr: bool,
}

impl RepoPlan {
    /// What a repository taking `route` does until a tick says otherwise.
    pub fn new(route: Route) -> Self {
        Self {
            route,
            push: true,
            open_pr: true,
            push_branch: false,
            merge: true,
            push_base: false,
            merge_pr: false,
        }
    }

    /// Whether `step` is ticked.
    pub fn ticked(&self, step: ShipStep) -> bool {
        match step {
            ShipStep::Push => self.push,
            ShipStep::OpenPr => self.push && self.open_pr,
            ShipStep::PushBranch => self.push_branch,
            ShipStep::Merge => self.merge,
            ShipStep::PushBase => self.merge && self.push_base,
            ShipStep::PushPr => self.push,
            ShipStep::MergePr => self.merge_pr,
        }
    }

    /// Flip `step`, and what depends on it or it depends on.
    pub fn toggle(&mut self, step: ShipStep) {
        let on = !self.ticked(step);
        match step {
            ShipStep::Push => {
                self.push = on;
                if !on {
                    self.open_pr = false;
                }
            }
            ShipStep::OpenPr => {
                self.open_pr = on;
                if on {
                    self.push = true;
                }
            }
            ShipStep::PushBranch => self.push_branch = on,
            ShipStep::Merge => {
                self.merge = on;
                if !on {
                    self.push_base = false;
                }
            }
            ShipStep::PushBase => {
                self.push_base = on;
                if on {
                    self.merge = true;
                }
            }
            ShipStep::PushPr => self.push = on,
            ShipStep::MergePr => self.merge_pr = on,
        }
    }

    /// The steps of its route that are ticked, in the order they run.
    pub fn steps(&self) -> Vec<ShipStep> {
        (self.route.steps().iter().copied())
            .filter(|s| self.ticked(*s))
            .collect()
    }
}

/// What the ticks on Ship's page say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipPlan {
    /// By `Repo::key`: a repository not here takes its default route, all
    /// its ticks as `RepoPlan::new` has them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repos: BTreeMap<String, RepoPlan>,
    /// Its worktrees and branches go once shipped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_worktrees: bool,
}

impl ShipPlan {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Whether a record of step `a` is one of step `b`: either route's push of
/// the branch is the same push.
pub fn same_step(a: ShipStep, b: ShipStep) -> bool {
    let push = |s: ShipStep| matches!(s, ShipStep::Push | ShipStep::PushBranch);
    a == b || (push(a) && push(b))
}

/// What names a repository among all a feature's: its `name` for a home
/// repository, `<project>:<name>` for a linked project's.
pub fn repo_key(project: Option<&str>, name: &str) -> String {
    match project {
        Some(project) => format!("{project}:{name}"),
        None => name.to_owned(),
    }
}

/// A repository the feature's agents may read but don't change: its main
/// checkout, with no worktree. Apart from `Feature::repos` so nothing that
/// walks those (setup, Verify, Ship, taking worktrees down) can ever act on
/// a main checkout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRepo {
    pub name: String,
    /// Its main checkout.
    pub main: PathBuf,
    /// The id of the project it belongs to when that isn't the home one.
    /// That project needs no link: nothing of the feature is in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl ContextRepo {
    /// See `repo_key`.
    pub fn key(&self) -> String {
        repo_key(self.project.as_deref(), &self.name)
    }
}

/// A repository taken out of the feature, kept so it can be added back.
/// Its worktree and branch are gone: adding it back makes new ones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedRepo {
    pub name: String,
    /// The id of the project it belongs to when that isn't the home one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// When it was taken out: Unix seconds.
    pub at: u64,
}

impl RemovedRepo {
    /// See `repo_key`.
    pub fn key(&self) -> String {
        repo_key(self.project.as_deref(), &self.name)
    }
}

/// One of the project's repositories, as the feature has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    /// Its folder's name, which its worktree in the feature folder takes
    /// too: `services-api`. For a single repository, its folder's name.
    pub name: String,
    /// Its main worktree: where it is checked out outside the feature.
    pub main: PathBuf,
    /// The branch the feature starts from and merges into: `dev`, `main`.
    pub base: String,
    /// The commit `base` was at when the worktree was made, or the one it
    /// took in when it was last updated from its base.
    pub base_commit: String,
    /// Its worktree for the feature.
    pub worktree: PathBuf,
    /// Whether the feature changes it: then its worktree is on `branch`.
    /// Every repository linked to a feature is; a feature made before that
    /// can hold others, read-only and detached at `base_commit`.
    pub touched: bool,
    /// `feature/<slug>` once touched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The id of the project it belongs to when that is a linked one (see
    /// `Link`); `None` for the feature's home project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl Repo {
    /// What names it among all the feature's repositories: its `name` for a
    /// home repository, `<project>:<name>` for a linked project's. Maps and
    /// lists keyed by repository use it.
    pub fn key(&self) -> String {
        repo_key(self.project.as_deref(), &self.name)
    }
}

/// A tracker issue a feature was started from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRef {
    /// As shown: `#12`, `ENG-123`.
    pub key: String,
    pub url: String,
    /// `owner/repo#12` of a GitHub issue, which merging the feature
    /// closes; `None` on Linear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closes: Option<String>,
}

/// Another project a feature spans: its own feature folder, made like the
/// home one, under its own root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The project's id.
    pub project: String,
    /// Like `Feature::root`, for this project.
    pub root: PathBuf,
    /// `<root>/.features/<slug>`.
    pub dir: PathBuf,
    /// Whether `root` holds several repositories.
    pub multi: bool,
}

/// Something that happened to a feature, kept in its history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Unix seconds.
    pub at: u64,
    /// What happened, in words: "Plan ticked", "touched services-api".
    pub what: String,
}

/// What a record is of: a feature gerdr builds, or a pull request it
/// reviews (see `pr`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Feature,
    /// Pull requests on GitHub, one per repository, the user's own or
    /// someone else's: born with the stages up to Build marked, as their
    /// authors built them. A record of one keeps reading as one.
    #[serde(deserialize_with = "pr::one_or_many")]
    PrReview(Vec<pr::PullRef>),
}

impl Kind {
    pub fn is_feature(&self) -> bool {
        matches!(self, Self::Feature)
    }
}

/// A feature: its record, `feature.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feature {
    #[serde(default)]
    pub version: u32,
    /// What it is of; a feature unless it says so.
    #[serde(default, skip_serializing_if = "Kind::is_feature")]
    pub kind: Kind,
    /// Unique within the project; names its folders and branches.
    pub slug: String,
    pub title: String,
    /// The project's id.
    pub project: String,
    /// Unix seconds.
    pub created: u64,
    /// The folder holding the repositories: the repository itself for a
    /// single one, else their common parent.
    pub root: PathBuf,
    /// `<root>/.features/<slug>`.
    pub dir: PathBuf,
    /// Whether `root` holds several repositories.
    pub multi: bool,
    /// The repositories it holds: the home project's in name order, then
    /// each link's in link order, by name within it. Not every repository
    /// of a project: one comes in when it is linked to the feature.
    pub repos: Vec<Repo>,
    /// The other projects it spans, in the order they were linked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// The repositories its agents may read but don't change, in the order
    /// they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextRepo>,
    /// The repositories taken out of it and not added back, latest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<RemovedRepo>,
    #[serde(default)]
    pub status: Status,
    /// The stages marked done.
    #[serde(default)]
    pub marks: BTreeMap<Stage, Mark>,
    /// When the stages whose marks went were last marked done, until they
    /// are again: they ran once, and the rail says so.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ran_once: BTreeMap<Stage, u64>,
    /// What happened to it, oldest first. Kept in `store::HISTORY`, not in
    /// `feature.json`: `store` takes it out when it saves and puts it back
    /// when it reads. An older gerdr's record still has it here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Event>,
    #[serde(default, skip_serializing_if = "Shipping::is_empty")]
    pub shipping: Shipping,
    /// What its Ship page's ticks say. Not `shipping`: ticks alone are no
    /// work of the stage.
    #[serde(default, skip_serializing_if = "ShipPlan::is_empty")]
    pub ship_plan: ShipPlan,
    /// The agent stages' latest runs (see `agents`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runs: BTreeMap<Stage, agents::StageRun>,
    /// The agents the user started for it with its AI button, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_agents: Vec<agents::OwnRun>,
    /// The questions Discover's agent asked to have researched, each with
    /// the agent gerdr started on it, in the order asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub research: Vec<agents::ResearchRun>,
    /// The agent picked on a stage's page, by the name the picker gives
    /// it; over the project's `workflow.agents`, and only where it differs
    /// from what that gives.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_agents: BTreeMap<Stage, String>,
    /// Whether each fix round, and each fix group of it, gets a fresh Build
    /// agent (per-group agents, the default); off, one agent makes them:
    /// the Build agent already open. As the fix pages' switch picks.
    #[serde(default = "per_group_agents")]
    pub fresh_fixes: bool,
    /// The model picked on a stage's page, by the agent it is for (its
    /// picker name): none starts the agent on its own default. Each agent
    /// keeps its own, as a model of one means nothing to another.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_models: BTreeMap<Stage, BTreeMap<String, String>>,
    /// The effort picked on a stage's page, by the agent it is for, as
    /// `stage_models` keeps models: none starts it on its own default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_efforts: BTreeMap<Stage, BTreeMap<String, String>>,
    /// A stage with no effort picked starts on gerdr's default for it
    /// (`agents::effort_defaults`), not its agent's own; an empty
    /// pick in `stage_efforts` is the agent's own. New features have it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub effort_defaults: bool,
    /// The feature its approved retro became, by slug (see
    /// `feature_retro`): it has none to approve again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retro_into: Option<String>,
    /// The issues its approved retro's proposals were filed as, by key:
    /// it has none to approve again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retro_filed: Vec<String>,
    /// Skills each of its stages works by, after the stage's own: a
    /// feature made from a retro's or run's proposals has the ones they
    /// were written by, which its brief may name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// The team's tracker issue it was started from (see `tracker`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<IssueRef>,
    /// The machine picked on a stage's page, by its id (`machines::Site::id`)
    /// or `machine_work::HERE`; over the project's `workflow.machines`, and
    /// only where it differs from what that gives.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_machines: BTreeMap<Stage, String>,
    /// The last setup on each other place than where `setup` ran: each has
    /// worktrees of its own to set up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setups_elsewhere: Vec<setup::SetupRun>,
    /// Build starts a fresh agent for each milestone, instead of one agent
    /// going on through them all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh_milestones: bool,
    /// What Build's milestones took, in the order they were ticked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub milestone_tokens: Vec<agents::MilestoneTokens>,
    /// Its worktrees' setup, once started (see `setup`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<setup::SetupRun>,
    /// Checks only this feature runs, after the ones it borrows from its
    /// projects, by `Repo::key` or `verify::FEATURE_KEY` (see `verify`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, Vec<String>>,
    /// The borrowed checks this feature doesn't run, by the same keys, as
    /// the project words them (see `verify`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skip_checks: BTreeMap<String, Vec<String>>,
    /// Its latest Verify run (see `verify`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<verify::VerifyRun>,
    /// Its sandbox, once started (see `sandbox_run`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<sandbox_run::SandboxRun>,
    /// Which of the project's sandbox commands its sandbox runs, as checked
    /// when it was last started: by `repo_key`, then by the command's words
    /// (see `feature_sandbox`). What isn't here runs unless it is a comment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sandbox_picks: BTreeMap<String, BTreeMap<String, bool>>,
    /// Its AI review's findings and what was decided of them (see
    /// `review_import`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<review_import::AiReview>,
    /// Plan review's suggestions and what was decided of them (see
    /// `plan_review`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_review: Option<plan_review::PlanReview>,
    /// Code review's viewed ticks (see `viewed`).
    #[serde(default, skip_serializing_if = "viewed::Viewed::is_empty")]
    pub viewed: viewed::Viewed,
    /// Manual test's results (see `manual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<manual::ManualTest>,
    /// The fix round open, if any (see `fix_round`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_round: Option<fix_round::FixRound>,
    /// The last round, once its fixes went and its agent rested: what it
    /// fixes can still be read and sent again, as resting doesn't tell the
    /// fixes were made. The next round starts afresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fix_round: Option<fix_round::FixRound>,
    /// Every round over or dropped, oldest first, as it last stood: the page
    /// of the stage that asked lists them, with what each changed
    /// (`fix_round::keep_past`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past_rounds: Vec<fix_round::FixRound>,
    /// Discover's and Plan's drafts, each as it went (see `drafts`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafts: Vec<drafts::Draft>,
    /// How many fix rounds it had: the next one's number goes on from it.
    #[serde(default)]
    pub fix_rounds: u32,
    /// The fix round Manual test asked for, whose commits leave the marks
    /// as they are (see `keep_marks`): the user goes on trying the feature as
    /// they land. Forgotten once the code is read after the round is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<u32>,
    /// The patch-id of the code those fixes made that Verify hasn't passed
    /// on yet: Manual test can't be marked passed until it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unverified: Option<String>,
    /// Verify's checks run again once its code is read and no agent fixes
    /// it: a pull request review's code changed, or a fix round Verify asked
    /// for ended (see `Gerdr::due_checks_read`). Saved, so a restart between
    /// the round's end and that read doesn't lose them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub checks_due: bool,
    /// The stage whose fixes took the flow back to Verify (Manual test's,
    /// see `back_to_verify`): the rail draws the line back from it until the
    /// flow is there again, and its page says it came back, until it is
    /// marked done again or the marks clear some other way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_from: Option<Stage>,
    /// The machine that writes it, when that isn't this one: it is only shown
    /// here (see `view`). Never saved: the record is its writer's.
    #[serde(skip)]
    pub writer: Option<String>,
    /// How many times it moved to another machine's gerdr: of two records of it,
    /// the higher goes on (see `lease`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub epoch: u64,
    /// The machine it was last taken over from by a press here, by id: the one
    /// it can be handed back to (see `lease::HAND_BACK`). None once it was
    /// handed back, or never moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came_from: Option<String>,
    /// The fix rounds Verify's failures started, oldest first: what Build's
    /// page says of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_fixes: Vec<fix_round::VerifyFix>,
    /// What each failed Verify run failed on, oldest first: what its record
    /// says. A run again replaces `verify`, so they are kept here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_failed: Vec<String>,
    /// Which stage sent each fix round, by its number: what Build's page
    /// calls its list. Round numbers go on across a start over, so they stay.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fix_asked: BTreeMap<u32, Stage>,
    /// The fix rounds Code review's comments started, oldest first: what its
    /// page says of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comment_fixes: Vec<fix_round::CommentFix>,
    /// The last run number of each stage whose run was forgotten: a later
    /// run goes on from it, so its prompt doesn't overwrite an old one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub run_counts: BTreeMap<Stage, u32>,
}

/// What serde needs to leave out a number that says nothing.
/// A feature saved with no fix switch makes its fixes with a fresh agent
/// per group, as a new one does.
fn per_group_agents() -> bool {
    true
}

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

/// How a stage stands once it comes to changing it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// Not done: being worked on, or not reached yet.
    #[default]
    Open,
    /// Done, and it can still be reopened.
    Approved,
    /// Done, and this later stage holds it: that one is done, or it has
    /// made something from this one's work.
    Locked(Stage),
}

impl Feature {
    /// Take from `here`, this record as this gerdr holds it, what a record
    /// never saves (the `#[serde(skip)]` fields): one read from the flow
    /// daemon goes in its place.
    pub fn keep_unsaved(&mut self, here: &Feature) {
        self.writer.clone_from(&here.writer);
        if let (Some(now), Some(was)) = (&mut self.sandbox, &here.sandbox) {
            now.elsewhere.clone_from(&was.elsewhere);
        }
        if let (Some(now), Some(was)) = (&mut self.verify, &here.verify) {
            now.keep_unsaved(was);
        }
    }

    /// The last setup on machine `machine` (`None`: this one).
    pub fn setup_at(&self, machine: Option<&str>) -> Option<&setup::SetupRun> {
        (self.setup.iter().chain(&self.setups_elsewhere)).find(|s| s.machine.as_deref() == machine)
    }

    /// `run` is its setup now, the last it had elsewhere kept.
    pub fn begin_setup(&mut self, run: setup::SetupRun) {
        if let Some(old) = self.setup.replace(run)
            && old.machine != self.setup.as_ref().and_then(|s| s.machine.clone())
        {
            self.setups_elsewhere.push(old);
        }
        let machine = self.setup.as_ref().and_then(|s| s.machine.clone());
        self.setups_elsewhere.retain(|s| s.machine != machine);
    }

    /// Bring a record of an older format up to this one; whether it was
    /// older. A feature that went past Plan before Plan review existed has
    /// that stage marked done, at Plan's time, so it stays where it was.
    /// Nothing changes for 3: saving it moves its history out (see `store`).
    /// From 4 a run keeps its phase, worked out once from its old flags.
    /// From 5 a pull request's review finished at Ship has Ship marked, so
    /// it can be reopened. From 7 a fix round keeps one state, worked out once
    /// from its old fields.
    pub fn migrate(&mut self, now: u64) -> bool {
        if self.version >= VERSION {
            return false;
        }
        let built = self.marks.contains_key(&Stage::Build) || self.runs.contains_key(&Stage::Build);
        if self.version < 2
            && built
            && let Some(at) = self.marks.get(&Stage::Plan).map(|m| m.at)
        {
            self.marks.insert(
                Stage::PlanReview,
                Mark {
                    at,
                    by: "gerdr".to_owned(),
                    note: "before this stage existed".to_owned(),
                    patch: None,
                },
            );
            self.log(now, "Plan review marked done: the feature was past it");
        }
        if self.version < 4 {
            let parked = self.plan_review.as_mut().and_then(|r| r.reviewer.as_mut());
            for run in self.runs.values_mut().chain(parked) {
                run.migrate();
            }
        }
        if self.version < 5
            && self.pull().is_some()
            && self.status == Status::Done
            && self.current() == Some(Stage::Ship)
        {
            let at = self.shipping.reviews.last().map_or(now, |r| r.at);
            self.marks.insert(
                Stage::Ship,
                Mark {
                    at,
                    by: "you".to_owned(),
                    note: "finished".to_owned(),
                    patch: None,
                },
            );
            self.log(now, "Ship marked done: the review was finished");
        }
        // A pull request's CI verifies it: its review no longer has Verify.
        if self.version < 6
            && self.pull().is_some()
            && !self.marks.contains_key(&Stage::Verify)
            && let Some(build) = self.marks.get(&Stage::Build)
        {
            let mark = Mark {
                at: now,
                by: pr::BY.to_owned(),
                note: "its CI verifies it".to_owned(),
                patch: build.patch.clone(),
            };
            self.marks.insert(Stage::Verify, mark);
            self.log(now, "Verify marked done: a pull request's CI verifies it");
        }
        if self.version < 7 {
            let rounds = (self.fix_round.iter_mut())
                .chain(self.last_fix_round.iter_mut())
                .chain(self.past_rounds.iter_mut());
            for round in rounds {
                round.migrate();
            }
        }
        self.version = VERSION;
        true
    }

    /// The first stage not done yet: the one being worked on. `None` once
    /// every stage is done.
    pub fn current(&self) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| !self.marks.contains_key(s))
    }

    /// Whether `stage` is done.
    pub fn is_done(&self, stage: Stage) -> bool {
        self.marks.contains_key(&stage)
    }

    /// Mark the current stage done at `now`, by `by`, on the code whose
    /// patch-id is `patch` (kept for a bound stage only); when it is Ship,
    /// the feature is done. Only the current stage can be ticked: stages
    /// go in order. Returns the stage ticked, or `None` when there is none.
    pub fn tick(&mut self, now: u64, by: &str, patch: Option<&str>) -> Option<Stage> {
        let word = if by == "you" { "approved" } else { "done" };
        self.tick_said(now, by, patch, word)
    }

    /// `tick`, the activity's one line for it saying `said` after the
    /// stage's name: "approved", "done: every milestone ticked and committed".
    pub fn tick_said(
        &mut self,
        now: u64,
        by: &str,
        patch: Option<&str>,
        said: &str,
    ) -> Option<Stage> {
        let stage = self.current()?;
        self.ran_once.remove(&stage);
        // The loop back is over once the stage that turned it is passed
        // again: until then the rail and its page say it is a round.
        if self.back_from.is_some_and(|from| stage >= from) {
            self.back_from = None;
        }
        self.marks.insert(
            stage,
            Mark {
                at: now,
                by: by.to_owned(),
                note: String::new(),
                patch: patch.filter(|_| stage.bound()).map(str::to_owned),
            },
        );
        if stage == Stage::Ship {
            self.status = Status::Done;
        }
        self.log(now, format!("{} {said}", stage.label()));
        Some(stage)
    }

    /// Clear `stage`'s mark and every later one's, as when it has to be
    /// done again. A done feature opens again. Returns whether anything
    /// was cleared.
    pub fn untick(&mut self, stage: Stage, now: u64) -> bool {
        let before = self.marks.len();
        self.clear_marks_from(stage, now);
        if self.marks.len() == before {
            return false;
        }
        if self.status == Status::Done {
            self.status = Status::Open;
        }
        self.log(now, format!("{} to do again", stage.label()));
        true
    }

    /// Take away `stage`'s mark and every later one's, keeping when they were
    /// made in `ran_once`. The stage it was at ran too if it got anywhere, a
    /// mark or not: as of `now`.
    fn clear_marks_from(&mut self, stage: Stage, now: u64) {
        let was_at = self.current().filter(|at| {
            *at > stage
                && (self.runs.contains_key(at)
                    || self.has_output(*at, |_| false)
                    || self.fix_round.as_ref().is_some_and(|r| r.stage == *at))
        });
        let cleared = self.marks.split_off(&stage);
        self.back_from = None;
        self.ran_once
            .extend(cleared.into_iter().map(|(s, mark)| (s, mark.at)));
        self.ran_once.extend(was_at.map(|at| (at, now)));
        // Verify to pass again as a stage: no fixes wait for it apart.
        if stage <= Stage::Verify {
            self.unverified = None;
        }
    }

    /// The first bound stage marked on other code than `patch`'s: from it
    /// on, the marks no longer hold.
    pub fn stale(&self, patch: &str) -> Option<Stage> {
        Stage::ALL.into_iter().filter(|s| s.bound()).find(|s| {
            self.marks
                .get(s)
                .is_some_and(|m| m.patch.as_deref() != Some(patch))
        })
    }

    /// gerdr changed the code from `from`'s to `to`'s itself as it shipped
    /// (renamed decision records): the marks on `from`'s code move onto it.
    pub fn move_marks(&mut self, from: &str, to: &str) {
        for mark in self.marks.values_mut() {
            if mark.patch.as_deref() == Some(from) {
                mark.patch = Some(to.to_owned());
            }
        }
    }

    /// The code is now `patch`'s by the fixes Manual test asked for (`carry`),
    /// with Manual test current: the marks before it are moved onto it, and
    /// it is logged ("Code changed by fix round 2: marks kept"). Verify is
    /// to run on it again (`unverified`). Says whether they were; when not,
    /// `invalidate` says what goes.
    pub fn keep_marks(&mut self, patch: &str, now: u64) -> bool {
        let Some(n) = self.carry else {
            return false;
        };
        if self.status != Status::Open
            || self.current() != Some(Stage::ManualTest)
            || self.stale(patch).is_none()
        {
            return false;
        }
        for (stage, mark) in &mut self.marks {
            if stage.bound() && *stage < Stage::ManualTest {
                mark.patch = Some(patch.to_owned());
            }
        }
        self.log(now, format!("Code changed by fix round {n}: marks kept"));
        true
    }

    /// The code is now `patch`'s: clear the marks that no longer hold, from
    /// the first stale stage on, and log it ("Code changed: Build to do
    /// again"). A done feature is left as it is: it shipped. Returns the
    /// stage it goes back to.
    pub fn invalidate(&mut self, patch: &str, now: u64) -> Option<Stage> {
        if matches!(self.status, Status::Done | Status::Abandoned) {
            return None;
        }
        let mut stage = self.stale(patch)?;
        // A pull request's author built it: Build's mark goes with the code.
        // Code changed here goes through Verify here (ADR 0031); its CI's
        // mark holds for code it reads: its head unread yet (the review just
        // made, or GitHub moved it, see `head_moved`), or code changed where
        // fixes aren't made here.
        if self.pull().is_some() {
            let unread = (self.marks.range(..pr::REVIEW_FROM))
                .any(|(s, mark)| s.bound() && mark.patch.is_none());
            let first = match unread || self.posts_review() {
                true => pr::REVIEW_FROM,
                false => Stage::Verify,
            };
            if stage < first {
                for (s, mark) in self.marks.range_mut(..first) {
                    if s.bound() {
                        mark.patch = Some(patch.to_owned());
                    }
                }
                stage = first;
            }
        }
        self.clear_marks_from(stage, now);
        // The code went its own way: what Manual test fixed is gone over again.
        self.carry = None;
        self.unverified = None;
        self.log(now, format!("Code changed: {} to do again", stage.label()));
        Some(stage)
    }

    /// Whether `stage` has made something that its starting over would
    /// lose. `wrote` says whether its file is there (see
    /// `artifacts::outputs`): a stage's own file, or the code review's
    /// comments.
    pub fn has_output(&self, stage: Stage, wrote: impl Fn(Stage) -> bool) -> bool {
        wrote(stage) || stage.facts().record.is_some_and(|r| self.holds(r))
    }

    /// The later stage that keeps done `stage` from being reopened: the
    /// next one once it is done too, else the current one once it has made
    /// something. Only those count: what a stage left behind before the
    /// code changed and sent the feature back doesn't hold an earlier one.
    pub fn locked_by(&self, stage: Stage, wrote: impl Fn(Stage) -> bool) -> Option<Stage> {
        if !self.is_done(stage) {
            return None;
        }
        // A pull request's author did it, or its CI: its review starts after it.
        if self.authors(stage) {
            return Some(pr::REVIEW_FROM);
        }
        let next = stage.next()?;
        if self.is_done(next) {
            return Some(next);
        }
        self.has_output(next, wrote).then_some(next)
    }

    /// How `stage` stands (see `Standing`).
    pub fn standing(&self, stage: Stage, wrote: impl Fn(Stage) -> bool) -> Standing {
        if !self.is_done(stage) {
            return Standing::Open;
        }
        match self.locked_by(stage, wrote) {
            Some(by) => Standing::Locked(by),
            None => Standing::Approved,
        }
    }

    /// The number the next run of `stage`'s agent takes.
    pub fn next_run(&self, stage: Stage) -> u32 {
        let last = self.runs.get(&stage).map(|r| r.n);
        let counted = self.run_counts.get(&stage).copied();
        last.max(counted).unwrap_or(0) + 1
    }

    /// Forget `stage`'s run, its number kept for the next one.
    pub fn forget_run(&mut self, stage: Stage) {
        if let Some(run) = self.runs.remove(&stage) {
            // Never back: a parked run with a lower number can be forgotten
            // after a later one (see `feature_plan_review`).
            let counted = self.run_counts.entry(stage).or_default();
            *counted = run.n.max(*counted);
        }
    }

    /// Forget what current `stage` has made, as if it had just been
    /// reached: its run, and what it recorded. The files are its host's.
    /// Returns false for any other stage.
    pub fn start_over(&mut self, stage: Stage, now: u64) -> bool {
        if self.current() != Some(stage) {
            return false;
        }
        self.forget_run(stage);
        // As if it had just been reached, nothing after it having run.
        self.ran_once.retain(|s, _| *s < stage);
        // What it fixed is gone with the stage that asked.
        if self
            .last_fix_round
            .as_ref()
            .is_some_and(|r| r.stage >= stage)
        {
            self.last_fix_round = None;
        }
        // Their runs' numbers start again with Verify's record.
        if stage <= Stage::Verify {
            self.verify_fixes.clear();
            self.verify_failed.clear();
        }
        // The comments went with the review that made them.
        if stage <= Stage::CodeReview {
            self.comment_fixes.clear();
        }
        if let Some(record) = stage.facts().record {
            self.forget(record);
        }
        self.log(now, format!("{} started over", stage.label()));
        true
    }

    /// Whether its Build agent's tab is gone.
    pub fn build_agent_gone(&self) -> bool {
        !(self.runs.get(&Stage::Build)).is_some_and(|run| run.live())
    }

    /// Whether a fresh agent makes its round's next fix group, the ask of
    /// who does left unanswered: as the fix switch says, or its agent gone.
    pub fn next_group_fresh(&self) -> bool {
        self.fresh_fixes || self.build_agent_gone()
    }

    /// The fixes of its open round, or of its last one with none open, went
    /// to its Build agent at `now`, the code as last read (`heads`, by
    /// `Repo::key`) if known. Whether they could go.
    ///
    /// A last round opens again on the stage the feature is at now if that
    /// comes after the one that asked. A later one keeps the round, as its
    /// page shows a round being fixed from an earlier stage, and the round's
    /// card stays on the page of the stage that asked.
    pub fn fixes_sent(
        &mut self,
        now: u64,
        heads: Option<&BTreeMap<String, String>>,
        sent: fix_round::FixesSent,
    ) -> bool {
        let current = self.current();
        let run = self.runs.get(&Stage::Build);
        if let Some(round) = self.fix_round.as_mut() {
            return round.fixes_sent(now, run, heads, sent);
        }
        let Some(mut round) = self.last_fix_round.take() else {
            return false;
        };
        round.stage = current.map_or(round.stage, |at| at.max(round.stage));
        round.fixes_sent_again(now, run, heads, sent);
        if current == Some(Stage::ManualTest) {
            self.carry = Some(round.n);
        }
        self.fix_round = Some(round);
        true
    }

    /// Its open agents' contexts are `contexts` (by stage, with the run each
    /// was read of), and Build's milestones `milestones` (`true` = ticked):
    /// kept on the runs, on the newest fix round the Build run makes fixes
    /// for, and on each milestone first seen ticked. Whether it changed
    /// enough to save: a milestone or round got its first, or a context
    /// moved by `SAVE_STEP`; smaller moves go with the next save.
    pub fn contexts_read(
        &mut self,
        contexts: &BTreeMap<Stage, (u32, crate::ai_work::context::Context)>,
        milestones: &[(bool, String)],
    ) -> bool {
        use crate::ai_work::context::Context;
        const SAVE_STEP: u64 = 10_000;
        let moved = |old: Option<Context>, new: Context| {
            old.is_none_or(|old| {
                old.used.abs_diff(new.used) >= SAVE_STEP || old.window != new.window
            })
        };
        let mut save = false;
        for (stage, (n, context)) in contexts {
            if let Some(run) = self.runs.get_mut(stage).filter(|r| r.n == *n) {
                // Its agent gone, this reading is its last: kept at once.
                let last = !run.live() && !run.context_last;
                save |= last || moved(run.context, *context);
                run.context = Some(*context);
                run.context_last |= last;
            }
        }
        let Some(&(n, context)) = contexts.get(&Stage::Build) else {
            return save;
        };
        // Rounds kept by the same agent share its run: the newest is at work.
        let newest = (self.fix_round.iter())
            .chain(&self.last_fix_round)
            .chain(&self.past_rounds)
            .filter(|r| r.trail.build_run == Some(n))
            .map(|r| r.n)
            .max();
        let rounds = (self.fix_round.iter_mut())
            .chain(self.last_fix_round.iter_mut())
            .chain(self.past_rounds.iter_mut());
        for round in rounds.filter(|r| Some(r.n) == newest) {
            save |= moved(round.trail.context, context);
            round.trail.context = Some(context);
            // The group at work is the last that went, if this agent's.
            if let Some(group) = (round.trail.groups.last_mut()).filter(|g| g.run == n) {
                save |= group.context.is_none();
                group.compacted |= group.context.is_some_and(|c| context.used < c.used);
                group.context = Some(context);
            }
        }
        let new: Vec<String> = (milestones.iter())
            .filter(|(done, name)| *done && !self.milestone_tokens.iter().any(|m| &m.name == name))
            .map(|(_, name)| name.clone())
            .collect();
        let before = (self.milestone_tokens.iter().rev())
            .find(|m| m.run == n)
            .map_or(0, |m| m.context.used);
        // A context that shrank was compacted: all it holds is the milestone's.
        let used =
            (new.len() == 1).then(|| context.used.checked_sub(before).unwrap_or(context.used));
        save |= !new.is_empty();
        self.milestone_tokens
            .extend(new.into_iter().map(|name| agents::MilestoneTokens {
                name,
                run: n,
                context,
                used,
            }));
        save
    }

    /// Its code reads `heads` (by `Repo::key`) at unix seconds `at`: the
    /// rounds' diffs take where they start, for one whose fixes went with no
    /// reading at hand (before any commit of theirs), and where they end, for
    /// those over since. Whether any changed.
    pub fn rounds_read(&mut self, heads: &BTreeMap<String, String>, at: u64) -> bool {
        let mut changed = false;
        if let Some(round) = self.fix_round.as_mut()
            && round.trail.from.is_empty()
            && !heads.is_empty()
            && round.trail.went.is_some_and(|went| at >= went)
            && round.done == 0
        {
            round.trail.from = heads.clone();
            changed = true;
        }
        let rounds = (self.last_fix_round.iter_mut()).chain(self.past_rounds.iter_mut());
        for round in rounds {
            changed |= round.code_read(heads, at);
        }
        // Fixes made with no code changed: no AI review run comes for them.
        if self.fix_round.is_none()
            && let Some(review) = self.review.as_mut()
        {
            let ids = review.settle_unread(heads);
            if !ids.is_empty() {
                let what = format!("{} fixed with no code changed", ids.join(", "));
                self.log(at, format!("{what}: no AI review run to check"));
                changed = true;
            }
        }
        changed
    }

    /// Every fix round it had that `stage`'s page lists, newest first: the
    /// open one, the last, then those before, each once as it last stood.
    pub fn rounds_of(&self, stage: Stage) -> Vec<&fix_round::FixRound> {
        let mut out: Vec<&fix_round::FixRound> = Vec::new();
        let all = (self.fix_round.iter())
            .chain(&self.last_fix_round)
            .chain(self.past_rounds.iter().rev());
        for round in all {
            let asked = self.fix_asked.get(&round.n).copied().unwrap_or(round.stage);
            if asked == stage && !out.iter().any(|r| r.n == round.n) {
                out.push(round);
            }
        }
        out.sort_by_key(|r| std::cmp::Reverse(r.n));
        out
    }

    /// Add `what` to its history at `now`.
    pub fn log(&mut self, now: u64, what: impl Into<String>) {
        self.history.push(Event {
            at: now,
            what: what.into(),
        });
    }

    /// The repositories it changes.
    pub fn touched(&self) -> impl Iterator<Item = &Repo> {
        self.repos.iter().filter(|r| r.touched)
    }

    /// The repositories it changes that Ship ships as a feature's: all of
    /// a feature's; of a pull request's review, its own repositories, those
    /// with no pull request behind them (ADR 0032).
    pub fn own_repos(&self) -> impl Iterator<Item = &Repo> {
        self.touched().filter(|r| self.pull_of(&r.key()).is_none())
    }

    /// Whether it has repositories to ship as a feature's (`own_repos`).
    pub fn ships_own(&self) -> bool {
        self.own_repos().next().is_some()
    }

    /// The branch its own repositories go to on origin: its branch; a pull
    /// request's review's, the first pull request's head branch, so all of
    /// its repositories have one name on GitHub (ADR 0032).
    pub fn push_branch(&self) -> String {
        match self.pull() {
            None => self.branch(),
            Some(pull) => pull.head_ref.clone(),
        }
    }

    /// Its branch name: `feature/<slug>`; a pull request's review has the
    /// first pull request's (`pr::PullRef::branch`): each repository's is
    /// its own `Repo::branch`.
    pub fn branch(&self) -> String {
        match self.pull() {
            None => format!("feature/{}", self.slug),
            Some(pull) => pull.branch(),
        }
    }

    /// The pull requests it reviews, one per repository, in the order they
    /// were picked; none for a feature.
    pub fn pulls(&self) -> &[pr::PullRef] {
        match &self.kind {
            Kind::Feature => &[],
            Kind::PrReview(pulls) => pulls,
        }
    }

    /// The same, to change.
    pub fn pulls_mut(&mut self) -> &mut [pr::PullRef] {
        match &mut self.kind {
            Kind::Feature => &mut [],
            Kind::PrReview(pulls) => pulls,
        }
    }

    /// The first pull request it reviews, if that is what it is: what goes
    /// for the review as a whole.
    pub fn pull(&self) -> Option<&pr::PullRef> {
        self.pulls().first()
    }

    /// The pull request of repository `key` (`Repo::key`), if it has one.
    pub fn pull_of(&self, key: &str) -> Option<&pr::PullRef> {
        // A record of one from before has it unnamed: its first repository's.
        let first = self.repos.first().is_some_and(|r| r.key() == key);
        (self.pulls().iter()).find(|p| p.repo == key || (p.repo.is_empty() && first))
    }

    /// The stages it goes through, in order: all of them for a feature;
    /// from Verify on for a pull request's review, the others marked when
    /// it was made. Its Verify is too, by its CI: code changed here comes
    /// back to it (`pr::STAGES`).
    pub fn stages(&self) -> &'static [Stage] {
        match self.kind {
            Kind::Feature => &Stage::ALL,
            Kind::PrReview(_) => &pr::STAGES,
        }
    }

    /// The commit its squash made on repository `key`'s base: one going, or
    /// the last one shipping ran, not undone.
    pub fn squash_sha(&self, key: &str) -> Option<&str> {
        if let Some(sha) = self.shipping.squash_shas.get(key) {
            return Some(sha);
        }
        (self.shipping.steps.iter().rev())
            .find(|d| d.repo == key && d.step == ShipStep::Merge && d.undone.is_none())
            .and_then(|d| d.sha.as_deref())
    }

    /// Every step shipping ran, oldest first: `Shipping::steps`, or for a
    /// record from before they were kept, what its other fields say, at the
    /// time Ship was done (0 while it isn't).
    pub fn ship_log(&self) -> Vec<ShipDone> {
        let shipping = &self.shipping;
        if !shipping.steps.is_empty() {
            return shipping.steps.clone();
        }
        let at = self.marks.get(&Stage::Ship).map_or(0, |m| m.at);
        let done = |repo: &str, step, url: Option<&str>| ShipDone {
            at,
            repo: repo.to_owned(),
            step,
            sha: None,
            url: url.map(str::to_owned),
            undone: None,
        };
        let mut out: Vec<ShipDone> = (shipping.pushed.iter())
            .map(|key| done(key, ShipStep::Push, None))
            .collect();
        out.extend((shipping.prs.iter()).map(|pr| done(&pr.repo, ShipStep::OpenPr, Some(&pr.url))));
        // A squash made Ship done once merged.
        if self.status == Status::Done && shipping.squash_at.is_some() {
            out.extend((shipping.squash_repos.iter()).map(|key| done(key, ShipStep::Merge, None)));
            out.extend((shipping.push_base.iter()).map(|key| done(key, ShipStep::PushBase, None)));
        }
        out
    }

    /// The last time `step` ran for repository `repo`, if it did and that
    /// wasn't undone. Either route's push of the branch counts for both.
    pub fn ship_done(&self, repo: &str, step: ShipStep) -> Option<ShipDone> {
        (self.ship_log().into_iter().rev())
            .find(|d| d.repo == repo && same_step(d.step, step))
            .filter(|d| d.undone.is_none())
    }

    /// Whether something it shipped still stands: a pull request open, or
    /// its branch merged into a base. A push alone ships nothing.
    pub fn shipped_any(&self) -> bool {
        (self.ship_log().iter())
            .any(|d| d.undone.is_none() && matches!(d.step, ShipStep::OpenPr | ShipStep::Merge))
    }

    /// Note that `step` of repository `repo` was undone at `now`: it counts
    /// as never run, and the record's other fields forget it too.
    pub fn ship_undid(&mut self, repo: &str, step: ShipStep, now: u64) {
        if self.shipping.steps.is_empty() {
            self.shipping.steps = self.ship_log();
        }
        for done in &mut self.shipping.steps {
            if done.repo == repo && same_step(done.step, step) && done.undone.is_none() {
                done.undone = Some(now);
            }
        }
        match step {
            ShipStep::Push | ShipStep::PushBranch => self.shipping.pushed.retain(|r| r != repo),
            ShipStep::OpenPr => self.shipping.prs.retain(|pr| pr.repo != repo),
            ShipStep::Merge => {
                self.shipping.squash_repos.retain(|r| r != repo);
                self.shipping.squash_shas.remove(repo);
            }
            ShipStep::PushBase => self.shipping.push_base.retain(|r| r != repo),
            ShipStep::PushPr | ShipStep::MergePr => {}
        }
    }

    /// The last time `step` followed shipping, while it isn't undone.
    pub fn after_done(&self, step: AfterStep) -> Option<&AfterDone> {
        (self.shipping.after.iter().rev())
            .find(|d| d.step == step)
            .filter(|d| d.undone.is_none())
    }

    /// Note that `done` followed shipping, with what undoing it takes.
    pub fn after_ran(&mut self, done: AfterDone) {
        self.shipping.after.push(done);
    }

    /// Note that `step`, as it last followed shipping, was undone at `now`.
    pub fn after_undid(&mut self, step: AfterStep, now: u64) {
        let last = (self.shipping.after.iter_mut().rev()).find(|d| d.step == step);
        if let Some(done) = last.filter(|d| d.undone.is_none()) {
            done.undone = Some(now);
        }
    }

    /// Note that shipping ran `done`. A record from before the log was kept
    /// gets what it did before in it first.
    pub fn ship_ran(&mut self, done: ShipDone) {
        if self.shipping.steps.is_empty() {
            self.shipping.steps = self.ship_log();
        }
        self.shipping.steps.push(done);
    }

    /// Repository `update.repo` took its base in, its code now `patch`'s (if
    /// read): it goes through Verify again. What stood before Verify moves
    /// onto that code, so it doesn't go back to Build; Verify and what follows
    /// it are to do again, AI review and Code review on what changed (an
    /// agent's resolution of conflicts included), Manual test with what was
    /// found kept. A shipped feature is open again for that.
    pub fn updated_from_base(&mut self, update: BaseUpdate, patch: Option<&str>, now: u64) {
        let what = format!(
            "{}: {} {}",
            update.repo,
            update.way.done_word(),
            update.onto
        );
        // Its change now starts at what it took in, for diffs read from here.
        if let Some(repo) = (self.repos.iter_mut()).find(|r| r.key() == update.repo)
            && !update.onto_sha.is_empty()
        {
            repo.base_commit = update.onto_sha.clone();
        }
        self.shipping.updates.push(update);
        if let Some(patch) = patch {
            for (stage, mark) in &mut self.marks {
                if stage.bound() && *stage < Stage::Verify {
                    mark.patch = Some(patch.to_owned());
                }
            }
        }
        self.untick(Stage::Verify, now);
        // The rail shows the turn back from Ship.
        self.back_from = Some(Stage::Ship);
        self.log(
            now,
            format!("Updated from its base ({what}): back to Verify"),
        );
    }

    /// Whether repository `repo`'s branch was rebased since it was last
    /// pushed: the push then replaces what origin has, with lease.
    pub fn rebased_since_push(&self, repo: &str) -> bool {
        let pushed = self.ship_done(repo, ShipStep::Push).map_or(0, |d| d.at);
        (self.shipping.updates.iter())
            .any(|u| u.repo == repo && u.way == UpdateWay::Rebase && u.at >= pushed)
    }

    /// Whether its Ship page can still run steps: Ship is its current
    /// stage, or it is done here with a worktree left to ship more from.
    pub fn ships(&self) -> bool {
        (self.status == Status::Open && self.current() == Some(Stage::Ship)) || self.ships_more()
    }

    /// Whether a squash of its started in a tab and isn't merged yet. One
    /// from before the log was kept, of a shipped feature, was merged when
    /// Ship was done.
    pub fn squash_going(&self) -> bool {
        let Some(at) = self.shipping.squash_at else {
            return false;
        };
        match self.status {
            Status::Open => true,
            Status::Done => self.marks.get(&Stage::Ship).is_none_or(|m| at > m.at),
            Status::Abandoned => false,
        }
    }

    /// Whether it is done but can still ship more: done here, not on
    /// another machine, with a worktree left.
    pub fn ships_more(&self) -> bool {
        self.status == Status::Done
            && self.writer.is_none()
            && self.touched().any(|r| r.worktree.is_dir())
    }

    /// The folders its agents are let into besides their working folder
    /// (`dir`): the feature data dir `data`, each linked project's feature
    /// folder, then each context repository's main checkout. Not the other
    /// repositories of its root, though its prompt says they are there to
    /// read: Claude asks to trust each `--add-dir` folder every time it
    /// starts (checked on 2.1.326), and those aren't the feature's.
    pub fn agent_dirs(&self, data: &Path) -> Vec<PathBuf> {
        std::iter::once(data.to_path_buf())
            .chain(self.links.iter().map(|l| l.dir.clone()))
            .chain(self.context.iter().map(|c| c.main.clone()))
            .collect()
    }

    /// `agent_dirs` for the agent `base` starts. One that `adds_roots` also
    /// gets the main checkout of each other repository of the root
    /// (`layout::others_in_root`), and each repository's worktree under a
    /// folder that holds several. A worktree that isn't there is left out,
    /// as such a CLI refuses to start on a root that doesn't exist (checked
    /// on 2026.11.05).
    pub fn agent_dirs_for(&self, base: &str, data: &Path) -> Vec<PathBuf> {
        let mut dirs = self.agent_dirs(data);
        if crate::agents::integrations::by_command(base).adds_roots() {
            dirs.extend(
                layout::others_in_root(self)
                    .into_iter()
                    .map(|(_, main)| main),
            );
            let roots = self.repos.iter().map(|r| &r.worktree).filter(|worktree| {
                **worktree != self.dir && !dirs.contains(*worktree) && worktree.is_dir()
            });
            let roots: Vec<_> = roots.cloned().collect();
            dirs.extend(roots);
        }
        dirs
    }

    /// Keep `repo` as context: it is no longer one taken out.
    pub fn add_context(&mut self, repo: ContextRepo) {
        let key = repo.key();
        self.removed.retain(|r| r.key() != key);
        self.context.retain(|c| c.key() != key);
        self.context.push(repo);
    }

    /// Note that the repository `name` of `project` was taken out at `at`.
    pub fn note_removed(&mut self, project: Option<String>, name: String, at: u64) {
        let gone = RemovedRepo { name, project, at };
        let key = gone.key();
        self.removed.retain(|r| r.key() != key);
        self.removed.insert(0, gone);
    }

    /// Whether it has more than one repository, over all its projects.
    pub fn many_repos(&self) -> bool {
        self.multi || !self.links.is_empty()
    }

    /// The repository whose `Repo::key` is `key`.
    pub fn repo(&self, key: &str) -> Option<&Repo> {
        self.repos.iter().find(|r| r.key() == key)
    }

    /// Its link to project `project`, if it spans it.
    pub fn link(&self, project: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.project == project)
    }

    /// The feature folder `repo` is in: the home `dir`, or its link's.
    pub fn dir_of(&self, repo: &Repo) -> &Path {
        repo.project
            .as_deref()
            .and_then(|p| self.link(p))
            .map_or(self.dir.as_path(), |l| l.dir.as_path())
    }

    /// Whether `repo` is a home repository: one holding the other
    /// repositories of its project, whose worktree is the feature folder
    /// theirs are in (`layout::Root::home`).
    pub fn is_home(&self, repo: &Repo) -> bool {
        let multi = (repo.project.as_deref())
            .and_then(|p| self.link(p))
            .map_or(self.multi, |l| l.multi);
        multi && repo.worktree == self.dir_of(repo)
    }

    /// Every project it spans with its feature folder: the home one
    /// (`None`) first, then each link in link order.
    pub fn folders(&self) -> Vec<(Option<&str>, &Path)> {
        std::iter::once((None, self.dir.as_path()))
            .chain(
                self.links
                    .iter()
                    .map(|l| (Some(l.project.as_str()), l.dir.as_path())),
            )
            .collect()
    }

    /// Its repositories of project `project` (`None`: the home one).
    pub fn repos_of<'a>(&'a self, project: Option<&'a str>) -> impl Iterator<Item = &'a Repo> {
        self.repos
            .iter()
            .filter(move |r| r.project.as_deref() == project)
    }

    /// Keep `new` among its repositories, in the order `repos` has them.
    /// They are no longer context or taken out.
    pub fn insert_repos(&mut self, new: Vec<Repo>) {
        let keys: Vec<String> = new.iter().map(Repo::key).collect();
        self.context.retain(|c| !keys.contains(&c.key()));
        self.removed.retain(|r| !keys.contains(&r.key()));
        let mut repos = std::mem::take(&mut self.repos);
        repos.extend(new);
        let rank = |r: &Repo| {
            r.project.as_deref().map_or(0, |id| {
                let at = self.links.iter().position(|l| l.project == id);
                at.map_or(self.links.len() + 1, |i| i + 1)
            })
        };
        // A home repository last: it ships once the others are in.
        repos.sort_by_cached_key(|r| (rank(r), self.is_home(r), r.name.clone()));
        self.repos = repos;
    }

    /// Its repositories in key order: the order patch-ids, setup and
    /// checks go in.
    pub fn repos_by_key(&self) -> Vec<&Repo> {
        let mut repos: Vec<&Repo> = self.repos.iter().collect();
        repos.sort_by_key(|r| r.key());
        repos
    }
}

/// A setting of a feature's projects' workflows, per project: the home
/// one's and each linked one's by id. `of` gives the one a repository's
/// own project sets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerProject<T> {
    pub home: T,
    pub links: BTreeMap<String, T>,
}

impl<T> PerProject<T> {
    /// The same `home` for every project, as for a feature of one.
    pub fn all(home: T) -> Self {
        Self {
            home,
            links: BTreeMap::new(),
        }
    }

    /// `repo`'s own project's setting; a project without one (gone from
    /// the store) gives nothing.
    pub fn of(&self, repo: &Repo) -> Option<&T> {
        match &repo.project {
            None => Some(&self.home),
            Some(p) => self.links.get(p),
        }
    }
}

impl PerProject<String> {
    /// What `repo` is called on screen, with these projects' names: its
    /// name, a linked project's as "<project>: <repo>".
    pub fn label(&self, repo: &Repo) -> String {
        self.label_of(repo.project.as_deref(), &repo.name)
    }

    /// The same of repository `name` of `project`, held by the feature or
    /// not.
    pub fn label_of(&self, project: Option<&str>, name: &str) -> String {
        match project {
            None => name.to_owned(),
            Some(id) => {
                let of = self.links.get(id).map_or(id, |p| p.as_str());
                format!("{of}: {name}")
            }
        }
    }
}

/// The Unix second now, as the feature code reads it (`clock::now_secs`).
pub use crate::sys::clock::now_secs as now;

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    /// `feature`, its stages up to `done` marked.
    fn done_up_to(done: Stage) -> Feature {
        let mut f = feature("x", 0);
        for stage in Stage::ALL.into_iter().filter(|s| *s <= done) {
            f.marks.insert(
                stage,
                Mark {
                    at: 1,
                    by: "you".into(),
                    note: String::new(),
                    patch: None,
                },
            );
        }
        f
    }

    #[test]
    fn a_done_stage_locks_once_the_next_has_made_something() {
        let f = done_up_to(Stage::Discover);
        let nothing = |_: Stage| false;
        let plan = |s: Stage| s == Stage::Plan;
        assert_eq!(f.standing(Stage::Plan, nothing), Standing::Open);
        assert_eq!(f.standing(Stage::Discover, nothing), Standing::Approved);
        assert_eq!(
            f.standing(Stage::Discover, plan),
            Standing::Locked(Stage::Plan)
        );
        // The next one done locks it, file or not.
        let f = done_up_to(Stage::Plan);
        assert_eq!(f.locked_by(Stage::Discover, nothing), Some(Stage::Plan));
        // Plan itself is still free while Build has made nothing: Build
        // writes no file, its run isn't output.
        assert_eq!(f.locked_by(Stage::Plan, nothing), None);
        // A record counts as much as a file.
        let mut f = done_up_to(Stage::ManualTest);
        assert_eq!(f.locked_by(Stage::ManualTest, nothing), None);
        f.shipping.prs.push(Pr {
            repo: "api".into(),
            url: "https://example.test/1".into(),
        });
        assert_eq!(f.locked_by(Stage::ManualTest, nothing), Some(Stage::Ship));
        // The last stage has none after it.
        let f = done_up_to(Stage::Ship);
        assert_eq!(f.standing(Stage::Ship, nothing), Standing::Approved);
    }

    #[test]
    fn what_a_stage_left_before_going_back_holds_nothing() {
        // Stale marks removed: Plan's file is there, Discover the current.
        let f = feature("x", 0);
        let plan = |s: Stage| s == Stage::Plan;
        assert_eq!(f.current(), Some(Stage::Discover));
        assert_eq!(f.standing(Stage::Discover, plan), Standing::Open);
    }

    #[test]
    fn a_run_number_is_never_used_twice() {
        let run = |n| agents::StageRun {
            n,
            ..agents::StageRun::default()
        };
        let mut f = done_up_to(Stage::Plan);
        // The reviewer, the writer, then the reviewer back and forgotten.
        f.runs.insert(Stage::PlanReview, run(2));
        f.forget_run(Stage::PlanReview);
        f.runs.insert(Stage::PlanReview, run(1));
        f.forget_run(Stage::PlanReview);
        assert_eq!(f.next_run(Stage::PlanReview), 3);
    }

    #[test]
    fn contexts_stay_on_runs_rounds_and_milestones() {
        use crate::ai_work::context::Context;
        let ctx = |used| Context {
            used,
            window: Some(1_000_000),
        };
        let mut f = feature("x", 0);
        let run = |n| agents::StageRun {
            n,
            pane: Some("p".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, run(1));
        let read = |n, used| BTreeMap::from([(Stage::Build, (n, ctx(used)))]);
        // Once its agent is gone, one more read is its last: kept however small.
        let mut h = feature("z", 0);
        h.runs.insert(Stage::Build, run(1));
        assert!(h.contexts_read(&read(1, 20_000), &[]));
        h.runs.get_mut(&Stage::Build).unwrap().pane = None;
        assert!(h.contexts_read(&read(1, 21_000), &[]));
        let last = &h.runs[&Stage::Build];
        assert_eq!((last.context, last.context_last), (Some(ctx(21_000)), true));
        assert!(!h.contexts_read(&read(1, 22_000), &[]));
        let ms = |ticked: usize| -> Vec<(bool, String)> {
            ["API", "UI", "Docs"]
                .iter()
                .enumerate()
                .map(|(i, m)| (i < ticked, m.to_string()))
                .collect()
        };
        // Nothing ticked: the run keeps it, nothing more.
        assert!(f.contexts_read(&read(1, 20_000), &ms(0)));
        assert_eq!(f.runs[&Stage::Build].context, Some(ctx(20_000)));
        assert!(f.milestone_tokens.is_empty());
        // A small move isn't worth a save, but is kept.
        assert!(!f.contexts_read(&read(1, 25_000), &ms(0)));
        assert_eq!(f.runs[&Stage::Build].context, Some(ctx(25_000)));
        // The first milestone took all the run's context; the next, its growth.
        assert!(f.contexts_read(&read(1, 50_000), &ms(1)));
        assert!(f.contexts_read(&read(1, 80_000), &ms(2)));
        let used: Vec<_> = f
            .milestone_tokens
            .iter()
            .map(|m| (m.name.as_str(), m.used))
            .collect();
        assert_eq!(used, [("API", Some(50_000)), ("UI", Some(30_000))]);
        // A fresh run counts from nothing; a read of another run is not its.
        f.runs.insert(Stage::Build, run(2));
        assert!(!f.contexts_read(&read(1, 90_000), &ms(2)));
        assert!(f.contexts_read(&read(2, 40_000), &ms(3)));
        assert_eq!(f.milestone_tokens[2].used, Some(40_000));
        assert_eq!(f.runs[&Stage::Build].context, Some(ctx(40_000)));
        // Two first seen ticked at once can't be told apart.
        let mut g = feature("y", 0);
        g.runs.insert(Stage::Build, run(1));
        g.contexts_read(&read(1, 60_000), &ms(2));
        assert!(g.milestone_tokens.iter().all(|m| m.used.is_none()));
        // A fix round made by run 2 keeps its context, the newest of them.
        let round = |n| {
            let mut r = fix_round::FixRound::new(n, "", "/i".into(), Stage::AiReview, 0)
                .at(fix_round::FixPhase::Fixing);
            r.trail = fix_round::Trail {
                build_run: Some(2),
                ..Default::default()
            };
            r
        };
        f.past_rounds.push(round(1));
        f.fix_round = Some(round(2));
        assert!(f.contexts_read(&read(2, 70_000), &ms(3)));
        assert_eq!(
            f.fix_round.as_ref().unwrap().trail.context,
            Some(ctx(70_000))
        );
        assert_eq!(f.past_rounds[0].trail.context, None);
        // Its fix group at work keeps what it costs, by its agent's run.
        let group = |run, from| fix_round::GroupTokens {
            group: 1,
            run,
            from: Some(from),
            ..Default::default()
        };
        let trail = &mut f.fix_round.as_mut().unwrap().trail;
        trail.groups.push(group(2, 70_000));
        assert!(f.contexts_read(&read(2, 75_000), &ms(3)));
        let kept = |f: &Feature| f.fix_round.as_ref().unwrap().trail.groups[0];
        assert_eq!(kept(&f).used(), Some(5_000));
        // Compacted on the way: what it cost isn't known.
        f.contexts_read(&read(2, 30_000), &ms(3));
        assert!(kept(&f).compacted && kept(&f).used().is_none());
        // Another run's reading isn't the group's.
        f.fix_round.as_mut().unwrap().trail.groups = vec![group(9, 0)];
        f.contexts_read(&read(2, 80_000), &ms(3));
        assert_eq!(kept(&f).context, None);
    }

    #[test]
    fn fix_rounds_keep_where_the_code_stood_when_their_fixes_went_and_ended() {
        let mut f = feature("x", 0);
        f.fix_round = Some(
            fix_round::FixRound::new(1, "1 failure", "/i".into(), Stage::ManualTest, 0)
                .at(fix_round::FixPhase::Ready),
        );
        f.fix_asked.insert(1, Stage::ManualTest);
        let heads = |h: &str| BTreeMap::from([("api".to_owned(), h.to_owned())]);
        // No reading at hand: the next one gives where they start.
        let sent = fix_round::FixesSent::default;
        assert!(f.fixes_sent(100, None, sent()));
        assert!(f.fix_round.as_ref().unwrap().trail.from.is_empty());
        assert!(!f.rounds_read(&heads("a0"), 99));
        assert!(f.rounds_read(&heads("a1"), 101));
        // Sent again, it keeps where it started.
        f.fix_round.as_mut().unwrap().stop("it stopped".into(), 140);
        assert!(f.fixes_sent(150, Some(&heads("a9")), sent()));
        let trail = &f.fix_round.as_ref().unwrap().trail;
        assert_eq!((trail.went, trail.from.clone()), (Some(100), heads("a1")));
        // Over, the next reading gives where they end.
        let mut round = f.fix_round.take().unwrap();
        round.over(200);
        fix_round::keep_past(&mut f.past_rounds, round.clone());
        f.last_fix_round = Some(round);
        assert!(f.rounds_read(&heads("a2"), 201));
        assert_eq!(f.past_rounds[0].trail.to, heads("a2"));
        assert_eq!(f.rounds_of(Stage::ManualTest).len(), 1);
        assert!(f.rounds_of(Stage::CodeReview).is_empty());
        // Reopened, it goes on to HEAD again.
        assert!(f.fixes_sent(300, None, sent()));
        assert!(f.fix_round.as_ref().unwrap().trail.to.is_empty());
    }

    #[test]
    fn an_older_record_s_fix_rounds_are_brought_to_their_state() {
        let round = |n: u32| {
            serde_json::json!({
                "n": n, "what": "1 finding", "input": "/i", "stage": "ai-review",
                "phase": "fixing", "asked": 10, "ready": 20, "stalled": "it stopped",
            })
        };
        let mut json = serde_json::to_value(feature("x", 0)).unwrap();
        json["version"] = 6.into();
        json["fix_round"] = round(3);
        json["last_fix_round"] = round(2);
        json["past_rounds"] = serde_json::json!([round(1)]);
        let mut f: Feature = serde_json::from_value(json).unwrap();
        assert!(f.migrate(99) && f.version == VERSION);
        let rounds = (f.fix_round.iter().chain(&f.last_fix_round)).chain(&f.past_rounds);
        for round in rounds {
            assert_eq!((round.stopped_at(), round.written()), (Some(10), Some(20)));
        }
        // Saved, it reads back as it is.
        let kept = serde_json::to_string(&f).unwrap();
        assert!(!kept.contains("\"stalled\""), "{kept}");
        let mut back: Feature = serde_json::from_str(&kept).unwrap();
        assert!(!back.migrate(100));
        assert_eq!(back, f);
    }

    #[test]
    fn the_last_fix_round_opens_again_on_the_stage_it_is_at() {
        let round = |stage| {
            fix_round::FixRound::new(1, "1 finding", "/d/a.md".into(), stage, 1)
                .at(fix_round::FixPhase::Fixing)
        };
        let again = |f: &mut Feature| f.fixes_sent(9, None, Default::default());
        let mut f = feature("a", 1);
        let at = f.current().unwrap();
        f.last_fix_round = Some(round(Stage::Discover));
        assert!(again(&mut f));
        assert_eq!(f.fix_round.as_ref().map(|r| r.stage), Some(at));
        assert_eq!(f.last_fix_round, None);
        // A later stage that asked keeps it: its card stays on that page.
        let mut later = feature("a", 1);
        later.last_fix_round = Some(round(Stage::Ship));
        assert!(again(&mut later));
        assert_eq!(later.fix_round.as_ref().map(|r| r.stage), Some(Stage::Ship));
        // Open again, it isn't over.
        let mut over = feature("a", 1);
        let mut ended = round(Stage::Ship);
        ended.over(5);
        over.last_fix_round = Some(ended);
        assert!(again(&mut over));
        assert_eq!(over.fix_round.as_ref().map(|r| r.ended), Some(None));
        // With none open and none over, there is nothing to send.
        assert!(!again(&mut feature("a", 1)));
        // Starting over the stage that asked, or one before, forgets it.
        let mut f = feature("b", 1);
        f.tick(1, "gerdr", None);
        let at = f.current().unwrap();
        f.last_fix_round = Some(round(at));
        assert!(f.start_over(at, 2));
        assert_eq!(f.last_fix_round, None);
        // One asked for earlier on stays.
        let mut f = feature("c", 1);
        f.tick(1, "gerdr", None);
        let at = f.current().unwrap();
        f.last_fix_round = Some(round(Stage::Discover));
        assert!(at > Stage::Discover);
        assert!(f.start_over(at, 2));
        assert!(f.last_fix_round.is_some());
    }

    #[test]
    fn starting_over_forgets_only_the_current_stage_and_keeps_counting() {
        let mut f = done_up_to(Stage::PlanReview);
        f.runs.insert(
            Stage::Build,
            agents::StageRun {
                n: 2,
                ..agents::StageRun::default()
            },
        );
        assert_eq!(f.next_run(Stage::Build), 3);
        // Only the current stage starts over.
        assert!(!f.start_over(Stage::Plan, 5));
        assert!(f.is_done(Stage::Plan));
        assert!(f.start_over(Stage::Build, 5));
        assert!(!f.runs.contains_key(&Stage::Build));
        // Its next run takes the next number, for chats kept apart.
        assert_eq!(f.next_run(Stage::Build), 3);
        assert_eq!(f.history.last().unwrap().what, "Build started over");
        // What it recorded goes.
        let mut f = done_up_to(Stage::ManualTest);
        f.shipping.prs.push(Pr {
            repo: "api".into(),
            url: "https://example.test/1".into(),
        });
        assert!(f.start_over(Stage::Ship, 5));
        assert!(f.shipping.is_empty());
        assert_eq!(f.standing(Stage::ManualTest, |_| false), Standing::Approved);
    }

    pub(crate) use crate::git::runner::tests::{Temp, commit, run, try_run};

    /// A feature over repositories `names` under `t`, all of them touched
    /// but those in `untouched`, each worktree on `feature/f` from main.
    pub(crate) fn feature_over(t: &Temp, names: &[&str], untouched: &[&str]) -> Feature {
        let dir = t.0.join(".features/f");
        std::fs::create_dir_all(&dir).unwrap();
        let repos = names
            .iter()
            .map(|name| {
                let main = t.repo(name, "main");
                let worktree = dir.join(name);
                let touched = !untouched.contains(name);
                let w = worktree.to_str().unwrap();
                if touched {
                    run(&main, &["worktree", "add", "-q", "-b", "feature/f", w]);
                } else {
                    run(&main, &["worktree", "add", "-q", "--detach", w]);
                }
                Repo {
                    name: (*name).into(),
                    base_commit: run(&main, &["rev-parse", "main"]).trim().into(),
                    main,
                    base: "main".into(),
                    worktree,
                    touched,
                    branch: touched.then(|| "feature/f".into()),
                    project: None,
                }
            })
            .collect();
        Feature {
            version: VERSION,
            kind: Default::default(),
            writer: None,
            slug: "f".into(),
            title: "Log in".into(),
            project: "p".into(),
            created: 1,
            root: t.0.clone(),
            dir,
            multi: true,
            repos,
            links: Vec::new(),
            status: Status::Open,
            marks: Default::default(),
            run_counts: Default::default(),
            context: Vec::new(),
            removed: Vec::new(),
            history: Vec::new(),
            shipping: Default::default(),
            ship_plan: Default::default(),
            runs: Default::default(),
            own_agents: Vec::new(),
            research: Vec::new(),
            stage_agents: Default::default(),
            fresh_fixes: false,
            stage_machines: Default::default(),
            setups_elsewhere: Vec::new(),
            came_from: None,
            epoch: 0,
            stage_models: Default::default(),
            stage_efforts: Default::default(),
            effort_defaults: false,
            retro_into: None,
            retro_filed: Vec::new(),
            skills: Vec::new(),
            issue: None,
            fresh_milestones: false,
            milestone_tokens: Vec::new(),
            setup: None,
            checks: Default::default(),
            skip_checks: Default::default(),
            verify: None,
            sandbox: None,
            sandbox_picks: Default::default(),
            review: None,
            plan_review: None,
            viewed: Default::default(),
            manual: None,
            fix_round: None,
            last_fix_round: None,
            verify_fixes: Vec::new(),
            verify_failed: Vec::new(),
            fix_asked: Default::default(),
            comment_fixes: Vec::new(),
            ran_once: Default::default(),
            fix_rounds: 0,
            past_rounds: Vec::new(),
            drafts: Vec::new(),
            carry: None,
            unverified: None,
            checks_due: false,
            back_from: None,
        }
    }

    /// Link project `project` to `f`: repositories `names` in folder
    /// `<t>/<project>` (its root), touched but those in `untouched`, each
    /// worktree in `<root>/.features/f`, as `feature_over` makes them.
    pub(crate) fn link_over(
        t: &Temp,
        f: &mut Feature,
        project: &str,
        names: &[&str],
        untouched: &[&str],
    ) {
        let root = t.0.join(project);
        let dir = root.join(".features/f");
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            let main = root.join(name);
            std::fs::create_dir_all(&main).unwrap();
            run(&main, &["init", "-q", "-b", "main"]);
            commit(&main, "a", "first");
            let worktree = dir.join(name);
            let touched = !untouched.contains(name);
            let w = worktree.to_str().unwrap();
            if touched {
                run(&main, &["worktree", "add", "-q", "-b", "feature/f", w]);
            } else {
                run(&main, &["worktree", "add", "-q", "--detach", w]);
            }
            f.repos.push(Repo {
                name: (*name).into(),
                base_commit: run(&main, &["rev-parse", "main"]).trim().into(),
                main,
                base: "main".into(),
                worktree,
                touched,
                branch: touched.then(|| "feature/f".into()),
                project: Some(project.into()),
            });
        }
        f.links.push(Link {
            project: project.into(),
            root,
            dir,
            multi: true,
        });
    }

    pub(crate) fn feature(slug: &str, created: u64) -> Feature {
        Feature {
            version: VERSION,
            kind: Default::default(),
            writer: None,
            slug: slug.into(),
            title: format!("Feature {slug}"),
            project: "p".into(),
            created,
            root: PathBuf::from("/r"),
            dir: PathBuf::from("/r/.features").join(slug),
            multi: false,
            repos: Vec::new(),
            links: Vec::new(),
            status: Status::Open,
            marks: BTreeMap::new(),
            history: Vec::new(),
            shipping: Shipping::default(),
            ship_plan: Default::default(),
            run_counts: BTreeMap::new(),
            context: Vec::new(),
            removed: Vec::new(),
            runs: BTreeMap::new(),
            own_agents: Vec::new(),
            research: Vec::new(),
            stage_agents: BTreeMap::new(),
            fresh_fixes: false,
            stage_machines: BTreeMap::new(),
            setups_elsewhere: Vec::new(),
            came_from: None,
            epoch: 0,
            stage_models: Default::default(),
            stage_efforts: Default::default(),
            effort_defaults: false,
            retro_into: None,
            retro_filed: Vec::new(),
            skills: Vec::new(),
            issue: None,
            fresh_milestones: false,
            milestone_tokens: Vec::new(),
            setup: None,
            checks: Default::default(),
            skip_checks: Default::default(),
            verify: None,
            sandbox: None,
            sandbox_picks: Default::default(),
            review: None,
            plan_review: None,
            viewed: Default::default(),
            manual: None,
            fix_round: None,
            last_fix_round: None,
            verify_fixes: Vec::new(),
            verify_failed: Vec::new(),
            fix_asked: Default::default(),
            comment_fixes: Vec::new(),
            ran_once: Default::default(),
            fix_rounds: 0,
            past_rounds: Vec::new(),
            drafts: Vec::new(),
            carry: None,
            unverified: None,
            checks_due: false,
            back_from: None,
        }
    }

    #[test]
    fn ticks_go_in_order_and_ship_finishes() {
        let mut f = feature("a", 1);
        assert_eq!(f.current(), Some(Stage::Discover));
        assert_eq!(f.tick(10, "you", None), Some(Stage::Discover));
        assert_eq!(f.tick(11, "you", None), Some(Stage::Plan));
        assert!(f.is_done(Stage::Plan));
        assert_eq!(f.current(), Some(Stage::PlanReview));
        assert_eq!(f.marks[&Stage::Plan].at, 11);
        assert_eq!(f.marks[&Stage::Plan].by, "you");
        assert_eq!(f.history.last().unwrap().what, "Plan approved");
        for _ in 2..8 {
            f.tick(12, "you", None).unwrap();
            assert_eq!(f.status, Status::Open);
        }
        assert_eq!(f.tick(13, "you", None), Some(Stage::Ship));
        assert_eq!(f.status, Status::Done);
        assert_eq!(f.tick(14, "you", None), None);
        assert_eq!(f.history.len(), 9);
    }

    #[test]
    fn untick_clears_later_stages_and_reopens() {
        let mut f = feature("a", 1);
        for _ in 0..9 {
            f.tick(1, "you", None);
        }
        assert_eq!(f.status, Status::Done);
        assert!(f.untick(Stage::AiReview, 5));
        assert_eq!(f.status, Status::Open);
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert!(f.is_done(Stage::Verify));
        assert!(!f.is_done(Stage::Ship));
        assert_eq!(f.history.last().unwrap().what, "AI review to do again");
        let len = f.history.len();
        assert!(!f.untick(Stage::Ship, 6));
        assert_eq!(f.history.len(), len);
    }

    #[test]
    fn a_code_change_sends_bound_marks_back() {
        let mut f = feature("a", 1);
        f.tick(1, "you", Some("p1"));
        f.tick(1, "you", Some("p1"));
        f.tick(1, "you", Some("p1"));
        // The stages before Build keep no patch: they hold whatever the code.
        assert!(f.marks[&Stage::Plan].patch.is_none());
        assert_eq!(f.stale("p2"), None);
        f.tick(2, "you", Some("p1"));
        f.tick(3, "you", Some("p2"));
        assert_eq!(f.stale("p1"), Some(Stage::Verify));
        assert_eq!(f.stale("p2"), Some(Stage::Build));
        assert_eq!(f.invalidate("p1", 5), Some(Stage::Verify));
        assert_eq!(f.current(), Some(Stage::Verify));
        assert!(f.is_done(Stage::Build));
        assert_eq!(
            f.history.last().unwrap().what,
            "Code changed: Verify to do again"
        );
        assert_eq!(f.invalidate("p1", 6), None);
        // A mark without a patch never held for any code.
        f.marks.get_mut(&Stage::Build).unwrap().patch = None;
        assert_eq!(f.stale("p1"), Some(Stage::Build));
    }

    #[test]
    fn a_mark_that_goes_leaves_that_its_stage_ran_once() {
        let mut f = feature("a", 1);
        for at in 0..6 {
            f.tick(at, "you", Some("p1"));
        }
        assert!(f.ran_once.is_empty());
        // The code changes: Build on go, and when they were marked stays.
        assert_eq!(f.invalidate("p2", 9), Some(Stage::Build));
        assert_eq!(f.current(), Some(Stage::Build));
        let ran: Vec<_> = f.ran_once.iter().map(|(s, at)| (*s, *at)).collect();
        assert_eq!(
            ran,
            [(Stage::Build, 3), (Stage::Verify, 4), (Stage::AiReview, 5)]
        );
        // Marked again, it has its mark instead.
        f.tick(10, "you", Some("p2"));
        // The stage it was at had got somewhere, with no mark to go.
        f.tick(10, "you", Some("p2"));
        f.tick(10, "you", Some("p2"));
        assert_eq!(f.current(), Some(Stage::CodeReview));
        f.viewed.0.insert("api/a.rs".into(), "blob".into());
        assert_eq!(f.invalidate("p3", 10), Some(Stage::Build));
        assert_eq!(f.ran_once[&Stage::CodeReview], 10);
        f.tick(10, "you", Some("p3"));
        assert!(!f.ran_once.contains_key(&Stage::Build));
        assert!(f.ran_once.contains_key(&Stage::Verify));
        // Reopening leaves the same, and starting over forgets from there on.
        assert!(f.untick(Stage::Build, 11));
        assert_eq!(f.ran_once[&Stage::Build], 10);
        assert!(f.start_over(Stage::Build, 12));
        assert!(f.ran_once.is_empty());
    }

    #[test]
    fn manual_test_fixes_keep_the_marks() {
        let mut f = feature("a", 1);
        while f.current() != Some(Stage::ManualTest) {
            f.tick(1, "you", Some("p1"));
        }
        // No round of Manual test's: the code changing sends it back.
        assert!(!f.keep_marks("p2", 2));
        let mut kept = f.clone();
        assert_eq!(f.invalidate("p2", 2), Some(Stage::Build));
        // Its round's commits leave every mark, moved onto the new code.
        kept.carry = Some(3);
        assert!(!kept.keep_marks("p1", 2));
        assert!(kept.keep_marks("p2", 2));
        assert_eq!(kept.current(), Some(Stage::ManualTest));
        assert_eq!(kept.stale("p2"), None);
        assert_eq!(
            kept.history.last().unwrap().what,
            "Code changed by fix round 3: marks kept"
        );
        // Away from Manual test it doesn't hold.
        kept.untick(Stage::CodeReview, 3);
        assert!(!kept.keep_marks("p3", 3));
        assert_eq!(kept.invalidate("p3", 3), Some(Stage::Build));
        assert_eq!(kept.carry, None);
        // Verify done again as a stage, nothing waits on it apart.
        let mut f = feature("a", 1);
        while f.current() != Some(Stage::ManualTest) {
            f.tick(1, "you", Some("p1"));
        }
        f.unverified = Some("p3".into());
        f.manual = Some(manual::ManualTest::default());
        assert!(f.untick(Stage::Verify, 4));
        assert_eq!(f.unverified, None);
        // What Manual test found stays for when it is reached again.
        assert_eq!(f.current(), Some(Stage::Verify));
        assert!(f.manual.is_some());
    }

    #[test]
    fn a_done_feature_is_not_invalidated() {
        let mut f = feature("a", 1);
        for _ in 0..9 {
            f.tick(1, "you", Some("p1"));
        }
        assert_eq!(f.status, Status::Done);
        assert_eq!(f.invalidate("p2", 2), None);
        assert_eq!(f.current(), None);
        f.status = Status::Abandoned;
        assert_eq!(f.invalidate("p2", 2), None);
    }

    #[test]
    fn cursor_gets_each_repository_of_a_folder_of_several_as_a_root() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &["web"]);
        let data = Path::new("/data");
        let (api, web) = (f.dir.join("api"), f.dir.join("web"));
        assert_eq!(
            f.agent_dirs_for("cursor-agent --model x", data),
            [data.to_path_buf(), api.clone(), web.clone()],
            "an untouched repository too: its worktree is there to read"
        );
        assert_eq!(
            f.agent_dirs_for("env A=1 cursor-agent", data),
            [data.to_path_buf(), api.clone(), web.clone()]
        );
        for other in ["claude", "codex"] {
            assert_eq!(f.agent_dirs_for(other, data), [data.to_path_buf()]);
        }

        // The CLI refuses a root that doesn't exist.
        std::fs::remove_dir_all(&web).unwrap();
        assert_eq!(
            f.agent_dirs_for("cursor-agent", data),
            [data.to_path_buf(), api.clone()]
        );

        // The folder it starts in is its first root already. The repository
        // left out of the feature is let in as main, for reading.
        f.repos[0].worktree = f.dir.clone();
        let web_main = f.repos[1].main.clone();
        f.repos.truncate(1);
        assert_eq!(
            f.agent_dirs_for("cursor-agent", data),
            [data.to_path_buf(), web_main]
        );
    }

    #[test]
    fn linked_repos_have_their_own_keys_and_folders() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        link_over(&t, &mut f, "other", &["api", "web"], &["web"]);
        let keys: Vec<String> = f.repos.iter().map(Repo::key).collect();
        assert_eq!(keys, ["api", "other:api", "other:web"]);
        assert!(f.many_repos());
        assert_eq!(f.repo("other:web").unwrap().name, "web");
        assert!(f.repo("web").is_none());
        let linked = f.repo("other:api").unwrap();
        assert_eq!(f.dir_of(linked), t.0.join("other/.features/f"));
        assert_eq!(f.dir_of(&f.repos[0]), f.dir);
        let folders: Vec<_> = f.folders().into_iter().map(|(p, _)| p).collect();
        assert_eq!(folders, [None, Some("other")]);
        assert_eq!(f.repos_of(Some("other")).count(), 2);
        assert_eq!(
            f.agent_dirs(Path::new("/data")),
            [PathBuf::from("/data"), t.0.join("other/.features/f")]
        );
        let modes = PerProject {
            home: 1,
            links: [("other".to_owned(), 2)].into(),
        };
        assert_eq!(modes.of(&f.repos[0]), Some(&1));
        assert_eq!(modes.of(linked), Some(&2));
        // An old record, without links or projects, loads as it was; so
        // does one from when T3 Code ran its stages, what was of it dropped.
        let old = r#"{"slug":"a","title":"A","project":"p","created":1,"root":"/r",
            "dir":"/r/.features/a","multi":false,"repos":[{"name":"r","main":"/r",
            "base":"main","base_commit":"c","worktree":"/r/.features/a","touched":true}],
            "t3_threads":{"t1":["plan-review","T3 Code"]},
            "runs":{"plan":{"n":1,"agent":"T3 Code","command":"t3","started":1,
            "prompt":"/p","template":"builtin:plan@1","t3":{"thread":{"id":"t1"}}}}}"#;
        let old: Feature = serde_json::from_str(old).unwrap();
        assert!(old.links.is_empty() && old.repos[0].project.is_none());
        assert!(old.context.is_empty() && old.removed.is_empty());
        assert!(!old.runs[&Stage::Plan].live());
        assert_eq!(old.repos[0].key(), "r");
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Feature>(&json).unwrap(), f);
    }

    #[test]
    fn log_adds_an_event() {
        let mut f = feature("a", 1);
        f.log(3, "touched x");
        assert_eq!(
            f.history,
            vec![Event {
                at: 3,
                what: "touched x".into()
            }]
        );
    }

    #[test]
    fn context_and_removed_stay_apart_and_an_added_repository_leaves_both() {
        let mut f = feature("a", 1);
        let docs = ContextRepo {
            name: "docs".into(),
            main: "/r/docs".into(),
            project: None,
        };
        f.note_removed(None, "auth".into(), 5);
        f.note_removed(Some("ops".into()), "infra".into(), 6);
        assert_eq!(f.removed[0].key(), "ops:infra", "latest first");
        f.add_context(docs.clone());
        f.add_context(docs.clone());
        assert_eq!(f.context.len(), 1);
        let data = Path::new("/data/a");
        assert_eq!(
            f.agent_dirs(data),
            [PathBuf::from("/data/a"), PathBuf::from("/r/docs")]
        );
        // A removed one added as context is no longer removed.
        f.add_context(ContextRepo {
            name: "auth".into(),
            main: "/r/auth".into(),
            project: None,
        });
        assert_eq!(f.removed.len(), 1);
        // One added to the feature is neither.
        let repo = |name: &str| Repo {
            name: name.into(),
            main: PathBuf::new(),
            base: "main".into(),
            base_commit: String::new(),
            worktree: PathBuf::new(),
            touched: true,
            branch: None,
            project: None,
        };
        f.note_removed(None, "web".into(), 7);
        f.insert_repos(vec![repo("web"), repo("docs")]);
        assert!(!f.removed.iter().any(|r| r.key() == "web"));
        assert!(!f.context.iter().any(|c| c.key() == "docs"));
        // It survives the record, and a record without them reads as empty.
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Feature>(&json).unwrap(), f);
        let mut bare = feature("a", 1);
        bare.context.clear();
        let json = serde_json::to_string(&bare).unwrap();
        assert!(!json.contains("context") && !json.contains("removed"));
    }

    /// A record of conflicts taken on in one repository, from before all
    /// were taken on at once, reads as one taking that repository on; one
    /// written now reads back as it was.
    #[test]
    fn an_old_resolving_record_reads_as_one_repository() {
        let old = r#"{"at":5,"repo":"api","onto":"origin/main","onto_sha":"b","before":"a",
            "files":["x.rs"],"agent":"claude","n":2,"planning":false}"#;
        let r: Resolving = serde_json::from_str(old).unwrap();
        assert_eq!(r.names(), "api");
        assert_eq!(r.onto(), "origin/main");
        assert_eq!(
            r.taking("api").map(|t| t.files.clone()),
            Some(vec!["x.rs".to_owned()])
        );
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"repos\":[{\"repo\":\"api\""), "{json}");
        assert_eq!(serde_json::from_str::<Resolving>(&json).unwrap(), r);
    }
}
