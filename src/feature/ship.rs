//! Shipping a feature, and what stops it.
//!
//! `probe` reads a feature for the panel, off the UI thread: its patch-id,
//! its guards, and when Ship is its stage, what can stop each step of it
//! (`ShipCheck`). Which steps run is the page's ticks (`ShipPlan`), so
//! `plan_actions` says what shipping does from the two, with no new probe.
//! Each repository with commits goes its own way (`Route`):
//!
//! - through origin (`run_steps`), in the feature's order (home project
//!   first, then each link): allow the push (`hook::allow`), push
//!   `feature/<slug>` with its upstream, guard it again, and open a pull
//!   request into its base with `gh pr create`, or keep the one open for the
//!   branch already. With more than one, every body links the others
//!   (`gh pr edit`).
//! - squash (`squash`): in each repository's own main worktree in turn (a
//!   linked project's too), the branch squashed into the base and
//!   committed, with the message the user edited in the Ship sheet
//!   (`squash_message` fills it first). When ticked, `feature/<slug>` goes
//!   to origin first, as through origin. The feature is done once every
//!   such branch reads as merged (`Probe::merged`), then those ticked go to
//!   origin (`push_base`).
//! - nothing: it stays as it is. With no step ticked anywhere, the feature
//!   finishes without shipping, once the user says so.
//!
//! A pull request's review ships the same way (ADR 0032): each pull request
//! it reviews has its fixes pushed to its branch first, its own
//! repositories go as above, and the pull requests ticked to merge merge on
//! GitHub last (`PullCheck`).
//!
//! Runs git and gh: call it off the UI thread (checklist D3).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use super::{
    Feature, PerProject, Pr, Repo, RepoPlan, Route, ShipDone, ShipMode, ShipStep, Stage, Status,
    hook::{self, Guard},
    layout::{merged_into_base, shown},
    page,
    patch::{self, Reading},
};
use crate::{
    git as gitinfo,
    git::runner::{self, Reach},
};

/// One step of shipping, in the order they run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    /// Put `feature/<slug>` of `repo` back on its worktree, on no branch
    /// (a detached HEAD), at its commit: the branch is in that commit's
    /// history (`RepoCheck::reattach`). Before any other step of `repo`.
    Reattach { repo: String },
    /// Push `feature/<slug>` of `repo` to origin.
    Push { repo: String },
    /// Open a pull request of `repo` into `base`.
    OpenPr { repo: String, base: String },
    /// Keep `repo`'s pull request open for the branch already: the push
    /// updates it.
    KeepPr { repo: String, url: String },
    /// Link the pull requests to each other in their bodies.
    LinkPrs,
    /// Squash `feature/<slug>` of `repo` into `base` in its main worktree.
    Squash { repo: String, base: String },
    /// Push `base` of `repo` to origin, once squashed.
    PushBase { repo: String, base: String },
    /// Push the fixes made in `repo` to reviewed pull request `number`'s
    /// branch `head_ref` on GitHub (ADR 0032): first of all.
    PushPr {
        repo: String,
        number: u64,
        head_ref: String,
    },
    /// Merge reviewed pull request `number` of `repo` into `base` on GitHub:
    /// last of all, once the rest went.
    MergePr {
        repo: String,
        number: u64,
        base: String,
    },
}

impl Action {
    /// In words, for the Ship sheet, as the Ship page's rows say it:
    /// "Push feature/x to origin", "Open a pull request into dev". With
    /// several repositories (`one` false) each names its own: "Push
    /// feature/x of services-api to origin".
    pub fn label(&self, branch: &str, one: bool) -> String {
        let named = |word: &str, repo: &str| match one {
            true => String::new(),
            false => format!(" {word} {repo}"),
        };
        match self {
            Self::Reattach { repo } => {
                format!("Put {branch} back on the worktree{}", named("of", repo))
            }
            Self::Push { repo } => format!("Push {branch}{} to origin", named("of", repo)),
            Self::OpenPr { repo, base } => {
                format!("Open a pull request into {base}{}", named("for", repo))
            }
            Self::KeepPr { repo, url } => {
                format!("Keep the pull request open{}: {url}", named("for", repo))
            }
            Self::LinkPrs => "Link the pull requests to each other".into(),
            Self::Squash { repo, base } => {
                format!("Squash {branch} into {base}{}", named("in", repo))
            }
            Self::PushBase { repo, base } => {
                format!("Push {base}{} to origin", named("of", repo))
            }
            Self::PushPr {
                number, head_ref, ..
            } => format!("Push the fixes of #{number} to {head_ref}"),
            Self::MergePr { number, base, .. } => {
                format!("Merge #{number} into {base} on GitHub")
            }
        }
    }
}

/// What can stop a feature shipping, however its ticks stand.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShipCheck {
    /// What stops any shipping, one line each ("services-api has uncommitted
    /// changes"). Finishing without shipping goes on regardless.
    pub blockers: Vec<String>,
    /// The repositories it can ship: those with commits, not merged yet.
    pub repos: Vec<RepoCheck>,
    /// A pull request's review: the pull requests it reviews (ADR 0032).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pulls: Vec<PullCheck>,
    /// What is worth knowing but stops nothing ("aft-backend has no
    /// commits: left out").
    pub notes: Vec<String>,
    /// Its code couldn't be read: nothing is known of what it would do,
    /// not even that it would do nothing.
    pub unread: bool,
}

/// A repository `ShipCheck` found to ship.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepoCheck {
    /// Its `Repo::key`.
    pub key: String,
    /// The branch it merges into.
    pub base: String,
    /// Where its base is checked out (`base_tree`): its squash goes there.
    pub tree: PathBuf,
    /// Its commits on the feature's branch.
    pub commits: usize,
    /// The route it takes without a pick (`mode_of`).
    pub route: Route,
    /// Why it can't go through origin, if so.
    pub no_origin: Option<String>,
    /// Why it can't merge into its base in its main worktree, if so.
    pub no_merge: Option<String>,
    /// Its branch reads as merged into its base already: by a squash of
    /// the feature's, or its pull request merged on GitHub.
    pub merged: bool,
    /// The commit its worktree is on, if read.
    pub head: Option<String>,
    /// The commit origin's `feature/<slug>` was at when last fetched, if
    /// known.
    pub pushed: Option<String>,
    /// Its worktree is on no branch, and `feature/<slug>` goes back on its
    /// commit losing nothing: Ship does that first (`Action::Reattach`).
    pub reattach: bool,
    /// Merged: the commits of its base here that origin's base lacks, as
    /// last fetched; none when that couldn't be read.
    pub unpushed: Option<usize>,
    /// It holds the team's record of the feature (`record::home_repo`): its
    /// base is pushed after the squash from the start, or the teammates'
    /// retros never see the record.
    pub records: bool,
}

impl RepoCheck {
    /// What it does until a tick says otherwise.
    pub fn plan(&self) -> RepoPlan {
        RepoPlan {
            push_base: self.records,
            ..RepoPlan::new(self.route)
        }
    }

    /// Why `step` can't run, if so.
    pub fn why_not(&self, step: ShipStep) -> Option<&str> {
        match step {
            ShipStep::Push | ShipStep::OpenPr | ShipStep::PushBranch | ShipStep::PushBase => {
                self.no_origin.as_deref()
            }
            ShipStep::Merge => self.no_merge.as_deref(),
            ShipStep::PushPr | ShipStep::MergePr => None,
        }
    }

    /// Its squash waits for its base to be pulled: its branch took in
    /// commits of origin's base that the base here lacks (`pull_base`).
    pub fn pulls_base(&self) -> bool {
        (self.no_merge.as_deref()).is_some_and(|why| why.ends_with(&pull_first(&self.base)))
    }
}

/// A pull request a review reviews, as `ShipCheck` found it: what its Push
/// and Merge ticks can do (ADR 0032).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PullCheck {
    /// Its repository's `Repo::key`.
    pub key: String,
    pub number: u64,
    /// Its branch on GitHub, and the branch it merges into.
    pub head_ref: String,
    pub base_ref: String,
    /// Its fixes made here: commits its branch on GitHub lacks.
    pub ahead: bool,
    /// It is open on GitHub, and wasn't merged from here.
    pub open: bool,
    /// Why its fixes can't be pushed, if so.
    pub no_push: Option<String>,
    /// Why it can't be merged, if so.
    pub no_merge: Option<String>,
}

impl PullCheck {
    /// What it does until a tick says otherwise: its fixes pushed, not
    /// merged.
    pub fn plan(&self) -> RepoPlan {
        RepoPlan::new(Route::Pr)
    }

    /// Whether `step`, one of `ShipStep::PushPr` and `ShipStep::MergePr`, is
    /// there to run: fixes to push, an open pull request to merge.
    pub fn offers(&self, step: ShipStep) -> bool {
        match step {
            ShipStep::PushPr => self.ahead,
            ShipStep::MergePr => self.open,
            _ => false,
        }
    }

    /// Why `step` can't run, if so.
    pub fn why_not(&self, step: ShipStep) -> Option<&str> {
        match step {
            ShipStep::PushPr => self.no_push.as_deref(),
            _ => self.no_merge.as_deref(),
        }
    }
}

/// What reviewed pull request `pull` of `feature` does, by the page's ticks.
pub fn pull_plan(feature: &Feature, pull: &PullCheck) -> RepoPlan {
    (feature.ship_plan.repos.get(&pull.key).cloned()).unwrap_or_else(|| pull.plan())
}

/// How the squash's blocker ends when `base` lacks what origin's has.
fn pull_first(base: &str) -> String {
    format!(": pull {base} first")
}

/// Where `repo`'s base is checked out, where its squash goes: the worktree
/// that has it, as a feature started from another feature's branch finds it
/// in that feature's worktree; else its main worktree, to switch to it.
fn base_tree(repo: &Repo) -> PathBuf {
    gitinfo::checked_out_in(&repo.main, &repo.base).unwrap_or_else(|| repo.main.clone())
}

/// `repo`'s worktree `dir` (`base_tree`) in words: "api's main worktree",
/// or "api's worktree of feature/x" for another.
fn tree_words(repo: &Repo, dir: &Path) -> String {
    match dir == repo.main {
        true => format!("{}'s main worktree", repo.key()),
        false => format!("{}'s worktree of {}", repo.key(), repo.base),
    }
}

/// Move `repo`'s base on to origin's where it is checked out
/// (`base_tree`), as a pull does, only fast-forward: what its squash waits
/// for (`RepoCheck::pulls_base`). How many commits it took.
pub fn pull_base(repo: &Repo) -> Result<usize, String> {
    let remote = format!("origin/{}", repo.base);
    let range = format!("{}..{remote}", repo.base);
    let count = runner::run(&repo.main, &["rev-list", "--count", &range], Reach::Read)?;
    let n = (count.trim().parse()).map_err(|err| format!("couldn't read a commit count: {err}"))?;
    runner::run(
        &base_tree(repo),
        &["merge", "-q", "--ff-only", &remote],
        Reach::Local,
    )?;
    Ok(n)
}

/// What the ticks ask of a feature, given its `ShipCheck`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Planned {
    /// What shipping does, in order; empty while `blockers` has any.
    pub actions: Vec<Action>,
    /// What stops what is ticked.
    pub blockers: Vec<String>,
    /// No step is ticked: shipping would do nothing.
    pub nothing: bool,
    /// Steps are ticked, but every one of them ran already, on the code
    /// as it is now: there is nothing left to run.
    pub all_done: bool,
}

impl Planned {
    /// How many of its actions run a step: keeping a pull request open and
    /// linking them come with those.
    pub fn steps(&self) -> usize {
        (self.actions.iter())
            .filter(|a| {
                !matches!(
                    a,
                    Action::KeepPr { .. } | Action::LinkPrs | Action::Reattach { .. }
                )
            })
            .count()
    }
}

/// Whether `step` of `repo` ran already and needn't again: a push only while
/// the branch is where it was pushed from, a squash only while it reads as
/// merged.
pub fn step_done(feature: &Feature, repo: &RepoCheck, step: ShipStep) -> Option<super::ShipDone> {
    let done = feature.ship_done(&repo.key, step)?;
    let holds = match step {
        // A push from before the log kept its commit holds while origin
        // has the branch where the worktree is.
        ShipStep::Push | ShipStep::PushBranch => match done.sha.as_deref() {
            Some(sha) => Some(sha) == repo.head.as_deref(),
            None => repo.pushed.is_some() && repo.pushed == repo.head,
        },
        ShipStep::Merge => repo.merged,
        ShipStep::OpenPr | ShipStep::PushBase | ShipStep::PushPr | ShipStep::MergePr => true,
    };
    holds.then_some(done)
}

/// What `repo` of `feature` does, by the page's ticks.
pub fn repo_plan(feature: &Feature, repo: &RepoCheck) -> RepoPlan {
    (feature.ship_plan.repos.get(&repo.key).cloned()).unwrap_or_else(|| repo.plan())
}

/// What `feature`'s ticks ask, as `check` found it. Runs nothing: the page
/// calls it as ticks change.
pub fn plan_actions(feature: &Feature, check: &ShipCheck) -> Planned {
    let mut out = Planned::default();
    if check.unread {
        out.blockers = check.blockers.clone();
        return out;
    }
    let plans: Vec<(&RepoCheck, RepoPlan)> = (check.repos.iter())
        .map(|repo| (repo, repo_plan(feature, repo)))
        .collect();
    // A review's pull requests: their pushes first, their merges last.
    let pull_steps: Vec<(&PullCheck, ShipStep)> = (check.pulls.iter())
        .flat_map(|pull| {
            let plan = pull_plan(feature, pull);
            [ShipStep::PushPr, ShipStep::MergePr]
                .into_iter()
                .filter(move |step| plan.ticked(*step) && pull.offers(*step))
                .map(move |step| (pull, step))
        })
        .collect();
    out.nothing = pull_steps.is_empty() && plans.iter().all(|(_, plan)| plan.steps().is_empty());
    if out.nothing {
        return out;
    }
    out.blockers = check.blockers.clone();
    let mut through_origin = Vec::new();
    let mut squashes = Vec::new();
    let mut pull_pushes = Vec::new();
    let mut merges = Vec::new();
    let mut prs = 0;
    let mut fresh = 0;
    let mut new_prs = 0;
    for (pull, step) in &pull_steps {
        fresh += 1;
        if let Some(why) = pull.why_not(*step) {
            if !out.blockers.iter().any(|b| b == why) {
                out.blockers.push(why.to_owned());
            }
            continue;
        }
        let (repo, number) = (pull.key.clone(), pull.number);
        match step {
            ShipStep::PushPr => pull_pushes.push(Action::PushPr {
                repo,
                number,
                head_ref: pull.head_ref.clone(),
            }),
            _ => merges.push(Action::MergePr {
                repo,
                number,
                base: pull.base_ref.clone(),
            }),
        }
    }
    for (repo, plan) in &plans {
        let mut reattach = repo.reattach;
        for step in plan.steps() {
            // What ran stays: only what is left runs. A pull request kept
            // open still counts for linking the others to it.
            if let Some(done) = step_done(feature, repo, step) {
                if let (ShipStep::OpenPr, Some(url)) = (step, done.url) {
                    prs += 1;
                    through_origin.push(Action::KeepPr {
                        repo: repo.key.clone(),
                        url,
                    });
                }
                continue;
            }
            // Merged, only its base is left to push, once its squash ran.
            let squashed = feature.ship_done(&repo.key, ShipStep::Merge).is_some();
            if repo.merged && !(step == ShipStep::PushBase && squashed) {
                continue;
            }
            fresh += 1;
            if let Some(why) = repo.why_not(step) {
                let why = why.to_owned();
                if !out.blockers.contains(&why) {
                    out.blockers.push(why);
                }
                continue;
            }
            let (key, base) = (repo.key.clone(), repo.base.clone());
            // Before its first step, squashes too: those come after these.
            if std::mem::take(&mut reattach) {
                through_origin.push(Action::Reattach { repo: key.clone() });
            }
            match step {
                ShipStep::Push | ShipStep::PushBranch => {
                    through_origin.push(Action::Push { repo: key })
                }
                ShipStep::OpenPr => {
                    prs += 1;
                    new_prs += 1;
                    let kept = feature.shipping.prs.iter().find(|p| p.repo == key);
                    through_origin.push(match kept {
                        Some(pr) => Action::KeepPr {
                            url: pr.url.clone(),
                            repo: key,
                        },
                        None => Action::OpenPr { repo: key, base },
                    });
                }
                ShipStep::Merge => squashes.push(Action::Squash { repo: key, base }),
                ShipStep::PushBase => squashes.push(Action::PushBase { repo: key, base }),
                // A review's pull requests' steps, above: never a route's.
                ShipStep::PushPr | ShipStep::MergePr => {}
            }
        }
    }
    if !out.blockers.is_empty() {
        return out;
    }
    if fresh == 0 {
        out.all_done = true;
        return out;
    }
    out.actions = pull_pushes;
    out.actions.extend(through_origin);
    // Those linked already stay as they are.
    if prs >= 2 && new_prs > 0 {
        out.actions.push(Action::LinkPrs);
    }
    out.actions.extend(merges);
    out.actions.extend(squashes);
    out
}

/// Whether the repositories with work all merge by `feature`'s ticks, which
/// makes removing its worktrees and branches safe to ask for ahead.
pub fn removable(feature: &Feature, check: &ShipCheck) -> bool {
    !check.unread
        && check.repos.iter().all(|repo| {
            let plan = repo_plan(feature, repo);
            repo.merged || (plan.route == Route::Merge && plan.merge)
        })
}

/// What `probe` read of a feature.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Probe {
    /// Its patch-id and uncommitted changes, or why they couldn't be read.
    pub reading: Result<Reading, String>,
    /// Per touched repository, by `Repo::key`: whether pushes from its
    /// worktree are guarded (after making sure of the hook there).
    pub guards: BTreeMap<String, Guard>,
    /// When Ship is its current stage: what can stop it shipping.
    pub ship: Option<ShipCheck>,
    /// When a squash started (`Shipping::squash_at`): whether every
    /// touched repository with commits reads as merged into its base.
    pub merged: bool,
    /// Per touched repository, by `Repo::key`: the files and lines it
    /// changes against its base, uncommitted ones included; none for one
    /// that couldn't be read (see `page::stats`).
    pub stats: BTreeMap<String, page::Stat>,
    /// Per fix round with its code read before its fixes, by number: what
    /// its fixes changed in each repository (see `page::round_stats`).
    pub rounds: BTreeMap<u32, Result<Vec<page::RoundStat>, String>>,
    /// The stage files in its data dir, and their milestones.
    pub docs: page::Docs,
    /// The models its stages' agents use, with the run each read was of
    /// (`agents::read_models`).
    pub models: BTreeMap<Stage, (u32, String)>,
    /// How full its open agents' contexts are, with the run each read was
    /// of (`ai_work::context::read_contexts`).
    pub contexts: BTreeMap<Stage, (u32, crate::ai_work::context::Context)>,
    /// Its pull requests as GitHub has them, by `Repo::key`, when read this
    /// time (`read_prs`): read less often than the rest.
    pub prs: Option<BTreeMap<String, Result<PrState, String>>>,
    /// How its repositories stand against their bases (`read_bases`), when
    /// it can still ship.
    pub bases: BTreeMap<String, BaseState>,
    /// How the conflicts its agent takes on stand (`read_resolution`).
    pub resolution: Option<Resolution>,
    /// The CI of the bases shipping pushed lately, by `Repo::key`, when read
    /// this time (`read_base_ci`): read as often as `prs`.
    pub base_ci: Option<BTreeMap<String, BaseCi>>,
    /// While Discover is its current stage: what the skills check found of
    /// the skills its stages name. Past it, only of other machines not yet
    /// asked since gerdr started.
    pub skills: super::skills::Checked,
}

impl Probe {
    /// How full the context of `feature`'s open `stage` agent is, as read
    /// of that very run: none for one closed or started since.
    pub fn context_of(
        &self,
        feature: &Feature,
        stage: Stage,
    ) -> Option<&crate::ai_work::context::Context> {
        let run = feature.runs.get(&stage).filter(|r| r.live())?;
        let (n, context) = self.contexts.get(&stage)?;
        (*n == run.n).then_some(context)
    }
}

