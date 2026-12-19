//! A shipping feature's summary: an agent writes `summary.md` in its data
//! dir from the brief, the plan and the diff, once Ship is reached or when
//! the user asks again. Ship's recap shows it, its pull requests take it as
//! their body and its squash as its message (`ship::pr_body`,
//! `ship::squash_message`).

#[cfg(feature = "desktop")]
mod desktop;

use std::path::Path;

use crate::feature::{Feature, SUMMARY_FILE, Stage, Status, store};

/// What tells each repository's diff, for the prompt: "- <worktree>: `git
/// diff main...HEAD`". A pull request's review's own repositories only:
/// the summary is the body of their pull requests (ADR 0032).
pub(crate) fn diffs(feature: &Feature) -> String {
    (feature.own_repos())
        .map(|repo| {
            format!(
                "- {}: `git diff {}...HEAD` and `git log --oneline {}..HEAD`",
                repo.worktree.display(),
                repo.base,
                repo.base
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pull requests a review's own repositories go with, for the prompt to
/// read as context only: "- <worktree>: #516 <url>". None for a feature.
pub(crate) fn context(feature: &Feature) -> String {
    (feature.pulls().iter())
        .filter_map(|p| {
            let repo = feature.repo(&p.repo)?;
            Some(format!(
                "- {}: #{} {}",
                repo.worktree.display(),
                p.number,
                p.url
            ))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `feature` still wants a summary started on its own: at Ship or
/// done here, with none written and none asked for. A pull request's
/// review wants one only of its own repositories (ADR 0032).
pub fn wants_summary(feature: &Feature, data: &Path) -> bool {
    feature.writer.is_none()
        && (feature.pull().is_none() || feature.ships_own())
        && feature.shipping.summary.is_none()
        && (feature.status == Status::Open && feature.current() == Some(Stage::Ship))
        && !data.join(SUMMARY_FILE).exists()
}
