//! A shipped feature's record, for the team: what it was for and what its
//! stages came to, committed with its code under `.gerdr/features/<slug>/`
//! of the project's home repository when the team's settings ask for it
//! (`team::Team::records`). Every teammate's gerdr reads the team's records
//! from git, for a retro across features.
//!
//! Only what the team needs to learn from goes in: no prompts, logs or
//! agents' transcripts, which stay with whoever ran them.

use std::path::Path;

use serde::Serialize;

use super::{
    Feature, IssueRef, Stage, artifacts, fix_round,
    review_import::{Danger, FindingState, Severity},
};

/// Where the records are, under a repository's top folder.
pub const DIR: &str = ".gerdr/features";

/// The commit message of a record committed on its own (a pull request's).
pub const RECORDED: &str = "Record the feature for the team";

/// How much of any one text a record keeps.
const CAP: usize = 600;

/// A shipped feature's record.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Record {
    pub title: String,
    pub slug: String,
    /// Who shipped it: their git name.
    pub author: String,
    /// Unix seconds.
    pub shipped: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<IssueRef>,
    /// Each stage marked done: when and by whom.
    pub stages: Vec<StageDone>,
    /// AI review's findings, as the user decided them.
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<Danger>,
    /// Code review's comments sent to fix rounds.
    pub comments: Vec<Comment>,
    /// How many fix rounds it took, and what each was for.
    pub fix_rounds: u32,
    pub fixes: Vec<String>,
    /// Manual test's criteria that failed, with the user's note.
    pub manual_failures: Vec<String>,
    /// What its Build agent said held it up (`Blocked:` in its log).
    pub blocked: Vec<String>,
    /// What failed in Verify, run by run.
    pub verify_failures: Vec<String>,
    /// The checks the last Verify run ran, each with how it ended and how
    /// long it took: "python3 -m unittest: exited with 0 in 3 s".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub verify_checks: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct StageDone {
    pub stage: Stage,
    pub at: u64,
    pub by: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub id: String,
    pub severity: Severity,
    pub file: String,
    pub title: String,
    pub state: FindingState,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The user raised it, not the reviewer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Comment {
    pub path: String,
    pub text: String,
}

/// `text` cut to `CAP` characters, marked where it was.
fn cap(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(CAP) {
        Some((at, _)) => format!("{}\u{2026}", &text[..at]),
        None => text.to_owned(),
    }
}

/// `feature`'s record, read from its data folder `data`, shipped by
/// `author` at `now`.
pub fn build(feature: &Feature, data: &Path, author: &str, now: u64) -> Record {
    let stages = (feature.marks.iter())
        .map(|(stage, mark)| StageDone {
            stage: *stage,
            at: mark.at,
            by: mark.by.clone(),
        })
        .collect();
    let review = feature.review.as_ref();
    let findings = (review.into_iter().flat_map(|r| &r.findings))
        .map(|f| Finding {
            id: f.id.clone(),
            severity: f.severity,
            file: f.file.clone(),
            title: cap(&f.title),
            state: f.state,
            reason: cap(&f.reason),
            note: cap(&f.note),
            yours: f.yours,
        })
        .collect();
    // A round's copy is a whole review, as Code review saved it.
    let comments = (1..=feature.fix_rounds)
        .map(|n| fix_round::comments_copy(data, n))
        .filter(|copy| copy.exists())
        .flat_map(|copy| crate::git::repos::review::load_file(&copy).comments)
        .map(|c| Comment {
            path: c.path,
            text: cap(&c.text),
        })
        .collect();
    let manual_failures = (feature.manual.iter().flat_map(|m| &m.checks))
        .filter(|c| c.state == super::manual::Verdict::Fail)
        .map(|c| cap(&format!("{}: {}", c.id, c.note)))
        .collect();
    let blocked = std::fs::read_to_string(data.join("build.md"))
        .map(|log| {
            (log.lines())
                .filter_map(|l| l.trim().strip_prefix("Blocked:"))
                .map(cap)
                .collect()
        })
        .unwrap_or_default();
    // Features from before `verify_failed` have only the rounds' and the last run's.
    let mut verify_failures: Vec<String> = Vec::new();
    let failed = (feature.verify_failed.iter())
        .chain(feature.verify_fixes.iter().flat_map(|v| &v.failures))
        .chain(feature.verify.iter().flat_map(|v| &v.failures));
    for f in failed.map(|f| cap(f)) {
        if !verify_failures.contains(&f) {
            verify_failures.push(f);
        }
    }
    let verify_checks = (feature.verify.iter().flat_map(|v| &v.checks))
        .map(|c| match &c.outcome {
            Some(o) => cap(&format!("{}: {} in {} s", c.command, o.how(), o.secs)),
            None => cap(&format!("{}: did not end", c.command)),
        })
        .collect();
    Record {
        title: feature.title.clone(),
        slug: feature.slug.clone(),
        author: author.to_owned(),
        shipped: now,
        issue: feature.issue.clone(),
        stages,
        findings,
        danger: review.and_then(|r| r.danger.clone()),
        comments,
        fix_rounds: feature.fix_rounds,
        fixes: (feature.past_rounds.iter()).map(|r| cap(&r.what)).collect(),
        manual_failures,
        blocked,
        verify_failures,
        verify_checks,
    }
}

