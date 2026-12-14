//! The repositories panel in gerdr (see `crate::git::repos`): what it lists, the
//! threads running its batches and the checks before them, the diffs and
//! logs it shows, and what its answers do: open conflicts in the
//! repository's Zed, run a command that wants a login in a terminal, show
//! the workspace where a branch is out already.

#[cfg(feature = "desktop")]
mod desktop;
pub(crate) mod host;
#[cfg(all(test, feature = "desktop"))]
pub(crate) use desktop::button_tip;

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};

use crate::git::repos::{Found, MarkAt, RepoEvent};
use crate::git::work::Tell;
use crate::ui::menu::{MenuAction, MenuItem, MenuSpec};
use crate::{
    chrome::{self, Hint, ReposButton, ReposView, SearchPart, Tone, TreeTool},
    feature::hook,
    geometry::{Logical, Point},
    git::{
        self, Change, GitStatus, InProgress,
        diff_view::Position,
        repos::{
            Batch, BatchKind, Job, RepoDir, RepoItem, RepoRun, RunState,
            diff_edit::{self, Cut, Done, FileEdit, Put, Register},
        },
        runner::{self, Failed, Failure, Head, Integrate, OpResult, Pull, Ran, Turn, Verdict},
    },
    ui::toast::Level,
};

/// How many repositories a batch works in at once.
const BATCH_THREADS: usize = 4;
/// How many commits a mark's tooltip lists.
const MARK_COMMITS: usize = 5;
/// How many cuts made from the diff can be undone.
const CUTS: usize = 100;

/// A batch that took this long says it is done in a toast, panel open
/// or not.
const SAY_DONE_AFTER: Duration = Duration::from_secs(5);

/// Opening the panel fetches the repositories last fetched longer ago.
pub(crate) const FETCH_AGE: Duration = Duration::from_secs(5 * 60);

/// What a batch's thread needs for its part in one repository.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Task {
    batch: u64,
    kind: BatchKind,
    job: Job,
    remote: Option<String>,
    /// What merges and rebases bring in: `origin/main`, else a local
    /// `main`.
    base: Option<String>,
    op: Option<InProgress>,
    /// For an undo: where the batch undone found it, and left it, and
    /// whether to keep what its commits changed (it committed).
    undo: Option<(Head, Head, bool)>,
    /// The git folder the repository's worktrees share: those of one
    /// repository take turns.
    common: Option<PathBuf>,
}

impl Task {
    /// Batch `batch`'s part in `job`'s repository, standing as `status`.
    pub(crate) fn new(
        batch: u64,
        kind: BatchKind,
        job: Job,
        status: &GitStatus,
        undo: Option<(Head, Head, bool)>,
    ) -> Self {
        Task {
            batch,
            kind,
            job,
            remote: status.remote.clone(),
            base: base_of(status),
            op: status.op,
            undo,
            common: status.common_dir.clone(),
        }
    }
}

/// A batch's tasks waiting, and the repositories being worked in, by
/// shared git folder: a repository's worktrees take turns, since at once
/// they'd fight over its refs, its stash and its fetches.
struct Queue {
    tasks: VecDeque<Task>,
    busy: Vec<PathBuf>,
}

