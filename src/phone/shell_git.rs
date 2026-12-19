//! The Git status and CI of the workspaces a shell page shows. While some
//! shell page of a project is open, its workspaces' status is read every
//! `STATUS_EVERY`, as a window reads it: by the flow daemon (ADR 0026).
//! Pages are told when something read differs. The project is shown while
//! one is open: its CI comes in its GitHub state (ADR 0033).

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use super::flow_link;
use crate::{
    git::{GitStatus, repos::RepoEvent, work::Work},
    github::ci::RepoCi,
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
    /// Why the last status read failed, until one works.
    problem: Option<String>,
}

static READ: Mutex<Option<HashMap<String, Read>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, Read>) -> T) -> T {
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    f(read.get_or_insert_with(HashMap::new))
}

/// Tell the flow daemon the projects some page watches: those it shows.
/// Under `READ`'s lock, so what is told keeps the order pages came and went.
fn tell_shown(all: &HashMap<String, Read>) {
    let shown = all.iter().filter(|(_, r)| r.pages > 0);
    flow_link::showing(shown.map(|(id, _)| id.clone()).collect());
}

/// A page watching a project's Git: reads go on while one is held.
pub(super) struct Watching(String);

impl Drop for Watching {
    fn drop(&mut self) {
        with(|all| {
            if let Some(read) = all.get_mut(&self.0) {
                read.pages = read.pages.saturating_sub(1);
            }
            tell_shown(all);
        });
    }
}

/// Watch project `id`'s Git: the first page starts its reads.
pub(super) fn watch(id: &str) -> Watching {
    let first = with(|all| {
        let read = all.entry(id.to_owned()).or_default();
        read.pages += 1;
        let first = !std::mem::replace(&mut read.reading, true);
        tell_shown(all);
        first
    });
    if first {
        let id = id.to_owned();
        std::thread::spawn(move || rounds(&id));
    }
    Watching(id.to_owned())
}

/// The status of folder `dir` of project `id` as last read, and its
/// repository's CI as the project's GitHub state has it.
pub(super) fn of(id: &str, dir: &Path) -> (Option<GitStatus>, Option<RepoCi>) {
    let status = with(|all| all.get(id).and_then(|r| r.status.get(dir).cloned()));
    let ci = (status.as_ref().and_then(|s| s.root.as_ref())).and_then(|root| {
        flow_link::held_view(|view| view.github(id).and_then(|g| g.ci.get(root).cloned())).flatten()
    });
    (status, ci)
}

/// Why project `id`'s last Git read failed, while it does; else the first
/// problem its GitHub state has.
pub(super) fn problem(id: &str) -> Option<String> {
    with(|all| all.get(id).and_then(|r| r.problem.clone())).or_else(|| {
        flow_link::held_view(|view| {
            view.github(id)
                .and_then(|g| g.problems.values().next().cloned())
        })
        .flatten()
    })
}

/// Note that project `id`'s status read failed (`Some`) or worked: logged
/// and told to the pages when it changes.
fn failed(id: &str, why: Option<String>) {
    let changed = with(|all| {
        let read = all.entry(id.to_owned()).or_default();
        (read.problem != why).then(|| std::mem::replace(&mut read.problem, why.clone()))
    });
    if changed.is_some() {
        if let Some(why) = &why {
            tracing::warn!("web: project {id}: {why}");
        }
        flow_link::CHANGES.bump();
    }
}

/// Read project `id`'s Git until no page watches it.
fn rounds(id: &str) {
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
                    failed(id, None);
                }
                Ok(other) => tracing::warn!("web: a status read told {other:?}"),
                Err(why) => failed(id, Some(format!("Couldn't read Git: {why}"))),
            }
        }
        std::thread::sleep(STATUS_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_failing_is_shown_until_that_read_works() {
        let id = "shell-git-problem-test";
        failed(id, Some("Couldn't read Git: gone".into()));
        assert_eq!(problem(id).as_deref(), Some("Couldn't read Git: gone"));
        failed(id, None);
        assert_eq!(with(|all| all[id].problem.clone()), None);
        with(|all| all.remove(id));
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
