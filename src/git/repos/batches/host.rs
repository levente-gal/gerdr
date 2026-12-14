//! What runs the repositories panel's batches, checks and reads, for any
//! host: a gerdr with a window, or the web server's git tab (ADR 0026,
//! ADR 0027). The host asks the flow daemon for the git work and says
//! what came of it; the rest is the same for both.

use super::*;
use crate::git::repos::steps::{Env, RepoEffect};
use crate::git::repos::{Outcome, RepoJobs, Repos};
use crate::git::work::Work;

/// What a host of the panel does for it.
pub(crate) trait Host {
    fn repos(&mut self) -> &mut Repos;
    fn jobs(&mut self) -> &mut RepoJobs;
    /// Have the flow daemon do `work`; false when it couldn't be asked.
    fn ask_git(&mut self, work: Work) -> bool;
    /// Say `text` apart from the panel, with an action to take.
    fn tell(&mut self, text: String, level: Level, action: Option<(String, MenuAction)>);
    /// Read the repositories' status again.
    fn reread_git(&mut self);
    /// Ask for the name and email git wants for commits.
    fn ask_identity(&mut self);
    /// What the panel's steps need of the host, now.
    fn env(&mut self) -> Env;
    /// What `run_effects` leaves to the host: saving, dragging, replaying.
    fn effect(&mut self, effect: RepoEffect);
}

/// Say under the field why the panel's last ask wasn't done; told apart
/// when the panel is closed.
pub(crate) fn refuse<H: Host + ?Sized>(h: &mut H, why: &str) {
    match h.repos().panel.as_mut() {
        Some(panel) => panel.error = Some(why.to_owned()),
        None => h.tell(why.to_owned(), Level::Warning, None),
    }
}

/// A batch running in the background is done: told apart, as the result
/// bar shows another.
fn background_finished<H: Host + ?Sized>(h: &mut H, id: u64) {
    let repos = h.repos();
    let Some(at) = (repos.background.iter()).position(|b| b.id == id && b.finished()) else {
        return;
    };
    let batch = repos.background.remove(at);
    let (summary, tone) = batch.summary();
    h.tell(summary, level(tone), None);
}

/// Run what a step of the panel asked for, in order; what the panel asked
/// to be done last is handed back.
pub(crate) fn run_effects<H: Host + ?Sized>(
    h: &mut H,
    effects: Vec<RepoEffect>,
) -> Option<Outcome> {
    let mut outcome = None;
    for effect in effects {
        match effect {
            RepoEffect::ReadDiffs(wanted) => {
                for ((root, changes, head, last), ticket) in wanted {
                    h.ask_git(Work::Diffs {
                        root,
                        changes,
                        head,
                        last,
                        ticket,
                    });
                }
            }
            RepoEffect::ReadDetail(key) => {
                h.ask_git(Work::Detail { key });
            }
            RepoEffect::Do(asked) => outcome = Some(asked),
            effect => h.effect(effect),
        }
    }
    outcome
}

/// Read the diffs, log or stashes the panel wants, unless they are being
/// read.
pub(crate) fn read_detail<H: Host + ?Sized>(h: &mut H) {
    let env = h.env();
    let effects = h.repos().reads(&env);
    run_effects(h, effects);
}

/// Do what the panel asked for that is the same for every host: its
/// batches, checks and stops. The rest is handed back.
pub(crate) fn apply<H: Host + ?Sized>(h: &mut H, outcome: Outcome) -> Option<Outcome> {
    match outcome {
        Outcome::Stop => {
            for id in h.repos().stop_batches() {
                h.ask_git(Work::Stop { id });
            }
        }
        Outcome::Batch { .. }
        | Outcome::Confirmed { .. }
        | Outcome::CreateBranch { .. }
        | Outcome::RetryFailed
            if h.jobs().checking.is_some() =>
        {
            refuse(h, "Wait for the check to finish")
        }
        Outcome::CreateBranch { name, jobs } => look_for(h, name, jobs),
        Outcome::Batch { kind, jobs } if kind.checked_first() => check(h, kind, jobs),
        Outcome::Batch { kind, jobs } | Outcome::Confirmed { kind, jobs } => {
            start_batch(h, kind, jobs)
        }
        Outcome::SetIdentity => h.ask_identity(),
        // git can't commit without a name and email: asked first, the
        // dialog runs it again once saved.
        Outcome::RetryFailed if h.repos().identity_failed() => h.ask_identity(),
        Outcome::RetryFailed => retry_failed(h),
        other => return Some(other),
    }
    None
}