impl Queue {
    /// The next task whose repository is free, waiting while every task
    /// left is in a busy one; `None` once none are left.
    fn next(queue: &Mutex<Queue>) -> Option<Task> {
        loop {
            {
                let mut q = queue.lock().ok()?;
                if q.tasks.is_empty() {
                    return None;
                }
                let free = q
                    .tasks
                    .iter()
                    .position(|t| t.common.as_ref().is_none_or(|c| !q.busy.contains(c)));
                if let Some(k) = free {
                    let task = q.tasks.remove(k)?;
                    q.busy.extend(task.common.clone());
                    return Some(task);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `task` is done: its repository is free again.
    fn done(queue: &Mutex<Queue>, task: &Task) {
        if let (Ok(mut q), Some(common)) = (queue.lock(), &task.common) {
            q.busy.retain(|c| c != common);
        }
    }
}

/// Not tried, and why.
fn blocked(why: &str) -> Failed {
    Failed {
        failure: Failure::Blocked(why.to_owned()),
        why: why.to_owned(),
        log: Vec::new(),
    }
}

/// A failure of a step gerdr ran itself, which says why in one line.
fn failed(why: &str) -> Failed {
    Failed {
        failure: Failure::Other,
        why: why.to_owned(),
        log: Vec::new(),
    }
}

/// `then` after the commands in `log`: both in the log, whatever `then`
/// came to.
fn chain(log: Vec<Ran>, then: OpResult) -> OpResult {
    match then {
        Ok(more) => Ok([log, more].concat()),
        Err(mut failed) => {
            failed.log = [log, failed.log].concat();
            Err(failed)
        }
    }
}

/// The branch new commits are merged or rebased in from.
fn base_of(status: &GitStatus) -> Option<String> {
    let default = status.default_branch.as_ref()?;
    Some(match &status.remote {
        Some(remote) => format!("{remote}/{default}"),
        None => default.clone(),
    })
}

/// What `op` is called in a sentence: "a merge".
fn op_name(op: InProgress) -> &'static str {
    match op {
        InProgress::Merge => "a merge",
        InProgress::Rebase { .. } => "a rebase",
        InProgress::CherryPick => "a cherry-pick",
        InProgress::Revert => "a revert",
    }
}

/// Do `task`'s part in its repository, telling `step` what it moves on to.
fn perform(task: &Task, step: &dyn Fn(&str)) -> OpResult {
    let dir = task.job.root.as_path();
    let need = |v: &Option<String>, why: &str| v.clone().ok_or_else(|| blocked(why));
    match &task.kind {
        BatchKind::Branch(name) => {
            step("switching…");
            runner::switch_or_create(dir, name)
        }
        BatchKind::Switch(names) => {
            let name = runner::branch_named(dir, names, task.remote.as_deref())
                .ok_or_else(|| blocked("no such branch here"))?;
            step("switching…");
            runner::switch_or_create(dir, &name)
        }
        BatchKind::DeleteBranch { names, force } => {
            let local = local_names(dir, names);
            if local.is_empty() {
                return Err(blocked("no such local branch here"));
            }
            step("deleting…");
            let mut log = Vec::new();
            for name in local {
                log = chain(log, runner::delete_branch(dir, name, *force))?;
            }
            Ok(log)
        }
        // A checked repository with nothing to commit is only pushed.
        BatchKind::Commit { push: true, .. } if task.job.files.is_empty() => {
            step("pushing…");
            runner::push(dir, task.remote.as_deref(), false)
        }
        BatchKind::Commit { msg, push } => {
            step("committing…");
            let log = runner::commit_paths(dir, &task.job.files, msg)?;
            if !push {
                return Ok(log);
            }
            step("pushing…");
            chain(log, runner::push(dir, task.remote.as_deref(), false))
        }
        BatchKind::Amend { msg, .. } => {
            step("amending…");
            runner::amend_paths(dir, &task.job.files, msg.as_deref())
        }
        BatchKind::Push { force } => {
            step("pushing…");
            runner::push(dir, task.remote.as_deref(), *force)
        }
        BatchKind::PushPastGuard => {
            let head = runner::head(dir).ok_or_else(|| blocked("can't read HEAD"))?;
            let branch = head.branch.ok_or_else(|| blocked("detached HEAD"))?;
            let oid = head.oid.ok_or_else(|| blocked("no commit"))?;
            // Allowing a branch that isn't guarded would guard it after.
            if !hook::guarded(dir, &branch) {
                return Err(blocked("not a guarded branch"));
            }
            step("pushing…");
            hook::past_guard(dir, &branch, &oid, || {
                runner::push(dir, task.remote.as_deref(), false)
            })
            .map_err(|why| failed(&why))?
        }
        BatchKind::TakeHere(names) => {
            let name = runner::branch_named(dir, names, task.remote.as_deref())
                .ok_or_else(|| blocked("no such branch here"))?;
            let holder = git::checked_out_in(dir, &name)
                .ok_or_else(|| blocked("not checked out elsewhere"))?;
            let main = (git::status(dir).and_then(|s| s.here))
                .filter(|w| w.main)
                .ok_or_else(|| blocked("not the main worktree"))?;
            let w = (git::status(&holder).and_then(|s| s.here))
                .ok_or_else(|| blocked("its worktree can't be read"))?;
            git::checkout_check(&main, &w).map_err(|why| blocked(&why))?;
            step("switching…");
            git::checkout_in_main(dir, &w).map_err(|why| failed(&why))?;
            Ok(Vec::new())
        }
        BatchKind::TakeBack(branch) => {
            let status = git::status(dir).ok_or_else(|| blocked("can't read it"))?;
            if status.branch.is_some() {
                return Err(blocked("on a branch already"));
            }
            let main = (status.worktrees.iter())
                .find(|w| w.main)
                .ok_or_else(|| blocked("no main worktree"))?;
            step("switching…");
            git::give_back(&main.path, dir, branch, task.base.as_deref())
                .map_err(|why| failed(&why))?;
            Ok(Vec::new())
        }
        BatchKind::Fetch => {
            step("fetching…");
            runner::fetch_all(dir)
        }
        BatchKind::Pull(how) => {
            step("pulling…");
            runner::pull(dir, *how)
        }
        BatchKind::Integrate { how, from } => {
            if from.is_none() {
                need(&task.base, "no default branch")?;
            }
            let log = match task.remote {
                Some(_) => {
                    step("fetching…");
                    runner::fetch_all(dir)?
                }
                None => Vec::new(),
            };
            // A branch picked is found after the fetch, which may bring it.
            let base = match from {
                None => task.base.clone(),
                Some(names) => runner::source_of(dir, names, task.remote.as_deref()),
            };
            let Some(base) = base else {
                return chain(log, Err(blocked("no such branch here")));
            };
            step(match how {
                Integrate::Merge => "merging…",
                Integrate::Rebase => "rebasing…",
            });
            chain(log, runner::integrate(dir, &base, *how))
        }
        BatchKind::MarkResolved => {
            let mut log = Vec::new();
            for file in &task.job.files {
                log = chain(log, runner::mark_resolved(dir, file))?;
            }
            Ok(log)
        }
        // Without an operation stopped half-way, conflicts are left to
        // the user.
        BatchKind::Continue => {
            step("continuing…");
            match task.op {
                Some(op) => runner::continue_op(dir, op),
                None => Err(blocked("nothing stopped half-way here")),
            }
        }
        BatchKind::Abort => {
            step("aborting…");
            match task.op {
                Some(op) => runner::abort_op(dir, op),
                None => Err(blocked("nothing stopped half-way here")),
            }
        }
        BatchKind::Undo => {
            let Some((before, after, soft)) = &task.undo else {
                return Err(blocked("nothing to undo"));
            };
            step("undoing…");
            runner::undo(dir, before, after, *soft)
        }
        BatchKind::Stash => {
            step("stashing…");
            runner::stash_push(dir)
        }
        BatchKind::StashPop(n, seen) => {
            step("popping the stash…");
            runner::stash_pop(dir, *n, seen)
        }
        BatchKind::StashDrop(n, seen) => {
            step("dropping the stash…");
            runner::stash_drop(dir, *n, seen)
        }
        BatchKind::Discard => {
            step("discarding…");
            runner::discard(dir, &task.job.files)
        }
    }
}

/// What the check before `kind` finds in the repository at `root`.
fn verdict(kind: &BatchKind, root: &Path, status: &GitStatus) -> Verdict {
    if let Some(op) = status.op {
        return Verdict::Blocked(format!("in the middle of {}", op_name(op)));
    }
    match kind {
        BatchKind::Switch(names) => {
            match runner::branch_named(root, names, status.remote.as_deref()) {
                Some(name) => verdict(&BatchKind::Branch(name), root, status),
                None => Verdict::Blocked("no such branch here".into()),
            }
        }
        BatchKind::Integrate { how, from } => {
            let base = match from {
                None => base_of(status).ok_or("no default branch"),
                Some(names) => runner::source_of(root, names, status.remote.as_deref())
                    .ok_or("no such branch here"),
            };
            let base = match base {
                Ok(base) => base,
                Err(why) => return Verdict::Blocked(why.into()),
            };
            if status.head.is_none() {
                return Verdict::Blocked("no commits yet".into());
            }
            if *how == Integrate::Rebase && tracked_changes(status) {
                return Verdict::Blocked(UNCOMMITTED.into());
            }
            runner::predict_merge(root, "HEAD", &base)
        }
        BatchKind::Pull(how) => {
            let Some(upstream) = &status.upstream else {
                return Verdict::Blocked("no upstream".into());
            };
            if *how == Pull::Rebase && tracked_changes(status) {
                return Verdict::Blocked(UNCOMMITTED.into());
            }
            runner::predict_merge(root, "HEAD", upstream)
        }
        BatchKind::Branch(name) => {
            let local = format!("refs/heads/{name}");
            let target = if runner::has_ref(root, &local) {
                Some(name.clone())
            } else {
                status
                    .remote
                    .as_ref()
                    .map(|remote| format!("{remote}/{name}"))
                    .filter(|t| runner::has_ref(root, &format!("refs/remotes/{t}")))
            };
            // A new branch from HEAD takes the changes as they are.
            let Some(target) = target else {
                return Verdict::Clean;
            };
            let dirty: Vec<String> = status.changes.iter().map(|c| c.path.clone()).collect();
            let blockers = runner::switch_blockers(root, &target, &dirty);
            if blockers.is_empty() {
                return Verdict::Clean;
            }
            Verdict::Blocked(format!(
                "{} differ on {target}: commit or stash them first",
                files(&blockers)
            ))
        }
        BatchKind::DeleteBranch { names, .. } => {
            let local = local_names(root, names);
            if local.is_empty() {
                return Verdict::Blocked("no such local branch here".into());
            }
            if status.branch.as_ref().is_some_and(|b| names.contains(b)) {
                return Verdict::Blocked("checked out here: switch away first".into());
            }
            let lost = local
                .iter()
                .map(|name| runner::unmerged_commits(root, name))
                .sum::<Option<usize>>();
            match lost {
                Some(0) => Verdict::Clean,
                Some(n) => Verdict::Unmerged(n),
                None => Verdict::Blocked("can't tell what it would lose".into()),
            }
        }
        _ => Verdict::Clean,
    }
}

/// Of `names`, those the repository at `dir` has as local branches.
fn local_names<'a>(dir: &Path, names: &'a [String]) -> Vec<&'a String> {
    names
        .iter()
        .filter(|name| runner::has_ref(dir, &format!("refs/heads/{name}")))
        .collect()
}

/// Why a rebase isn't tried: git won't over uncommitted changes, and the
/// panel doesn't stash them around it (see `runner::pull`).
const UNCOMMITTED: &str = "uncommitted changes: commit or stash them first";

/// Whether a tracked file is changed: untracked ones don't stop a rebase.
fn tracked_changes(status: &GitStatus) -> bool {
    status.changes.iter().any(|c| c.code != '?')
}

/// Whether the check before `kind` fetches first, to judge against what
/// the batch will bring in.
fn fetches_first(kind: &BatchKind) -> bool {
    matches!(kind, BatchKind::Integrate { .. } | BatchKind::Pull(_))
}

/// Of `roots` with their shared git folders, one per repository, with
/// what its turn is taken by (`runner::Turn`).
pub(crate) fn one_per_repository(roots: Vec<(PathBuf, Option<PathBuf>)>) -> Vec<(PathBuf, PathBuf)> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (root, common) in roots {
        if common.as_ref().is_some_and(|c| seen.contains(c)) {
            continue;
        }
        seen.extend(common.clone());
        let key = common.unwrap_or_else(|| root.clone());
        out.push((root, key));
    }
    out
}