/// How long after shipping pushed a base its CI is read: by then it ran.
pub const BASE_CI_FOR: u64 = 2 * 86_400;

/// The CI of a base shipping pushed: the commit pushed, and its checks as
/// GitHub Actions ran them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BaseCi {
    pub base: String,
    pub sha: String,
    pub checks: Result<Vec<super::pr::CiCheck>, String>,
}

/// The last base push of each repository of `feature`, by `Repo::key`, of
/// those `BASE_CI_FOR` before `now` or later: its base and the commit.
pub fn base_pushes(feature: &Feature, now: u64) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    for done in feature.ship_log() {
        let recent = done.at + BASE_CI_FOR >= now;
        if done.step != ShipStep::PushBase || !recent {
            continue;
        }
        let (Some(sha), Some(repo)) = (done.sha, feature.repo(&done.repo)) else {
            continue;
        };
        out.insert(done.repo, (repo.base.clone(), sha));
    }
    out
}

/// Read the CI of `feature`'s bases pushed lately on GitHub, as of `now`, in
/// each repository's main checkout: its worktree may be gone.
pub fn read_base_ci(feature: &Feature, now: u64) -> BTreeMap<String, BaseCi> {
    (base_pushes(feature, now).into_iter())
        .filter_map(|(key, (base, sha))| {
            let dir = &feature.repo(&key)?.main;
            let checks = crate::github::ci::commit_checks(dir, &sha).map(|checks| {
                (checks.into_iter())
                    .map(|c| super::pr::CiCheck {
                        name: c.name,
                        state: c.state,
                        link: c.link,
                    })
                    .collect()
            });
            if let Err(why) = &checks {
                tracing::warn!("reading the CI of {base} at {sha} in {key}: {why}");
            }
            Some((key, BaseCi { base, sha, checks }))
        })
        .collect()
}

/// A pull request as GitHub has it now.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrState {
    pub number: u64,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub state: String,
    pub draft: bool,
    /// Its checks: passed, failed and running ones.
    pub passed: usize,
    pub failed: usize,
    pub running: usize,
    /// Each of its checks, with its name and page.
    pub checks: Vec<super::pr::CiCheck>,
    /// `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`, or empty.
    pub review: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub mergeable: String,
}

impl PrState {
    /// How it stands in a few words: "open \u{b7} 2 checks passed \u{b7}
    /// approved".
    pub fn words(&self) -> String {
        let mut parts = vec![match self.state.as_str() {
            "MERGED" => "merged".to_owned(),
            "CLOSED" => "closed".to_owned(),
            _ if self.draft => "draft".to_owned(),
            _ => "open".to_owned(),
        }];
        if self.state == "OPEN" {
            let checks = |n: usize, what: &str| match n {
                1 => format!("1 check {what}"),
                n => format!("{n} checks {what}"),
            };
            if self.failed > 0 {
                parts.push(checks(self.failed, "failed"));
            } else if self.running > 0 {
                parts.push(checks(self.running, "running"));
            } else if self.passed > 0 {
                parts.push(checks(self.passed, "passed"));
            }
            match self.review.as_str() {
                "APPROVED" => parts.push("approved".into()),
                "CHANGES_REQUESTED" => parts.push("changes asked".into()),
                "REVIEW_REQUIRED" => parts.push("review required".into()),
                _ => {}
            }
            if self.mergeable == "CONFLICTING" {
                parts.push("conflicts with its base".into());
            }
        }
        parts.join(" \u{b7} ")
    }

    /// Its failed checks, while it is open: what a fix round is asked for.
    pub fn failed_checks(&self) -> Vec<&super::pr::CiCheck> {
        (self.checks.iter())
            .filter(|c| self.state == "OPEN" && c.state == crate::github::ci::CiState::Failed)
            .collect()
    }
}

/// Read `feature`'s pull requests on GitHub with `gh`, by `Repo::key`: those
/// shipping opened, of repositories whose worktree is still there.
pub fn read_prs(feature: &Feature, gh: &str) -> BTreeMap<String, Result<PrState, String>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct View {
        #[serde(default)]
        number: u64,
        #[serde(default)]
        state: String,
        #[serde(default)]
        is_draft: bool,
        #[serde(default)]
        mergeable: String,
        #[serde(default)]
        review_decision: Option<String>,
        #[serde(default)]
        status_check_rollup: serde_json::Value,
    }
    let mut out = BTreeMap::new();
    for repo in feature.touched().filter(|r| r.worktree.is_dir()) {
        let Some(url) = (feature.ship_done(&repo.key(), ShipStep::OpenPr)).and_then(|d| d.url)
        else {
            continue;
        };
        let fields = "number,state,isDraft,mergeable,reviewDecision,statusCheckRollup";
        let read = run_gh(gh, &repo.worktree, &["pr", "view", &url, "--json", fields])
            .and_then(|out| serde_json::from_str::<View>(&out).map_err(|e| e.to_string()))
            .map(|view| {
                let checks: Vec<super::pr::CiCheck> =
                    (crate::github::ci::rollup_checks(view.status_check_rollup).into_iter())
                        .map(|c| super::pr::CiCheck {
                            name: c.name,
                            state: c.state,
                            link: c.link,
                        })
                        .collect();
                let count = |s| checks.iter().filter(|x| x.state == s).count();
                PrState {
                    number: view.number,
                    state: view.state,
                    draft: view.is_draft,
                    passed: count(crate::github::ci::CiState::Passed),
                    failed: count(crate::github::ci::CiState::Failed),
                    running: count(crate::github::ci::CiState::Running),
                    review: view.review_decision.unwrap_or_default(),
                    mergeable: view.mergeable,
                    checks,
                }
            });
        if let Err(why) = &read {
            tracing::warn!("reading the pull request {url}: {why}");
        }
        out.insert(repo.key(), read);
    }
    out
}

/// Each project's ship mode setting, if it has one (`Workflow::ship`).
pub type Modes = PerProject<Option<ShipMode>>;

/// How `feature`'s repository `repo` (its `Repo::key`) ships: the mode its
/// own project sets in `modes`, if any, else a pull request when its
/// `origin` is on GitHub, else a squash.
pub fn mode_of(feature: &Feature, repo: &str, modes: &Modes) -> ShipMode {
    let found = feature.repo(repo);
    if let Some(mode) = found.and_then(|r| modes.of(r)).copied().flatten() {
        return mode;
    }
    let on_github = found
        .and_then(|r| gitinfo::web_url(&r.main))
        .is_some_and(|url| url.starts_with("https://github.com/"));
    if on_github {
        ShipMode::Pr
    } else {
        ShipMode::Squash
    }
}

/// Read `feature` for the panel (see `Probe`), but its stage files (the
/// caller reads them, `page::read_docs`); `modes` are its projects'
/// settings. Makes sure of every touched repository's hook and guard file
/// on the way (`hook::ensure`, `hook::guard_if_missing`).
pub fn probe(feature: &Feature, modes: &Modes) -> Probe {
    let reading = patch::read(feature);
    let branch = feature.branch();
    // The user's own pull request's branch is theirs to push from anywhere.
    let guards = (feature.touched())
        .filter(|repo| {
            !feature
                .pull_of(&repo.key())
                .is_some_and(super::pr::PullRef::own)
        })
        .map(|repo| {
            let branch = repo.branch.clone().unwrap_or_else(|| branch.clone());
            (repo.key(), guard_of(repo, &branch))
        })
        .collect();
    // A pull request's review ships its pull requests' fixes and merges, and
    // its own repositories (ADR 0032).
    let ship = feature.ships().then(|| check(feature, &reading, modes));
    let merged =
        feature.shipping.squash_at.is_some() && reading.as_ref().is_ok_and(|r| merged(feature, r));
    Probe {
        reading,
        guards,
        ship,
        merged,
        stats: page::stats(feature.touched().filter(|r| r.worktree.is_dir())),
        rounds: page::round_stats(feature),
        docs: page::Docs::default(),
        models: BTreeMap::new(),
        contexts: BTreeMap::new(),
        prs: None,
        bases: BTreeMap::new(),
        resolution: None,
        base_ci: None,
        skills: Default::default(),
    }
}

/// Read `feature` written on another machine, as much as is read of it here: its
/// code as far as it came. Its hooks aren't made sure of: nothing is pushed from
/// here, and Ship is for its writer.
pub fn probe_seen(feature: &Feature) -> Probe {
    Probe {
        reading: patch::read(feature),
        guards: BTreeMap::new(),
        ship: None,
        merged: false,
        stats: page::stats(feature.touched().filter(|r| r.worktree.is_dir())),
        rounds: page::round_stats(feature),
        docs: page::Docs::default(),
        models: BTreeMap::new(),
        contexts: BTreeMap::new(),
        prs: None,
        bases: BTreeMap::new(),
        resolution: None,
        base_ci: None,
        skills: Default::default(),
    }
}

/// Read finished `feature` for its tab: the line counts of its touched
/// repositories whose worktree is still there, and nothing of its code
/// (`reading` says so; a finished feature's tab doesn't show it).
pub fn probe_finished(feature: &Feature) -> Probe {
    Probe {
        reading: Err(format!(
            "feature is {}: its code isn't read",
            status_word(feature.status)
        )),
        guards: BTreeMap::new(),
        ship: None,
        merged: false,
        stats: page::stats(feature.touched().filter(|r| r.worktree.is_dir())),
        rounds: page::round_stats(feature),
        docs: page::Docs::default(),
        models: BTreeMap::new(),
        contexts: BTreeMap::new(),
        prs: None,
        bases: BTreeMap::new(),
        resolution: None,
        base_ci: None,
        skills: Default::default(),
    }
}

/// How a feature's `status` reads in a sentence.
fn status_word(status: Status) -> &'static str {
    match status {
        Status::Open => "open",
        Status::Done => "done",
        Status::Abandoned => "abandoned",
    }
}

/// Whether pushes of `branch` from `repo`'s worktree are guarded, making
/// sure of its hook and guard file.
fn guard_of(repo: &Repo, branch: &str) -> Guard {
    if !repo.worktree.is_dir() {
        return Guard::Off(format!(
            "its worktree {} isn't there",
            shown(&repo.worktree)
        ));
    }
    if let Err(err) = hook::guard_if_missing(&repo.main, branch) {
        return Guard::Off(err);
    }
    hook::ensure(&repo.worktree)
}

/// Whether the repositories squashing have `feature`'s branch merged into
/// their bases: those of `Shipping::squash_repos`, or on a record from
/// before it was kept, every touched repository with commits.
fn merged(feature: &Feature, reading: &Reading) -> bool {
    let branch = feature.branch();
    let squashing = &feature.shipping.squash_repos;
    let mut shipped = feature
        .touched()
        .filter(|r| match squashing.is_empty() {
            true => reading.commits.get(&r.key()).is_some_and(|n| *n > 0),
            false => squashing.contains(&r.key()),
        })
        .peekable();
    if shipped.peek().is_none() {
        return false;
    }
    shipped.all(|repo| repo_merged(feature, repo, &branch))
}

/// Whether `feature`'s repository `repo` is merged into its base: by the
/// commit its squash made there, or `branch` (or a commit) by content.
pub(crate) fn repo_merged(feature: &Feature, repo: &Repo, branch: &str) -> bool {
    squashed_into_base(repo, feature.squash_sha(&repo.key())) || merged_into_base(repo, branch)
}

/// Whether `repo`'s base holds commit `sha`, the squash made of it: a commit
/// hook may have changed what that holds, so its content can't tell.
fn squashed_into_base(repo: &Repo, sha: Option<&str>) -> bool {
    let Some(sha) = sha else {
        return false;
    };
    let args = ["merge-base", "--is-ancestor", sha, &repo.base];
    runner::run(&repo.main, &args, Reach::Read).is_ok()
}

/// What can stop `feature`, at Ship, shipping as `reading` found it.
fn check(feature: &Feature, reading: &Result<Reading, String>, modes: &Modes) -> ShipCheck {
    let mut out = ShipCheck::default();
    for stage in Stage::ALL.into_iter().filter(|s| *s < Stage::Ship) {
        if !feature.is_done(stage) {
            out.blockers.push(format!("{} isn't done", stage.label()));
        }
    }
    let open = feature.review.as_ref().map_or(0, |r| r.open());
    match open {
        0 => {}
        1 => out.blockers.push("1 AI review finding open".into()),
        n => out.blockers.push(format!("{n} AI review findings open")),
    }
    let reading = match reading {
        Ok(reading) => reading,
        Err(err) => {
            out.blockers.push(format!("Couldn't read the code: {err}"));
            out.unread = true;
            return out;
        }
    };
    if let Some(stage) = feature.stale(&reading.patch).filter(|s| *s < Stage::Ship) {
        out.blockers
            .push(format!("Code changed since {} was marked", stage.label()));
    }
    // A pull request's own fixes go to its branch (`PullCheck`).
    for name in reading
        .dirty
        .iter()
        .filter(|n| feature.pull_of(n).is_none())
    {
        out.blockers.push(format!("{name} has uncommitted changes"));
    }
    for name in &reading.stray {
        out.blockers.push(format!(
            "{name} has changes, but the feature doesn't change it"
        ));
    }
    let branch = feature.branch();
    let remote = feature.push_branch();
    let home = super::record::home_repo(feature);
    for repo in feature.own_repos() {
        let commits = reading.commits.get(&repo.key()).copied().unwrap_or(0);
        if commits == 0 {
            out.notes
                .push(format!("{} has no commits: left out", repo.key()));
            continue;
        }
        let reattach = match detached(repo, &branch) {
            Some(Err(why)) => {
                out.blockers.push(why);
                false
            }
            on => on.is_some(),
        };
        let head = reading.heads.get(&repo.key()).cloned();
        // Put back first, the branch is where its worktree is: read that.
        let at = (head.as_deref()).filter(|_| reattach).unwrap_or(&branch);
        let merged = repo_merged(feature, repo, at);
        let pushed = tracking(repo, &remote);
        // Under another name on origin, as a review's own repository is: a
        // branch there it never pushed is someone else's.
        if remote != branch
            && pushed.is_some()
            && feature.ship_done(&repo.key(), ShipStep::Push).is_none()
        {
            out.blockers.push(taken_branch(&repo.key(), &remote));
        }
        out.repos.push(RepoCheck {
            key: repo.key(),
            base: repo.base.clone(),
            tree: base_tree(repo),
            commits,
            route: Route::of_mode(mode_of(feature, &repo.key(), modes)),
            no_origin: runner::run(&repo.main, &["remote", "get-url", "origin"], Reach::Read)
                .is_err()
                .then(|| format!("{} has no origin remote", repo.key())),
            no_merge: (!merged)
                .then(|| squash_blocker(repo, &branch, at))
                .flatten(),
            merged,
            head,
            pushed,
            reattach,
            unpushed: merged.then(|| unpushed(repo)).flatten(),
            records: home.as_deref() == Some(repo.key().as_str()),
        });
    }
    out.pulls = pull_checks(feature, reading);
    out
}

/// What `feature`'s reviewed pull requests can do on Ship, as `reading`
/// found its code (ADR 0032).
fn pull_checks(feature: &Feature, reading: &Reading) -> Vec<PullCheck> {
    (feature.pulls().iter())
        .filter_map(|pull| {
            let key = feature.repo(&pull.repo).or(feature.repos.first())?.key();
            let moved = pull.moved().is_some().then(|| {
                format!(
                    "#{} moved on GitHub: update to its new head first",
                    pull.number
                )
            });
            let dirty =
                (reading.dirty.contains(&key)).then(|| format!("{key} has uncommitted changes"));
            let open =
                pull.ended().is_none() && feature.ship_done(&key, ShipStep::MergePr).is_none();
            Some(PullCheck {
                number: pull.number,
                head_ref: pull.head_ref.clone(),
                base_ref: pull.base_ref.clone(),
                // Its fixes go to it only while it is open.
                ahead: open && pull.works_here() && reading.heads.get(&key) != Some(&pull.head_sha),
                open,
                no_push: moved.clone().or(dirty),
                no_merge: moved,
                key,
            })
        })
        .collect()
}

/// What stops repository `key`'s first push to `branch` on origin, which
/// has a branch of that name already.
fn taken_branch(key: &str, branch: &str) -> String {
    format!("{key}: origin has a branch {branch} already, not pushed from here")
}

/// The commits of `repo`'s base that origin's base lacks, if read.
fn unpushed(repo: &Repo) -> Option<usize> {
    let range = format!("origin/{0}..{0}", repo.base);
    let count = runner::run(&repo.main, &["rev-list", "--count", &range], Reach::Read).ok()?;
    count.trim().parse().ok()
}

/// Whether `repo`'s worktree is on no branch (a detached HEAD): then
/// whether `branch` can go back on its commit (`reattachable`).
fn detached(repo: &Repo, branch: &str) -> Option<Result<(), String>> {
    let on = runner::run(&repo.worktree, &["symbolic-ref", "-q", "HEAD"], Reach::Read);
    on.is_err().then(|| reattachable(repo, branch))
}

/// `branch` of `repo` can go on its worktree's commit losing nothing: it is
/// in that commit's history, or there is no such branch yet.
fn reattachable(repo: &Repo, branch: &str) -> Result<(), String> {
    let name = format!("refs/heads/{branch}");
    if runner::run(
        &repo.worktree,
        &["rev-parse", "-q", "--verify", &name],
        Reach::Read,
    )
    .is_err()
    {
        return Ok(());
    }
    let held = runner::run(
        &repo.worktree,
        &["merge-base", "--is-ancestor", &name, "HEAD"],
        Reach::Read,
    );
    held.map(|_| ()).map_err(|_| {
        format!(
            "{} is on no branch, and {branch} has commits it lacks: switch it to {branch}",
            repo.key()
        )
    })
}

/// Put `branch` of `repo` on its worktree's commit and switch to it, when
/// the worktree is on no branch still and that loses nothing.
fn reattach(repo: &Repo, branch: &str) -> Result<(), String> {
    if detached(repo, branch).is_none() {
        return Ok(());
    }
    reattachable(repo, branch)?;
    runner::run(
        &repo.worktree,
        &["switch", "-q", "-C", branch],
        Reach::Local,
    )
    .map(|_| ())
    .map_err(String::from)
}

/// The commit origin's `branch` of `repo` was at when last fetched.
fn tracking(repo: &Repo, branch: &str) -> Option<String> {
    let name = format!("refs/remotes/origin/{branch}");
    let sha = runner::run(
        &repo.main,
        &["rev-parse", "-q", "--verify", &name],
        Reach::Read,
    )
    .ok()?;
    Some(sha.trim().to_owned())
}

/// What stops squashing `branch`, at commit `at`, into `repo`'s base where
/// it is checked out (`base_tree`).
/// What stops repository `name`'s squash into `base` that conflicts in
/// `files`.
pub fn squash_conflicts(name: &str, base: &str, files: &[String]) -> String {
    format!(
        "{name}: squashing into {base} conflicts in {}",
        files.join(", ")
    )
}

fn squash_blocker(repo: &Repo, branch: &str, at: &str) -> Option<String> {
    let (name, base) = (&repo.key(), &repo.base);
    let dir = base_tree(repo);
    let tree = tree_words(repo, &dir);
    // Checked out nowhere: the main worktree is to be switched to it.
    if dir == repo.main {
        let on = runner::run(
            &repo.main,
            &["symbolic-ref", "-q", "--short", "HEAD"],
            Reach::Read,
        )
        .map(|b| b.trim().to_owned())
        .unwrap_or_default();
        if on.is_empty() {
            return Some(format!("{tree} is on no branch: switch it to {base}"));
        }
        if &on != base {
            return Some(format!("{tree} is on {on}: switch it to {base}"));
        }
    }
    match runner::run(
        &dir,
        &["status", "--porcelain", "--untracked-files=no"],
        Reach::Read,
    ) {
        Ok(status) if !status.trim().is_empty() => {
            return Some(format!("{tree} has uncommitted changes on {base}"));
        }
        Ok(_) => {}
        Err(err) => {
            return Some(format!("{name}: couldn't tell what {tree} has: {err}"));
        }
    }
    // Taken in from origin's base, its commits would go into the squash
    // when the local base lacks them: as the feature's own, once pushed.
    let remote = format!("origin/{base}");
    let taken = runner::run(&repo.main, &["merge-base", at, &remote], Reach::Read)
        .ok()
        .map(|at| at.trim().to_owned())
        .filter(|at| !at.is_empty())
        .and_then(|at| {
            runner::run(
                &repo.main,
                &["rev-list", "--count", &at, "--not", base],
                Reach::Read,
            )
            .ok()
        })
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(0);
    if taken > 0 {
        let commits = match taken {
            1 => "a commit".to_owned(),
            n => format!("{n} commits"),
        };
        return Some(format!(
            "{name}: {branch} has {commits} of {remote} that {base} lacks{}",
            pull_first(base)
        ));
    }
    match runner::predict_merge(&repo.main, base, at) {
        runner::Verdict::Clean => None,
        runner::Verdict::Conflicts(files) => Some(squash_conflicts(name, base, &files)),
        runner::Verdict::Blocked(why) => Some(format!(
            "{name}: couldn't tell whether squashing into {base} conflicts: {why}"
        )),
        runner::Verdict::Unmerged(_) => None,
    }
}