/// Check before `kind` over `jobs`, off the event loop: run it straight
/// away when all is clean, else ask about what was found.
fn check<H: Host + ?Sized>(h: &mut H, kind: BatchKind, jobs: Vec<Job>) {
    let switching = matches!(kind, BatchKind::Branch(_) | BatchKind::Switch(_));
    // A branch can be out in only one worktree of a repository.
    let mut found = Vec::new();
    let mut probes = Vec::new();
    let mut seen: Vec<(PathBuf, String)> = Vec::new();
    for job in &jobs {
        let Some(item) = h.repos().items.iter().find(|i| i.root == job.root) else {
            continue;
        };
        if let Some(common) = item.status.common_dir.as_ref().filter(|_| switching) {
            if let Some((_, label)) = seen.iter().find(|(c, _)| c == common) {
                let why = format!("the same repository as {label}, where it will be out");
                found.push((job.root.clone(), Verdict::Blocked(why)));
                continue;
            }
            seen.push((common.clone(), item.label.clone()));
        }
        probes.push((job.root.clone(), item.status.clone()));
    }
    // Judged against what the batch will bring in, fetched once per
    // repository.
    let fetches = if fetches_first(&kind) {
        one_per_repository(
            probes
                .iter()
                .filter(|(_, s)| s.remote.is_some())
                .map(|(root, s)| (root.clone(), s.common_dir.clone()))
                .collect(),
        )
    } else {
        Vec::new()
    };
    // Switching clean checkouts needs no look.
    let clean = probes
        .iter()
        .all(|(_, s)| s.changes.is_empty() && s.op.is_none());
    if switching && found.is_empty() && clean {
        return start_batch(h, kind, jobs);
    }
    let id = h.jobs().next_id;
    let label = kind.label().to_lowercase();
    let fetching = !fetches.is_empty();
    let asked = Work::Check {
        id,
        kind,
        jobs,
        found,
        probes,
        fetches,
    };
    if !h.ask_git(asked) {
        return;
    }
    let jobs = h.jobs();
    jobs.next_id += 1;
    jobs.checking = Some(id);
    if fetching {
        jobs.fetches += 1;
    }
    if let Some(panel) = h.repos().panel.as_mut() {
        panel.error = Some(format!("Checking {label}…"));
    }
}

/// Before creating branch `name` in `jobs`, off the event loop: fetch
/// (once per repository), then look for a branch by that name in each,
/// local or on its remote. None has it: it is created; else the panel
/// asks what to do.
fn look_for<H: Host + ?Sized>(h: &mut H, name: String, jobs: Vec<Job>) {
    let items = &h.repos().items;
    let probes: Vec<(PathBuf, Option<String>, Option<String>)> = jobs
        .iter()
        .filter_map(|job| {
            let item = items.iter().find(|i| i.root == job.root)?;
            let status = &item.status;
            Some((
                job.root.clone(),
                status.remote.clone(),
                status.branch.clone(),
            ))
        })
        .collect();
    let fetches = one_per_repository(
        jobs.iter()
            .filter_map(|job| items.iter().find(|i| i.root == job.root))
            .filter(|i| i.status.remote.is_some())
            .map(|i| (i.root.clone(), i.status.common_dir.clone()))
            .collect(),
    );
    let id = h.jobs().next_id;
    let said = format!("Fetching to look for {name}…");
    let fetching = !fetches.is_empty();
    let asked = Work::LookFor {
        id,
        name,
        jobs,
        probes,
        fetches,
    };
    if !h.ask_git(asked) {
        return;
    }
    let jobs = h.jobs();
    jobs.next_id += 1;
    jobs.checking = Some(id);
    if fetching {
        jobs.fetches += 1;
    }
    if let Some(panel) = h.repos().panel.as_mut() {
        panel.error = Some(said);
    }
}