/// `fetch --all` in `root` in its repository's turn (`key`), waiting for
/// what runs there first.
fn fetch_in_turn(root: &Path, key: &Path) -> OpResult {
    let _turn = Turn::take(key, "a fetch");
    runner::fetch_all(root)
}

/// Fetch `roots`, each in its repository's turn, all at once.
fn fetch_each(roots: &[(PathBuf, PathBuf)]) {
    std::thread::scope(|scope| {
        for (root, key) in roots {
            scope.spawn(move || fetch_in_turn(root, key));
        }
    });
}

/// Fetch `roots` (`one_per_repository`), then say so.
pub(crate) fn run_fetch(roots: Vec<(PathBuf, PathBuf)>, tell: &Tell) {
    fetch_each(&roots);
    tell(RepoEvent::Fetched);
}

/// The check before batch `kind` over `jobs`: fetch `fetches` first, then
/// judge each of `probes`; `found` are verdicts known already.
pub(crate) fn run_check(
    id: u64,
    kind: BatchKind,
    jobs: Vec<Job>,
    found: Vec<(PathBuf, Verdict)>,
    probes: Vec<(PathBuf, GitStatus)>,
    fetches: Vec<(PathBuf, PathBuf)>,
    tell: &Tell,
) {
    let mut verdicts = found;
    if !fetches.is_empty() {
        fetch_each(&fetches);
        tell(RepoEvent::Fetched);
    }
    std::thread::scope(|scope| {
        let kind = &kind;
        let handles: Vec<_> = probes
            .iter()
            .map(|(root, status)| scope.spawn(move || verdict(kind, root, status)))
            .collect();
        for ((root, _), handle) in probes.iter().zip(handles) {
            let verdict = handle
                .join()
                .unwrap_or_else(|_| Verdict::Blocked("the check failed".into()));
            verdicts.push((root.clone(), verdict));
        }
    });
    tell(RepoEvent::Checked {
        id,
        kind,
        jobs,
        verdicts,
    });
}

