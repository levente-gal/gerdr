//! The AI review stage of features, run by gerdr (inc 5, agent A): the
//! reviewer agent, its `review.json` read in as findings (see
//! `feature::review_import`), the user's Fix and Dismiss, their edits and
//! their own comments, and the fixes sent to the Build agent. All of it can
//! be done on the stage's page (`features::finding_cards`), the deciding in
//! the feature's diff too.
//!
//! Verify passing starts the reviewer, an agent other than Build's (see
//! `agents::pick_reviewer`). Once it is done, its findings are read
//! in against the code Verify passed: code that changed since sends the
//! feature back. A review with no finding that holds up marks AI review
//! done; else its gate waits for the user to decide each one, then to send
//! those to fix to the Build agent: straight away when the user only took
//! them as they are, through a fix plan they read first when they wrote
//! anything of their own. Fixed code goes through Build and Verify again, and
//! a new review checks the fixes.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    feature::{
        Feature, Repo, Stage,
        review_import::{self, AiReview, CodeRead, Decision, Finding, FindingState},
        store,
    },
    features::{
        plural,
        stages::{
            code_check::Refusal,
            code_review::COMMENTS,
        },
    },
    git::repos::review,
    ui::toast::Level,
};

/// The values the AI review prompt gets of `feature` besides the stage's
/// own: per touched repository the diff to review (all of the change the
/// first time, since the last review after), and the earlier findings,
/// sent, dismissed and still open. A repository whose HEAD in `heads` (as
/// its code was last read) is the one the last review read is left out,
/// and named as unchanged. After a first review, `review.again` says so:
/// the agent reads only what the change since touches.
pub(crate) fn review_vars(
    feature: &Feature,
    heads: Option<&BTreeMap<String, String>>,
) -> Vec<(String, String)> {
    let review = feature.review.as_ref();
    let same = |repo: &&Repo| {
        let key = repo.key();
        let read = review.and_then(|r| r.reviewed.get(&key));
        read.is_some() && read == heads.and_then(|h| h.get(&key))
    };
    let (unchanged, mut moved): (Vec<&Repo>, Vec<&Repo>) = feature.touched().partition(same);
    // None moved: the patch did all the same (a rebase), so all is read.
    let unchanged = match moved.is_empty() {
        true => std::mem::replace(&mut moved, unchanged),
        false => unchanged,
    };
    let unchanged = (unchanged.iter())
        .map(|r| r.key())
        .collect::<Vec<_>>()
        .join(", ");
    let diffs = moved
        .into_iter()
        .map(|repo| {
            // A pull request's is against origin's base, as GitHub shows it.
            let from = match feature.pull() {
                Some(_) => &repo.base,
                None => &repo.base_commit,
            };
            let whole = format!("git diff {from}...HEAD");
            let at = repo.worktree.display();
            let key = repo.key();
            // Since the last review, only in the feature's own files: what
            // its base brought in, by a merge, isn't its change.
            let own = format!("$(git diff --name-only {from}...HEAD)");
            match review.and_then(|r| r.reviewed.get(&key)) {
                Some(sha) => format!(
                    "   - {key}, in {at}: `git diff {sha}..HEAD -- {own}` (what changed since the last review in the feature's own files; `{whole}` shows the whole change)"
                ),
                None => format!("   - {key}, in {at}: `{whole}`"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let list = |states: &[FindingState]| {
        review
            .map(|r| {
                r.findings
                    .iter()
                    .filter(|f| states.contains(&f.state))
                    .map(|f| finding_line(f, feature.many_repos()))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    let again = review.is_some_and(|r| !r.reviewed.is_empty());
    vec![
        ("review.diffs".into(), diffs),
        (
            "review.again".into(),
            match again {
                true => "yes".into(),
                false => String::new(),
            },
        ),
        ("review.unchanged".into(), unchanged),
        ("review.sent".into(), list(&[FindingState::Sent])),
        ("review.dismissed".into(), list(&[FindingState::Dismissed])),
        (
            "review.open".into(),
            list(&[FindingState::Open, FindingState::Fix]),
        ),
    ]
}

/// The user's comments in `own` to follow the fixes sent to Build, on
/// repositories `roots` (their top folders and labels). At AI review the
/// code is as they read it, so none is marked outdated.
pub(crate) fn own_comments_markdown(own: &review::Review, roots: &[(PathBuf, String)]) -> String {
    let order: Vec<PathBuf> = roots.iter().map(|(root, _)| root.clone()).collect();
    let label = |root: &Path| {
        (roots.iter().find(|(r, _)| r == root))
            .map_or_else(|| root.display().to_string(), |(_, label)| label.clone())
    };
    format!(
        "\n---\n\n{}",
        review::markdown(own, &order, label, |_| false)
    )
}

/// A finding as the reviewer's prompt lists it: "- r1-2 (high,
/// src/a.rs:12): Off by one", with the reason a dismissed one has.
fn finding_line(f: &Finding, multi: bool) -> String {
    let mut line = if f.yours {
        format!("- {} (added by the user): {}", f.id, f.title)
    } else {
        format!(
            "- {} ({}, {}): {}",
            f.id,
            f.severity.label(),
            review_import::location(f, multi),
            f.title
        )
    };
    let one_line = |text: &str| text.replace('\n', " ");
    if f.yours && !f.body.is_empty() {
        line.push_str(&format!(". {}", one_line(&f.body)));
    }
    if let Some(fix) = &f.my_fix {
        line.push_str(&format!(". The user wants this fix: {}", one_line(fix)));
    }
    if !f.note.is_empty() {
        line.push_str(&format!(". The user's comment: {}", one_line(&f.note)));
    }
    if f.state == FindingState::Dismissed && !f.reason.is_empty() {
        line.push_str(&format!(". Dismissed because: {}", f.reason));
    }
    line
}

/// `what` as a file name has it: its words, "review-comments" of "review
/// comments", "findings" of "2 findings".
pub(crate) fn file_key(what: &str) -> String {
    let words: Vec<String> = what
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        "fixes".into()
    } else {
        words.join("-")
    }
}

/// What AI review of `title` waits for in `review`, for its toast and
/// notification; `None` once nothing does.
pub(crate) fn waiting_text(title: &str, review: &AiReview) -> Option<String> {
    let open = review.count(FindingState::Open);
    // Those to comment on GitHub wait for the review, not for AI review.
    let fix = if review.posts {
        0
    } else {
        review.count(FindingState::Fix)
    };
    let what = if open > 0 {
        format!("{} to decide", plural(open, "finding"))
    } else if fix > 0 {
        format!("{} to fix", plural(fix, "finding"))
    } else {
        return None;
    };
    Some(format!("AI review of \u{201c}{title}\u{201d}: {what}"))
}

/// Whether the AI review agent left the code as it was: it may only read.
pub(super) fn judge(read: &CodeRead) -> Result<(), Refusal> {
    let mut changed: Vec<String> = read.reading.dirty.clone();
    changed.extend(read.reading.stray.iter().cloned());
    changed.sort();
    changed.dedup();
    if changed.is_empty() {
        return Ok(());
    }
    let repos = changed.join(", ");
    Err(Refusal::new(
        format!("the agent changed the code in {repos}"),
        format!(
            "The AI review agent changed the code in {repos}; undo its changes for its findings to be read, or start a fresh agent"
        ),
    ))
}

/// A change the user makes to a feature's AI review, on its page: the flow
/// makes it (`Engine::change_review`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewChange {
    Decide {
        id: String,
        decision: Decision,
    },
    /// Mark every undecided finding to fix: answers how many.
    FixAll,
    /// Set the user's comment on finding `id`; empty deletes it.
    Note {
        id: String,
        note: String,
    },
    /// Delete an item of the user's own: answers where it was, and it.
    DeleteOwn {
        id: String,
    },
    RestoreOwn {
        at: usize,
        finding: Box<Finding>,
    },
    /// Reword finding `id`'s fix.
    Edit {
        id: String,
        fix: String,
    },
    EditOwn {
        id: String,
        text: String,
    },
    /// Add an item of the user's own: answers its id.
    Add {
        text: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::prompts;
    use crate::{
        feature::review_import::{Raw, Severity},
        features::fixtures::{feature, repo},
    };

    fn reviewed() -> Feature {
        let mut f = feature("a", vec![repo("api", true), repo("web", true)], 5);
        let mut review = AiReview::default();
        let raw = |title: &str| Raw {
            file: "src/a.rs".into(),
            repo: Some("api".into()),
            line: Some(3),
            title: title.into(),
            severity: Severity::High,
            ..Raw::default()
        };
        review_import::import(
            &mut review,
            1,
            vec![raw("sent"), raw("dismissed"), raw("open")],
            &[],
            &Default::default(),
        );
        review.findings[0].state = FindingState::Sent;
        review.findings[1].state = FindingState::Dismissed;
        review.findings[1].reason = "by design".into();
        review.reviewed.insert("api".into(), "f00d".into());
        f.review = Some(review);
        f
    }

    #[test]
    fn the_first_review_reads_the_whole_change() {
        let f = feature("a", vec![repo("api", true), repo("web", false)], 5);
        let v: prompts::render::Vars = review_vars(&f, None).into_iter().collect();
        assert_eq!(
            v["review.diffs"],
            "   - api, in /work/.features/bulk/api: `git diff abc123...HEAD`"
        );
        assert_eq!(v["review.sent"], "");
        assert_eq!(v["review.open"], "");
        assert_eq!(v["review.again"], "");
    }

    #[test]
    fn the_diffs_comments_follow_the_fixes() {
        let own = review::Review {
            comments: vec![review::Comment {
                root: "/w/api".into(),
                path: "src/a.rs".into(),
                text: "This name is wrong".into(),
                ..review::Comment::default()
            }],
            ..review::Review::default()
        };
        let md = own_comments_markdown(&own, &[("/w/api".into(), "api".to_owned())]);
        assert!(md.starts_with("\n---\n\n"), "{md}");
        for words in ["## api (/w/api)", "src/a.rs", "This name is wrong"] {
            assert!(md.contains(words), "{words}: {md}");
        }
        assert!(!md.contains("code changed since"), "{md}");
    }

    #[test]
    fn the_next_review_reads_the_users_words() {
        let f = Finding {
            id: "r1-2".into(),
            file: "src/a.rs".into(),
            title: "Off by one".into(),
            fix: "Reviewer's".into(),
            my_fix: Some("Mine\ntoo".into()),
            note: "Careful".into(),
            ..Finding::default()
        };
        let line = finding_line(&f, false);
        assert!(line.contains("The user wants this fix: Mine too"), "{line}");
        assert!(line.contains("The user's comment: Careful"), "{line}");
        assert!(
            !line.contains('\n') && !line.contains("Reviewer's"),
            "{line}"
        );
        let yours = Finding {
            id: "u1".into(),
            title: "Rename it".into(),
            body: "It reads badly".into(),
            yours: true,
            ..Finding::default()
        };
        assert_eq!(
            finding_line(&yours, false),
            "- u1 (added by the user): Rename it. It reads badly"
        );
    }

    #[test]
    fn a_later_review_reads_what_changed_and_the_earlier_findings() {
        let v: prompts::render::Vars = review_vars(&reviewed(), None).into_iter().collect();
        assert_eq!(v["review.again"], "yes");
        assert!(
            v["review.diffs"].contains(
                "api, in /work/.features/bulk/api: `git diff f00d..HEAD -- $(git diff --name-only abc123...HEAD)`"
            )
        );
        assert!(v["review.diffs"].contains("`git diff abc123...HEAD` shows the whole change"));
        assert!(
            v["review.diffs"]
                .contains("web, in /work/.features/bulk/web: `git diff abc123...HEAD`")
        );
        assert_eq!(v["review.sent"], "- r1-1 (high, api/src/a.rs:3): sent");
        assert_eq!(
            v["review.dismissed"],
            "- r1-2 (high, api/src/a.rs:3): dismissed. Dismissed because: by design"
        );
        assert_eq!(v["review.open"], "- r1-3 (high, api/src/a.rs:3): open");
        let mut all = crate::features::stages::agents::vars(
            &reviewed(),
            &crate::feature::PerProject::all("Acme".to_owned()),
            std::path::Path::new("/d"),
            Stage::AiReview,
        );
        all.extend(review_vars(&reviewed(), None));
        let text = prompts::render_builtin("ai-review", &all).unwrap();
        let file = std::path::Path::new("/d").join("review.json");
        assert!(text.contains(&file.display().to_string()) && text.contains("by design"));
        assert!(!text.contains("didn't change since"), "{text}");
    }

    #[test]
    fn a_later_review_leaves_out_what_it_read_already() {
        let f = reviewed();
        let heads: BTreeMap<String, String> = [("api", "f00d"), ("web", "beef")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        let v: prompts::render::Vars = review_vars(&f, Some(&heads)).into_iter().collect();
        // The web repository was never reviewed: it stays.
        assert!(
            !v["review.diffs"].contains("api, in"),
            "{}",
            v["review.diffs"]
        );
        assert!(v["review.diffs"].contains("web, in"));
        assert_eq!(v["review.unchanged"], "api");
        let mut all = crate::features::stages::agents::vars(
            &f,
            &crate::feature::PerProject::all("Acme".to_owned()),
            std::path::Path::new("/d"),
            Stage::AiReview,
        );
        all.extend(review_vars(&f, Some(&heads)));
        let text = prompts::render_builtin("ai-review", &all).unwrap();
        assert!(
            text.contains("The code of api didn't change since"),
            "{text}"
        );
        // Moved since: read again.
        let heads: BTreeMap<String, String> = [("api", "cafe")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        let v: prompts::render::Vars = review_vars(&f, Some(&heads)).into_iter().collect();
        assert!(v["review.diffs"].contains("`git diff f00d..HEAD -- "));
        assert_eq!(v["review.unchanged"], "");
        // Nothing moved at all: all of it is read as before.
        let mut one = feature("a", vec![repo("api", true)], 5);
        one.review = f.review.clone();
        let heads: BTreeMap<String, String> = [("api", "f00d")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        let v: prompts::render::Vars = review_vars(&one, Some(&heads)).into_iter().collect();
        assert!(v["review.diffs"].contains("api, in"));
        assert_eq!(v["review.unchanged"], "");
    }

    #[test]
    fn what_is_sent_names_its_file() {
        assert_eq!(file_key("2 findings"), "findings");
        assert_eq!(file_key("review comments"), "review-comments");
        assert_eq!(file_key("42"), "fixes");
    }

    #[test]
    fn the_toast_says_what_waits() {
        let mut review = reviewed().review.unwrap();
        assert_eq!(
            waiting_text("T", &review).as_deref(),
            Some("AI review of \u{201c}T\u{201d}: 1 finding to decide")
        );
        review.findings[2].state = FindingState::Fix;
        assert_eq!(
            waiting_text("T", &review).as_deref(),
            Some("AI review of \u{201c}T\u{201d}: 1 finding to fix")
        );
        review.findings[2].state = FindingState::Dismissed;
        assert_eq!(waiting_text("T", &review), None);
    }
}
