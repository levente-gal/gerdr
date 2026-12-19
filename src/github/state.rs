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
/// A round reads the open pull requests only this long after a client
/// asked for them (a review dialog, the web's New tab): a costly read.
pub const PULLS_FOR: Duration = Duration::from_secs(5 * 60);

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
    /// Read only while a client asks for them (`PULLS_FOR`); kept as last
    /// read otherwise.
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

/// `gh args` ran in `dir` and did what it was asked: a write to GitHub
/// (`writes`) touches `dir`, as a push when it starts CI there (a merge, a
/// run started again).
pub fn gh_ran(dir: &Path, args: &[&str]) {
    if writes(args) {
        let starts_ci = matches!(args, ["pr", "merge", ..] | ["run", "rerun", ..]);
        touched(dir, starts_ci);
    }
}

/// Whether `gh args` changes something on GitHub: a pull request or issue
/// made, edited, merged, closed or commented on, a run started again or
/// stopped, an API call that isn't a read.
fn writes(args: &[&str]) -> bool {
    match args {
        ["api", rest @ ..] => {
            let method = (rest.windows(2))
                .find(|w| matches!(w[0], "-X" | "--method"))
                .map(|w| w[1])
                .or_else(|| {
                    (rest.iter()).find_map(|a| {
                        (a.strip_prefix("--method="))
                            .or_else(|| a.strip_prefix("-X").filter(|m| !m.is_empty()))
                    })
                });
            match method {
                Some(method) => !method.eq_ignore_ascii_case("GET"),
                // GraphQL is POSTed: only a mutation writes.
                None if rest.first() == Some(&"graphql") => (rest.iter()).any(|a| {
                    (a.strip_prefix("query="))
                        .is_some_and(|q| q.trim_start().starts_with("mutation"))
                }),
                // A field given, gh POSTs.
                None => (rest.iter())
                    .any(|a| matches!(*a, "-f" | "-F" | "--field" | "--raw-field" | "--input")),
            }
        }
        [noun, verb, ..] => matches!(
            (*noun, *verb),
            (
                "pr",
                "create" | "edit" | "merge" | "close" | "reopen" | "ready" | "comment" | "review"
            ) | ("run", "rerun" | "cancel")
                | (
                    "issue",
                    "create" | "edit" | "close" | "reopen" | "comment" | "delete" | "transfer"
                )
                | ("label", "create" | "edit" | "delete")
        ),
        _ => false,
    }
}

/// Whether `why`, what a `gh` that failed said, is GitHub refusing for its
/// rate limit (the primary one or a secondary one).
pub fn rate_limited(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    why.contains("rate limit") || why.contains("http 429")
}

/// When GitHub's rate limit lets gerdr read again, in Unix seconds, from
/// what `gh api rate_limit` printed (`reply`) at `now`: the latest reset of
/// what is used up; a minute on for a secondary limit, which it doesn't
/// list.
pub fn back_at(reply: &str, now: u64) -> u64 {
    #[derive(serde::Deserialize)]
    struct Limits {
        resources: BTreeMap<String, Limit>,
    }
    #[derive(serde::Deserialize)]
    struct Limit {
        remaining: u64,
        reset: u64,
    }
    let spent = serde_json::from_str::<Limits>(reply)
        .ok()
        .and_then(|limits| {
            (limits.resources.into_values())
                .filter(|l| l.remaining == 0)
                .map(|l| l.reset)
                .max()
        });
    spent.filter(|&at| at > now).unwrap_or(now + 60)
}

/// The problem a project's state says while its rounds pause for GitHub's
/// rate limit, under `RATE_LIMIT`: "GitHub rate limit, back at 14:05".
pub fn rate_limit_words(until: u64) -> String {
    match crate::sys::clock::Local::at(until) {
        Some(at) => format!("GitHub rate limit, back at {:02}:{:02}", at.hour, at.minute),
        None => "GitHub rate limit, back in a while".to_owned(),
    }
}

/// The key of the rate limit's problem in `GithubState::problems`.
pub const RATE_LIMIT: &str = "github:rate-limit";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_writes_are_told_apart_from_reads() {
        assert!(writes(&["pr", "create", "--title", "t"]));
        assert!(writes(&["pr", "merge", "https://x/pull/1"]));
        assert!(writes(&["run", "rerun", "7", "--failed"]));
        assert!(writes(&["api", "-X", "POST", "repos/o/r/pulls/1/reviews"]));
        assert!(writes(&["api", "--method=DELETE", "x"]));
        assert!(writes(&["api", "repos/o/r/issues", "-f", "title=t"]));
        assert!(writes(&["api", "graphql", "-f", "query=mutation{x}"]));
        assert!(!writes(&["api", "graphql", "-f", "query=query{x}"]));
        // A name with "mutation" in it is no mutation.
        let read = r#"query=query{repository(owner:"acme",name:"mutation-tests"){id}}"#;
        assert!(!writes(&[
            "api",
            "graphql",
            "-f",
            read,
            "-f",
            "name=mutation"
        ]));
        assert!(writes(&["api", "graphql", "-f", "query= mutation{x}"]));
        assert!(!writes(&["api", "-X", "GET", "x", "-f", "a=b"]));
        assert!(!writes(&["api", "rate_limit"]));
        assert!(!writes(&["pr", "view", "1", "--json", "state"]));
        assert!(!writes(&["run", "list"]));
    }

    #[test]
    fn a_rate_limit_is_read_from_what_gh_said() {
        assert!(rate_limited(
            "GraphQL: API rate limit exceeded for user ID 1."
        ));
        assert!(rate_limited(
            "HTTP 403: You have exceeded a secondary rate limit (https://api.github.com/x)"
        ));
        assert!(rate_limited("HTTP 429: Too Many Requests"));
        assert!(!rate_limited(
            "HTTP 403: Resource not accessible by integration"
        ));
        let reply = r#"{"resources":{"core":{"limit":5000,"remaining":0,"reset":2000,"used":5000},
            "graphql":{"limit":5000,"remaining":10,"reset":3000,"used":1}}}"#;
        assert_eq!(back_at(reply, 1000), 2000);
        // Nothing used up: a secondary limit.
        assert_eq!(
            back_at(&reply.replace("\"remaining\":0", "\"remaining\":5"), 1000),
            1060
        );
        assert_eq!(back_at("not json", 1000), 1060);
    }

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