/// Before creating branch `name` in `jobs`: fetch `fetches`, then look
/// for the branch in each of `probes` (root, remote, branch checked out).
pub(crate) fn run_look_for(
    id: u64,
    name: String,
    jobs: Vec<Job>,
    probes: Vec<(PathBuf, Option<String>, Option<String>)>,
    fetches: Vec<(PathBuf, PathBuf)>,
    tell: &Tell,
) {
    if !fetches.is_empty() {
        fetch_each(&fetches);
        tell(RepoEvent::Fetched);
    }
    let have = probes
        .iter()
        .filter_map(|(root, remote, on)| {
            let found = if on.as_deref() == Some(name.as_str()) {
                Found::On
            } else if runner::has_ref(root, &format!("refs/heads/{name}")) {
                Found::Local
            } else {
                let remote = remote.as_ref()?;
                let at = format!("refs/remotes/{remote}/{name}");
                runner::has_ref(root, &at).then(|| Found::Remote(remote.clone()))?
            };
            Some((root.clone(), found))
        })
        .collect();
    tell(RepoEvent::Found {
        id,
        name,
        jobs,
        have,
    });
}

/// Run `tasks`, a few repositories at a time, each on threads of its own;
/// each one's progress and result are told. `stop` set, what runs is
/// killed and the rest not run. `done` is called once all are.
pub(crate) fn run_batch(
    tasks: VecDeque<Task>,
    stop: Arc<AtomicBool>,
    tell: Tell,
    done: impl Fn() + Send + Sync + 'static,
) {
    let threads = tasks.len().min(BATCH_THREADS);
    let queue = Arc::new(Mutex::new(Queue {
        tasks,
        busy: Vec::new(),
    }));
    // The last thread out calls `done`.
    let done = Arc::new(done);
    let left = Arc::new(std::sync::atomic::AtomicUsize::new(threads));
    for _ in 0..threads {
        let (queue, tell, stop) = (queue.clone(), tell.clone(), stop.clone());
        let (done, left) = (done.clone(), left.clone());
        std::thread::spawn(move || {
            while let Some(task) = Queue::next(&queue) {
                let root = task.job.root.clone();
                let step = |what: &str| {
                    tell(RepoEvent::Step {
                        batch: task.batch,
                        root: root.clone(),
                        what: what.to_owned(),
                    });
                };
                // What its commands wait for is said too; stopped, they
                // are killed.
                let say = {
                    let (tell, batch, root) = (tell.clone(), task.batch, root.clone());
                    move |what: &str| {
                        // "": a wait is over; the next step says what runs.
                        if what.is_empty() {
                            return;
                        }
                        tell(RepoEvent::Step {
                            batch,
                            root: root.clone(),
                            what: what.to_owned(),
                        });
                    }
                };
                runner::watch(Some(runner::Watch {
                    stop: stop.clone(),
                    say: Box::new(say),
                }));
                // A fetch of the panel's own, or a check's, may run there
                // still: the wait says so through `say`.
                let key = task.common.clone().unwrap_or_else(|| root.clone());
                let what = format!("the {}", task.kind.label().to_lowercase());
                let turn = Turn::take_unless_stopped(&key, &what);
                let stopped = turn.is_none() || stop.load(AtomicOrdering::Relaxed);
                let before = (!stopped).then(|| runner::head(&root)).flatten();
                let result = match stopped {
                    true => Err(blocked(runner::STOPPED)),
                    false => perform(&task, &step),
                };
                let after = (!stopped).then(|| runner::head(&root)).flatten();
                let committed = matches!(
                    task.kind,
                    BatchKind::Commit { .. } | BatchKind::Amend { .. }
                );
                let staged_apart = match result.is_ok() && committed {
                    true => runner::staged_apart(&root, &task.job.files),
                    false => Vec::new(),
                };
                runner::watch(None);
                drop(turn);
                Queue::done(&queue, &task);
                tell(RepoEvent::Finished {
                    batch: task.batch,
                    root,
                    result,
                    before,
                    after,
                    staged_apart,
                });
            }
            if left.fetch_sub(1, AtomicOrdering::AcqRel) == 1 {
                done();
            }
        });
    }
}