/// Run `actions` of a pull-request ship of `feature`, with `gh` the
/// program to run as gh. Returns the pull requests, or why it stopped with
/// those opened by then: running it again goes on from there.
///
/// Every push is allowed right before it (`hook::allow`) and guarded again
/// after, whether it went or not.
#[cfg(test)]
pub fn open_prs(
    feature: &Feature,
    actions: &[Action],
    gh: &str,
) -> Result<Vec<Pr>, (String, Vec<Pr>)> {
    let (ran, failed) = run_steps(feature, actions, gh, super::now());
    match failed {
        None => Ok(ran.prs),
        Some(why) => Err((why, ran.prs)),
    }
}

/// What `run_steps` did: each step it ran, and the pull requests it opened or
/// kept, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ran {
    pub done: Vec<ShipDone>,
    pub prs: Vec<Pr>,
    /// Decision records renamed before a push, as the base on origin had
    /// their numbers since (`renumber`): key, from, to.
    pub renumbered: Vec<(String, String, String)>,
    /// The code's patch-id after those renames, when it could be read.
    pub patch: Option<String>,
    /// The repository the feature's record for the team was committed in
    /// before its push (`record`), by key.
    pub recorded: Option<String>,
    /// The pull requests ticked to merge that GitHub holds for their checks:
    /// the next Ship merges them (ADR 0032).
    #[serde(default)]
    pub waiting: Vec<u64>,
    /// Why it stopped is GitHub's: it won't merge a pull request ticked to
    /// merge. No agent here fixes that.
    #[serde(default)]
    pub on_github: bool,
}

/// Run `actions` of `feature` that go through origin, at unix seconds
/// `now` (see `open_prs`): what ran, and why it stopped if it did. A
/// `PushBase` here is of a repository merged already, as no squash of it
/// comes first; one after a squash waits for it and isn't run here.
pub fn run_steps(
    feature: &Feature,
    actions: &[Action],
    gh: &str,
    now: u64,
) -> (Ran, Option<String>) {
    let branch = feature.branch();
    let remote = feature.push_branch();
    let mut ran = Ran::default();
    let repo_of = |key: &str| feature.repo(key);
    let squashing = |key: &str| {
        (actions.iter()).any(|a| matches!(a, Action::Squash { repo, .. } if repo == key))
    };
    let done = |repo: &str, step, sha: Option<String>, url: Option<String>| ShipDone {
        at: now,
        repo: repo.to_owned(),
        step,
        sha,
        url,
        undone: None,
    };
    // A pull request that can't merge stops it all before anything goes;
    // one waiting on its checks only stays for the next Ship.
    for action in actions {
        let Action::MergePr { repo, .. } = action else {
            continue;
        };
        let (Some(r), Some(pull)) = (repo_of(repo), feature.pull_of(repo)) else {
            continue;
        };
        // Fixes going to it first: its checks so far are of the old head.
        let pushing =
            (actions.iter()).any(|a| matches!(a, Action::PushPr { repo: to, .. } if to == repo));
        let read = read_merge(&r.worktree, pull, gh);
        if let Err(why) = read.and_then(|v| v.refusal(pull, pushing)) {
            ran.on_github = true;
            return (ran, Some(why));
        }
    }
    let mut pushed_to: BTreeMap<String, String> = BTreeMap::new();
    for action in actions {
        let missing = || {
            format!(
                "{} has no repository {}",
                feature.title,
                action_repo(action)
            )
        };
        match action {
            Action::Reattach { repo } => {
                let Some(r) = repo_of(repo) else {
                    return (ran, Some(missing()));
                };
                if let Err(why) = reattach(r, &branch) {
                    let why = format!("Couldn't put {branch} back on {repo}: {why}");
                    return (ran, Some(why));
                }
            }
            Action::Push { repo } => {
                let Some(r) = repo_of(repo) else {
                    return (ran, Some(missing()));
                };
                match renumber(r) {
                    Ok(moves) => {
                        let moved = moves.into_iter().map(|(f, t)| (repo.clone(), f, t));
                        ran.renumbered.extend(moved);
                        if !ran.renumbered.is_empty() {
                            ran.patch = patch::read(feature).ok().map(|r| r.patch);
                        }
                    }
                    Err(why) => return (ran, Some(why)),
                }
                if super::record::home_repo(feature).as_deref() == Some(repo.as_str()) {
                    match record(feature, r) {
                        Ok(true) => {
                            ran.recorded = Some(repo.clone());
                            ran.patch = patch::read(feature).ok().map(|r| r.patch);
                        }
                        Ok(false) => {}
                        Err(why) => return (ran, Some(why)),
                    }
                }
                let lease = feature.rebased_since_push(repo);
                // A review's own repository goes to origin under the name of
                // the branch it goes with (ADR 0032).
                let pushed = match remote == branch {
                    true => push(r, &branch, lease),
                    false => {
                        let first = feature.ship_done(repo, ShipStep::Push).is_none();
                        let local = r.branch.clone().unwrap_or_else(|| branch.clone());
                        push_as(r, &local, &remote, lease, first)
                    }
                };
                match pushed {
                    Ok(sha) => ran.done.push(done(repo, ShipStep::Push, Some(sha), None)),
                    Err(why) => {
                        return (
                            ran,
                            Some(format!("Couldn't push {remote} of {repo}: {why}")),
                        );
                    }
                }
            }
            Action::KeepPr { repo, url } => ran.prs.push(Pr {
                repo: repo.clone(),
                url: url.clone(),
            }),
            Action::OpenPr { repo, base } => {
                let Some(r) = repo_of(repo) else {
                    return (ran, Some(missing()));
                };
                match open_pr(feature, r, base, &remote, gh) {
                    Ok(url) => {
                        ran.done
                            .push(done(repo, ShipStep::OpenPr, None, Some(url.clone())));
                        ran.prs.push(Pr {
                            repo: repo.clone(),
                            url,
                        });
                    }
                    Err(why) => {
                        let why = format!("Couldn't open a pull request of {repo}: {why}");
                        return (ran, Some(why));
                    }
                }
            }
            Action::LinkPrs => {
                if ran.prs.len() < 2 {
                    continue;
                }
                for pr in &ran.prs {
                    let Some(r) = repo_of(&pr.repo) else { continue };
                    let mut body = format!("{}\n\nThe others:\n", pr_body(feature));
                    for other in ran.prs.iter().filter(|o| o.url != pr.url) {
                        body.push_str(&format!("- {}: {}\n", other.repo, other.url));
                    }
                    let args = ["pr", "edit", pr.url.as_str(), "--body", body.as_str()];
                    if let Err(why) = run_gh(gh, &r.worktree, &args) {
                        let why = format!("Couldn't link the pull request of {}: {why}", pr.repo);
                        return (ran, Some(why));
                    }
                }
            }
            Action::PushBase { repo, base } if !squashing(repo) => {
                let Some(r) = repo_of(repo) else {
                    return (ran, Some(missing()));
                };
                match push_base(r) {
                    Ok(sha) => ran
                        .done
                        .push(done(repo, ShipStep::PushBase, Some(sha), None)),
                    Err(why) => {
                        return (ran, Some(format!("Couldn't push {base} of {repo}: {why}")));
                    }
                }
            }
            Action::PushPr { repo, head_ref, .. } => {
                let (Some(r), Some(pull)) = (repo_of(repo), feature.pull_of(repo)) else {
                    return (ran, Some(missing()));
                };
                match push_pull(r, pull) {
                    Ok(sha) => {
                        pushed_to.insert(repo.clone(), sha.clone());
                        ran.done.push(done(repo, ShipStep::PushPr, Some(sha), None));
                    }
                    Err(why) => {
                        return (ran, Some(format!("Couldn't push to {head_ref}: {why}")));
                    }
                }
            }
            Action::MergePr { repo, number, .. } => {
                let (Some(r), Some(pull)) = (repo_of(repo), feature.pull_of(repo)) else {
                    return (ran, Some(missing()));
                };
                let head = pushed_to.get(repo).map(String::as_str);
                match merge_pull(r, pull, head, gh) {
                    Ok(true) => {
                        ran.done
                            .push(done(repo, ShipStep::MergePr, None, Some(pull.url.clone())))
                    }
                    Ok(false) => ran.waiting.push(*number),
                    Err(why) => {
                        ran.on_github = true;
                        return (ran, Some(format!("Couldn't merge #{number}: {why}")));
                    }
                }
            }
            Action::Squash { .. } | Action::PushBase { .. } => {}
        }
    }
    (ran, None)
}

/// Push `repo`'s HEAD to `pull`'s branch, only while GitHub's is at the head
/// last seen of it: the head pushed.
/// Someone else's goes to their branch, in a fork when it is one's, past
/// the guard on gerdr's branch for it (`hook`) for this push only; what
/// was fetched of it moves along, as it is GitHub's now.
pub(crate) fn push_pull(repo: &Repo, pull: &super::pr::PullRef) -> Result<String, String> {
    let dir = &repo.worktree;
    // Not while the panel or Ship writes there: the push and the ref it
    // moves after it are one.
    let _turn = runner::Turn::take(&runner::common_dir(dir), "the push");
    let origin = runner::run(dir, &["remote", "get-url", "origin"], Reach::Read)?;
    let Some(remote) = pull.push_remote(&origin) else {
        return Err(format!("couldn't tell the address of {}", pull.head_repo));
    };
    let head = runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)?
        .trim()
        .to_owned();
    let to = format!("HEAD:refs/heads/{}", pull.head_ref);
    let lease = format!(
        "--force-with-lease=refs/heads/{}:{}",
        pull.head_ref, pull.head_sha
    );
    let branch = pull.branch();
    let guarded = !pull.own();
    if guarded {
        hook::allow(&repo.main, &branch, &head)?;
    }
    let pushed = runner::run(dir, &["push", "-q", &lease, &remote, &to], Reach::Network);
    if guarded && let Err(err) = hook::guard(&repo.main, &branch) {
        tracing::warn!("guarding {branch} again: {err}");
    }
    pushed?;
    if guarded
        && let Err(err) = runner::run(dir, &["update-ref", &pull.fetch_ref(), &head], Reach::Local)
    {
        tracing::warn!("moving {}: {err}", pull.fetch_ref());
    }
    Ok(head)
}

/// A pull request as GitHub has it, for merging it.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeView {
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    mergeable: String,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    status_check_rollup: serde_json::Value,
    #[serde(default)]
    head_ref_oid: String,
}

impl MergeView {
    /// Its checks, each as it stands.
    fn checks(&self) -> Vec<crate::github::ci::CiState> {
        (crate::github::ci::rollup_checks(self.status_check_rollup.clone()).into_iter())
            .map(|c| c.state)
            .collect()
    }

    /// Why `pull`, as GitHub has it here, can't merge from Ship, if so: all
    /// but its checks still running, which only wait. Its checks don't
    /// count while fixes go to it first (`pushing`): they are the old head's.
    fn refusal(&self, pull: &super::pr::PullRef, pushing: bool) -> Result<(), String> {
        use crate::github::ci::CiState;
        let n = pull.number;
        let failed = (self.checks().into_iter())
            .filter(|c| *c == CiState::Failed && !pushing)
            .count();
        let why = match () {
            _ if self.state != "OPEN" => format!("#{n} isn't open on GitHub"),
            _ if self.head_ref_oid != pull.head_sha => {
                format!("#{n} moved on GitHub: update to its new head first")
            }
            _ if self.is_draft => format!("#{n} is a draft on GitHub"),
            _ if self.mergeable == "CONFLICTING" => {
                format!("#{n} conflicts with {} on GitHub", pull.base_ref)
            }
            _ if failed > 0 => match failed {
                1 => format!("#{n} can't merge: 1 check failed"),
                k => format!("#{n} can't merge: {k} checks failed"),
            },
            _ => match self.review_decision.as_deref() {
                Some("CHANGES_REQUESTED") => format!("#{n} can't merge: changes were requested"),
                Some("REVIEW_REQUIRED") => {
                    format!("#{n} can't merge: it needs an approving review")
                }
                _ => return Ok(()),
            },
        };
        Err(why)
    }

    /// Whether checks of it still run.
    fn running(&self) -> bool {
        (self.checks().into_iter()).any(|c| c == crate::github::ci::CiState::Running)
    }
}

/// Read `pull` on GitHub for merging it, from `dir`.
fn read_merge(dir: &Path, pull: &super::pr::PullRef, gh: &str) -> Result<MergeView, String> {
    let number = pull.number.to_string();
    let fields = "state,isDraft,mergeable,reviewDecision,statusCheckRollup,headRefOid";
    let args = [
        "pr",
        "view",
        &number,
        "-R",
        &pull.repo_arg(),
        "--json",
        fields,
    ];
    let out = run_gh(gh, dir, &args)?;
    serde_json::from_str(&out).map_err(|err| format!("couldn't read #{}: {err}", pull.number))
}

/// The way `pull`'s repository merges on GitHub, read there: a squash, else a
/// merge commit, else a rebase, whichever it allows first.
fn merge_way(dir: &Path, pull: &super::pr::PullRef, gh: &str) -> Result<&'static str, String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Allowed {
        #[serde(default)]
        squash_merge_allowed: bool,
        #[serde(default)]
        merge_commit_allowed: bool,
        #[serde(default)]
        rebase_merge_allowed: bool,
    }
    let fields = "squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed";
    let out = run_gh(
        gh,
        dir,
        &["repo", "view", &pull.repo_arg(), "--json", fields],
    )?;
    let allowed: Allowed = serde_json::from_str(&out)
        .map_err(|err| format!("couldn't read how {} merges: {err}", pull.slug))?;
    match allowed {
        Allowed {
            squash_merge_allowed: true,
            ..
        } => Ok("--squash"),
        Allowed {
            merge_commit_allowed: true,
            ..
        } => Ok("--merge"),
        Allowed {
            rebase_merge_allowed: true,
            ..
        } => Ok("--rebase"),
        _ => Err(format!("{} allows no way to merge", pull.slug)),
    }
}

/// Merge `pull` on GitHub, at the head `pushed` just now or else the one
/// reviewed: whether it merged. GitHub holding it for its checks (they still
/// run, or start on the head just pushed) isn't a failure: it waits for the
/// next Ship. No `--auto`, `--admin` or `--delete-branch`: the branch is
/// its author's, and the rules are the repository's.
fn merge_pull(
    repo: &Repo,
    pull: &super::pr::PullRef,
    pushed: Option<&str>,
    gh: &str,
) -> Result<bool, String> {
    let dir = &repo.worktree;
    let way = merge_way(dir, pull, gh)?;
    let number = pull.number.to_string();
    let head = pushed.unwrap_or(&pull.head_sha);
    let args = [
        "pr",
        "merge",
        &number,
        "-R",
        &pull.repo_arg(),
        way,
        "--match-head-commit",
        head,
    ];
    let Err(why) = run_gh(gh, dir, &args) else {
        return Ok(true);
    };
    let checking = pushed.is_some() || read_merge(dir, pull, gh).is_ok_and(|v| v.running());
    if checking {
        tracing::info!("#{} waits for its checks: {why}", pull.number);
        return Ok(false);
    }
    Err(why)
}

/// How a repository's branch stands against its base on origin.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BaseState {
    /// What it is held against: `origin/main`, else the local `main`.
    pub onto: String,
    /// The base's commits not in the branch.
    pub behind: usize,
    /// The files that conflict taking them in; none when it goes cleanly.
    pub conflicts: Vec<String>,
    /// Why it couldn't be told whether it conflicts, or fetched.
    pub why: Option<String>,
    /// The branch took its base in by merges before: a rebase would play
    /// its commits again one by one, and stop where those merges settled
    /// conflicts.
    pub merges: bool,
}

impl BaseState {
    /// It can take its base in by itself: behind, with no conflict known.
    pub fn clean(&self) -> bool {
        self.behind > 0 && self.conflicts.is_empty() && self.why.is_none()
    }
}

/// How each of `feature`'s repositories stands against its base, by
/// `Repo::key`: those with a worktree, not merged. `fetch`: ask origin
/// for the base first (network: not every read).
pub fn read_bases(feature: &Feature, fetch: bool) -> BTreeMap<String, BaseState> {
    let branch = feature.branch();
    let mut out = BTreeMap::new();
    // A pull request's review takes no base into its pull requests' (ADR
    // 0012): only into its own repositories'.
    for repo in feature.own_repos().filter(|r| r.worktree.is_dir()) {
        if repo_merged(feature, repo, &branch) {
            continue;
        }
        let dir = &repo.worktree;
        let mut state = BaseState::default();
        if fetch && let Err(failed) = runner::fetch_branch(dir, "origin", &repo.base) {
            state.why = Some(format!("couldn't fetch {}: {}", repo.base, failed.why));
        }
        let remote = format!("origin/{}", repo.base);
        let has =
            |r: &str| runner::run(dir, &["rev-parse", "--verify", "-q", r], Reach::Read).is_ok();
        state.onto = if has(&remote) {
            remote
        } else {
            repo.base.clone()
        };
        let range = format!("HEAD..{}", state.onto);
        state.behind = runner::run(dir, &["rev-list", "--count", &range], Reach::Read)
            .ok()
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0);
        let mine = format!("{}..HEAD", state.onto);
        state.merges = runner::run(
            dir,
            &["rev-list", "--merges", "--count", &mine],
            Reach::Read,
        )
        .ok()
        .and_then(|n| n.trim().parse::<usize>().ok())
        .is_some_and(|n| n > 0);
        if state.behind > 0 {
            match runner::predict_merge(dir, "HEAD", &state.onto) {
                runner::Verdict::Clean | runner::Verdict::Unmerged(_) => {}
                runner::Verdict::Conflicts(files) => state.conflicts = files,
                runner::Verdict::Blocked(why) => {
                    state
                        .why
                        .get_or_insert(format!("couldn't tell what conflicts: {why}"));
                }
            }
        }
        out.insert(repo.key(), state);
    }
    out
}

/// Take `onto` into repository `key`'s branch of `feature`, `way`, in its
/// worktree: what it was, what it is now, and the commit taken in; the
/// feature's patch-id after, if it can be read. A merge or rebase that
/// stops on conflicts is aborted, leaving all as it was.
pub fn update_from_base(
    feature: &Feature,
    key: &str,
    way: super::UpdateWay,
    now: u64,
) -> Result<(super::BaseUpdate, Option<String>), String> {
    let repo =
        (feature.repo(key)).ok_or_else(|| format!("{} has no repository {key}", feature.title))?;
    let dir = &repo.worktree;
    let status = runner::run(
        dir,
        &["status", "--porcelain", "--untracked-files=no"],
        Reach::Read,
    )?;
    if !status.trim().is_empty() {
        return Err(format!("{key} has uncommitted changes: commit them first"));
    }
    let remote = format!("origin/{}", repo.base);
    let onto = match runner::run(dir, &["rev-parse", "--verify", "-q", &remote], Reach::Read) {
        Ok(_) => remote,
        Err(_) => repo.base.clone(),
    };
    let before = runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)?
        .trim()
        .to_owned();
    let onto_sha = runner::run(dir, &["rev-parse", &onto], Reach::Read)?
        .trim()
        .to_owned();
    let how = match way {
        super::UpdateWay::Merge => runner::Integrate::Merge,
        super::UpdateWay::Rebase => runner::Integrate::Rebase,
    };
    if let Err(failed) = runner::integrate(dir, &onto, how) {
        // Not stopped part way, say on one the user had going: theirs stays.
        let own = matches!(
            failed.failure,
            runner::Failure::Conflict(_) | runner::Failure::Timeout
        );
        if !own {
            return Err(format!("{key}: couldn't take {onto} in: {}", failed.why));
        }
        // Stopped part way: back to where it was.
        let stopped = match way {
            super::UpdateWay::Merge => crate::git::InProgress::Merge,
            super::UpdateWay::Rebase => crate::git::InProgress::Rebase { step: 0, total: 0 },
        };
        if let Err(left) = runner::abort_op(dir, stopped) {
            tracing::warn!("aborting the update of {key}: {}", left.why);
            return Err(format!(
                "{key}: couldn't take {onto} in: {}; nor stop it: {}",
                failed.why, left.why
            ));
        }
        return Err(format!("{key}: couldn't take {onto} in: {}", failed.why));
    }
    let after = runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)?
        .trim()
        .to_owned();
    let patch = patch::read(feature).ok().map(|r| r.patch);
    let update = super::BaseUpdate {
        at: now,
        repo: key.to_owned(),
        way,
        onto,
        onto_sha,
        before,
        after,
    };
    Ok((update, patch))
}

