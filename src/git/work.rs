//! Git work done for a client off its event loop (ADR 0026): a status
//! round, the repositories panel's fetches, checks, batches and reads, a
//! diff's read, the identity dialog's guess and save, the GitHub CI. What it comes to is
//! told as `RepoEvent`s, which the client handles as its own threads'.
//!
//! A `Worker` runs `Work` for one client: in the flow daemon, for each
//! client linked to it.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::feature::Repo;
use crate::git::diff_read::{Got, Seen, Target, Ticket};
use crate::git::repos::batches::{self, Task};
use crate::git::repos::{BatchKind, DetailKey, Job, MarkAt, RepoEvent};
use crate::git::runner::{self, Identity, Verdict};
use crate::git::worktrees::Done;
use crate::git::{Change, GitStatus, Untracked, Worktree};

/// How a worker tells its client what its work came to.
pub type Tell = Arc<dyn Fn(RepoEvent) + Send + Sync>;

/// What a client asks to be done in git.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// Read the status of `dirs` (`git::read_all`): told `Status`.
    Status { dirs: Vec<PathBuf> },
    /// Fetch these checkouts, one per repository with its turn's key:
    /// told `Fetched`.
    Fetch { roots: Vec<(PathBuf, PathBuf)> },
    /// The check before batch `kind` over `jobs` (`batches::run_check`).
    Check {
        id: u64,
        kind: BatchKind,
        jobs: Vec<Job>,
        found: Vec<(PathBuf, Verdict)>,
        probes: Vec<(PathBuf, GitStatus)>,
        fetches: Vec<(PathBuf, PathBuf)>,
    },
    /// Look for branch `name` before creating it (`batches::run_look_for`).
    LookFor {
        id: u64,
        name: String,
        jobs: Vec<Job>,
        probes: Vec<(PathBuf, Option<String>, Option<String>)>,
        fetches: Vec<(PathBuf, PathBuf)>,
    },
    /// Run batch `id`'s tasks (`batches::run_batch`).
    Batch { id: u64, tasks: Vec<Task> },
    /// Stop batch `id`: its commands killed, the rest not run.
    Stop { id: u64 },
    /// The first commits to push (`ahead`) or pull at `root`.
    MarkCommits {
        root: PathBuf,
        ahead: bool,
        at: MarkAt,
    },
    /// The log or stashes `key` is for.
    Detail { key: DetailKey },
    /// A checkout's diff, unless it stands as `last` (`diff_read`).
    Diffs {
        root: PathBuf,
        changes: Vec<Change>,
        head: Option<String>,
        last: Option<Seen>,
        ticket: Ticket,
    },
    /// A worktree's or commit's diff (`worktrees::diff`).
    WorktreeDiff {
        target: Target,
        ticket: Ticket,
        last: Option<Seen>,
    },
    /// A feature's touched repositories, for its code review.
    FeatureDiff(Box<FeatureDiff>),
    /// Put the staged copy of `files` at `root` back to HEAD's.
    Unstage { root: PathBuf, files: Vec<String> },
    /// Guess a name and email for the identity dialog.
    GuessIdentity {
        serial: u64,
        roots: Vec<PathBuf>,
        others: Vec<PathBuf>,
    },
    /// Look before checking worktree `wt`'s branch out in `main` (the
    /// repository's main worktree), or before squashing it: told
    /// `Worktree(CheckoutLooked)` or `Worktree(SquashLooked)`.
    WorktreeLook {
        main: Worktree,
        wt: Worktree,
        squash: bool,
    },
    /// Check worktree `wt`'s branch out in main worktree `main`, in the
    /// turn of git folder `common`, bringing untracked `files` along;
    /// `said` once it is.
    WorktreeCheckout {
        main: PathBuf,
        wt: Worktree,
        common: PathBuf,
        files: Vec<Untracked>,
        said: String,
    },
    /// Delete these worktrees (main worktree, worktree, git folder), and
    /// their branches; losing what they have when `force`.
    WorktreeDelete {
        doomed: Vec<(PathBuf, Worktree, PathBuf)>,
        force: bool,
    },
    /// Squash worktree `path`'s branch `branch` into main worktree `main`
    /// (on `target`), committed with `msg`.
    WorktreeSquash {
        main: PathBuf,
        path: PathBuf,
        branch: String,
        target: String,
        msg: String,
        common: PathBuf,
    },
    /// Read the GitHub CI of these repositories (`ci::read_all`), with
    /// the pull requests watched: told `Ci`.
    Ci {
        roots: Vec<PathBuf>,
        watched: crate::github::ci::Watched,
    },
    /// Write the identity dialog's name and email.
    SaveIdentity {
        serial: u64,
        roots: Vec<PathBuf>,
        global: bool,
        who: Identity,
    },
}

