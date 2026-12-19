//! A project's GitHub state (ADR 0033): everything gerdr shows of GitHub
//! for it, read by the flow daemon in GitHub rounds and sent whole to every
//! client showing the project (`flow::Reply::Github`). Clients never call
//! `gh` to read it: they ask for a round (`flow::Request::RefreshGithub`).
//!
//! A round runs every `EVERY` for each project some client shows
//! (`flow::Request::Showing`) and each one whose CI still runs; at once, too,
//! after gerdr changed something on GitHub or saw a push (`touched`).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use crate::{
    feature::{
        pr::OpenPull,
        ship::{BaseCi, PrState},
    },
    github::ci::RepoCi,
    inbox::issues::IssuesRead,
};

/// How often a round runs for a project polled.
pub const EVERY: Duration = Duration::from_secs(60);
/// How long triggers are gathered before their round starts.
pub const GATHER: Duration = Duration::from_secs(2);
/// After a push, a second round this much later: GitHub lists the runs a
/// push starts a few seconds late.
pub const AFTER_PUSH: Duration = Duration::from_secs(10);
/// A project no client shows is polled while its CI runs, at most this
/// long with nothing changing.
pub const PENDING_FOR: Duration = Duration::from_secs(2 * 60 * 60);

/// What gerdr shows of GitHub for a project, as its last round read it.
/// What a read that failed was about keeps what was read before.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GithubState {
    /// The CI card of each of its repositories, by root.
    pub ci: BTreeMap<PathBuf, RepoCi>,
    /// Its features' pull requests and the CI of the bases they pushed, by
    /// slug.
    pub features: BTreeMap<String, FeatureGithub>,
    /// The open pull requests of each of its repositories, by main
    /// worktree (`feature::pr::open_pulls`), or why they couldn't be read.
    pub pulls: BTreeMap<PathBuf, Result<Vec<OpenPull>, String>>,
    /// The inbox's issues: GitHub's, the tickets, Linear's, the team's.
    pub issues: IssuesRead,
    /// Why reading a repository failed, by its key (`ci::key`): the same
    /// words in every client.
    pub problems: BTreeMap<String, String>,
    /// GitHub refused for its rate limit: no round until then, in Unix
    /// seconds.
    pub paused_until: Option<u64>,
    /// When its last round ended, in Unix seconds; 0 before one did.
    pub at: u64,
}

/// A feature's pull requests and the CI of the bases it pushed lately.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FeatureGithub {
    /// By `Repo::key` (`ship::read_prs`).
    pub prs: BTreeMap<String, Result<PrState, String>>,
    /// By `Repo::key` (`ship::read_base_ci`).
    pub base_ci: BTreeMap<String, BaseCi>,
}

impl GithubState {
    /// Some CI it shows still runs: its project is polled with no client
    /// showing it.
    pub fn running(&self) -> bool {
        use crate::github::ci::CiState;
        let card = self.ci.values().any(RepoCi::busy);
        let features = self.features.values().any(|f| {
            let prs = (f.prs.values().flatten()).any(|pr| pr.state == "OPEN" && pr.running > 0);
            let bases = (f.base_ci.values())
                .filter_map(|b| b.checks.as_ref().ok())
                .any(|checks| checks.iter().any(|c| c.state == CiState::Running));
            prs || bases
        });
        card || features
    }
}

/// A folder where gerdr changed something on GitHub, or moved a
/// remote-tracking ref, since the daemon last looked; whether by a push.
static TOUCHED: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());
/// More than this many waiting are dropped: a process that never takes
/// them (a desktop) keeps no more.
const TOUCHED_MAX: usize = 256;

/// gerdr changed something on GitHub from folder `dir` (a `gh` write), or a
/// remote-tracking ref moved there (`pushed`: by a push): the projects
/// holding its repository get a round soon (`take_touched`).
pub fn touched(dir: &Path, pushed: bool) {
    let mut all = TOUCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if all.len() < TOUCHED_MAX {
        all.push((dir.to_owned(), pushed));
    }
}

/// The folders `touched` since the last call, each once; pushed if any
/// touch of it was a push.
pub fn take_touched() -> Vec<(PathBuf, bool)> {
    let taken = std::mem::take(
        &mut *TOUCHED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    for (dir, pushed) in taken {
        match out.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, p)) => *p |= pushed,
            None => out.push((dir, pushed)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touched_folders_come_back_once_pushed_if_any_was() {
        let _ = take_touched();
        touched(Path::new("/a"), false);
        touched(Path::new("/b"), false);
        touched(Path::new("/a"), true);
        let got = take_touched();
        assert_eq!(
            got,
            vec![(PathBuf::from("/a"), true), (PathBuf::from("/b"), false)]
        );
        assert!(take_touched().is_empty());
    }
}