/// Where a merge for an agent to resolve starts: what it takes in and the
/// branch's HEAD before it, and the files it stopped on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeBegun {
    pub onto: String,
    pub onto_sha: String,
    pub before: String,
    /// Empty: it merged cleanly, with nothing to resolve.
    pub files: Vec<String>,
}

/// What repository `key`'s branch of `feature` would take in from its base:
/// `origin/<base>` if there, else the local base; and its HEAD.
fn merge_ends(feature: &Feature, key: &str) -> Result<(PathBuf, String, String, String), String> {
    let repo =
        (feature.repo(key)).ok_or_else(|| format!("{} has no repository {key}", feature.title))?;
    let dir = repo.worktree.clone();
    let remote = format!("origin/{}", repo.base);
    let onto = match runner::run(&dir, &["rev-parse", "--verify", "-q", &remote], Reach::Read) {
        Ok(_) => remote,
        Err(_) => repo.base.clone(),
    };
    let onto_sha = runner::run(&dir, &["rev-parse", &onto], Reach::Read)?
        .trim()
        .to_owned();
    let before = runner::run(&dir, &["rev-parse", "HEAD"], Reach::Read)?
        .trim()
        .to_owned();
    Ok((dir, onto, onto_sha, before))
}

/// Start merging repository `key`'s base into `feature`'s branch, in its
/// worktree, for an agent to resolve what it stops on.
pub fn begin_conflict_merge(feature: &Feature, key: &str) -> Result<MergeBegun, String> {
    let (dir, onto, onto_sha, before) = merge_ends(feature, key)?;
    clean_for_merge(&dir, key)?;
    let files = runner::begin_merge(&dir, &onto)
        .map_err(|failed| format!("{key}: couldn't merge {onto}: {}", failed.why))?;
    Ok(MergeBegun {
        onto,
        onto_sha,
        before,
        files,
    })
}

/// Whether repository `key`'s worktree `dir` can take a merge: nothing
/// uncommitted in tracked files.
fn clean_for_merge(dir: &Path, key: &str) -> Result<(), String> {
    let status = runner::run(
        dir,
        &["status", "--porcelain", "--untracked-files=no"],
        Reach::Read,
    )?;
    match status.trim().is_empty() {
        true => Ok(()),
        false => Err(format!("{key} has uncommitted changes: commit them first")),
    }
}

/// Whether repository `key` of `feature` can take a merge for an agent to
/// resolve: checked for each before any begins.
pub fn conflict_merge_ready(feature: &Feature, key: &str) -> Result<(), String> {
    let (dir, ..) = merge_ends(feature, key)?;
    clean_for_merge(&dir, key)
}

/// What repository `key`'s branch of `feature` would take in, before any
/// merge: for an agent that only plans.
pub fn conflict_ends(feature: &Feature, key: &str) -> Result<MergeBegun, String> {
    let (_, onto, onto_sha, before) = merge_ends(feature, key)?;
    Ok(MergeBegun {
        onto,
        onto_sha,
        before,
        files: Vec::new(),
    })
}

/// How the conflicts an agent takes on stand (see `super::Resolving`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Resolution {
    /// The take it was read for (`Resolving::at`, `planning`): a read for
    /// another is old by the time it is back.
    pub at: u64,
    pub planning: bool,
    /// Each repository taken on, as its worktree stands.
    pub repos: Vec<RepoResolution>,
    /// The agent wrote its plan, or its questions.
    pub plan: bool,
    pub questions: bool,
}

/// How a repository whose conflicts an agent takes on stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepoResolution {
    /// The repository's `Repo::key`.
    pub repo: String,
    /// A merge is under way in the worktree.
    pub merging: bool,
    /// The files still conflicted.
    pub left: Vec<String>,
    /// The branch's HEAD now.
    pub head: String,
    /// The base's commit is in the branch: the merge was committed.
    pub took_in: bool,
}

impl Resolution {
    /// A merge is under way in any of them.
    pub fn merging(&self) -> bool {
        self.repos.iter().any(|r| r.merging)
    }

    /// Every merge was committed.
    pub fn took_in(&self) -> bool {
        !self.repos.is_empty() && self.repos.iter().all(|r| r.took_in)
    }

    /// How repository `key` stands.
    pub fn of(&self, key: &str) -> Option<&RepoResolution> {
        self.repos.iter().find(|r| r.repo == key)
    }
}

/// How repository worktree `dir` stands against `taking`.
fn read_taking(dir: &Path, taking: &super::Taking) -> RepoResolution {
    let merging = runner::run(
        dir,
        &["rev-parse", "-q", "--verify", "MERGE_HEAD"],
        Reach::Read,
    )
    .is_ok();
    let left = runner::run(
        dir,
        &["diff", "--name-only", "--diff-filter=U"],
        Reach::Read,
    )
    .map(|out| out.lines().map(str::to_owned).collect())
    .unwrap_or_default();
    let head = runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)
        .map_or(String::new(), |h| h.trim().to_owned());
    let took_in = !taking.onto_sha.is_empty()
        && runner::run(
            dir,
            &["merge-base", "--is-ancestor", &taking.onto_sha, "HEAD"],
            Reach::Read,
        )
        .is_ok();
    RepoResolution {
        repo: taking.repo.clone(),
        merging,
        left,
        head,
        took_in,
    }
}

/// Read how the conflicts `feature`'s agent takes on stand, its files in
/// data dir `data`; none when it takes none on.
pub fn read_resolution(feature: &Feature, data: &Path) -> Option<Resolution> {
    let resolving = feature.shipping.resolving.as_ref()?;
    let repos = (resolving.repos.iter())
        .filter_map(|t| Some(read_taking(&feature.repo(&t.repo)?.worktree, t)))
        .collect();
    Some(Resolution {
        at: resolving.at,
        planning: resolving.planning,
        repos,
        plan: resolving.plan(data).exists(),
        questions: resolving.questions(data).exists(),
    })
}

/// Stop the merges `feature`'s agent resolves: aborted in their worktrees,
/// leaving those branches as they were. The repositories whose merge was
/// committed already stay so: they go back to Verify.
pub fn abort_conflict_merge(feature: &Feature) -> Result<Vec<String>, String> {
    let Some(resolving) = feature.shipping.resolving.as_ref() else {
        return Ok(Vec::new());
    };
    let mut committed = Vec::new();
    let mut failed = Vec::new();
    for taking in &resolving.repos {
        let Some(repo) = feature.repo(&taking.repo) else {
            failed.push(format!(
                "{} has no repository {}",
                feature.title, taking.repo
            ));
            continue;
        };
        let found = read_taking(&repo.worktree, taking);
        if !found.merging {
            if found.took_in && found.head != taking.before && !resolving.planning {
                committed.push(taking.repo.clone());
            }
            continue;
        }
        if let Err(why) = runner::abort_op(&repo.worktree, crate::git::InProgress::Merge) {
            failed.push(format!(
                "Couldn't stop the merge in {}: {}",
                taking.repo, why.why
            ));
        }
    }
    match failed.is_empty() {
        true => Ok(committed),
        false => Err(failed.join("; ")),
    }
}

/// What undoing a step that ran does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    /// Close `repo`'s pull request.
    ClosePr { repo: String, url: String },
    /// Delete `feature/<slug>` of `repo` on origin.
    DeleteBranch { repo: String, sha: Option<String> },
    /// Take the squash off `base` of `repo` in its main worktree, before it
    /// went to origin.
    ResetSquash { repo: String, base: String },
}

impl Undo {
    /// What follows, in words, for the dialog asking first: a line under
    /// its question, not the question again.
    pub fn label(&self, branch: &str) -> String {
        match self {
            Self::ClosePr { url, .. } => format!("Its pull request closes on GitHub: {url}"),
            Self::DeleteBranch { .. } => format!("{branch} goes off origin"),
            Self::ResetSquash { repo, base } => {
                format!("The squash comes off {base} in {repo}")
            }
        }
    }

    /// The repository it acts on, and the step it undoes.
    pub fn step(&self) -> (&str, ShipStep) {
        match self {
            Self::ClosePr { repo, .. } => (repo, ShipStep::OpenPr),
            Self::DeleteBranch { repo, .. } => (repo, ShipStep::Push),
            Self::ResetSquash { repo, .. } => (repo, ShipStep::Merge),
        }
    }
}

/// What undoing `step` of repository `repo` of `feature` does, in order, or
/// why it can't be undone. Undoing a push closes its pull request too: an
/// open one can't stay without its branch.
pub fn undo_of(feature: &Feature, repo: &str, step: ShipStep) -> Result<Vec<Undo>, String> {
    let ran = feature.ship_done(repo, step);
    if ran.is_none() {
        return Err(format!("{repo} has nothing of that to undo"));
    }
    let pr = || {
        (feature.ship_done(repo, ShipStep::OpenPr))
            .and_then(|d| d.url)
            .map(|url| Undo::ClosePr {
                repo: repo.to_owned(),
                url,
            })
    };
    let base = feature.repo(repo).map_or("its base", |r| r.base.as_str());
    match step {
        ShipStep::Push | ShipStep::PushBranch => Ok((pr().into_iter())
            .chain([Undo::DeleteBranch {
                repo: repo.to_owned(),
                sha: ran.and_then(|d| d.sha),
            }])
            .collect()),
        ShipStep::OpenPr => Ok(pr().into_iter().collect()),
        ShipStep::Merge if feature.ship_done(repo, ShipStep::PushBase).is_some() => Err(format!(
            "{base} of {repo} went to origin since: that can't be undone here"
        )),
        ShipStep::Merge => Ok(vec![Undo::ResetSquash {
            repo: repo.to_owned(),
            base: base.to_owned(),
        }]),
        ShipStep::PushBase => Err(format!(
            "{base} of {repo} is on origin: that can't be undone here"
        )),
        // The pull request's branch is its author's, its merge GitHub's.
        ShipStep::PushPr | ShipStep::MergePr => Err(format!(
            "what went to {repo}'s pull request on GitHub can't be undone here"
        )),
    }
}

/// Run `undos` of `feature`, with `gh` the program to run as gh: the steps
/// undone, and why it stopped if it did.
pub fn run_undo(
    feature: &Feature,
    undos: &[Undo],
    gh: &str,
) -> (Vec<(String, ShipStep)>, Option<String>) {
    let branch = feature.branch();
    let remote = feature.push_branch();
    let mut undone = Vec::new();
    for undo in undos {
        let (key, step) = undo.step();
        let Some(repo) = feature.repo(key) else {
            return (
                undone,
                Some(format!("{} has no repository {key}", feature.title)),
            );
        };
        let result = match undo {
            Undo::ClosePr { url, .. } => close_pr(repo, url, gh),
            Undo::DeleteBranch { sha, .. } => delete_branch(repo, &remote, sha.as_deref()),
            Undo::ResetSquash { base, .. } => {
                let made = feature.ship_done(key, ShipStep::Merge).and_then(|d| d.sha);
                reset_squash(repo, base, &branch, made.as_deref())
            }
        };
        match result {
            Ok(()) => undone.push((key.to_owned(), step)),
            Err(why) => return (undone, Some(why)),
        }
    }
    (undone, None)
}

/// Close the pull request at `url` of `repo`: one closed already is fine, a
/// merged one can't be.
fn close_pr(repo: &Repo, url: &str, gh: &str) -> Result<(), String> {
    match run_gh(gh, &repo.worktree, &["pr", "close", url]) {
        Ok(_) => Ok(()),
        Err(why) if why.contains("already closed") => Ok(()),
        Err(why) if why.contains("merged") => Err(format!(
            "the pull request of {} is merged: that can't be undone here",
            repo.key()
        )),
        Err(why) => Err(format!(
            "Couldn't close the pull request of {}: {why}",
            repo.key()
        )),
    }
}

/// Delete `branch` of `repo` on origin: one gone already is fine.
fn delete_branch(repo: &Repo, branch: &str, sha: Option<&str>) -> Result<(), String> {
    let dir = if repo.worktree.is_dir() {
        &repo.worktree
    } else {
        &repo.main
    };
    match runner::delete_remote_branch(dir, "origin", branch, sha).map_err(|f| f.why) {
        Ok(_) => Ok(()),
        Err(why) if why.contains("remote ref does not exist") => Ok(()),
        Err(why) if why.contains("stale info") => Err(format!(
            "{branch} of {} moved on origin since it was pushed from here: left as it is",
            repo.key()
        )),
        Err(why) => Err(format!(
            "Couldn't delete {branch} of {} on origin: {why}",
            repo.key()
        )),
    }
}

/// Take the squash of `branch` off `base` in `repo`'s main worktree: only
/// while it is the last commit there, on `base`, not on origin, the
/// worktree clean. The last commit is the squash when it is `made`, the
/// commit Ship recorded, or else changes what the branch does: a commit
/// hook may have changed the one, and the branch moved on since.
fn reset_squash(repo: &Repo, base: &str, branch: &str, made: Option<&str>) -> Result<(), String> {
    let name = repo.key();
    let main = &base_tree(repo);
    let tree = tree_words(repo, main);
    let on = runner::run(
        main,
        &["symbolic-ref", "-q", "--short", "HEAD"],
        Reach::Read,
    )
    .unwrap_or_default();
    if on.trim() != base {
        return Err(format!("{tree} isn't on {base}: switch it back to undo"));
    }
    let status = runner::run(
        main,
        &["status", "--porcelain", "--untracked-files=no"],
        Reach::Read,
    )?;
    if !status.trim().is_empty() {
        return Err(format!("{tree} has uncommitted changes"));
    }
    // The last commit is the squash: it changes what the branch does.
    let not_squash = || format!("{base}'s last commit in {name} isn't the feature's squash");
    if runner::run(
        main,
        &["rev-parse", "--verify", "-q", "HEAD~1"],
        Reach::Read,
    )
    .is_err()
    {
        return Err(not_squash());
    }
    let head = runner::run(main, &["rev-parse", "HEAD"], Reach::Read)?;
    if made != Some(head.trim()) {
        let fork = runner::run(main, &["merge-base", "HEAD~1", branch], Reach::Read)?;
        let squash = patch::diff_id(main, "HEAD~1", "HEAD")?;
        let feature = patch::diff_id(main, fork.trim(), branch)?;
        if squash.is_empty() || squash != feature {
            return Err(not_squash());
        }
    }
    // Origin as it is now: a push from another clone counts too.
    if let Err(failed) = runner::fetch_branch(main, "origin", base) {
        return Err(format!(
            "couldn't ask origin whether {base} of {name} has the squash: {}",
            failed.why
        ));
    }
    let remote = runner::run(main, &["branch", "-r", "--contains", "HEAD"], Reach::Read)?;
    if !remote.trim().is_empty() {
        return Err(format!(
            "{base} of {name} is on origin with the squash: that can't be undone here"
        ));
    }
    runner::run(main, &["reset", "-q", "--keep", "HEAD~1"], Reach::Local)
        .map(|_| ())
        .map_err(String::from)
}

/// The repository `action` acts on, or "" for one on all.
pub(crate) fn action_repo(action: &Action) -> &str {
    match action {
        Action::Reattach { repo }
        | Action::Push { repo }
        | Action::OpenPr { repo, .. }
        | Action::KeepPr { repo, .. }
        | Action::Squash { repo, .. }
        | Action::PushBase { repo, .. }
        | Action::PushPr { repo, .. }
        | Action::MergePr { repo, .. } => repo,
        Action::LinkPrs => "",
    }
}

/// The body a feature's pull request starts with: its summary, if written,
/// then what feature it is part of; a pull request's review's own, the
/// pull requests it goes with.
fn pr_body(feature: &Feature) -> String {
    let part = match feature.pulls() {
        [] => format!("Part of “{}”.", feature.title),
        pulls => {
            let with = (pulls.iter())
                .map(|p| format!("- {} #{}: {}", p.repo, p.number, p.url))
                .collect::<Vec<_>>();
            format!("Goes with:\n{}", with.join("\n"))
        }
    };
    let body = match summary_text(feature) {
        Some(summary) => format!("{summary}\n\n{part}"),
        None => part,
    };
    closes(feature, body)
}

/// The title of `feature`'s pull requests: its title; a pull request's
/// review's own, the title of the first pull request it goes with.
fn pr_title(feature: &Feature) -> &str {
    feature.pull().map_or(&feature.title, |p| &p.title)
}

/// `text`, then the line by which merging `feature` closes the GitHub
/// issue it was started from, if it was.
fn closes(feature: &Feature, text: String) -> String {
    match feature.issue.as_ref().and_then(|i| i.closes.as_ref()) {
        Some(issue) => format!("{text}\n\nCloses {issue}"),
        None => text,
    }
}