/// Run `kind` over `jobs`, a few repositories at a time, off the event
/// loop; each one's progress and result come back as `RepoEvent`s.
pub(crate) fn start_batch<H: Host + ?Sized>(h: &mut H, kind: BatchKind, jobs: Vec<Job>) {
    if jobs.is_empty() {
        return;
    }
    // Only those repositories wait that a batch still runs in; the
    // others go ahead, that batch going on in the background.
    let repos = h.repos();
    let running = (repos.batch.iter())
        .chain(&repos.background)
        .find(|b| jobs.iter().any(|j| b.runs_in(&j.root)));
    if let Some(batch) = running {
        let what = batch.kind.label().to_lowercase();
        let why = format!(
            "Wait for the {what} running there ({} stops it)",
            super::super::key_name(crate::chrome::ReposButton::Stop)
        );
        return refuse(h, &why);
    }
    let id = h.jobs().next_id;
    h.jobs().next_id += 1;
    let repos = h.repos();
    let previous = repos.batch.take();
    let mut tasks = Vec::new();
    let mut runs = Vec::new();
    for job in jobs {
        let Some(item) = repos.items.iter().find(|i| i.root == job.root) else {
            continue;
        };
        let undo = match (&kind, &previous) {
            (BatchKind::Undo, Some(undone)) => {
                let soft = matches!(
                    undone.kind,
                    BatchKind::Commit { .. } | BatchKind::Amend { .. }
                );
                undone
                    .run(&job.root)
                    .and_then(|r| Some((r.before.clone()?, r.after.clone()?, soft)))
            }
            _ => None,
        };
        let status = &item.status;
        tasks.push(Task::new(id, kind.clone(), job.clone(), status, undo));
        runs.push(RepoRun {
            root: job.root.clone(),
            job,
            before: None,
            after: None,
            state: RunState::Queued,
            log: Vec::new(),
            since: None,
        });
    }
    if tasks.is_empty() {
        repos.batch = previous;
        return;
    }
    if !h.ask_git(Work::Batch { id, tasks }) {
        h.repos().batch = previous;
        return;
    }
    let repos = h.repos();
    if let Some(previous) = previous.filter(|b| !b.finished()) {
        repos.background.push(previous);
    }
    repos.batch = Some(Batch {
        id,
        kind,
        runs,
        started: SystemTime::now(),
        stopping: false,
    });
    if let Some(panel) = repos.panel.as_mut() {
        panel.error = None;
    }
}

/// Run the panel's batch again where it failed but in conflict: what
/// committed only pushed again.
pub(crate) fn retry_failed<H: Host + ?Sized>(h: &mut H) {
    if let Some((kind, jobs)) = h.repos().retry_jobs() {
        start_batch(h, kind, jobs);
    }
}

/// The batch is done in every repository: empty the field it used, ask
/// which way to pull those that diverged; told apart when the panel is
/// closed.
fn batch_finished<H: Host + ?Sized>(h: &mut H) {
    let repos = h.repos();
    let Some(batch) = &repos.batch else {
        return;
    };
    let done = batch.runs.iter().any(|r| r.state == RunState::Done);
    let diverged: Vec<PathBuf> = batch
        .runs
        .iter()
        .filter(|r| {
            matches!(
                r.state,
                RunState::Failed {
                    failure: Failure::Diverged,
                    ..
                }
            )
        })
        .map(|r| r.root.clone())
        .collect();
    let (summary, tone) = batch.summary();
    let batch_started = batch.started;
    match batch.kind {
        BatchKind::Commit { .. } | BatchKind::Amend { .. } if done => {
            if let Some(panel) = repos.panel.as_mut() {
                panel.clear_field();
            }
        }
        BatchKind::Pull(Pull::FastForward) if !diverged.is_empty() => {
            if let Some(panel) = repos.panel.as_mut() {
                panel.ask_diverged(diverged);
            }
        }
        _ => {}
    }
    // Told when the panel is closed, or took long enough that the
    // result bar may not be looked at.
    let long = SystemTime::now()
        .duration_since(batch_started)
        .is_ok_and(|d| d >= SAY_DONE_AFTER);
    let identity = repos.identity_failed();
    let open = repos.panel.is_some();
    if identity && open {
        // git wants a name and email to commit: asked at once, the
        // batch run again once they are saved.
        h.ask_identity();
    } else if identity {
        let set = (
            "Set name and email\u{2026}".to_owned(),
            MenuAction::SetGitIdentity,
        );
        h.tell(summary, level(tone), Some(set));
    } else if !open || long {
        h.tell(summary, level(tone), None);
    }
}