/// The first commits to push (`ahead`) or pull of the checkout at `root`.
pub(crate) fn run_mark_commits(root: PathBuf, ahead: bool, at: MarkAt, tell: &Tell) {
    let range = if ahead {
        "@{upstream}..HEAD"
    } else {
        "HEAD..@{upstream}"
    };
    let commits = runner::commits_between(&root, range, MARK_COMMITS);
    tell(RepoEvent::MarkCommits {
        root,
        ahead,
        at,
        commits,
    });
}

/// A few file names, then how many more.
fn files(paths: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut text = paths
        .iter()
        .take(SHOWN)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() > SHOWN {
        text.push_str(&format!(" and {} more", paths.len() - SHOWN));
    }
    text
}

/// What the repositories button shows of the project's repositories, each
/// counted once however many checkouts share it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RepoCounts {
    /// Repositories with uncommitted changes or stopped half-way (a merge,
    /// rebase or the like, or a conflicted file): the button's badge.
    pub changed: usize,
    /// Of those, the ones stopped half-way: they turn the badge red.
    pub stuck: usize,
    /// Repositories with commits to push to their upstream: the ↑ mark.
    pub ahead: usize,
    /// Repositories with commits to pull from their upstream: the ↓ mark.
    pub behind: usize,
}

/// What the repositories button shows of the repositories of `statuses`
/// (see `RepoCounts`).
fn changed_repos<'a>(statuses: impl Iterator<Item = &'a GitStatus>) -> RepoCounts {
    let mut roots: Vec<&Path> = Vec::new();
    let mut counts = RepoCounts::default();
    for status in statuses {
        let Some(root) = status.root.as_deref() else {
            continue;
        };
        if roots.contains(&root) {
            continue;
        }
        roots.push(root);
        let stopped = status.op.is_some() || status.changes.iter().any(Change::conflicted);
        counts.changed += (status.dirty || stopped) as usize;
        counts.stuck += stopped as usize;
        let tracked = status.upstream.is_some();
        counts.ahead += (tracked && status.ahead > 0) as usize;
        counts.behind += (tracked && status.behind > 0) as usize;
    }
    counts
}

/// `n` repositories, in words.
fn repo_count(n: usize) -> String {
    match n {
        1 => "1 repo".into(),
        n => format!("{n} repos"),
    }
}

/// The repositories button's tooltip, saying what `counts` counts.
pub(crate) fn repos_tip(counts: &RepoCounts) -> String {
    let mut parts = Vec::new();
    if counts.changed > 0 {
        parts.push(format!("{} with changes", counts.changed));
    }
    if counts.stuck > 0 {
        parts.push(format!("{} stopped half-way", counts.stuck));
    }
    if counts.ahead > 0 {
        parts.push(format!("{} to push", repo_count(counts.ahead)));
    }
    if counts.behind > 0 {
        parts.push(format!("{} to pull", repo_count(counts.behind)));
    }
    match parts.is_empty() {
        true => "Repositories".to_owned(),
        false => format!("Repositories: {}", parts.join(", ")),
    }
}