/// `feature`'s summary (`SUMMARY_FILE`), trimmed, if one is written.
pub fn summary_text(feature: &Feature) -> Option<String> {
    let data = super::store::dir(None, &feature.project, &feature.slug);
    let (text, at) = page::read_summary(&data)?;
    // Asked again since: the old one, or half the new one, isn't it.
    if (feature.shipping.summary.as_ref()).is_some_and(|run| at < run.at) {
        return None;
    }
    let text = text.ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Push `branch` of `repo` to origin with its upstream, allowed for its
/// HEAD alone; guarded again after. With `lease`, it replaces what origin
/// has, as long as that is what was last fetched: after a rebase. The commit
/// pushed.
/// Rename the decision records `repo`'s branch adds whose number its base
/// on origin took since (`memory::adr_moves`, origin fetched first), in one
/// commit on the branch: its pull request then has them free. The renames
/// made, none when nothing clashed; a failure undoes them.
fn renumber(repo: &Repo) -> Result<Vec<(String, String)>, String> {
    let dir = &repo.worktree;
    if let Err(failed) = runner::fetch_branch(dir, "origin", &repo.base) {
        // origin's base as last fetched still serves.
        tracing::warn!(
            "fetching {} into {}: {}",
            repo.base,
            dir.display(),
            failed.why
        );
    }
    let base = format!("origin/{}", repo.base);
    let moves = super::memory::adr_moves(dir, &base, "HEAD");
    if moves.is_empty() {
        return Ok(moves);
    }
    let mut paths: Vec<&str> = Vec::new();
    let mut went = Ok(String::new());
    for (from, to) in &moves {
        went = runner::run(dir, &["mv", from, to], Reach::Local);
        if went.is_err() {
            break;
        }
        paths.extend([from.as_str(), to.as_str()]);
    }
    if went.is_ok() {
        let mut commit = vec!["commit", "-q", "-m", RENUMBERED, "--"];
        commit.extend(&paths);
        went = runner::run(dir, &commit, Reach::Local);
    }
    let Err(why) = went else {
        return Ok(moves);
    };
    for pair in paths.chunks(2).rev() {
        if let Err(undo) = runner::run(dir, &["mv", pair[1], pair[0]], Reach::Local) {
            tracing::warn!("undoing a rename in {}: {undo}", dir.display());
        }
    }
    let key = repo.key();
    Err(format!(
        "Couldn't renumber the decision records of {key}: {why}"
    ))
}

/// `feature`'s record (`record::files`), shipped now from repository
/// folder `dir` by its git user.
fn record_files(feature: &Feature, dir: &Path) -> Vec<(String, Vec<u8>)> {
    let author = runner::run(dir, &["config", "user.name"], Reach::Read).unwrap_or_default();
    let data = super::store::dir(None, &feature.project, &feature.slug);
    // Pushed again, it keeps when it first shipped: no new commit for that.
    let kept = super::record::shipped(&dir.join(super::record::path(&feature.slug)));
    super::record::files(
        feature,
        &data,
        author.trim(),
        kept.unwrap_or_else(super::now),
    )
}

/// Commit `feature`'s record (`record_files`) on its branch in `repo`'s
/// worktree, before it is pushed for its pull request: whether a commit was
/// made, none when the record committed before still holds. A failure
/// leaves nothing of it staged.
fn record(feature: &Feature, repo: &Repo) -> Result<bool, String> {
    let dir = &repo.worktree;
    let files = record_files(feature, dir);
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    let wrote = (files.iter()).try_for_each(|(path, bytes)| {
        let file = dir.join(path);
        (file.parent().map_or(Ok(()), std::fs::create_dir_all))
            .and_then(|()| std::fs::write(&file, bytes))
            .map_err(|err| format!("writing {path}: {err}"))
    });
    let mut add = vec!["add", "--"];
    add.extend(&paths);
    let staged = wrote.and_then(|()| {
        runner::run(dir, &add, Reach::Local)
            .map(drop)
            .map_err(String::from)
    });
    let mut quiet = vec!["diff", "--cached", "--quiet", "--"];
    quiet.extend(&paths);
    let went = staged.and_then(|()| {
        if runner::run(dir, &quiet, Reach::Read).is_ok() {
            return Ok(false);
        }
        let mut commit = vec!["commit", "-q", "-m", super::record::RECORDED, "--"];
        commit.extend(&paths);
        runner::run(dir, &commit, Reach::Local)
            .map(|_| true)
            .map_err(String::from)
    });
    went.map_err(|why| {
        let mut reset = vec!["reset", "-q", "--"];
        reset.extend(&paths);
        if let Err(undo) = runner::run(dir, &reset, Reach::Local) {
            tracing::warn!("unstaging the record in {}: {undo}", dir.display());
        }
        format!(
            "Couldn't commit the record of {} for the team: {why}",
            feature.slug
        )
    })
}

/// The commit message of `renumber`'s renames.
const RENUMBERED: &str = "Renumber decision records whose number the base took since";

fn push(repo: &Repo, branch: &str, lease: bool) -> Result<String, String> {
    let head = runner::run(&repo.worktree, &["rev-parse", "HEAD"], Reach::Read)?;
    let head = head.trim().to_owned();
    let pushed = hook::past_guard(&repo.main, branch, &head, || {
        runner::push(&repo.worktree, Some("origin"), lease)
    })?;
    pushed.map(|_| head).map_err(|failed| failed.why)
}

/// Push `repo`'s HEAD, on local `branch`, to `remote` on origin, and track
/// it there, allowed past `branch`'s guard for its HEAD alone; with
/// `lease`, as `push` does. The `first` push refuses a `remote` origin has
/// already: it would go on someone else's branch. The commit pushed.
fn push_as(
    repo: &Repo,
    branch: &str,
    remote: &str,
    lease: bool,
    first: bool,
) -> Result<String, String> {
    let dir = &repo.worktree;
    if first {
        let name = format!("refs/heads/{remote}");
        let found = runner::run(dir, &["ls-remote", "origin", &name], Reach::Network)?;
        if !found.trim().is_empty() {
            return Err(format!(
                "origin has a branch {remote} already, not pushed from here"
            ));
        }
    }
    let head = runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)?;
    let head = head.trim().to_owned();
    let to = format!("HEAD:refs/heads/{remote}");
    let lease: &[&str] = match lease {
        true => &["--force-with-lease", "--force-if-includes"],
        false => &[],
    };
    let args: Vec<&str> = ["push", "-q"]
        .into_iter()
        .chain(lease.iter().copied())
        .chain(["-u", "origin", to.as_str()])
        .collect();
    hook::past_guard(&repo.main, branch, &head, || {
        runner::run(dir, &args, Reach::Network)
    })??;
    Ok(head)
}

/// The open pull request of `branch` of `repo`, or a new one into `base`:
/// its address.
fn open_pr(
    feature: &Feature,
    repo: &Repo,
    base: &str,
    branch: &str,
    gh: &str,
) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct View {
        url: String,
        state: String,
    }
    // An error here is mostly "no pull requests found": creating one says
    // what is wrong otherwise.
    if let Ok(out) = run_gh(
        gh,
        &repo.worktree,
        &["pr", "view", branch, "--json", "url,state"],
    ) && let Ok(view) = serde_json::from_str::<View>(&out)
        && view.state == "OPEN"
    {
        return Ok(view.url);
    }
    let body = pr_body(feature);
    let args = [
        "pr",
        "create",
        "--base",
        base,
        "--head",
        branch,
        "--title",
        pr_title(feature),
        "--body",
        body.as_str(),
    ];
    let out = run_gh(gh, &repo.worktree, &args)?;
    out.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "gh pr create printed no address".to_owned())
}

/// How long a gh command may take.
const GH_TIMEOUT: Duration = Duration::from_secs(120);

/// What `gh args`, run in `dir`, prints, or one line on why it failed.
pub(crate) fn run_gh(gh: &str, dir: &Path, args: &[&str]) -> Result<String, String> {
    let what = args.get(..2).unwrap_or(args).join(" ");
    let mut command = Command::new(gh);
    // The real gh, not a test's.
    if gh == "gh" {
        crate::github::ci::signed_in(&mut command)?;
    }
    command
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1");
    let out = crate::sys::process::output_within(command, GH_TIMEOUT).map_err(|err| match err {
        missing if missing.starts_with("gh ") => missing,
        err => format!("gh {what}: {err}"),
    })?;
    if out.status.success() {
        crate::github::state::gh_ran(dir, args);
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = stderr.lines().map(str::trim).find(|l| !l.is_empty());
    Err(why.map_or_else(|| format!("gh {what} failed"), str::to_owned))
}

/// Push the base of `repo` to origin from where the squash went
/// (`base_tree`), unless the user went elsewhere since: then that is what
/// would go. A base that is another feature's branch is guarded: allowed for
/// this commit alone, and guarded again after. The commit pushed, or what
/// stops it, in a line.
pub fn push_base(repo: &Repo) -> Result<String, String> {
    let dir = base_tree(repo);
    let on = runner::run(
        &dir,
        &["symbolic-ref", "-q", "--short", "HEAD"],
        Reach::Read,
    )
    .map(|b| b.trim().to_owned())
    .unwrap_or_default();
    if on != repo.base {
        // Its callers name the repository first.
        let tree = match dir == repo.main {
            true => "its main worktree".to_owned(),
            false => format!("its worktree of {}", repo.base),
        };
        return Err(format!("{tree} isn't on {} now", repo.base));
    }
    let _turn = runner::Turn::take(&runner::common_dir(&dir), "the push");
    let head = runner::run(&dir, &["rev-parse", "HEAD"], Reach::Read)?
        .trim()
        .to_owned();
    let guarded = hook::guarded(&repo.main, &repo.base);
    if guarded {
        hook::allow(&repo.main, &repo.base, &head)?;
    }
    let pushed = runner::push(&dir, Some("origin"), false);
    if guarded && let Err(err) = hook::guard(&repo.main, &repo.base) {
        tracing::warn!("guarding {} of {} again: {err}", repo.base, repo.key());
    }
    pushed.map(|_| head).map_err(|failed| failed.why)
}

/// Where each `Squash` action of `actions` squashes, in order: its
/// repository's key and the tree `check` found its base checked out in
/// (`RepoCheck::tree`), else its main worktree. No git runs here: it is
/// called on the UI thread.
pub fn squash_trees(
    feature: &Feature,
    actions: &[Action],
    check: Option<&ShipCheck>,
) -> Vec<(String, PathBuf)> {
    let tree = |key: &str| {
        (check.into_iter().flat_map(|c| &c.repos))
            .find(|r| r.key == key)
            .map(|r| r.tree.clone())
    };
    (actions.iter())
        .filter_map(|a| match a {
            Action::Squash { repo, .. } => {
                let dir = tree(repo).or_else(|| feature.repo(repo).map(|r| r.main.clone()))?;
                Some((repo.clone(), dir))
            }
            _ => None,
        })
        .collect()
}

/// The message `feature`'s squash starts with, for the user to edit: its
/// title, then its summary, if written.
pub fn squash_message(feature: &Feature) -> String {
    let message = match summary_text(feature) {
        Some(summary) => format!("{}\n\n{summary}", feature.title),
        None => feature.title.clone(),
    };
    closes(feature, message)
}

/// What a squash of a feature did: each repository squashed, with its
/// commit, and the one it stopped at, with why.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Squashed {
    pub went: Vec<(String, String)>,
    pub failed: Option<(String, String)>,
    /// Those a commit hook changed as they were committed, by key.
    pub hooked: Vec<(String, Hooked)>,
    /// Decision records renamed to the next free numbers, as the base had
    /// theirs taken since (`memory::adr_moves`): key, from, to.
    pub renumbered: Vec<(String, String, String)>,
}

/// What a commit hook changed in a squash: the files whose content isn't
/// the branch's merged, and whether only spacing, line breaks, commas and
/// semicolons differ, as a formatter changes them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hooked {
    pub files: Vec<String>,
    pub layout: bool,
}

/// What a commit hook changed in the squash of `branch` just committed in
/// `dir`, against merging it into the commit before (`git merge-tree`):
/// none when nothing did, or that couldn't be read. The files of `moves`,
/// the squash's own renames, and `own`, its own files, don't count.
fn hooked(dir: &Path, branch: &str, moves: &[(String, String)], own: &[String]) -> Option<Hooked> {
    let merged = runner::run(
        dir,
        &["merge-tree", "--write-tree", "HEAD~1", branch],
        Reach::Read,
    )
    .ok()?;
    let want = merged.lines().next()?.trim().to_owned();
    let have = runner::run(dir, &["rev-parse", "HEAD^{tree}"], Reach::Read)
        .ok()?
        .trim()
        .to_owned();
    if want == have {
        return None;
    }
    let names = runner::run(dir, &["diff", "--name-only", &want, &have], Reach::Read).ok()?;
    let files: Vec<String> = (names.lines())
        .filter(|l| !l.is_empty())
        .filter(|l| !moves.iter().any(|(from, to)| l == from || l == to))
        .filter(|l| !own.iter().any(|o| l == o))
        .map(str::to_owned)
        .collect();
    if files.is_empty() {
        return None;
    }
    // A file gone or new on one side reads as empty there: content, not layout.
    let squeezed = |tree: &str, file: &str| {
        (runner::run(dir, &["show", &format!("{tree}:{file}")], Reach::Read).ok()).map(|text| {
            (text.chars())
                .filter(|c| !c.is_whitespace() && !matches!(c, ',' | ';'))
                .collect::<String>()
        })
    };
    let layout = (files.iter()).all(|f| {
        let (a, b) = (squeezed(&want, f), squeezed(&have, f));
        a.is_some() && a == b
    });
    Some(Hooked { files, layout })
}