/// What the flow daemon said of the panel's git work, as every host takes
/// it; the news only a host knows what to do with is handed back.
pub(crate) fn event<H: Host + ?Sized>(h: &mut H, event: RepoEvent) -> Option<RepoEvent> {
    match event {
        RepoEvent::Lost => lost(h),
        RepoEvent::Turns(turns) => h.jobs().turns = turns,
        RepoEvent::Step { batch, root, what } => {
            if let Some(run) = h.repos().batch_run_mut(batch, &root) {
                run.state = RunState::Running(what);
                run.since.get_or_insert_with(SystemTime::now);
            }
        }
        RepoEvent::Finished {
            batch,
            root,
            result,
            before,
            after,
            staged_apart,
        } => {
            if !staged_apart.is_empty() {
                let n = staged_apart.len();
                tracing::warn!(
                    "{}: committed, but the staged copy differs for {}",
                    root.display(),
                    staged_apart.join(", ")
                );
                let name = root.file_name().unwrap_or_default().to_string_lossy();
                let text = format!(
                    "{name}: committed, but {} still staged differently: a commit hook changed them",
                    chrome::files_text(n)
                );
                let unstage = (
                    "Unstage".to_owned(),
                    MenuAction::Unstage(root.clone(), staged_apart),
                );
                h.tell(text, Level::Warning, Some(unstage));
            }
            if let Some(run) = h.repos().batch_run_mut(batch, &root) {
                run.before = before;
                run.after = after;
                match result {
                    Ok(log) => {
                        run.log = log;
                        run.state = RunState::Done;
                    }
                    Err(failed) => {
                        run.log = failed.log;
                        run.state = match failed.failure {
                            Failure::Blocked(why) => RunState::Skipped(why),
                            failure => RunState::Failed {
                                failure,
                                why: failed.why,
                            },
                        };
                    }
                }
            }
            if (h.repos().batch.as_ref()).is_some_and(|b| b.id == batch && b.finished()) {
                batch_finished(h);
            }
            background_finished(h, batch);
            h.reread_git();
        }
        RepoEvent::Checked {
            id,
            kind,
            jobs,
            verdicts,
        } => {
            if h.jobs().checking != Some(id) {
                return None;
            }
            h.jobs().checking = None;
            if let Some(panel) = h.repos().panel.as_mut() {
                panel.error = None;
            }
            if verdicts.iter().all(|(_, v)| *v == Verdict::Clean) {
                start_batch(h, kind, jobs);
            } else if let Some(panel) = h.repos().panel.as_mut() {
                panel.ask_preflight(kind, jobs, verdicts);
            }
        }
        RepoEvent::Found {
            id,
            name,
            jobs,
            have,
        } => {
            if h.jobs().checking != Some(id) {
                return None;
            }
            h.jobs().checking = None;
            if let Some(panel) = h.repos().panel.as_mut() {
                panel.error = None;
            }
            // The fetch may have brought branches the panel lists.
            h.reread_git();
            if have.is_empty() {
                let kind = BatchKind::Branch(name);
                // A batch is the hosts' alike: nothing comes back.
                let _ = apply(h, Outcome::Batch { kind, jobs });
            } else if let Some(panel) = h.repos().panel.as_mut() {
                panel.ask_exists(name, jobs, have);
            }
        }
        RepoEvent::Detail { key, text, oids } => {
            let repos = h.repos();
            if repos.reading.as_ref() == Some(&key) {
                repos.reading = None;
            }
            if let Some(panel) = repos.panel.as_mut() {
                panel.set_detail(key, text, oids);
            }
            // The selection may have moved on while it was read.
            read_detail(h);
        }
        RepoEvent::Diffs { root, ticket, got } => {
            let env = h.env();
            let effects = h.repos().diffs_read(&env, root, ticket, got);
            run_effects(h, effects);
        }
        RepoEvent::Unstaged { root, n, result } => {
            let name = root.file_name().unwrap_or_default().to_string_lossy();
            match result {
                Ok(_) => h.tell(
                    format!("{name}: unstaged {}", chrome::files_text(n)),
                    Level::Success,
                    None,
                ),
                Err(failed) => {
                    tracing::warn!("unstaging in {}: {failed}", root.display());
                    let text = format!("{name}: couldn't unstage: {failed}");
                    h.tell(text, Level::Error, None);
                }
            }
            h.reread_git();
        }
        RepoEvent::Fetched => {
            let jobs = h.jobs();
            jobs.fetches = jobs.fetches.saturating_sub(1);
            h.reread_git();
        }
        other => return Some(other),
    }
    None
}

/// The link to the flow daemon went away: what it was doing won't be
/// told, so nothing waits on it any more; a batch's repositories not
/// done fail.
fn lost<H: Host + ?Sized>(h: &mut H) {
    let jobs = h.jobs();
    jobs.link = None;
    jobs.turns.clear();
    jobs.fetches = 0;
    jobs.checking = None;
    let repos = h.repos();
    repos.reading = None;
    repos.diff_reads = Default::default();
    repos.wd_reads = Default::default();
    repos.mark_commits.retain(|_, read| read.commits.is_some());
    if let Some(dialog) = repos.identity.as_mut().filter(|d| d.saving) {
        dialog.saving = false;
        dialog.error = Some("The flow daemon stopped; try again.".into());
    }
    let left: Vec<(u64, PathBuf)> = (repos.batch.iter())
        .chain(&repos.background)
        .flat_map(|b| {
            (b.runs.iter())
                .filter(|r| !r.state.over())
                .map(|r| (b.id, r.root.clone()))
        })
        .collect();
    for (batch, root) in left {
        event(
            h,
            RepoEvent::Finished {
                batch,
                root,
                result: Err(blocked("the flow daemon stopped")),
                before: None,
                after: None,
                staged_apart: Vec::new(),
            },
        );
    }
}