/// `n` lines, in words.
fn lines(n: usize) -> String {
    match n {
        1 => "1 line".into(),
        n => format!("{n} lines"),
    }
}

/// What `edit` does to its file, as said once done: `Deleted 2 lines from
/// src/a.rs:40`.
fn cut_said(edit: &FileEdit) -> String {
    let path = &edit.path;
    match &edit.cut {
        Cut::Lines(numbers) => {
            let first = numbers.iter().min().copied().unwrap_or(edit.caret.line);
            format!("Deleted {} from {path}:{first}", lines(numbers.len()))
        }
        Cut::Chars(from, to) if from.line == to.line => {
            let n = to.col.saturating_sub(from.col);
            let chars = if n == 1 { "char" } else { "chars" };
            format!("Deleted {n} {chars} from {path}:{}", from.line)
        }
        Cut::Chars(from, to) => format!(
            "Deleted from {path}:{} to line {}, joining them",
            from.line, to.line
        ),
        Cut::Restore { drop, put } => {
            let n = edit.cut.restored().unwrap_or(0);
            let first = (drop.iter().copied())
                .chain(put.iter().map(|(at, _)| *at))
                .min()
                .unwrap_or(edit.caret.line);
            format!("Restored {} in {path}:{first}", lines(n))
        }
    }
}

/// What pasting `register` as `put` does, as said once done: `Pasted 2
/// lines into src/a.rs:41`.
fn paste_said(put: &Put, register: &diff_edit::Register) -> String {
    let path = &put.path;
    let line = match (register.lines, put.before) {
        (true, false) => put.at.line + 1,
        _ => put.at.line,
    };
    if register.lines {
        let n = register.text.lines().count() * put.count.max(1);
        format!("Pasted {} into {path}:{line}", lines(n))
    } else {
        let n = register.text.chars().count() * put.count.max(1);
        let chars = if n == 1 { "char" } else { "chars" };
        format!("Pasted {n} {chars} into {path}:{line}")
    }
}

fn level(tone: Tone) -> Level {
    match tone {
        Tone::Success => Level::Success,
        Tone::Warning | Tone::Medium => Level::Warning,
        Tone::Error => Level::Error,
        Tone::Muted | Tone::Normal => Level::Info,
    }
}

impl crate::git::repos::Repos {
    /// The edits made from the diff can't be undone once it closes: they
    /// are let go, and the tree's marks with them.
    fn forget_edits(&mut self) {
        let edits = self.cuts.len();
        self.cuts.clear();
        self.undone.clear();
        if let Some((_, panel)) = self.kept.as_mut() {
            panel.edited.clear();
        }
        if edits > 0 {
            tracing::debug!("let go of {edits} edits made from the diff");
        }
    }

    /// A batch's run in the repository at `root`, while it is the batch
    /// or runs in the background.
    fn batch_run_mut(&mut self, batch: u64, root: &Path) -> Option<&mut RepoRun> {
        let mut batches = self.batch.iter_mut().chain(&mut self.background);
        let found = batches.find(|b| b.id == batch)?;
        found.runs.iter_mut().find(|r| r.root == root)
    }

    /// Stop every batch running: their commands killed, the rest not run.
    /// The ids of those to stop.
    fn stop_batches(&mut self) -> Vec<u64> {
        let running = (self.batch.iter_mut())
            .chain(&mut self.background)
            .filter(|b| !b.finished());
        running
            .map(|batch| {
                batch.stopping = true;
                batch.id
            })
            .collect()
    }

    /// The panel's batch again where it failed but in conflict: what
    /// committed only pushed again.
    fn retry_jobs(&self) -> Option<(BatchKind, Vec<Job>)> {
        let batch = self.batch.as_ref()?;
        let jobs = batch
            .runs
            .iter()
            .filter(|r| match &r.state {
                RunState::Failed { failure, .. } => !matches!(failure, Failure::Conflict(_)),
                _ => false,
            })
            .map(|r| {
                // What committed is only pushed again.
                let committed = r
                    .log
                    .iter()
                    .any(|ran| ran.ok && ran.command.contains(" commit "));
                let mut job = r.job.clone();
                if matches!(batch.kind, BatchKind::Commit { push: true, .. }) && committed {
                    job.files.clear();
                }
                job
            })
            .collect();
        Some((batch.kind.clone(), jobs))
    }
}

/// `file` as Zed's command line takes it to open it at `at`: `:line`,
/// then `:column` (see `diff_edit::zed_column`) when its line can be read.
fn zed_place(file: &Path, at: Position) -> PathBuf {
    let text = at
        .col
        .and_then(|col| Some((std::fs::read_to_string(file).ok()?, col)));
    let column = text.and_then(|(text, col)| {
        let line = text.lines().nth(at.line.checked_sub(1)?)?;
        Some(diff_edit::zed_column(line, col))
    });
    let mut place = file.as_os_str().to_owned();
    place.push(format!(":{}", at.line));
    if let Some(column) = column {
        place.push(format!(":{column}"));
    }
    PathBuf::from(place)
}