/// What a feature's code review reads (`code_review::feature_diff_read`).
#[derive(Debug, Serialize, Deserialize)]
pub struct FeatureDiff {
    pub project: String,
    pub slug: String,
    pub ticket: Ticket,
    pub repos: Vec<Repo>,
    /// A fix round's: each repository's commits it spans, by key.
    pub span: Option<BTreeMap<String, (String, Option<String>)>>,
    /// The blobs each repository's files were viewed on, by key and path.
    pub kept: BTreeMap<String, BTreeMap<String, String>>,
    /// What each repository's last read came from, by key.
    pub seen: BTreeMap<String, Seen>,
}

/// Runs a client's work, telling it what each comes to.
pub struct Worker {
    tell: Tell,
    /// The batches running, by id: what stops each.
    stops: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

impl Worker {
    pub fn new(tell: Tell) -> Self {
        Worker {
            tell,
            stops: Arc::default(),
        }
    }

    /// Start `work`; it runs on threads of its own.
    pub fn run(&self, work: Work) {
        let tell = self.tell.clone();
        match work {
            Work::Batch { id, tasks } => {
                let stop = Arc::new(AtomicBool::new(false));
                let stops = self.stops.clone();
                lock(&stops).insert(id, stop.clone());
                batches::run_batch(VecDeque::from(tasks), stop, tell, move || {
                    lock(&stops).remove(&id);
                });
            }
            Work::Stop { id } => {
                if let Some(stop) = lock(&self.stops).get(&id) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            Work::Status { dirs } => {
                let asked = dirs.clone();
                crate::git::read_all(dirs, move |git| {
                    remotes_moved(&git);
                    tell(RepoEvent::Status { asked, git })
                });
            }
            Work::Ci { roots, watched } => {
                crate::github::ci::read_all(roots, watched, move |read| tell(RepoEvent::Ci(read)));
            }
            work => {
                std::thread::spawn(move || run(work, &tell));
            }
        }
    }
}

/// Whether `event` is the last a client waits for of one piece of work:
/// not a step on the way, a fetch before a check, nor the turns told
/// unasked.
pub fn ends_work(event: &RepoEvent) -> bool {
    !matches!(
        event,
        RepoEvent::Fetched | RepoEvent::Step { .. } | RepoEvent::Turns(_)
    )
}

/// Do `work` here and wait for what it comes to (`ends_work`), as a
/// client of the daemon does; for tests.
#[cfg(test)]
pub fn wait(work: Work) -> Option<RepoEvent> {
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = Mutex::new(tx);
    let worker = Worker::new(Arc::new(move |event| {
        let _ = lock(&tx).send(event);
    }));
    worker.run(work);
    let time = std::time::Duration::from_secs(60);
    std::iter::from_fn(|| rx.recv_timeout(time).ok()).find(ends_work)
}

/// What the remote-tracking refs of each repository stood at when a status
/// read last looked (`remotes_seen`), by shared git folder.
static REMOTES_SEEN: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// A status read found the repositories of `git`: one whose
/// remote-tracking refs moved since the last look, a push from a terminal or
/// an agent, gets a GitHub round soon (ADR 0033). The first look only notes
/// where they stand.
fn remotes_moved(git: &HashMap<PathBuf, GitStatus>) {
    let mut repos: Vec<(&PathBuf, &PathBuf)> = (git.values())
        .filter_map(|s| Some((s.common_dir.as_ref()?, s.root.as_ref()?)))
        .collect();
    repos.sort();
    repos.dedup_by(|a, b| a.0 == b.0);
    for (common, root) in repos {
        let now = remotes_seen(common);
        if lock(&REMOTES_SEEN)
            .insert(common.clone(), now)
            .is_some_and(|was| was != now)
        {
            crate::github::state::touched(root, true);
        }
    }
}

/// Where the remote-tracking refs of the repository whose shared git folder
/// is `common` stand, as a number that changes when one moves: its loose
/// refs under `refs/remotes` with what they hold, and its packed refs and
/// reftable as their files were last written. Files only: no git runs.
fn remotes_seen(common: &std::path::Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    for file in ["packed-refs", "reftable/tables.list"] {
        let meta = std::fs::metadata(common.join(file)).ok();
        meta.map(|m| (m.len(), m.modified().ok())).hash(&mut hasher);
    }
    let (mut dirs, mut refs) = (vec![common.join("refs/remotes")], Vec::new());
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => dirs.push(path),
                Ok(_) => refs.push((std::fs::read(&path).unwrap_or_default(), path)),
                Err(_) => {}
            }
        }
    }
    refs.sort();
    refs.hash(&mut hasher);
    hasher.finish()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Do `work` on this thread.