/// Squash `feature`'s branch into each of `trees` (`squash_trees`) in turn,
/// committed with `msg`, one git at a time in each repository. It stops at
/// the first that fails, left as it was (`runner::squash_commit`).
pub fn squash(feature: &Feature, trees: &[(String, PathBuf)], msg: &str) -> Squashed {
    let branch = feature.branch();
    let mut out = Squashed::default();
    let home = super::record::home_repo(feature);
    for (key, dir) in trees {
        // The team's record of it goes in with the home repository's code.
        let record = match home.as_deref() == Some(key.as_str()) {
            true => record_files(feature, dir),
            false => Vec::new(),
        };
        let own: Vec<String> = record.iter().map(|(p, _)| p.clone()).collect();
        let one = || -> Result<(String, Vec<(String, String)>), String> {
            let _turn = runner::Turn::take(&runner::common_dir(dir), "the squash");
            let moves = super::memory::adr_moves(dir, "HEAD", &branch);
            runner::squash_commit(dir, &branch, msg, &moves, &record).map_err(
                |failed| match failed.failure {
                    runner::Failure::Conflict(files) if !files.is_empty() => {
                        format!("it conflicts in {}", files.join(", "))
                    }
                    _ => failed.why,
                },
            )?;
            Ok((
                runner::run(dir, &["rev-parse", "HEAD"], Reach::Read)?
                    .trim()
                    .to_owned(),
                moves,
            ))
        };
        match one() {
            Ok((sha, moves)) => {
                if let Some(changed) = hooked(dir, &branch, &moves, &own) {
                    out.hooked.push((key.clone(), changed));
                }
                for (from, to) in moves {
                    out.renumbered.push((key.clone(), from, to));
                }
                out.went.push((key.clone(), sha));
            }
            Err(why) => {
                out.failed = Some((key.clone(), why));
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::feature::UpdateWay;
    use crate::feature::tests::{Temp, commit, feature_over, link_over, run, try_run};

    /// Give each of `f`'s repositories a bare origin with main on it.
    fn origins(t: &Temp, f: &Feature) {
        for repo in &f.repos {
            let origin = t.0.join(format!("{}.git", repo.key().replace(':', "-")));
            std::fs::create_dir_all(&origin).unwrap();
            run(&origin, &["init", "-q", "--bare", "-b", "main"]);
            run(
                &repo.main,
                &["remote", "add", "origin", origin.to_str().unwrap()],
            );
            run(&repo.main, &["push", "-q", "origin", "main"]);
        }
    }

    /// Reviewed pull request #12 of `api`, fixes made here (`ahead`).
    fn pull_check(ahead: bool) -> PullCheck {
        PullCheck {
            key: "api".into(),
            number: 12,
            head_ref: "fix".into(),
            base_ref: "dev".into(),
            ahead,
            open: true,
            no_push: None,
            no_merge: None,
        }
    }

    #[test]
    fn a_review_pushes_its_fixes_first_and_merges_last() {
        let f = Feature::default();
        let own = RepoCheck {
            key: "aft".into(),
            base: "dev".into(),
            tree: PathBuf::new(),
            commits: 1,
            route: Route::Pr,
            no_origin: None,
            no_merge: None,
            merged: false,
            head: None,
            pushed: None,
            reattach: false,
            unpushed: None,
            records: false,
        };
        let mut check = ShipCheck {
            repos: vec![own],
            pulls: vec![pull_check(true)],
            ..ShipCheck::default()
        };
        let push = Action::PushPr {
            repo: "api".into(),
            number: 12,
            head_ref: "fix".into(),
        };
        let merge = Action::MergePr {
            repo: "api".into(),
            number: 12,
            base: "dev".into(),
        };
        // By default its fixes are pushed, and it isn't merged.
        let planned = plan_actions(&f, &check);
        assert_eq!(planned.actions.first(), Some(&push));
        assert!(!planned.actions.contains(&merge));
        // Ticked, its merge goes last of all, after its own repositories'.
        let mut f = f;
        let mut plan = check.pulls[0].plan();
        plan.toggle(ShipStep::MergePr);
        f.ship_plan.repos.insert("api".into(), plan);
        let planned = plan_actions(&f, &check);
        assert_eq!(
            planned.actions,
            vec![
                push.clone(),
                Action::Push { repo: "aft".into() },
                Action::OpenPr {
                    repo: "aft".into(),
                    base: "dev".into()
                },
                merge.clone()
            ]
        );
        assert_eq!(planned.steps(), 4);
        // Nothing fixed here: only its merge is left of it.
        check.pulls[0].ahead = false;
        assert!(!plan_actions(&f, &check).actions.contains(&push));
        // Moved on GitHub: neither runs, and it says why.
        let why = "#12 moved on GitHub: update to its new head first".to_owned();
        check.pulls[0].no_merge = Some(why.clone());
        let planned = plan_actions(&f, &check);
        assert!(planned.actions.is_empty());
        assert_eq!(planned.blockers, vec![why]);
        // Unticked, nothing of it is left: the review can finish.
        let only = ShipCheck {
            pulls: vec![pull_check(true)],
            ..ShipCheck::default()
        };
        let mut plan = only.pulls[0].plan();
        plan.toggle(ShipStep::PushPr);
        f.ship_plan.repos.insert("api".into(), plan);
        assert!(plan_actions(&f, &only).nothing);
        // No undo of what went to the pull request.
        assert!(undo_of(&f, "api", ShipStep::MergePr).is_err());
    }

    #[test]
    fn a_merge_is_refused_for_all_but_checks_that_still_run() {
        let pull = super::super::pr::PullRef {
            number: 12,
            head_sha: "abc".into(),
            base_ref: "dev".into(),
            ..Default::default()
        };
        let check = |status: &str, conclusion: &str| serde_json::json!([{"__typename":"CheckRun","name":"build","status":status,"conclusion":conclusion}]);
        let open = MergeView {
            state: "OPEN".into(),
            mergeable: "MERGEABLE".into(),
            head_ref_oid: "abc".into(),
            status_check_rollup: check("IN_PROGRESS", ""),
            ..MergeView::default()
        };
        // Its checks still running only wait.
        assert_eq!(open.refusal(&pull, false), Ok(()));
        assert!(open.running());
        let failed = MergeView {
            status_check_rollup: check("COMPLETED", "FAILURE"),
            ..open
        };
        assert_eq!(
            failed.refusal(&pull, false),
            Err("#12 can't merge: 1 check failed".into())
        );
        // Fixes going to it first: those were the old head's.
        assert_eq!(failed.refusal(&pull, true), Ok(()));
        let draft = MergeView {
            is_draft: true,
            ..MergeView::default()
        };
        let draft = MergeView {
            state: "OPEN".into(),
            head_ref_oid: "abc".into(),
            ..draft
        };
        assert_eq!(
            draft.refusal(&pull, false),
            Err("#12 is a draft on GitHub".into())
        );
        let moved = MergeView {
            state: "OPEN".into(),
            head_ref_oid: "def".into(),
            ..MergeView::default()
        };
        assert!(moved.refusal(&pull, false).unwrap_err().contains("moved"));
        let asked = MergeView {
            state: "OPEN".into(),
            head_ref_oid: "abc".into(),
            review_decision: Some("REVIEW_REQUIRED".into()),
            ..MergeView::default()
        };
        assert_eq!(
            asked.refusal(&pull, false),
            Err("#12 can't merge: it needs an approving review".into())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_merge_held_for_its_checks_waits_for_the_next_ship() {
        let t = Temp::new();
        let gh = t.0.join("gh");
        let script = format!(
            r#"#!/bin/sh
dir={dir}
printf '%s|' "$@" >> "$dir/gh.log"
echo >> "$dir/gh.log"
case "$1 $2" in
"repo view") echo '{{"squashMergeAllowed":false,"mergeCommitAllowed":true,"rebaseMergeAllowed":true}}' ;;
"pr view") echo '{{"state":"OPEN","headRefOid":"abc","statusCheckRollup":[{{"__typename":"CheckRun","name":"build","status":"IN_PROGRESS","conclusion":""}}]}}' ;;
"pr merge")
	if [ -e "$dir/hold" ]; then echo "the base branch policy prohibits the merge" >&2; exit 1; fi ;;
esac
"#,
            dir = t.0.display()
        );
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let gh = gh.to_str().unwrap();
        let repo = Repo {
            name: "api".into(),
            main: t.0.clone(),
            worktree: t.0.clone(),
            base: "dev".into(),
            base_commit: String::new(),
            touched: true,
            branch: None,
            project: None,
        };
        let pull = super::super::pr::PullRef {
            host: "github.com".into(),
            slug: "o/api".into(),
            number: 12,
            head_sha: "abc".into(),
            ..Default::default()
        };
        // Merged, by a merge commit: squashing isn't allowed there.
        assert_eq!(merge_pull(&repo, &pull, None, gh), Ok(true));
        let log = std::fs::read_to_string(t.0.join("gh.log")).unwrap();
        assert!(
            log.contains("pr|merge|12|-R|o/api|--merge|--match-head-commit|abc|"),
            "{log}"
        );
        assert!(
            !log.contains("--auto") && !log.contains("--delete-branch"),
            "{log}"
        );
        // Held while its checks run: no failure, it waits.
        std::fs::write(t.0.join("hold"), "").unwrap();
        assert_eq!(merge_pull(&repo, &pull, None, gh), Ok(false));
    }

    /// What `f`'s ticks ask, by a fresh probe.
    fn planned(f: &Feature, modes: &Modes) -> Planned {
        plan_actions(f, &probe(f, modes).ship.unwrap())
    }

    /// Mark every stage before Ship on `f`'s code as it is now.
    fn mark_all(f: &mut Feature) {
        let patch = patch::read(f).unwrap().patch;
        while f.current() != Some(Stage::Ship) {
            f.tick(1, "you", Some(&patch));
        }
    }

    fn wt(f: &Feature, name: &str) -> PathBuf {
        f.repos
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .worktree
            .clone()
    }

    #[cfg(unix)]
    /// A fake gh in `t` logging its arguments to `gh.log`: `pr view`
    /// finds a pull request only once `open` is there, `pr create`
    /// prints an address naming the folder it ran in, or fails there when
    /// `refuse` names that folder.
    fn fake_gh(t: &Temp) -> String {
        let gh = t.0.join("gh");
        let script = format!(
            r#"#!/bin/sh
dir={dir}
printf '%s|' "$@" >> "$dir/gh.log"
echo >> "$dir/gh.log"
case "$1 $2" in
"pr view")
	if [ -e "$dir/open" ]; then
		echo '{{"url":"https://github.com/o/r/pull/9","state":"OPEN"}}'
	else
		echo "no pull requests found for branch \"$3\"" >&2
		exit 1
	fi ;;
"pr create")
	[ "$(cat "$dir/refuse" 2>/dev/null)" = "$(basename "$PWD")" ] && {{ echo "GraphQL: refused" >&2; echo more >&2; exit 1; }}
	echo "Creating pull request"
	echo "https://github.com/o/$(basename "$PWD")/pull/1" ;;
esac
"#,
            dir = t.0.display()
        );
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
        gh.to_string_lossy().into_owned()
    }

    fn gh_log(t: &Temp) -> String {
        std::fs::read_to_string(t.0.join("gh.log")).unwrap_or_default()
    }

    #[test]
    fn a_team_records_home_pushes_its_base_from_the_start() {
        let repo = |records: bool| RepoCheck {
            key: "api".into(),
            base: "main".into(),
            tree: PathBuf::from("/m"),
            commits: 1,
            route: Route::Merge,
            no_origin: None,
            no_merge: None,
            merged: false,
            head: None,
            pushed: None,
            reattach: false,
            unpushed: None,
            records,
        };
        assert!(repo(true).plan().ticked(ShipStep::PushBase));
        assert!(!repo(false).plan().ticked(ShipStep::PushBase));
        assert!(repo(true).plan().ticked(ShipStep::Merge));
    }

    #[cfg(unix)]
    #[test]
    fn one_repository_ships_as_a_pull_request_and_again_keeps_it() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "login", "log in");
        mark_all(&mut f);
        let gh = fake_gh(&t);

        let p = probe(&f, &Modes::all(Some(ShipMode::Pr)));
        assert_eq!(p.guards["api"], Guard::On);
        assert!(hook::guarded(&f.repos[0].main, "feature/f"));
        let check = plan_actions(&f, &p.ship.unwrap());
        assert!(check.blockers.is_empty(), "{:?}", check.blockers);
        assert_eq!(
            check.actions,
            [
                Action::Push { repo: "api".into() },
                Action::OpenPr {
                    repo: "api".into(),
                    base: "main".into()
                }
            ]
        );
        // Guarded: a push by hand is refused.
        let err = try_run(&wt(&f, "api"), &["push", "-q", "origin", "HEAD"]).unwrap_err();
        assert!(err.contains("gerdr"), "{err}");

        // The hook that was there refuses it: its words, guarded after.
        let chained = f.repos[0].main.join(".git/hooks").join(hook::CHAINED);
        std::fs::write(&chained, "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&chained, PermissionsExt::from_mode(0o755)).unwrap();
        let (why, so_far) = open_prs(&f, &check.actions, &gh).unwrap_err();
        assert_eq!(
            why,
            "Couldn't push feature/f of api: a pre-push hook refused it: lint failed"
        );
        assert!(so_far.is_empty());
        let guard_file = f.repos[0].main.join(".git/gerdr/guard/feature/f");
        assert_eq!(std::fs::read_to_string(&guard_file).unwrap(), "");
        std::fs::remove_file(&chained).unwrap();

        let prs = open_prs(&f, &check.actions, &gh).unwrap();
        assert_eq!(
            prs,
            [Pr {
                repo: "api".into(),
                url: "https://github.com/o/api/pull/1".into()
            }]
        );
        let origin = t.0.join("api.git");
        assert_eq!(
            run(&origin, &["rev-parse", "feature/f"]),
            run(&wt(&f, "api"), &["rev-parse", "HEAD"])
        );
        // Guarded again after.
        assert_eq!(std::fs::read_to_string(&guard_file).unwrap(), "");
        let log = gh_log(&t);
        assert!(log.contains("pr|view|feature/f|--json|url,state|"), "{log}");
        assert!(
            log.contains(
                "pr|create|--base|main|--head|feature/f|--title|Log in|--body|Part of “Log in”.|"
            ),
            "{log}"
        );

        // Shipped again: the pull request is kept, the push updates it.
        f.shipping.prs = prs.clone();
        let check = planned(&f, &Modes::all(Some(ShipMode::Pr)));
        assert_eq!(
            check.actions[1],
            Action::KeepPr {
                repo: "api".into(),
                url: prs[0].url.clone()
            }
        );
        std::fs::remove_file(t.0.join("gh.log")).unwrap();
        assert_eq!(open_prs(&f, &check.actions, &gh).unwrap(), prs);
        assert_eq!(gh_log(&t), "");
    }

    #[cfg(unix)]
    #[test]
    fn a_reviews_own_repository_ships_under_its_pull_requests_branch() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "fix", "fix it");
        commit(&wt(&f, "web"), "own", "own change");
        mark_all(&mut f);
        let head = run(&wt(&f, "api"), &["rev-parse", "HEAD"])
            .trim()
            .to_owned();
        f.kind = super::super::Kind::PrReview(vec![super::super::pr::PullRef {
            repo: "api".into(),
            number: 12,
            title: "Tide bands".into(),
            url: "https://github.com/o/api/pull/12".into(),
            base_ref: "main".into(),
            head_ref: "tide".into(),
            head_sha: head,
            fix_here: true,
            ..Default::default()
        }]);
        assert_eq!(f.current(), Some(Stage::Ship));
        assert_eq!(f.push_branch(), "tide");
        let own: Vec<String> = f.own_repos().map(Repo::key).collect();
        assert_eq!(own, ["web"]);
        let modes = Modes::all(Some(ShipMode::Pr));
        let gh = fake_gh(&t);

        // Only its own repository ships; its pull request's is reviewed.
        let check = planned(&f, &modes);
        assert!(check.blockers.is_empty(), "{:?}", check.blockers);
        assert_eq!(
            check.actions,
            [
                Action::Push { repo: "web".into() },
                Action::OpenPr {
                    repo: "web".into(),
                    base: "main".into()
                }
            ]
        );
        // Origin has that branch already, someone else's: it stops.
        let web = f.repos[1].main.clone();
        run(&web, &["push", "-q", "origin", "main:tide"]);
        let blockers = planned(&f, &modes).blockers;
        assert_eq!(
            blockers,
            ["web: origin has a branch tide already, not pushed from here"]
        );
        let (why, _) = open_prs(&f, &check.actions, &gh).unwrap_err();
        assert_eq!(
            why,
            "Couldn't push tide of web: origin has a branch tide already, not pushed from here"
        );
        run(&web, &["push", "-q", "origin", ":tide"]);

        let prs = open_prs(&f, &check.actions, &gh).unwrap();
        assert_eq!(prs[0].repo, "web");
        let origin = t.0.join("web.git");
        assert_eq!(
            run(&origin, &["rev-parse", "tide"]),
            run(&wt(&f, "web"), &["rev-parse", "HEAD"])
        );
        assert!(try_run(&origin, &["rev-parse", "-q", "--verify", "feature/f"]).is_err());
        // The local branch tracks it, guarded again after.
        let up = run(&wt(&f, "web"), &["rev-parse", "--abbrev-ref", "@{u}"]);
        assert_eq!(up.trim(), "origin/tide");
        let guard_file = f.repos[1].main.join(".git/gerdr/guard/feature/f");
        assert_eq!(std::fs::read_to_string(&guard_file).unwrap(), "");
        let log = gh_log(&t);
        assert!(log.contains("|--head|tide|--title|Tide bands|"), "{log}");
        assert!(
            log.contains("Goes with:\n- api #12: https://github.com/o/api/pull/12|"),
            "{log}"
        );
        assert!(!log.contains("Part of"), "{log}");
    }

    #[test]
    fn a_push_renumbers_a_decision_record_whose_number_origin_took() {
        let t = Temp::new();
        let f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        let (main, tree) = (f.repos[0].main.clone(), wt(&f, "api"));
        std::fs::create_dir_all(tree.join("docs/adr")).unwrap();
        commit(&tree, "docs/adr/0001-csv.md", "csv");
        assert!(renumber(&f.repos[0]).unwrap().is_empty());
        // Another feature shipped its 0001 since.
        std::fs::create_dir_all(main.join("docs/adr")).unwrap();
        commit(&main, "docs/adr/0001-tax.md", "tax");
        run(&main, &["push", "-q", "origin", "main"]);
        assert_eq!(
            renumber(&f.repos[0]).unwrap(),
            [("docs/adr/0001-csv.md".into(), "docs/adr/0002-csv.md".into())]
        );
        let files = run(&tree, &["show", "--name-status", "--format=%s", "HEAD"]);
        assert_eq!(
            files.trim(),
            format!("{RENUMBERED}\n\nR100\tdocs/adr/0001-csv.md\tdocs/adr/0002-csv.md")
        );
        assert!(renumber(&f.repos[0]).unwrap().is_empty());
    }

    #[test]
    fn a_teams_feature_squashes_with_its_record() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        let main = f.repos[0].main.clone();
        f.root = main.clone();
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let check = planned(&f, &Modes::default());
        let trees = squash_trees(&f, &check.actions, None);
        // No team: the squash is the code alone.
        let done = squash(&f, &trees, "First");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        let files = run(&main, &["show", "--name-only", "--format=", "HEAD"]);
        assert_eq!(files.trim(), "x");
        run(&main, &["reset", "-q", "--hard", "HEAD~1"]);
        std::fs::create_dir_all(main.join(".gerdr")).unwrap();
        std::fs::write(
            main.join(crate::projects::team::FILE),
            "tracker = \"github:o/api\"\n",
        )
        .unwrap();
        let done = squash(&f, &trees, "Second");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        assert!(done.hooked.is_empty(), "{:?}", done.hooked);
        let files = run(&main, &["show", "--name-only", "--format=", "HEAD"]);
        let record = super::super::record::path(&f.slug);
        assert_eq!(files.trim(), format!("{record}\nx"));
        assert_eq!(
            super::super::record::shipped(&main.join(&record)).map(|s| s > 0),
            Some(true)
        );
    }

    #[test]
    fn a_pull_requests_record_is_committed_once_and_again_only_when_it_changed() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        let tree = wt(&f, "api");
        commit(&tree, "x", "feature");
        assert_eq!(record(&f, &f.repos[0]), Ok(true));
        let head = run(&tree, &["log", "-1", "--format=%s"]);
        assert_eq!(head.trim(), super::super::record::RECORDED);
        // Pushed again unchanged: no new commit, its shipped time kept.
        assert_eq!(record(&f, &f.repos[0]), Ok(false));
        f.fix_rounds = 2;
        assert_eq!(record(&f, &f.repos[0]), Ok(true));
        assert_eq!(run(&tree, &["status", "--porcelain"]), "");
    }

    #[cfg(unix)]
    #[test]
    fn two_repositories_link_their_pull_requests() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "docs", "web"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a1", "api change");
        commit(&wt(&f, "web"), "w1", "web change");
        mark_all(&mut f);
        let gh = fake_gh(&t);
        let modes = Modes::all(Some(ShipMode::Pr));
        assert_eq!(
            probe(&f, &modes).ship.unwrap().notes,
            ["docs has no commits: left out"]
        );
        let check = planned(&f, &modes);
        assert_eq!(check.actions.len(), 5);
        assert_eq!(check.actions[4], Action::LinkPrs);
        assert_eq!(
            check.actions[4].label("feature/x", false),
            "Link the pull requests to each other"
        );

        // web's create fails: api's is kept for the run again.
        std::fs::write(t.0.join("refuse"), "web").unwrap();
        let (why, so_far) = open_prs(&f, &check.actions, &gh).unwrap_err();
        assert_eq!(why, "Couldn't open a pull request of web: GraphQL: refused");
        assert_eq!(so_far.len(), 1);
        std::fs::remove_file(t.0.join("refuse")).unwrap();

        f.shipping.prs = so_far;
        let check = planned(&f, &Modes::all(Some(ShipMode::Pr)));
        assert!(matches!(check.actions[1], Action::KeepPr { .. }));
        let prs = open_prs(&f, &check.actions, &gh).unwrap();
        let urls: Vec<&str> = prs.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/o/api/pull/1",
                "https://github.com/o/web/pull/1"
            ]
        );
        let log = gh_log(&t);
        assert!(
            log.contains(
                "pr|edit|https://github.com/o/api/pull/1|--body|Part of “Log in”.\n\n\
                 The others:\n- web: https://github.com/o/web/pull/1\n|"
            ),
            "{log}"
        );
        assert!(
            log.contains("- api: https://github.com/o/api/pull/1\n|"),
            "{log}"
        );

        // One open for the branch already is used, not made again.
        std::fs::write(t.0.join("open"), "").unwrap();
        let fresh = planned(&feature_over_again(&f), &Modes::all(Some(ShipMode::Pr)));
        let prs = open_prs(&f, &fresh.actions, &gh).unwrap();
        assert_eq!(prs[0].url, "https://github.com/o/r/pull/9");
    }

    /// `f` with no pull requests kept.
    fn feature_over_again(f: &Feature) -> Feature {
        let mut f = f.clone();
        f.shipping.prs.clear();
        f
    }

    #[test]
    fn what_stops_shipping() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "docs"], &["docs"]);
        origins(&t, &f);
        mark_all(&mut f);
        // No commits: nothing to do, which stops nothing.
        let none = planned(&f, &Modes::all(Some(ShipMode::Pr)));
        assert!(none.nothing);
        assert!(none.blockers.is_empty());

        // The marks were given on code without commits.
        commit(&wt(&f, "api"), "a1", "change");
        std::fs::write(wt(&f, "api").join("a1"), "more").unwrap();
        std::fs::write(wt(&f, "docs").join("a"), "x").unwrap();
        let check = planned(&f, &Modes::all(Some(ShipMode::Pr)));
        assert_eq!(
            check.blockers,
            [
                "Code changed since Build was marked",
                "api has uncommitted changes",
                "docs has changes, but the feature doesn't change it",
            ]
        );
        assert!(check.actions.is_empty());

        // Not at Ship: no check.
        f.untick(Stage::Verify, 2);
        assert!(probe(&f, &Modes::default()).ship.is_none());
    }

    #[test]
    fn open_findings_stop_shipping() {
        use crate::feature::review_import::{AiReview, Finding, FindingState};
        let mut f = crate::features::fixtures::feature("a", vec![], 7);
        let finding = |state| Finding {
            state,
            ..Finding::default()
        };
        f.review = Some(AiReview {
            findings: vec![
                finding(FindingState::Open),
                finding(FindingState::Sent),
                finding(FindingState::Dismissed),
            ],
            ..AiReview::default()
        });
        let err = Err("gone".to_owned());
        let blockers = check(&f, &err, &Modes::default()).blockers;
        assert!(
            blockers.contains(&"2 AI review findings open".to_owned()),
            "{blockers:?}"
        );
        f.review.as_mut().unwrap().findings.truncate(1);
        let blockers = check(&f, &err, &Modes::default()).blockers;
        assert!(
            blockers.contains(&"1 AI review finding open".to_owned()),
            "{blockers:?}"
        );
        f.review = None;
        let blockers = check(&f, &err, &Modes::default()).blockers;
        assert!(
            !blockers.iter().any(|b| b.contains("AI review")),
            "{blockers:?}"
        );
    }

    #[test]
    fn a_squash_needs_its_main_worktree_on_the_base_and_clean() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        let main = f.repos[0].main.clone();
        commit(&wt(&f, "api"), "a", "feature side");
        mark_all(&mut f);
        // No origin on GitHub: a squash.
        assert_eq!(mode_of(&f, "api", &Modes::default()), ShipMode::Squash);
        let check = |f: &Feature| planned(f, &Modes::default());
        assert_eq!(
            check(&f).actions,
            [Action::Squash {
                repo: "api".into(),
                base: "main".into()
            }]
        );

        std::fs::write(main.join("a"), "edited").unwrap();
        assert_eq!(
            check(&f).blockers,
            ["api's main worktree has uncommitted changes on main"]
        );
        run(&main, &["checkout", "-q", "--", "a"]);
        // Untracked files don't stop it.
        std::fs::write(main.join("loose"), "x").unwrap();
        assert!(check(&f).blockers.is_empty());

        run(&main, &["switch", "-q", "-c", "other"]);
        assert_eq!(
            check(&f).blockers,
            ["api's main worktree is on other: switch it to main"]
        );
        run(&main, &["switch", "-q", "main"]);

        commit(&main, "a", "main side");
        assert_eq!(
            check(&f).blockers,
            ["api: squashing into main conflicts in a"]
        );
    }

    #[test]
    fn a_feature_from_a_github_issue_closes_it_as_it_merges() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        f.title = "Dark mode".into();
        assert!(!pr_body(&f).contains("Closes"));
        f.issue = Some(super::super::IssueRef {
            key: "#12".into(),
            url: "https://github.com/o/shop/issues/12".into(),
            closes: Some("o/shop#12".into()),
        });
        assert_eq!(squash_message(&f), "Dark mode\n\nCloses o/shop#12");
        assert!(
            pr_body(&f).ends_with("\n\nCloses o/shop#12"),
            "{}",
            pr_body(&f)
        );
        // A Linear issue is linked only: nothing on GitHub closes it.
        f.issue.as_mut().unwrap().closes = None;
        assert_eq!(squash_message(&f), "Dark mode");
    }

    #[test]
    fn a_squash_commits_with_the_message_and_reads_as_merged() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        f.title = "Don't break".into();
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let check = planned(&f, &Modes::default());
        let trees = squash_trees(&f, &check.actions, None);
        let main = f.repos[0].main.clone();
        assert_eq!(trees, [("api".to_owned(), main.clone())]);
        assert!(squash_trees(&f, &[], None).is_empty());
        assert_eq!(squash_message(&f), "Don't break");

        f.shipping.squash_at = Some(5);
        assert!(!probe(&f, &Modes::default()).merged);
        let done = squash(&f, &trees, "Don't break\n\nWhy");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        let head = run(&main, &["rev-parse", "HEAD"]);
        assert_eq!(done.went, [("api".to_owned(), head.trim().to_owned())]);
        let msg = run(&main, &["log", "-1", "--format=%B"]);
        assert_eq!(msg.trim(), "Don't break\n\nWhy");
        let p = probe(&f, &Modes::default());
        assert!(p.merged);
        f.shipping.squash_at = None;
        assert!(!probe(&f, &Modes::default()).merged);
    }

    #[cfg(unix)]
    #[test]
    fn a_squash_a_commit_hook_reformats_reads_as_merged_by_its_commit() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        // As a formatter in lint-staged does: the squash isn't the branch.
        let hook = main.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho formatted >> x && git add x\n").unwrap();
        std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();
        let check = planned(&f, &Modes::default());
        let done = squash(&f, &squash_trees(&f, &check.actions, None), "Hooked");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        // It says so: a word added is more than layout.
        let changed = Hooked {
            files: vec!["x".into()],
            layout: false,
        };
        assert_eq!(done.hooked, [("api".to_owned(), changed)]);
        f.shipping.squash_at = Some(5);
        f.shipping.squash_repos = vec!["api".into()];
        assert!(
            !probe(&f, &Modes::default()).merged,
            "its content can't tell"
        );
        f.shipping.squash_shas = done.went.into_iter().collect();
        assert!(probe(&f, &Modes::default()).merged);
        // Taken back off the base, it isn't.
        run(&main, &["reset", "-q", "--hard", "HEAD~1"]);
        assert!(!probe(&f, &Modes::default()).merged);
    }

    #[cfg(unix)]
    #[test]
    fn a_shipped_squash_a_hook_changed_reads_merged_with_no_conflicts() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        let hook = main.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho formatted >> x && git add x\n").unwrap();
        std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();
        let check = planned(&f, &Modes::default());
        let done = squash(&f, &squash_trees(&f, &check.actions, None), "Hooked");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        // Shipped: the squash's commit kept only in its record.
        let (repo, sha) = done.went[0].clone();
        f.status = Status::Done;
        f.shipping.steps.push(ShipDone {
            at: 5,
            repo,
            step: ShipStep::Merge,
            sha: Some(sha),
            url: None,
            undone: None,
        });
        let no_merge = |f: &Feature| {
            let ship = probe(f, &Modes::default()).ship.unwrap();
            ship.repos[0].no_merge.clone()
        };
        assert_eq!(no_merge(&f), None);
        assert!(read_bases(&f, false).is_empty());
        // By content alone, the hook's change reads as a conflict.
        f.shipping.steps.clear();
        assert!(no_merge(&f).is_some());
        assert!(!read_bases(&f, false).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_hook_that_only_reformats_the_squash_reads_as_layout_and_none_as_nothing() {
        let t = Temp::new();
        let f = feature_over(&t, &["api", "web"], &[]);
        commit(&wt(&f, "api"), "x", "a b");
        commit(&wt(&f, "web"), "y", "a b");
        let api = f.repos[0].main.clone();
        // Spacing and a trailing comma, as prettier wraps a line.
        let hook = api.join(".git/hooks/pre-commit");
        let script = "#!/bin/sh\nprintf 'a\\n  b,\\n' > x && git add x\n";
        std::fs::write(&hook, script).unwrap();
        std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();
        let trees: Vec<(String, PathBuf)> = (f.repos.iter())
            .map(|r| (r.key(), r.main.clone()))
            .collect();
        let done = squash(&f, &trees, "m");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        let layout = Hooked {
            files: vec!["x".into()],
            layout: true,
        };
        assert_eq!(done.hooked, [("api".to_owned(), layout)]);
    }

    #[test]
    fn a_merged_base_counts_what_origin_lacks_until_pushed() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let check = planned(&f, &Modes::default());
        let done = squash(&f, &squash_trees(&f, &check.actions, None), "m");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        f.shipping.squash_shas = done.went.into_iter().collect();
        let unpushed = |f: &Feature| probe(f, &Modes::default()).ship.unwrap().repos[0].unpushed;
        assert_eq!(unpushed(&f), Some(1));
        run(&f.repos[0].main, &["push", "-q", "origin", "main"]);
        assert_eq!(unpushed(&f), Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn a_squash_a_hook_changed_comes_off_by_its_commit_after_the_branch_moved() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "x", "feature");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        let hook = main.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho formatted >> x && git add x\n").unwrap();
        std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();
        let check = planned(&f, &Modes::default());
        let done = squash(&f, &squash_trees(&f, &check.actions, None), "m");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        let made = done.went[0].1.clone();
        // A fix on the branch since, as a Build fix round makes.
        commit(&wt(&f, "api"), "y", "fix");
        let err = reset_squash(&f.repos[0], "main", "feature/f", None).unwrap_err();
        assert!(err.contains("isn't the feature's squash"), "{err}");
        reset_squash(&f.repos[0], "main", "feature/f", Some(&made)).unwrap();
        assert_ne!(run(&main, &["rev-parse", "HEAD"]).trim(), made);
    }

    #[test]
    fn a_squash_stops_at_the_first_repository_that_fails_left_as_it_was() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        commit(&wt(&f, "api"), "x", "feature");
        commit(&wt(&f, "web"), "y", "feature");
        mark_all(&mut f);
        let check = planned(&f, &Modes::default());
        let trees = squash_trees(&f, &check.actions, None);
        assert_eq!(trees.len(), 2);
        // Web's main moves on with the same file since.
        let web = f.repos[1].main.clone();
        commit(&web, "y", "main");
        let before = run(&web, &["rev-parse", "HEAD"]);
        let done = squash(&f, &trees, "m");
        assert_eq!(done.went.len(), 1);
        assert_eq!(done.went[0].0, "api");
        assert_eq!(
            done.failed,
            Some(("web".to_owned(), "it conflicts in y".to_owned()))
        );
        assert_eq!(run(&web, &["rev-parse", "HEAD"]), before);
        assert_eq!(run(&web, &["status", "--porcelain"]), "");
    }

    #[cfg(unix)]
    #[test]
    fn each_project_ships_its_own_way_and_squashes_in_its_own_main() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        link_over(&t, &mut f, "other", &["api", "docs"], &["docs"]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "x", "home change");
        commit(&f.repos[1].worktree.clone(), "y", "linked change");
        mark_all(&mut f);
        let modes = Modes {
            home: Some(ShipMode::Pr),
            links: [("other".to_owned(), Some(ShipMode::Squash))].into(),
        };
        assert_eq!(mode_of(&f, "other:api", &modes), ShipMode::Squash);
        assert_eq!(mode_of(&f, "api", &modes), ShipMode::Pr);
        let p = probe(&f, &modes);
        assert_eq!(p.guards.keys().collect::<Vec<_>>(), ["api", "other:api"]);
        let check = plan_actions(&f, &p.ship.unwrap());
        assert!(check.blockers.is_empty(), "{:?}", check.blockers);
        assert_eq!(
            check.actions,
            [
                Action::Push { repo: "api".into() },
                Action::OpenPr {
                    repo: "api".into(),
                    base: "main".into()
                },
                Action::Squash {
                    repo: "other:api".into(),
                    base: "main".into()
                },
            ]
        );
        let linked = f.repos[1].main.clone();
        assert_eq!(
            squash_trees(&f, &check.actions, None),
            [("other:api".to_owned(), linked)]
        );

        let gh = fake_gh(&t);
        let prs = open_prs(&f, &check.actions, &gh).unwrap();
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].repo, "api");
    }

    /// Set `key`'s route on `f`, its ticks as they are.
    fn route(f: &mut Feature, key: &str, route: Route) {
        let plan = f.ship_plan.repos.entry(key.into());
        plan.or_insert_with(|| RepoPlan::new(route)).route = route;
    }

    #[test]
    fn the_route_picks_the_steps_whatever_the_project_sets() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        let modes = Modes::all(Some(ShipMode::Pr));
        let api = || "api".to_owned();

        route(&mut f, "api", Route::Merge);
        let merge = Action::Squash {
            repo: api(),
            base: "main".into(),
        };
        assert_eq!(planned(&f, &modes).actions, std::slice::from_ref(&merge));

        // Push the base too: run after the squash.
        let plan = f.ship_plan.repos.get_mut("api").unwrap();
        plan.toggle(ShipStep::PushBase);
        let check = planned(&f, &modes);
        assert_eq!(
            check.actions,
            [
                merge.clone(),
                Action::PushBase {
                    repo: api(),
                    base: "main".into()
                }
            ]
        );

        // Push the feature's branch too: through origin, before the squash.
        let plan = f.ship_plan.repos.get_mut("api").unwrap();
        plan.toggle(ShipStep::PushBranch);
        let check = planned(&f, &modes);
        assert_eq!(
            check.actions,
            [
                Action::Push { repo: api() },
                merge,
                Action::PushBase {
                    repo: api(),
                    base: "main".into()
                }
            ]
        );

        // Push without a pull request.
        route(&mut f, "api", Route::Pr);
        let plan = f.ship_plan.repos.get_mut("api").unwrap();
        plan.toggle(ShipStep::OpenPr);
        assert_eq!(planned(&f, &modes).actions, [Action::Push { repo: api() }]);

        route(&mut f, "api", Route::Nothing);
        let none = planned(&f, &modes);
        assert!(none.nothing && none.actions.is_empty());
    }

    #[test]
    fn nothing_ticked_stops_nothing_and_a_ticked_step_that_cant_run_stops_it() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        // Uncommitted, and no origin: no pull request can go.
        std::fs::write(wt(&f, "api").join("a"), "more").unwrap();
        let modes = Modes::all(Some(ShipMode::Pr));
        let check = planned(&f, &modes);
        assert!(!check.nothing);
        assert_eq!(
            check.blockers,
            ["api has uncommitted changes", "api has no origin remote"]
        );
        assert!(check.actions.is_empty());

        let mut plan = RepoPlan::new(Route::Pr);
        plan.toggle(ShipStep::Push);
        f.ship_plan.repos.insert("api".into(), plan);
        let none = planned(&f, &modes);
        assert!(none.nothing);
        assert!(none.blockers.is_empty(), "{:?}", none.blockers);
    }

    #[test]
    fn a_step_not_ticked_doesnt_stop_it() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        let main = f.repos[0].main.clone();
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        // The main worktree stops a merge, which isn't what is asked.
        run(&main, &["switch", "-q", "-c", "other"]);
        let modes = Modes::all(Some(ShipMode::Pr));
        assert!(planned(&f, &modes).blockers.is_empty());
        route(&mut f, "api", Route::Merge);
        assert_eq!(
            planned(&f, &modes).blockers,
            ["api's main worktree is on other: switch it to main"]
        );
        // The tick stays: it goes once the cause does.
        run(&main, &["switch", "-q", "main"]);
        assert!(planned(&f, &modes).blockers.is_empty());
    }

    #[test]
    fn only_those_squashing_hold_the_merge_open() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        commit(&wt(&f, "api"), "a", "api change");
        commit(&wt(&f, "web"), "w", "web change");
        mark_all(&mut f);
        f.shipping.squash_at = Some(5);
        f.shipping.squash_repos = vec!["api".into()];
        let modes = Modes::default();
        assert!(!probe(&f, &modes).merged);
        let main = f.repos[0].main.clone();
        run(&main, &["merge", "-q", "--squash", "feature/f"]);
        run(&main, &["commit", "-q", "-m", "api"]);
        assert!(probe(&f, &modes).merged, "web stays out of it");
        // A record from before these were kept waits for all.
        f.shipping.squash_repos.clear();
        assert!(!probe(&f, &modes).merged);
    }

    #[test]
    fn a_branch_merged_already_has_nothing_left_to_run() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        run(&main, &["merge", "-q", "--squash", "feature/f"]);
        run(&main, &["commit", "-q", "-m", "by hand"]);
        let check = probe(&f, &Modes::default()).ship.unwrap();
        assert!(check.repos[0].merged);
        assert!(check.repos[0].no_merge.is_none());
        assert!(check.notes.is_empty());
        let planned = plan_actions(&f, &check);
        assert!(planned.all_done && !planned.nothing);
        assert!(planned.actions.is_empty());
        assert!(removable(&f, &check), "nothing is lost");
    }

    /// What ran is kept, and a later ship leaves it out: a push stays done
    /// while the branch is where it went from.
    #[test]
    fn keeping_a_pull_request_counts_as_no_step() {
        let planned = Planned {
            actions: vec![
                Action::Push { repo: "api".into() },
                Action::KeepPr {
                    repo: "api".into(),
                    url: "https://github.com/o/api/pull/7".into(),
                },
                Action::LinkPrs,
            ],
            ..Planned::default()
        };
        assert_eq!(planned.steps(), 1);
    }

    #[cfg(unix)]
    /// Committed on no branch, the worktree gets its branch back first,
    /// then it goes; with the branch ahead of it, nothing goes.
    #[test]
    fn a_detached_worktree_gets_its_branch_back_first() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        let w = wt(&f, "api");
        // The branch is still at its base: it would read as merged.
        run(&w, &["switch", "-q", "--detach"]);
        commit(&w, "a1", "api change");
        mark_all(&mut f);
        let gh = fake_gh(&t);
        let modes = Modes::all(Some(ShipMode::Pr));
        f.ship_plan
            .repos
            .insert("api".into(), RepoPlan::new(Route::Pr));
        let check = probe(&f, &modes).ship.unwrap();
        let planned = plan_actions(&f, &check);
        let api = || "api".to_owned();
        assert!(planned.actions.len() >= 2, "{planned:?}");
        assert_eq!(
            planned.actions[..2],
            [
                Action::Reattach { repo: api() },
                Action::Push { repo: api() }
            ]
        );
        assert_eq!(planned.steps(), planned.actions.len() - 1, "{planned:?}");
        let (_, failed) = run_steps(&f, &planned.actions[..2], &gh, 7);
        assert_eq!(failed, None);
        let on = run(&w, &["symbolic-ref", "--short", "HEAD"]);
        assert_eq!(on.trim(), "feature/f");

        // The branch has a commit the detached HEAD lacks: it stops.
        run(&w, &["switch", "-q", "--detach", "HEAD~1"]);
        commit(&w, "a2", "other change");
        mark_all(&mut f);
        let check = probe(&f, &modes).ship.unwrap();
        let planned = plan_actions(&f, &check);
        assert!(planned.actions.is_empty(), "{planned:?}");
        assert!(
            (planned.blockers.iter()).any(|b| b.contains("is on no branch")),
            "{planned:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_ran_is_left_out_until_the_branch_moves() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a1", "api change");
        mark_all(&mut f);
        let gh = fake_gh(&t);
        let modes = Modes::all(Some(ShipMode::Pr));
        // Only the push ticked: the pull request comes later.
        let check = probe(&f, &modes).ship.unwrap();
        f.ship_plan
            .repos
            .insert("api".into(), RepoPlan::new(Route::Pr));
        f.ship_plan
            .repos
            .get_mut("api")
            .unwrap()
            .toggle(ShipStep::OpenPr);
        let planned = plan_actions(&f, &check);
        assert_eq!(planned.actions, [Action::Push { repo: "api".into() }]);
        let (ran, failed) = run_steps(&f, &planned.actions, &gh, 7);
        assert_eq!(failed, None);
        let head = run(&wt(&f, "api"), &["rev-parse", "HEAD"]);
        assert_eq!(ran.done.len(), 1);
        assert_eq!(ran.done[0].sha.as_deref(), Some(head.trim()));
        assert_eq!(ran.done[0].at, 7);
        for done in ran.done {
            f.ship_ran(done);
        }
        f.tick(8, "gerdr", None);
        assert!(f.ships_more());

        // Shipped, the push ran: nothing is left until more is ticked.
        let check = probe(&f, &modes)
            .ship
            .expect("a shipped feature is checked");
        let planned = plan_actions(&f, &check);
        assert!(planned.all_done, "{planned:?}");
        f.ship_plan
            .repos
            .get_mut("api")
            .unwrap()
            .toggle(ShipStep::OpenPr);
        let planned = plan_actions(&f, &check);
        assert_eq!(
            planned.actions,
            [Action::OpenPr {
                repo: "api".into(),
                base: "main".into()
            }]
        );

        // The branch moved: the push is to run again, once the code is
        // gone over again.
        commit(&wt(&f, "api"), "a2", "more");
        let check = probe(&f, &modes).ship.unwrap();
        assert!(step_done(&f, &check.repos[0], ShipStep::Push).is_none());
        assert!(step_done(&f, &check.repos[0], ShipStep::PushBranch).is_none());
        let planned = plan_actions(&f, &check);
        assert!(
            (planned.blockers.iter()).any(|b| b.starts_with("Code changed since")),
            "{planned:?}"
        );
    }

    #[cfg(unix)]
    /// A squash not on origin comes off its base, a pushed branch off
    /// origin; a base pushed stays.
    #[test]
    fn undo_takes_back_what_isnt_on_origins_base() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a1", "api change");
        mark_all(&mut f);
        let gh = fake_gh(&t);
        let (ran, failed) = run_steps(&f, &[Action::Push { repo: "api".into() }], &gh, 5);
        assert_eq!(failed, None);
        for done in ran.done {
            f.ship_ran(done);
        }
        let main = f.repos[0].main.clone();
        let before = run(&main, &["rev-parse", "HEAD"]);
        run(&main, &["merge", "-q", "--squash", "feature/f"]);
        run(&main, &["commit", "-q", "-m", "squashed"]);
        f.ship_ran(ShipDone {
            at: 6,
            repo: "api".into(),
            step: ShipStep::Merge,
            sha: None,
            url: None,
            undone: None,
        });

        assert!(undo_of(&f, "api", ShipStep::PushBase).is_err(), "never ran");
        let undos = undo_of(&f, "api", ShipStep::Merge).unwrap();
        assert_eq!(
            undos,
            [Undo::ResetSquash {
                repo: "api".into(),
                base: "main".into()
            }]
        );
        let (undone, failed) = run_undo(&f, &undos, &gh);
        assert_eq!(failed, None);
        assert_eq!(undone, [("api".to_owned(), ShipStep::Merge)]);
        assert_eq!(run(&main, &["rev-parse", "HEAD"]), before);
        // Gone already, it isn't taken off again.
        let (_, failed) = run_undo(&f, &undos, &gh);
        assert_eq!(
            failed.as_deref(),
            Some("main's last commit in api isn't the feature's squash")
        );

        let undos = undo_of(&f, "api", ShipStep::PushBranch).unwrap();
        let pushed = f.ship_done("api", ShipStep::Push).and_then(|d| d.sha);
        assert!(pushed.is_some());
        assert_eq!(
            undos,
            [Undo::DeleteBranch {
                repo: "api".into(),
                sha: pushed
            }]
        );
        let (_, failed) = run_undo(&f, &undos, &gh);
        assert_eq!(failed, None);
        let origin = t.0.join("api.git");
        assert!(try_run(&origin, &["rev-parse", "--verify", "-q", "feature/f"]).is_err());
        // Gone already: nothing to undo, nothing fails.
        let (_, failed) = run_undo(&f, &undos, &gh);
        assert_eq!(failed, None);
        f.ship_undid("api", ShipStep::Push, 9);
        assert!(f.ship_done("api", ShipStep::PushBranch).is_none());
        assert!(
            f.shipping
                .steps
                .iter()
                .all(|d| d.step != ShipStep::Push || d.undone == Some(9))
        );

        // A base on origin stays.
        f.ship_ran(ShipDone {
            at: 10,
            repo: "api".into(),
            step: ShipStep::PushBase,
            sha: None,
            url: None,
            undone: None,
        });
        assert!(undo_of(&f, "api", ShipStep::PushBase).is_err());
    }

    /// A base that moved on reads as behind, and as conflicting where it
    /// does; taking it in merges it, or leaves all as it was.
    #[test]
    fn a_base_that_moved_on_is_read_and_taken_in() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a1", "api change");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        let bases = read_bases(&f, false);
        assert_eq!(bases["api"].behind, 0);
        assert!(!bases["api"].clean());

        // The base moves on, elsewhere: fetched, it is behind, cleanly.
        commit(&main, "m1", "on main");
        run(&main, &["push", "-q", "origin", "main"]);
        let bases = read_bases(&f, true);
        assert_eq!(bases["api"].onto, "origin/main");
        assert_eq!(bases["api"].behind, 1);
        assert!(bases["api"].clean(), "{:?}", bases["api"]);
        assert!(!bases["api"].merges);

        let (update, patch) = update_from_base(&f, "api", UpdateWay::Merge, 7).unwrap();
        assert_eq!(update.onto, "origin/main");
        assert_ne!(update.before, update.after);
        assert!(patch.is_some());
        let bases = read_bases(&f, false);
        assert_eq!(bases["api"].behind, 0);
        assert!(bases["api"].merges, "the merge is in its history now");
        // A local main that lacks what was taken in: squashing waits for a
        // pull, as the squash would take it in as the feature's own.
        assert_eq!(squash_blocker(&f.repos[0], &f.branch(), &f.branch()), None);
        run(&main, &["reset", "-q", "--hard", "HEAD~1"]);
        assert_eq!(
            squash_blocker(&f.repos[0], &f.branch(), &f.branch()).as_deref(),
            Some("api: feature/f has a commit of origin/main that main lacks: pull main first")
        );
        let check = |no_merge: Option<String>| RepoCheck {
            key: "api".into(),
            base: "main".into(),
            tree: main.clone(),
            commits: 1,
            route: Route::Merge,
            no_origin: None,
            no_merge,
            merged: false,
            head: None,
            pushed: None,
            reattach: false,
            unpushed: None,
            records: false,
        };
        assert!(check(squash_blocker(&f.repos[0], &f.branch(), &f.branch())).pulls_base());
        assert_eq!(pull_base(&f.repos[0]), Ok(1));
        assert_eq!(squash_blocker(&f.repos[0], &f.branch(), &f.branch()), None);
        assert!(!check(Some("api: squashing into main conflicts in c".into())).pulls_base());

        // A change to the same file conflicts: read so, and refused as it was.
        commit(&wt(&f, "api"), "c", "feature side");
        commit(&main, "c", "base side");
        run(&main, &["push", "-q", "origin", "main"]);
        let bases = read_bases(&f, true);
        assert_eq!(bases["api"].conflicts, ["c"]);
        let head = run(&wt(&f, "api"), &["rev-parse", "HEAD"]);
        let why = update_from_base(&f, "api", UpdateWay::Merge, 8).unwrap_err();
        assert!(
            why.starts_with("api: couldn't take origin/main in"),
            "{why}"
        );
        assert_eq!(run(&wt(&f, "api"), &["rev-parse", "HEAD"]), head);
        let status = run(&wt(&f, "api"), &["status", "--porcelain"]);
        assert!(status.trim().is_empty(), "{status}");
    }

    /// A merge for an agent starts in the worktree and stops on its
    /// conflicts; read, it is under way, and stopping it leaves all as it was.
    #[test]
    fn a_merge_for_an_agent_starts_reads_and_stops() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "c", "feature side");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        commit(&main, "c", "base side");
        run(&main, &["push", "-q", "origin", "main"]);
        read_bases(&f, true);
        let head = run(&wt(&f, "api"), &["rev-parse", "HEAD"]);
        let begun = begin_conflict_merge(&f, "api").unwrap();
        assert_eq!(begun.files, ["c"]);
        assert_eq!(begun.onto, "origin/main");
        assert_eq!(begun.before, head.trim());
        f.shipping.resolving = Some(super::super::Resolving {
            at: 1,
            repos: vec![super::super::Taking {
                repo: "api".into(),
                onto: begun.onto.clone(),
                onto_sha: begun.onto_sha.clone(),
                before: begun.before.clone(),
                files: begun.files.clone(),
            }],
            agent: "claude".into(),
            pane: None,
            n: 1,
            planning: false,
            nudged: false,
        });
        let data = t.0.join("data");
        let found = read_resolution(&f, &data).unwrap();
        assert!(found.merging() && !found.took_in());
        assert_eq!(found.of("api").unwrap().left, ["c"]);
        assert_eq!(abort_conflict_merge(&f).unwrap(), Vec::<String>::new());
        let found = read_resolution(&f, &data).unwrap();
        assert!(!found.merging() && !found.took_in());
        assert_eq!(run(&wt(&f, "api"), &["rev-parse", "HEAD"]), head);

        // Resolved and committed: the base is in.
        begin_conflict_merge(&f, "api").unwrap();
        std::fs::write(wt(&f, "api").join("c"), "both sides").unwrap();
        run(&wt(&f, "api"), &["add", "c"]);
        run(&wt(&f, "api"), &["commit", "-q", "--no-edit"]);
        let found = read_resolution(&f, &data).unwrap();
        let api = found.of("api").unwrap();
        assert!(!found.merging() && found.took_in() && api.left.is_empty());
        assert_ne!(api.head, head.trim());
        // Stopped once committed: it stays so, named as such.
        assert_eq!(abort_conflict_merge(&f).unwrap(), ["api"]);
    }

    /// Conflicts in two repositories are taken on at once: both merges
    /// start, are read apart, and stopping aborts each.
    #[test]
    fn merges_in_two_repositories_are_read_and_stopped_together() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        origins(&t, &f);
        for key in ["api", "web"] {
            commit(&wt(&f, key), "c", "feature side");
        }
        mark_all(&mut f);
        for repo in f.repos.clone() {
            commit(&repo.main, "c", "base side");
            run(&repo.main, &["push", "-q", "origin", "main"]);
        }
        read_bases(&f, true);
        let heads: Vec<String> = ["api", "web"]
            .map(|key| run(&wt(&f, key), &["rev-parse", "HEAD"]))
            .into();
        for key in ["api", "web"] {
            conflict_merge_ready(&f, key).unwrap();
        }
        let repos = ["api", "web"]
            .map(|key| {
                let begun = begin_conflict_merge(&f, key).unwrap();
                super::super::Taking {
                    repo: key.into(),
                    onto: begun.onto,
                    onto_sha: begun.onto_sha,
                    before: begun.before,
                    files: begun.files,
                }
            })
            .into();
        f.shipping.resolving = Some(super::super::Resolving {
            at: 1,
            repos,
            agent: "claude".into(),
            pane: None,
            n: 1,
            planning: false,
            nudged: false,
        });
        let data = t.0.join("data");
        // One resolved and committed, the other still under way.
        std::fs::write(wt(&f, "api").join("c"), "both sides").unwrap();
        run(&wt(&f, "api"), &["add", "c"]);
        run(&wt(&f, "api"), &["commit", "-q", "--no-edit"]);
        let found = read_resolution(&f, &data).unwrap();
        assert!(found.merging() && !found.took_in());
        assert!(found.of("api").unwrap().took_in && !found.of("web").unwrap().took_in);
        assert_eq!(found.of("web").unwrap().left, ["c"]);
        // Stopping aborts web's and leaves api's commit.
        assert_eq!(abort_conflict_merge(&f).unwrap(), ["api"]);
        let found = read_resolution(&f, &data).unwrap();
        assert!(!found.merging());
        assert_eq!(run(&wt(&f, "web"), &["rev-parse", "HEAD"]), heads[1]);
        assert_ne!(run(&wt(&f, "api"), &["rev-parse", "HEAD"]), heads[0]);
    }

    /// Updated from its base, a shipped feature is open at Verify again,
    /// Build's mark on the code as it is now.
    #[test]
    fn an_update_goes_back_to_verify() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "a1", "api change");
        mark_all(&mut f);
        f.tick(5, "gerdr", None);
        assert_eq!(f.status, Status::Done);
        let update = super::super::BaseUpdate {
            at: 6,
            repo: "api".into(),
            way: UpdateWay::Rebase,
            onto: "origin/main".into(),
            onto_sha: "abc".into(),
            before: "1".into(),
            after: "2".into(),
        };
        f.updated_from_base(update, Some("new-patch"), 6);
        assert_eq!(f.status, Status::Open);
        assert_eq!(f.current(), Some(Stage::Verify));
        assert_eq!(f.back_from, Some(Stage::Ship));
        let build = f.marks.get(&Stage::Build).unwrap();
        assert_eq!(build.patch.as_deref(), Some("new-patch"));
        assert_eq!(f.stale("new-patch"), None);
        assert!(f.rebased_since_push("api"), "a rebase pushes with lease");
    }

    /// Origin's base taken in while the local base stays behind isn't the
    /// feature's change: not in its diff, line count or patch-id, and
    /// pulling the local base after changes none of them.
    #[test]
    fn a_base_taken_in_is_not_the_features_change() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a1", "api change");
        let own = patch::read(&f).unwrap().patch;
        // Origin's main moves on by two commits; the local main stays behind.
        let main = f.repos[0].main.clone();
        commit(&main, "m1", "on main");
        commit(&main, "m2", "more on main");
        run(&main, &["push", "-q", "origin", "main"]);
        run(&main, &["reset", "-q", "--hard", "HEAD~2"]);

        let (update, patch) = update_from_base(&f, "api", UpdateWay::Merge, 7).unwrap();
        assert_eq!(patch.as_deref(), Some(own.as_str()));
        f.updated_from_base(update.clone(), patch.as_deref(), 7);
        assert_eq!(f.repos[0].base_commit, update.onto_sha);
        let reading = patch::read(&f).unwrap();
        assert_eq!(reading.patch, own);
        assert_eq!(reading.commits["api"], 2, "a1 and the merge");
        let stat = super::super::page::stat(&f.repos[0]).unwrap();
        assert_eq!((stat.files, stat.added), (1, 1));
        let read = super::super::viewed::read(&f.repos[0], &Default::default(), None)
            .unwrap()
            .unwrap();
        let paths: Vec<_> = read.blobs.keys().collect();
        assert_eq!(paths, ["a1"]);
        // Standing as that read had it, it isn't read again; a commit is.
        let again = |seen| super::super::viewed::read(&f.repos[0], &Default::default(), seen);
        assert!(read.seen.is_some());
        assert!(again(read.seen.as_ref()).is_none());
        commit(&wt(&f, "api"), "a2", "more api");
        let next = again(read.seen.as_ref()).unwrap().unwrap();
        assert_eq!(next.blobs.keys().collect::<Vec<_>>(), ["a1", "a2"]);
        run(&wt(&f, "api"), &["reset", "-q", "--hard", "HEAD~1"]);

        // Pulling the local main changes nothing of the feature's.
        run(&main, &["merge", "-q", "--ff-only", "origin/main"]);
        let pulled = patch::read(&f).unwrap();
        assert_eq!(pulled.patch, own);
        assert_eq!(pulled.commits, reading.commits);
        let stat = super::super::page::stat(&f.repos[0]).unwrap();
        assert_eq!((stat.files, stat.added), (1, 1));
    }

    /// A push from before the log kept its commit holds only while origin's
    /// branch is where the worktree is.
    #[test]
    fn an_old_push_holds_only_while_origin_has_the_head() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        f.shipping.pushed = vec!["api".into()];
        let repo = |head: &str, pushed: Option<&str>| RepoCheck {
            key: "api".into(),
            base: "main".into(),
            tree: PathBuf::from("/m"),
            commits: 1,
            route: Route::Pr,
            no_origin: None,
            no_merge: None,
            merged: false,
            head: Some(head.into()),
            pushed: pushed.map(str::to_owned),
            reattach: false,
            unpushed: None,
            records: false,
        };
        assert!(step_done(&f, &repo("a", Some("a")), ShipStep::Push).is_some());
        assert!(step_done(&f, &repo("b", Some("a")), ShipStep::Push).is_none());
        assert!(step_done(&f, &repo("a", None), ShipStep::Push).is_none());
        f.shipping.steps.clear();
        f.ship_ran(ShipDone {
            at: 3,
            repo: "api".into(),
            step: ShipStep::Push,
            sha: Some("c".into()),
            url: None,
            undone: None,
        });
        assert!(step_done(&f, &repo("c", None), ShipStep::Push).is_some());
    }

    /// A record from before the log was kept reads as one.
    #[test]
    fn an_old_record_reads_as_a_log() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        f.shipping.pushed = vec!["api".into()];
        f.shipping.prs = vec![Pr {
            repo: "api".into(),
            url: "https://github.com/o/api/pull/3".into(),
        }];
        f.shipping.squash_at = Some(5);
        f.shipping.squash_repos = vec!["web".into()];
        f.shipping.push_base = vec!["web".into()];
        // Not merged yet: the squash isn't in it.
        let steps: Vec<ShipStep> = f.ship_log().iter().map(|d| d.step).collect();
        assert_eq!(steps, [ShipStep::Push, ShipStep::OpenPr]);
        assert!(f.squash_going());
        while f.current().is_some() {
            f.tick(9, "gerdr", None);
        }
        let steps: Vec<ShipStep> = f.ship_log().iter().map(|d| d.step).collect();
        assert_eq!(
            steps,
            [
                ShipStep::Push,
                ShipStep::OpenPr,
                ShipStep::Merge,
                ShipStep::PushBase
            ]
        );
        assert!(f.ship_log().iter().all(|d| d.at == 9));
        assert!(!f.squash_going(), "merged when Ship was done");
        assert!(f.ship_done("api", ShipStep::PushBranch).is_some());
        // A step that runs now keeps those before it.
        f.ship_ran(ShipDone {
            at: 10,
            repo: "web".into(),
            step: ShipStep::Push,
            sha: None,
            url: None,
            undone: None,
        });
        assert_eq!(f.shipping.steps.len(), 5);
    }

    #[test]
    fn a_squashed_branch_loses_nothing_and_goes_with_its_worktree() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        assert_eq!(
            crate::feature::layout::losses(&f),
            ["api: 1 commit not in main"]
        );
        run(&main, &["merge", "-q", "--squash", "feature/f"]);
        run(&main, &["commit", "-q", "-m", "squashed"]);
        assert!(crate::feature::layout::losses(&f).is_empty());
        crate::feature::layout::remove(&f, false).unwrap();
        assert!(!wt(&f, "api").exists());
        assert!(try_run(&main, &["rev-parse", "--verify", "-q", "feature/f"]).is_err());
    }

    #[test]
    fn a_branch_merged_on_origin_loses_nothing_before_main_is_pulled() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        // Merged on GitHub: squashed into origin's main from elsewhere.
        let other = t.0.join("other");
        let origin = t.0.join("api.git");
        let (origin, other_dir) = (origin.to_str().unwrap(), other.to_str().unwrap());
        run(&t.0, &["clone", "-q", origin, other_dir]);
        run(&main, &["push", "-q", "origin", "feature/f"]);
        run(&other, &["fetch", "-q", "origin", "feature/f"]);
        run(&other, &["merge", "-q", "--squash", "FETCH_HEAD"]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
        run(
            &other,
            &[&who[..], &["commit", "-q", "-m", "squashed"]].concat(),
        );
        run(&other, &["push", "-q", "origin", "main"]);
        assert!(crate::feature::layout::losses(&f).is_empty());
    }

    #[test]
    fn a_branch_fast_forwarded_on_origin_loses_nothing_and_still_counts() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        commit(&wt(&f, "api"), "a", "change");
        mark_all(&mut f);
        let main = f.repos[0].main.clone();
        // Merged on GitHub as a fast-forward, from elsewhere: origin's main
        // is its tip, and here origin's main is as it was.
        let other = t.0.join("other");
        let origin = t.0.join("api.git");
        let (origin, other_dir) = (origin.to_str().unwrap(), other.to_str().unwrap());
        run(&t.0, &["clone", "-q", origin, other_dir]);
        run(&main, &["push", "-q", "origin", "feature/f"]);
        run(&other, &["fetch", "-q", "origin", "feature/f"]);
        let to_main = ["push", "-q", "origin", "FETCH_HEAD:refs/heads/main"];
        run(&other, &to_main);
        assert!(crate::feature::layout::losses(&f).is_empty());
        // Fetched now, origin's main has its tip: what it shipped still
        // counts, for the recap, not an empty change.
        let reading = super::patch::read(&f).unwrap();
        assert_eq!(reading.commits[&f.repos[0].key()], 1);
        assert_eq!(super::page::stat(&f.repos[0]).unwrap().added, 1);
    }

    #[test]
    fn removing_goes_only_with_every_repository_merging() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web"], &[]);
        commit(&wt(&f, "api"), "a", "api change");
        commit(&wt(&f, "web"), "w", "web change");
        mark_all(&mut f);
        let modes = Modes::all(Some(ShipMode::Squash));
        let check = probe(&f, &modes).ship.unwrap();
        assert!(removable(&f, &check));
        route(&mut f, "web", Route::Nothing);
        assert!(!removable(&f, &check));
        route(&mut f, "web", Route::Merge);
        assert!(removable(&f, &check));
        f.ship_plan
            .repos
            .get_mut("web")
            .unwrap()
            .toggle(ShipStep::Merge);
        assert!(!removable(&f, &check));
    }

    #[test]
    fn pushing_the_base_goes_from_its_branch_only() {
        let t = Temp::new();
        let f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        let repo = &f.repos[0];
        commit(&repo.main, "m", "on main");
        push_base(repo).unwrap();
        let origin = t.0.join("api.git");
        assert_eq!(
            run(&origin, &["rev-parse", "main"]),
            run(&repo.main, &["rev-parse", "main"])
        );
        run(&repo.main, &["switch", "-q", "-c", "other"]);
        assert_eq!(
            push_base(repo).unwrap_err(),
            "its main worktree isn't on main now"
        );
    }

    /// A feature started from another feature's branch: that branch is
    /// checked out in the other feature's worktree, where the main
    /// worktree can't switch to it. The squash goes there.
    #[test]
    fn a_base_checked_out_in_another_worktree_takes_the_squash_there() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        origins(&t, &f);
        let main = f.repos[0].main.clone();
        commit(&wt(&f, "api"), "a", "feature side");
        mark_all(&mut f);
        run(&main, &["switch", "-q", "-c", "other"]);
        let other = t.0.join("other-feature");
        run(
            &main,
            &["worktree", "add", "-q", &other.to_string_lossy(), "main"],
        );
        let plan = planned(&f, &Modes::default());
        assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
        let check = probe(&f, &Modes::default()).ship.unwrap();
        assert_eq!(check.repos[0].tree, other);
        let trees = squash_trees(&f, &plan.actions, Some(&check));
        assert_eq!(trees, [("api".to_owned(), other.clone())]);

        std::fs::write(other.join("a"), "edited").unwrap();
        assert_eq!(
            planned(&f, &Modes::default()).blockers,
            ["api's worktree of main has uncommitted changes on main"]
        );
        run(&other, &["checkout", "-q", "--", "a"]);

        // Squashed there, it comes off there, and its base pushes from
        // there, through the other feature's guard, which stays.
        let done = squash(&f, &trees, "squash");
        assert!(done.failed.is_none(), "{:?}", done.failed);
        reset_squash(&f.repos[0], "main", "feature/f", None).unwrap();
        run(&other, &["merge", "-q", "--squash", "feature/f"]);
        run(&other, &["commit", "-q", "-m", "squash"]);
        hook::guard(&main, "main").unwrap();
        push_base(&f.repos[0]).unwrap();
        assert_eq!(
            run(&t.0.join("api.git"), &["rev-parse", "main"]),
            run(&other, &["rev-parse", "HEAD"])
        );
        assert!(hook::guarded(&main, "main"));
        assert_eq!(
            run(&main, &["symbolic-ref", "--short", "HEAD"]).trim(),
            "other"
        );
    }

    #[test]
    fn a_tick_keeps_what_it_needs() {
        let mut plan = RepoPlan::new(Route::Pr);
        plan.toggle(ShipStep::Push);
        assert!(!plan.ticked(ShipStep::OpenPr));
        plan.toggle(ShipStep::OpenPr);
        assert!(plan.ticked(ShipStep::Push) && plan.ticked(ShipStep::OpenPr));
        plan.route = Route::Merge;
        assert_eq!(plan.steps(), [ShipStep::Merge]);
        // Its own push, not the pull request route's.
        plan.toggle(ShipStep::PushBranch);
        assert_eq!(plan.steps(), [ShipStep::PushBranch, ShipStep::Merge]);
        plan.toggle(ShipStep::PushBranch);
        assert!(plan.ticked(ShipStep::Push));
        plan.toggle(ShipStep::PushBase);
        assert_eq!(plan.steps(), [ShipStep::Merge, ShipStep::PushBase]);
        plan.toggle(ShipStep::Merge);
        assert!(plan.steps().is_empty());
        plan.toggle(ShipStep::PushBase);
        assert_eq!(plan.steps(), [ShipStep::Merge, ShipStep::PushBase]);
        // Another route's ticks wait.
        plan.route = Route::Pr;
        assert_eq!(plan.steps(), [ShipStep::Push, ShipStep::OpenPr]);
    }

    #[test]
    fn actions_read_as_words() {
        let api = || "api".to_owned();
        let labels: Vec<String> = [
            Action::Push { repo: api() },
            Action::OpenPr {
                repo: api(),
                base: "dev".into(),
            },
            Action::KeepPr {
                repo: api(),
                url: "https://x/1".into(),
            },
            Action::Squash {
                repo: api(),
                base: "main".into(),
            },
            Action::PushBase {
                repo: api(),
                base: "main".into(),
            },
        ]
        .iter()
        .map(|a| a.label("feature/x", false))
        .collect();
        assert_eq!(
            labels,
            [
                "Push feature/x of api to origin",
                "Open a pull request into dev for api",
                "Keep the pull request open for api: https://x/1",
                "Squash feature/x into main in api",
                "Push main of api to origin",
            ]
        );
        // One repository: as the Ship page's rows say it.
        let push = Action::Push { repo: api() };
        assert_eq!(push.label("feature/x", true), "Push feature/x to origin");
    }
}