/// A menu of `hints`, each with its key and dimmed when it can't be done
/// now, and a line to copy `path`, under `anchor`.
fn repos_menu_spec(hints: &[&Hint], path: Option<PathBuf>, anchor: chrome::Rect) -> MenuSpec {
    let mut items: Vec<MenuItem> = hints
        .iter()
        .map(|hint| {
            let mut item =
                MenuItem::new(&sentence(&hint.label), MenuAction::ReposAction(hint.button))
                    .enabled(hint.disabled.is_none());
            if !hint.key.is_empty() {
                item = item.hint(&hint.key);
            }
            item
        })
        .collect();
    // Those deciding a file under review (Approve, Send back) go apart
    // from the rest, a rule either side.
    let decides = |i: &MenuItem| {
        matches!(
            i.action,
            MenuAction::ReposAction(ReposButton::Approve | ReposButton::SendBack)
        )
    };
    if let Some(first) = items.iter().position(decides).filter(|i| *i > 0) {
        items.insert(first, MenuItem::separator());
    }
    if let Some(last) = items
        .iter()
        .rposition(decides)
        .filter(|i| i + 1 < items.len())
    {
        items.insert(last + 1, MenuItem::separator());
    }
    if let Some(path) = path {
        items.push(MenuItem::new("Copy path", MenuAction::CopyPath(path)));
    }
    MenuSpec { anchor, items }
}