fn run(work: Work, tell: &Tell) {
    match work {
        Work::Status { .. } | Work::Ci { .. } | Work::Batch { .. } | Work::Stop { .. } => {}
        Work::Fetch { roots } => batches::run_fetch(roots, tell),
        Work::Check {
            id,
            kind,
            jobs,
            found,
            probes,
            fetches,
        } => batches::run_check(id, kind, jobs, found, probes, fetches, tell),
        Work::LookFor {
            id,
            name,
            jobs,
            probes,
            fetches,
        } => batches::run_look_for(id, name, jobs, probes, fetches, tell),
        Work::MarkCommits { root, ahead, at } => batches::run_mark_commits(root, ahead, at, tell),
        Work::Detail { key } => {
            use crate::chrome::DetailTab;
            let (text, oids) = match key.tab {
                DetailTab::Diff => (String::new(), Vec::new()),
                DetailTab::Log => {
                    let lines = runner::log_upstream(&key.root).lines();
                    let text = lines.iter().map(|(l, _)| l.as_str());
                    let text = text.collect::<Vec<_>>().join("\n");
                    (text, lines.into_iter().map(|(_, oid)| oid).collect())
                }
                DetailTab::Stashes => runner::stash_list(&key.root),
            };
            tell(RepoEvent::Detail { key, text, oids });
        }
        Work::Diffs {
            root,
            changes,
            head,
            last,
            ticket,
        } => {
            // Taken before the diff is read: a change during it reads
            // again next.
            let seen = Seen::of(&root, &changes, head.into_iter().collect());
            let got = match Seen::same(seen.as_ref(), last.as_ref()) {
                true => Got::Same,
                false => {
                    let (files, failed) = runner::repo_diff_read(&root, &changes, None);
                    // A failed read doesn't stand: the next reads again.
                    Got::Fresh(seen.filter(|_| !failed), files)
                }
            };
            tell(RepoEvent::Diffs { root, ticket, got });
        }
        Work::WorktreeDiff {
            target,
            ticket,
            last,
        } => {
            let got = crate::git::worktrees::diff::read_target(&target, last);
            tell(RepoEvent::WorktreeDiff {
                target,
                ticket,
                got,
            });
        }
        Work::FeatureDiff(asked) => {
            let read = crate::features::stages::code_review::read_feature(*asked);
            tell(RepoEvent::FeatureDiff(Box::new(read)));
        }
        Work::Unstage { root, files } => {
            let result = runner::unstage(&root, &files);
            let n = files.len();
            tell(RepoEvent::Unstaged { root, n, result });
        }
        Work::WorktreeLook { main, wt, squash } => {
            let path = wt.path.clone();
            let done = match squash {
                true => Done::SquashLooked {
                    path,
                    result: crate::git::squash_check(&main.path, &wt),
                },
                false => Done::CheckoutLooked {
                    result: crate::git::checkout_check(&main, &wt)
                        .map(|()| crate::git::untracked(&wt.path)),
                    path,
                },
            };
            tell(RepoEvent::Worktree(Box::new(done)));
        }
        Work::WorktreeCheckout {
            main,
            wt,
            common,
            files,
            said,
        } => {
            let (result, brought) = {
                let _turn = runner::Turn::take(&common, "a worktree checkout");
                let result = crate::git::checkout_in_main(&main, &wt);
                let brought = match result {
                    Ok(()) => crate::git::bring_untracked(&wt.path, &main, &files),
                    Err(_) => Ok(0),
                };
                (result, brought)
            };
            tell(RepoEvent::Worktree(Box::new(Done::CheckedOut {
                path: wt.path,
                said,
                result,
                brought,
            })));
        }
        Work::WorktreeDelete { doomed, force } => {
            let deleted = (doomed.into_iter())
                .map(|(main, wt, common)| {
                    let result = {
                        let _turn = runner::Turn::take(&common, "a worktree delete");
                        crate::git::remove_worktree(&main, &wt, force)
                    };
                    (wt.name(), wt.path, result)
                })
                .collect();
            tell(RepoEvent::Worktree(Box::new(Done::Deleted(deleted))));
        }
        Work::WorktreeSquash {
            main,
            path,
            branch,
            target,
            msg,
            common,
        } => {
            let result = {
                let _turn = runner::Turn::take(&common, "a worktree squash");
                runner::squash_commit(&main, &branch, &msg, &[], &[])
            };
            let result = result.map(|_| ()).map_err(|failed| match failed.failure {
                runner::Failure::Conflict(files) if !files.is_empty() => {
                    format!("it conflicts in {}", files.join(", "))
                }
                _ => failed.why,
            });
            tell(RepoEvent::Worktree(Box::new(Done::Squashed {
                path,
                name: branch,
                target,
                msg,
                result,
            })));
        }
        Work::GuessIdentity {
            serial,
            roots,
            others,
        } => {
            let guess = runner::guess_identity(&roots, &others);
            tell(RepoEvent::IdentityGuess { serial, guess });
        }
        Work::SaveIdentity {
            serial,
            roots,
            global,
            who,
        } => {
            let result = runner::set_identity(&roots, global, &who);
            tell(RepoEvent::IdentitySaved { serial, result });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::runner::tests::Temp;
    use std::sync::mpsc;
    use std::time::Duration;

    fn worker() -> (Worker, mpsc::Receiver<RepoEvent>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let tell: Tell = Arc::new(move |event| {
            let _ = lock(&tx).send(event);
        });
        (Worker::new(tell), rx)
    }

    #[test]
    fn a_status_round_tells_the_folders_asked_and_those_read() {
        let temp = Temp::new();
        let repo = temp.repo("r", "main");
        let (worker, rx) = worker();
        let dirs = vec![repo.clone(), temp.0.clone()];
        worker.run(Work::Status { dirs: dirs.clone() });
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            RepoEvent::Status { asked, git } => {
                assert_eq!(asked, dirs);
                assert_eq!(git.keys().collect::<Vec<_>>(), [&repo]);
                assert_eq!(git[&repo].branch.as_deref(), Some("main"));
            }
            other => panic!("told {other:?}"),
        }
    }

    #[test]
    fn work_and_what_it_comes_to_go_over_a_wire() {
        let work = Work::Unstage {
            root: "/r".into(),
            files: vec!["a".into()],
        };
        let text = serde_json::to_string(&work).unwrap();
        assert!(matches!(
            serde_json::from_str::<Work>(&text).unwrap(),
            Work::Unstage { files, .. } if files == ["a"]
        ));
        let event = RepoEvent::Unstaged {
            root: "/r".into(),
            n: 1,
            result: Err(runner::Failed {
                failure: runner::Failure::Other,
                why: "no".into(),
                log: Vec::new(),
            }),
        };
        let text = serde_json::to_string(&event).unwrap();
        let back: RepoEvent = serde_json::from_str(&text).unwrap();
        assert_eq!(format!("{back:?}"), format!("{event:?}"));
    }

    #[test]
    fn the_ci_read_goes_over_a_wire() {
        use crate::github::ci::{CiRow, CiState, Group, RepoCi, Subject};
        let repo = RepoCi {
            slug: "o/r".into(),
            host: "github.com".into(),
            rows: vec![CiRow {
                subject: Subject::Pr(3),
                title: Some("t".into()),
                head: None,
                state: CiState::Running,
                checks: Vec::new(),
                link: "l".into(),
                group: Group::Mine,
                watched: false,
            }],
            other_prs: 1,
            closed: vec![2],
            error: None,
        };
        let event = RepoEvent::Ci(vec![
            ("/r".into(), Ok(repo)),
            ("/s".into(), Err("no".into())),
        ]);
        let text = serde_json::to_string(&event).unwrap();
        let back: RepoEvent = serde_json::from_str(&text).unwrap();
        assert_eq!(format!("{back:?}"), format!("{event:?}"));
        assert!(ends_work(&back));
    }

    #[test]
    fn a_remote_tracking_ref_moving_changes_what_is_seen() {
        let temp = Temp::new();
        let common = temp.repo("r", "main").join(".git");
        let empty = remotes_seen(&common);
        assert_eq!(remotes_seen(&common), empty);
        let at = common.join("refs/remotes/origin");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("main"), "a\n").unwrap();
        let one = remotes_seen(&common);
        assert_ne!(one, empty);
        std::fs::write(at.join("main"), "b\n").unwrap();
        assert_ne!(remotes_seen(&common), one);
    }

    #[test]
    fn stopping_a_batch_not_running_does_nothing() {
        let (worker, rx) = worker();
        worker.run(Work::Stop { id: 7 });
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }
}
