//! The Git status and CI of the workspaces a shell page shows. While some
//! shell page of a project is open, its workspaces' status is read every
//! `STATUS_EVERY` and their repositories' CI every `ci::BUSY_INTERVAL` or
//! `ci::IDLE_INTERVAL`, as a window reads them: by the flow daemon (ADR
//! 0026). Pages are told when something read differs.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use super::flow_link;
use crate::{
    git::{GitStatus, repos::RepoEvent, work::Work},
    github::ci::{self, CiState, RepoCi},
};

/// How often the open workspaces' status is read.
const STATUS_EVERY: Duration = Duration::from_secs(5);

/// What was read of a project's workspaces, and how many pages watch it.
#[derive(Default)]
struct Read {
    pages: usize,
    /// Its reads run.
    reading: bool,
    status: BTreeMap<PathBuf, GitStatus>,
    /// By repository root; a failed read keeps what was read before.
    ci: BTreeMap<PathBuf, RepoCi>,
}

static READ: Mutex<Option<HashMap<String, Read>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, Read>) -> T) -> T {
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    f(read.get_or_insert_with(HashMap::new))
}

/// A page watching a project's Git: reads go on while one is held.
pub(super) struct Watching(String);

impl Drop for Watching {
    fn drop(&mut self) {
        with(|all| {
            if let Some(read) = all.get_mut(&self.0) {
                read.pages = read.pages.saturating_sub(1);
            }
        });
    }
}

/// Watch project `id`'s Git: the first page starts its reads.
pub(super) fn watch(id: &str) -> Watching {
    let first = with(|all| {
        let read = all.entry(id.to_owned()).or_default();
        read.pages += 1;
        !std::mem::replace(&mut read.reading, true)
    });
    if first {
        let id = id.to_owned();
        std::thread::spawn(move || rounds(&id));
    }
    Watching(id.to_owned())
}

/// The status of folder `dir` of project `id`, and its repository's CI, as
/// last read.
pub(super) fn of(id: &str, dir: &Path) -> (Option<GitStatus>, Option<RepoCi>) {
    with(|all| {
        let Some(read) = all.get(id) else {
            return (None, None);
        };
        let status = read.status.get(dir).cloned();
        let ci = (status.as_ref().and_then(|s| s.root.as_ref()))
            .and_then(|root| read.ci.get(root).cloned());
        (status, ci)
    })
}

/// Read project `id`'s Git until no page watches it.
fn rounds(id: &str) {
    let mut ci_asked: Option<(Instant, Vec<PathBuf>)> = None;
    loop {
        let done = with(|all| {
            let done = all.get(id).is_none_or(|r| r.pages == 0);
            if done {
                all.remove(id);
            }
            done
        });
        if done {
            return;
        }
        let dirs = flow_link::with_view(|view| {
            let spaces = view.mirror.workspaces.get(id);
            spaces.map_or_else(Vec::new, |s| s.iter().map(|s| s.dir.clone()).collect())
        })
        .unwrap_or_default();
        if !dirs.is_empty() {
            match flow_link::git(Work::Status { dirs }) {
                Ok(RepoEvent::Status { git, .. }) => {
                    let git: BTreeMap<_, _> = git.into_iter().collect();
                    let changed = with(|all| {
                        let read = all.entry(id.to_owned()).or_default();
                        let changed = read.status != git;
                        read.status = git;
                        changed
                    });
                    if changed {
                        flow_link::CHANGES.bump();
                    }
                }
                Ok(other) => tracing::warn!("web: a status read told {other:?}"),
                Err(why) => tracing::debug!("web: reading the status of {id}: {why}"),
            }
        }
        let (roots, busy) = with(|all| {
            let read = all.get(id);
            let status = read.map(|r| &r.status);
            let busy = read.is_some_and(|r| running(&r.ci));
            (status.map(roots).unwrap_or_default(), busy)
        });
        let every = if busy { ci::BUSY_INTERVAL } else { ci::IDLE_INTERVAL };
        let due = ci_asked
            .as_ref()
            .is_none_or(|(at, asked)| *asked != roots || at.elapsed() >= every);
        if due && !roots.is_empty() {
            ci_asked = Some((Instant::now(), roots.clone()));
            let watched = crate::projects::Store::load().0.ci_watched;
            match flow_link::git(Work::Ci { roots, watched }) {
                Ok(RepoEvent::Ci(read)) => {
                    let changed = with(|all| {
                        let mine = all.entry(id.to_owned()).or_default();
                        let mut changed = false;
                        for (root, repo) in read {
                            match repo {
                                Ok(repo) if mine.ci.get(&root) != Some(&repo) => {
                                    mine.ci.insert(root, repo);
                                    changed = true;
                                }
                                Ok(_) => {}
                                Err(why) => tracing::debug!("web: CI of {}: {why}", root.display()),
                            }
                        }
                        changed
                    });
                    if changed {
                        flow_link::CHANGES.bump();
                    }
                }
                Ok(other) => tracing::warn!("web: a CI read told {other:?}"),
                Err(why) => tracing::debug!("web: reading the CI of {id}: {why}"),
            }
        }
        std::thread::sleep(STATUS_EVERY);
    }
}

/// The repositories `status` is of, each once.
fn roots(status: &BTreeMap<PathBuf, GitStatus>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = status.values().filter_map(|s| s.root.clone()).collect();
    roots.sort();
    roots.dedup();
    roots
}

/// Some CI run of them runs still: read again sooner.
fn running(ci: &BTreeMap<PathBuf, RepoCi>) -> bool {
    ci.values()
        .flat_map(|repo| &repo.rows)
        .any(|row| row.state == CiState::Running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositories_read_are_each_once_and_a_running_one_reads_sooner() {
        let at = |dir: &str, root: Option<&str>| {
            let status = GitStatus {
                root: root.map(PathBuf::from),
                ..GitStatus::default()
            };
            (PathBuf::from(dir), status)
        };
        let status = BTreeMap::from([at("/a", Some("/r")), at("/a/b", Some("/r")), at("/x", None)]);
        assert_eq!(roots(&status), vec![PathBuf::from("/r")]);

        let repo = |state| RepoCi {
            slug: "o/r".into(),
            host: "github.com".into(),
            rows: vec![ci::CiRow {
                subject: ci::Subject::Branch("main".into()),
                title: None,
                head: None,
                state,
                checks: Vec::new(),
                link: String::new(),
                group: ci::Group::Branch,
                watched: false,
            }],
            other_prs: 0,
            closed: Vec::new(),
            error: None,
        };
        let ci = |state| BTreeMap::from([(PathBuf::from("/r"), repo(state))]);
        assert!(running(&ci(CiState::Running)));
        assert!(!running(&ci(CiState::Passed)));
    }

    #[test]
    fn a_watched_project_is_read_until_its_last_page_goes() {
        with(|all| {
            all.insert(
                "w1".into(),
                Read {
                    pages: 1,
                    reading: true,
                    status: BTreeMap::from([(PathBuf::from("/a"), GitStatus::default())]),
                    ..Read::default()
                },
            );
        });
        let page = watch("w1");
        assert_eq!(with(|all| all["w1"].pages), 2);
        drop(page);
        assert_eq!(with(|all| all["w1"].pages), 1);
        assert_eq!(of("w1", Path::new("/a")).0, Some(GitStatus::default()));
        assert_eq!(of("nope", Path::new("/a")), (None, None));
        with(|all| all.remove("w1"));
    }
}