/// `label` with its first letter in upper case, as menus write their items
/// (`Push 3`).
fn sentence(label: &str) -> String {
    let mut chars = label.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// An anchor that opens `spec`'s menu above `button`, its bottom a gap over
/// the button's top, on an output of `output`: a button at the bottom of
/// the panel has its menu go up, inside the panel.
fn above(button: chrome::Rect, spec: &MenuSpec) -> chrome::Rect {
    let rows: Vec<chrome::MenuRow> = spec
        .items
        .iter()
        .map(|item| chrome::MenuRow {
            label: item.label.clone(),
            hint: item.hint.clone(),
            enabled: item.enabled,
            note: item.note,
            danger: item.danger,
        })
        .collect();
    let y = button.loc.y - chrome::menu_height(&rows) - 2 * chrome::MENU_GAP - 1;
    if y < 0 {
        return button;
    }
    chrome::Rect::new((button.loc.x, y).into(), (button.size.w, 1).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::repos::Repos;

    fn run(root: &str, state: RunState) -> RepoRun {
        RepoRun {
            job: Job {
                root: root.into(),
                files: vec!["a.rs".into()],
            },
            root: root.into(),
            before: None,
            after: None,
            state,
            log: Vec::new(),
            since: None,
        }
    }

    fn batch(id: u64, kind: BatchKind, runs: Vec<RepoRun>) -> Batch {
        Batch {
            id,
            kind,
            runs,
            started: SystemTime::UNIX_EPOCH,
            stopping: false,
        }
    }

    fn failed(failure: Failure) -> RunState {
        RunState::Failed {
            failure,
            why: String::new(),
        }
    }

    #[test]
    fn a_run_is_found_in_the_batch_or_the_background() {
        let mut repos = Repos {
            batch: Some(batch(
                1,
                BatchKind::Fetch,
                vec![run("/a", RunState::Queued)],
            )),
            ..Repos::default()
        };
        repos.background.push(batch(
            2,
            BatchKind::Fetch,
            vec![run("/b", RunState::Queued)],
        ));
        assert!(repos.batch_run_mut(1, Path::new("/a")).is_some());
        assert!(repos.batch_run_mut(2, Path::new("/b")).is_some());
        assert!(repos.batch_run_mut(1, Path::new("/b")).is_none());
        assert!(repos.batch_run_mut(3, Path::new("/a")).is_none());
    }

    #[test]
    fn stopping_reaches_only_the_batches_still_running() {
        let mut repos = Repos {
            batch: Some(batch(1, BatchKind::Fetch, vec![run("/a", RunState::Done)])),
            ..Repos::default()
        };
        repos.background.push(batch(
            2,
            BatchKind::Fetch,
            vec![run("/b", RunState::Queued)],
        ));
        assert_eq!(repos.stop_batches(), [2]);
        assert!(!repos.batch.as_ref().is_some_and(|b| b.stopping));
        assert!(repos.background[0].stopping);
    }

    #[test]
    fn a_retry_skips_conflicts_and_only_pushes_what_committed() {
        assert_eq!(Repos::default().retry_jobs(), None);
        let mut committed = run("/b", failed(Failure::Rejected));
        committed.log.push(Ran {
            command: "git commit -m x".into(),
            output: String::new(),
            ok: true,
        });
        let kind = BatchKind::Commit {
            msg: "x".into(),
            push: true,
        };
        let runs = vec![
            run("/a", failed(Failure::Conflict(Vec::new()))),
            committed,
            run("/c", failed(Failure::Identity)),
            run("/d", RunState::Done),
        ];
        let repos = Repos {
            batch: Some(batch(1, kind.clone(), runs)),
            ..Repos::default()
        };
        let (again, jobs) = repos.retry_jobs().unwrap();
        assert_eq!(again, kind);
        let roots: Vec<_> = jobs
            .iter()
            .map(|j| (j.root.to_str().unwrap(), j.files.len()))
            .collect();
        assert_eq!(roots, [("/b", 0), ("/c", 1)]);
    }

    pub(super) fn status(root: &str, dirty: bool) -> GitStatus {
        GitStatus {
            root: Some(PathBuf::from(root)),
            dirty,
            ..GitStatus::default()
        }
    }

    #[test]
    fn edits_from_the_diff_say_what_they_did_and_where() {
        use crate::git::repos::diff_edit::Spot;
        let spot = |line, col| Spot { line, col };
        let edit = |cut| FileEdit {
            root: PathBuf::from("/r"),
            path: "src/a.rs".into(),
            cut,
            shown: Vec::new(),
            caret: spot(40, 0),
        };
        assert_eq!(
            cut_said(&edit(Cut::Lines(vec![40, 41]))),
            "Deleted 2 lines from src/a.rs:40"
        );
        assert_eq!(
            cut_said(&edit(Cut::Chars(spot(7, 2), spot(7, 3)))),
            "Deleted 1 char from src/a.rs:7"
        );
        let restore = Cut::Restore {
            drop: vec![12],
            put: vec![(10, vec!["a".into(), "b".into()])],
        };
        assert_eq!(cut_said(&edit(restore)), "Restored 3 lines in src/a.rs:10");
        let put = Put {
            root: PathBuf::from("/r"),
            path: "src/a.rs".into(),
            shown: Vec::new(),
            at: spot(40, 0),
            before: false,
            count: 2,
        };
        let lines = Register {
            text: "x\n".into(),
            lines: true,
        };
        assert_eq!(paste_said(&put, &lines), "Pasted 2 lines into src/a.rs:41");
        let chars = Register {
            text: "ab".into(),
            lines: false,
        };
        assert_eq!(paste_said(&put, &chars), "Pasted 4 chars into src/a.rs:40");
    }

    #[test]
    fn changed_repos_count_each_root_once() {
        let statuses = [
            status("/a", true),
            status("/a", true),
            status("/b", false),
            status("/c", true),
            GitStatus::default(),
        ];
        let counts = |c: RepoCounts| (c.changed, c.stuck);
        assert_eq!(counts(changed_repos(statuses.iter())), (2, 0));
        assert_eq!(changed_repos(std::iter::empty()), RepoCounts::default());
    }

    #[test]
    fn a_stopped_repo_counts_and_marks_the_badge() {
        let mut merging = status("/a", false);
        merging.op = Some(InProgress::Merge);
        let mut conflicted = status("/b", true);
        conflicted.changes.push(Change {
            path: "f".into(),
            orig: None,
            code: 'U',
        });
        let statuses = [merging, status("/c", false)];
        let counts = |c: RepoCounts| (c.changed, c.stuck);
        assert_eq!(counts(changed_repos(statuses.iter())), (1, 1));
        assert_eq!(counts(changed_repos([conflicted].iter())), (1, 1));
    }

    #[test]
    fn repos_to_push_or_pull_count_each_tracked_root_once() {
        let tracked = |root, ahead, behind| GitStatus {
            upstream: Some("origin/main".into()),
            ahead,
            behind,
            ..status(root, false)
        };
        let untracked = GitStatus {
            ahead: 3,
            ..status("/d", false)
        };
        let statuses = [
            tracked("/a", 2, 0),
            tracked("/a", 2, 0),
            tracked("/b", 1, 4),
            tracked("/c", 0, 0),
            untracked,
        ];
        let counts = changed_repos(statuses.iter());
        assert_eq!((counts.ahead, counts.behind), (2, 1));
        assert_eq!(counts.changed, 0);
    }

    #[test]
    fn the_repos_tip_counts_changed_stopped_and_to_push_or_pull() {
        let tip = |changed, stuck, ahead, behind| {
            repos_tip(&RepoCounts {
                changed,
                stuck,
                ahead,
                behind,
            })
        };
        assert_eq!(tip(0, 0, 0, 0), "Repositories");
        assert_eq!(tip(2, 0, 0, 0), "Repositories: 2 with changes");
        assert_eq!(
            tip(3, 1, 0, 0),
            "Repositories: 3 with changes, 1 stopped half-way"
        );
        assert_eq!(tip(0, 0, 1, 0), "Repositories: 1 repo to push");
        assert_eq!(
            tip(3, 0, 2, 1),
            "Repositories: 3 with changes, 2 repos to push, 1 repo to pull"
        );
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ReposPopup;
