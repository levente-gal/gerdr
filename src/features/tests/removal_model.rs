//! Tests of what taking repositories out of a feature, and removing a
//! feature, decide (`removal_model.rs`).

use super::*;
use crate::features::removal_model::RemovalQuestion;

fn two() -> Feature {
    feature("r", vec![repo("api", true), repo("web", true)], 2)
}

fn shipped() -> Feature {
    feature(
        "r",
        vec![repo("api", true), repo("web", true)],
        Stage::ALL.len(),
    )
}

fn keys(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_busy_feature_refuses_first() {
    let f = shipped();
    let why = f.repos_refusal(&keys(&["api"]), true, false, "api");
    assert_eq!(
        why.as_deref(),
        Some("\u{201c}Feature r\u{201d} is busy; try again once it is done")
    );
}

#[test]
fn a_shipped_feature_keeps_its_repos() {
    let f = shipped();
    let why = f
        .repos_refusal(&keys(&["api"]), false, false, "api")
        .unwrap();
    assert!(why.contains("has shipped"), "{why}");
    // Open and not shipped, one of two goes; the last one to change can't.
    let f = two();
    assert_eq!(f.repos_refusal(&keys(&["api"]), false, false, "api"), None);
    let why = f.repos_refusal(&keys(&["api", "web"]), false, true, "api, web");
    assert_eq!(
        why.as_deref(),
        Some("Can't make api, web context only: a feature needs a repository to change")
    );
}

#[test]
fn repos_made_context_stay_as_context() {
    let mut f = two();
    let removed = f.repos_removed(5, true, vec![("api".into(), Ok(()))]);
    assert_eq!(removed.gone, ["api"]);
    assert!(removed.failed.is_empty());
    assert!(f.repo("api").is_none());
    assert!(f.context.iter().any(|c| c.name == "api"));
    assert!(
        f.removed.is_empty(),
        "context is not a repository taken out"
    );
    assert_eq!(f.history.last().unwrap().what, "made api context only");
}

#[test]
fn a_failed_removal_keeps_the_repo_and_says_why() {
    let mut f = two();
    let removed = f.repos_removed(
        5,
        false,
        vec![("api".into(), Ok(())), ("web".into(), Err("locked".into()))],
    );
    assert_eq!(removed.gone, ["api"]);
    assert_eq!(removed.failed, [("web".to_owned(), "locked".to_owned())]);
    assert!(f.repo("api").is_none() && f.repo("web").is_some());
    assert!(f.context.is_empty());
    assert!(f.removed.iter().any(|r| r.name == "api"));
    assert_eq!(f.history.last().unwrap().what, "removed api");
}

#[test]
fn an_open_feature_is_abandoned_a_done_one_loses_only_its_worktrees() {
    let mut f = two();
    let RemovalQuestion {
        question,
        go,
        lines,
        abandon,
    } = f.removal_question(&["2 stashes".into()]);
    assert!(abandon);
    assert_eq!(
        (question.as_str(), go),
        ("Abandon \u{201c}Feature r\u{201d}?", "Abandon")
    );
    assert_eq!(
        lines,
        ["Its worktrees and branches go; commits and changes are kept"]
    );
    f.status = Status::Done;
    let q = f.removal_question(&["2 stashes".into()]);
    assert!(!q.abandon);
    assert_eq!(q.go, "Remove");
    assert_eq!(
        q.question,
        "Remove the worktrees and branches of \u{201c}Feature r\u{201d}?"
    );
    assert_eq!(
        q.lines,
        ["Its worktrees and branches go, and with them 2 stashes"]
    );
}