/// Where feature `slug`'s record is, from the repository's top folder.
pub fn path(slug: &str) -> String {
    format!("{DIR}/{slug}/record.json")
}

/// When the record in `file` says its feature shipped, if there is one.
pub fn shipped(file: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?["shipped"].as_u64()
}

/// The files of `feature`'s record, by their path from the repository's
/// top folder: its record, its brief and its decision log.
pub fn files(feature: &Feature, data: &Path, author: &str, now: u64) -> Vec<(String, Vec<u8>)> {
    let dir = format!("{DIR}/{}", feature.slug);
    let record = build(feature, data, author, now);
    let mut json = serde_json::to_vec_pretty(&record).unwrap_or_default();
    json.push(b'\n');
    let mut files = vec![(path(&feature.slug), json)];
    let brief = artifacts::path(data, Stage::Discover).and_then(|p| std::fs::read(p).ok());
    if let Some(brief) = brief {
        files.push((format!("{dir}/brief.md"), brief));
    }
    // What an ADR's `Source: <slug> D<n>` line points to.
    let decisions = artifacts::DECISIONS;
    if let Ok(log) = std::fs::read(data.join(decisions)) {
        files.push((format!("{dir}/{decisions}"), log));
    }
    files
}

/// The repository of `feature` its record goes in, by key: the project's
/// home one, when the team's settings there ask for records and the
/// feature changed it. `None` for a project of no team, or one whose home
/// the feature doesn't hold.
pub fn home_repo(feature: &Feature) -> Option<String> {
    let team = match crate::projects::team::read(&crate::projects::home::team_dir(&feature.root)) {
        Ok(team) => team?,
        Err(err) => {
            tracing::warn!("no record of {}: {err}", feature.slug);
            return None;
        }
    };
    if !team.records {
        return None;
    }
    (feature.touched())
        .find(|r| r.project.is_none() && r.main == feature.root)
        .map(|r| r.key())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::{
        Mark,
        manual::{Check, ManualTest, Verdict},
        review_import::{AiReview, Finding as Raised},
        tests::{Temp, feature_over},
    };

    #[test]
    fn a_record_keeps_what_the_team_learns_from() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        f.title = "Dark mode".into();
        f.issue = Some(IssueRef {
            key: "#12".into(),
            url: "u".into(),
            closes: Some("o/shop#12".into()),
        });
        f.marks.insert(
            Stage::Build,
            Mark {
                at: 5,
                by: "you".into(),
                note: String::new(),
                patch: None,
            },
        );
        f.review = Some(AiReview {
            findings: vec![Raised {
                id: "r1-1".into(),
                title: "Crash on an empty file".into(),
                state: FindingState::Dismissed,
                reason: "x".repeat(700),
                ..Raised::default()
            }],
            ..AiReview::default()
        });
        f.manual = Some(ManualTest {
            checks: vec![Check {
                id: "AC-2".into(),
                text: "t".into(),
                state: Verdict::Fail,
                note: "the button is grey".into(),
                at: 1,
                sent: false,
                patch: String::new(),
                made: false,
                shots: Vec::new(),
                again: false,
            }],
            ..ManualTest::default()
        });
        use crate::feature::verify::{CheckRun, Outcome, VerifyRun};
        f.verify = Some(VerifyRun {
            checks: vec![
                CheckRun {
                    command: "python3 -m unittest".into(),
                    outcome: Some(Outcome {
                        exit: Some(0),
                        secs: 3,
                        ..Outcome::default()
                    }),
                    ..CheckRun::default()
                },
                CheckRun {
                    command: "ruff check".into(),
                    ..CheckRun::default()
                },
            ],
            failures: vec!["test_b failed".into()],
            ..VerifyRun::default()
        });
        // Run 1 failed and a run again replaced it; the last one's are kept once.
        f.verify_failed = vec!["test_a failed".into(), "test_b failed".into()];
        let data = t.0.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("build.md"), "- did a\nBlocked: no test DB\n").unwrap();
        f.fix_rounds = 2;
        let copy = fix_round::comments_copy(&data, 2);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(
            &copy,
            r#"{"version":1,"comments":[{"root":"/r","path":"a.py","lines":[],"text":"Name it"}]}"#,
        )
        .unwrap();
        let r = build(&f, &data, "alice", 9);
        assert_eq!((r.author.as_str(), r.shipped), ("alice", 9));
        assert_eq!(r.issue.as_ref().map(|i| i.key.as_str()), Some("#12"));
        assert_eq!(
            r.stages,
            [StageDone {
                stage: Stage::Build,
                at: 5,
                by: "you".into()
            }]
        );
        assert_eq!(r.findings[0].state, FindingState::Dismissed);
        // Long texts are cut, marked so.
        assert_eq!(r.findings[0].reason.chars().count(), CAP + 1);
        assert!(r.findings[0].reason.ends_with('\u{2026}'));
        assert_eq!(r.manual_failures, ["AC-2: the button is grey"]);
        assert_eq!(r.blocked, ["no test DB"]);
        assert_eq!(
            r.comments,
            [Comment {
                path: "a.py".into(),
                text: "Name it".into()
            }]
        );
        assert_eq!(
            r.verify_checks,
            [
                "python3 -m unittest: exited with 0 in 3 s",
                "ruff check: did not end"
            ]
        );
        assert_eq!(r.verify_failures, ["test_a failed", "test_b failed"]);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"state\":\"dismissed\""), "{json}");
    }

    #[test]
    fn a_record_has_its_brief_beside_it() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        f.slug = "dark".into();
        let data = t.0.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let names = |f: &Feature| -> Vec<String> {
            files(f, &data, "a", 1)
                .into_iter()
                .map(|(p, _)| p)
                .collect()
        };
        assert_eq!(names(&f), [".gerdr/features/dark/record.json"]);
        std::fs::write(
            artifacts::path(&data, Stage::Discover).unwrap(),
            "# Brief\n",
        )
        .unwrap();
        assert_eq!(
            names(&f),
            [
                ".gerdr/features/dark/record.json",
                ".gerdr/features/dark/brief.md"
            ]
        );
        std::fs::write(data.join(artifacts::DECISIONS), "## D1: Dark\n").unwrap();
        assert_eq!(
            names(&f).last().map(String::as_str),
            Some(".gerdr/features/dark/decisions.md")
        );
    }

    #[test]
    fn only_a_team_that_asks_gets_records_in_its_home_repository() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        f.root = f.repos[0].main.clone();
        assert_eq!(home_repo(&f), None);
        let file = f.root.join(crate::projects::team::FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "tracker = \"github:o/api\"\n").unwrap();
        assert_eq!(home_repo(&f), Some(f.repos[0].key()));
        std::fs::write(&file, "tracker = \"github:o/api\"\nrecords = false\n").unwrap();
        assert_eq!(home_repo(&f), None);
        // A home the feature doesn't change gets none.
        std::fs::write(&file, "tracker = \"github:o/api\"\n").unwrap();
        f.repos[0].touched = false;
        assert_eq!(home_repo(&f), None);
    }
}
