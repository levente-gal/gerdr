//! Code review as the flow daemon holds it (ADR 0020): the user's comments
//! on the code, written only by the daemon (`Act::CodeComment`, a desktop's
//! and a browser's alike), the fixes they go to (`Act::CodeReviewFixes`),
//! and the diff a browser reads (`Request::DiffOf`), with the same gate a
//! desktop's Approve asks (`FeatureOf::gate`).

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::code_review::{Counts, FeatureOf, Role, approve_refusal, code_locked, next_step};
use super::doc_review::{DocCommentChange, changed_comments};
use crate::{
    chrome::ReposButton,
    feature::review_import::{FindingState, Severity},
    feature::{Feature, Stage, viewed},
    git::diff::{FileDiff, LineKind},
    git::repos::review::{self, Comment, Flag, Review},
};

/// The most lines of one file's diff sent to a browser: a bigger one is
/// listed, its hunks not sent.
pub const FILE_LINES: usize = 3000;

/// Why a comment names a repository the feature didn't change.
const NOT_ITS_REPO: &str = "That repository isn't one the feature changed";

/// Make `change` to `feature`'s Code review comments, kept at `path`: why
/// not, if not.
pub(crate) fn write_code_comment(
    feature: &Feature,
    path: &Path,
    change: DocCommentChange,
) -> Result<(), String> {
    if let Some(why) = code_locked(feature) {
        return Err(why.into());
    }
    if let DocCommentChange::Insert { comment } = &change
        && !feature.touched().any(|r| r.worktree == comment.root)
    {
        return Err(NOT_ITS_REPO.into());
    }
    let review = changed_comments(review::load_file(path), None, change)?;
    review::save_file(path, &review).map_err(|err| {
        tracing::warn!("saving {}: {err}", path.display());
        format!("Couldn't save the comments: {err}")
    })
}

/// Feature `feature`'s diff for a browser (`Request::DiffOf`), read now
/// through the git runner: its files, each's tick, the gate Approve asks;
/// of repository `repo`'s file `file`, its hunks too, with the comments and
/// findings on its lines. Slow: run it off the daemon's lock.
pub fn diff_of(
    feature: &Feature,
    store: &crate::projects::Store,
    repo: Option<&str>,
    file: Option<&str>,
) -> DiffPage {
    let mut fe = FeatureOf::of(feature, &store.names(feature));
    for (r, of) in feature.touched().zip(fe.repos.iter_mut()) {
        let kept = kept(&fe.viewed, &r.key());
        let read = viewed::read(r, &kept, None).unwrap_or_else(|| Err("Not read".into()));
        of.take_read(r.key(), read);
    }
    let own = review::load_file(&fe.comments).without_findings();
    let only = repo.zip(file);
    DiffPage {
        fresh_fixes: feature.fresh_fixes,
        ..diff_page(&fe, &own, only)
    }
}

/// The blobs each file of repository `key` was viewed on, by path.
fn kept(viewed: &viewed::Viewed, key: &str) -> BTreeMap<String, String> {
    let prefix = format!("{key}/");
    (viewed.0.iter())
        .filter_map(|(k, blob)| Some((k.strip_prefix(&prefix)?.to_owned(), blob.clone())))
        .collect()
}

/// A feature's diff as a browser's Code review shows it (`Request::DiffOf`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffPage {
    pub title: String,
    /// Where Code review stands (`FeatureOf::state`).
    pub state: String,
    /// The stage the feature is at.
    pub stage: Option<Stage>,
    /// Why Approve can't approve now, as a desktop's Approve asks it.
    pub refusal: Option<String>,
    /// What to do next, in words (`next_step`).
    pub next: String,
    /// Its buttons now, those of a desktop's diff (`FeatureOf::buttons`).
    pub buttons: Vec<DiffButton>,
    /// Why it takes no comments or viewed ticks (`FeatureOf::locked`).
    pub locked: Option<String>,
    pub counts: Counts,
    /// The user's comments on the change as a whole.
    pub general: Vec<LineComment>,
    /// The user's own findings on no file, listed with the general comments
    /// as a desktop's review lists them.
    pub general_findings: Vec<FindingOf>,
    /// Findings on a file but on no line of its diff, as a desktop's review
    /// lists them under `diff_view::OFF_DIFF`: each by its repository and place.
    pub off_diff: Vec<(String, FindingOf)>,
    pub repos: Vec<RepoPage>,
    /// Its fixes go to a fresh agent (`Feature::fresh_fixes`).
    pub fresh_fixes: bool,
}

/// A button of a `DiffPage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffButton {
    pub button: ReposButton,
    pub label: String,
    /// Why it can't be pressed yet.
    pub refusal: Option<String>,
}

/// A touched repository of a `DiffPage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPage {
    /// `Repo::key`.
    pub name: String,
    /// What it is called on screen (`RepoOf::shown`).
    pub label: String,
    /// Why its read failed.
    pub error: Option<String>,
    pub files: Vec<FilePage>,
}

/// A changed file of a `RepoPage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePage {
    pub path: String,
    /// The path it was renamed from.
    pub orig: Option<String>,
    /// Its viewed key (`viewed::key`).
    pub key: String,
    /// The committed blob a tick is on.
    pub blob: Option<String>,
    /// It has changes not committed.
    pub dirty: bool,
    pub tick: viewed::Tick,
    /// Why it can't be ticked, or what changed since it was.
    pub note: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    /// How many of the user's comments and of the findings are on it.
    pub comments: usize,
    pub findings: usize,
    /// The file asked for: its hunks and what is said at them.
    pub open: Option<FileOpen>,
}

/// The file a `DiffPage` was asked for, with its hunks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOpen {
    /// Over `FILE_LINES`: its hunks not sent.
    pub too_big: bool,
    pub lines: usize,
    pub comments: Vec<LineComment>,
    pub findings: Vec<FindingOf>,
    pub hunks: Vec<Hunk>,
}

/// A comment of the user's, as a browser shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineComment {
    /// Its place in the review, which Edit and Delete name.
    pub at: usize,
    /// The hunk and line it is at in its file's diff: none if not there.
    pub on: Option<(usize, usize)>,
    /// The first and last line numbers it quotes.
    pub first: Option<usize>,
    pub last: Option<usize>,
    /// It quotes lines.
    pub lines: bool,
    /// Its first line's words.
    pub quote: Option<String>,
    pub text: String,
}

/// A finding as a browser shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingOf {
    /// Who raised it, in a desktop review's words ("AI review", "Your comment").
    pub who: String,
    pub id: String,
    pub severity: Severity,
    pub state: FindingState,
    /// The user wrote it.
    pub yours: bool,
    /// The hunk and line it is at in its file's diff: none if not there.
    pub on: Option<(usize, usize)>,
    pub text: String,
    /// The user's note on it.
    pub note: Option<String>,
}

/// A hunk of a file's diff as a browser shows it; its JSON is what
/// `/api/repos` sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub context: String,
    pub lines: Vec<HunkLine>,
}

/// A line of a `Hunk`, coloured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkLine {
    #[serde(rename = "k")]
    pub mark: Mark,
    /// Its old and new line numbers, where it has them.
    #[serde(rename = "o")]
    pub old: Option<usize>,
    #[serde(rename = "n")]
    pub new: Option<usize>,
    /// The line as a comment quotes it.
    pub number: usize,
    #[serde(rename = "t")]
    pub text: String,
    /// Its text as coloured HTML.
    #[serde(rename = "h")]
    pub html: String,
}

/// A `HunkLine`'s kind, by the letter a browser's diff classes it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    #[serde(rename = "a")]
    Added,
    #[serde(rename = "r")]
    Removed,
    #[serde(rename = "c")]
    Context,
}

/// `fe`, read, as a browser shows it, the user's comments `own`; the hunks
/// of file `only` (a repository's name and the file's path).
pub(crate) fn diff_page(fe: &FeatureOf, own: &Review, only: Option<(&str, &str)>) -> DiffPage {
    let gate = fe.gate(fe.stage, false, true, own.own());
    let counts = fe.counts(own.own());
    // In a fix round there is no Approve to go on with.
    let next = match fe.role() {
        Role::Round(_) => fe.not_now().to_owned(),
        _ => next_step(&gate, counts.files, counts.changed).0,
    };
    let refusal = approve_refusal(&gate);
    let buttons = (fe.buttons(own.own()).into_iter())
        .map(|(button, why)| DiffButton {
            button,
            label: fe.label_of(button),
            refusal: match button {
                ReposButton::Approve => refusal.clone(),
                _ => why,
            },
        })
        .collect();
    let diffs: HashMap<PathBuf, (Option<crate::git::diff_read::Seen>, Vec<FileDiff>)> =
        (fe.repos.iter())
            .map(|r| (r.root.clone(), (None, r.files.clone())))
            .collect();
    let findings = findings_of(fe, &diffs);
    let general = (own.comments.iter().enumerate())
        .filter(|(_, c)| review::is_general(c))
        .map(|(at, c)| line_comment(at, c, None))
        .collect();
    let general_findings = (findings.iter())
        .filter(|f| review::is_general(&f.at))
        .map(|f| finding_of(f, None))
        .collect();
    let off_diff = (findings.iter())
        .filter(|f| !review::is_general(&f.at))
        .filter_map(|f| {
            let repo = fe.repos.iter().find(|r| r.root == f.at.root);
            let diff = (repo.into_iter().flat_map(|r| &r.files)).find(|d| d.path == f.at.path);
            if diff.is_some_and(|d| review::locate(d, &f.at).is_some()) {
                return None;
            }
            let label = repo.map_or("", |r| r.shown());
            let place = format!("{label} \u{203a} {}", review::place(&f.at));
            Some((place, finding_of(f, None)))
        })
        .collect();
    let repos = (fe.repos.iter())
        .map(|r| {
            let files = (r.since.changes.iter())
                .map(|change| {
                    let path = change.path.as_str();
                    let diff = r.files.iter().find(|f| f.path == path);
                    let on = |c: &&Comment| c.root == r.root && c.path == path;
                    let mine: Vec<(usize, &Comment)> = (own.comments.iter().enumerate())
                        .filter(|(_, c)| on(c))
                        .collect();
                    let theirs: Vec<&Finding> = findings.iter().filter(|f| on(&&f.at)).collect();
                    let asked = only == Some((r.name.as_str(), path));
                    FilePage {
                        path: path.to_owned(),
                        orig: change.orig.clone(),
                        key: viewed::key(&r.name, path),
                        blob: r.blobs.get(path).cloned(),
                        dirty: r.dirty.contains(path),
                        tick: fe.tick(&r.root, path),
                        note: fe.note(&r.root, path),
                        added: diff.map_or(0, |d| d.added),
                        removed: diff.map_or(0, |d| d.removed),
                        binary: diff.is_some_and(binary),
                        comments: mine.len(),
                        findings: theirs.len(),
                        open: asked.then(|| file_open(diff, &mine, &theirs)),
                    }
                })
                .collect();
            RepoPage {
                name: r.name.clone(),
                label: r.shown().to_owned(),
                error: r.error.clone(),
                files,
            }
        })
        .collect();
    DiffPage {
        title: fe.title.clone(),
        state: fe.state.clone(),
        stage: fe.stage,
        refusal,
        next,
        buttons,
        locked: fe.locked().map(Into::into),
        counts,
        general,
        general_findings,
        off_diff,
        repos,
        fresh_fixes: false,
    }
}

/// A finding as a browser shows it on its line: the comment that places
/// it, its flag, and the user's note on it.
struct Finding {
    at: Comment,
    flag: Flag,
    note: Option<String>,
}

/// `fe`'s findings placed as a desktop's review places them, those still
/// to see: each with the user's note on it.
fn findings_of(
    fe: &FeatureOf,
    diffs: &HashMap<PathBuf, (Option<crate::git::diff_read::Seen>, Vec<FileDiff>)>,
) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut note = None;
    for c in fe.finding_comments(diffs) {
        let Some(flag) = c.flag.clone().filter(|f| !f.sent) else {
            continue;
        };
        // A note comes right before the finding it is on.
        if flag.note {
            note = Some(c.text.clone());
            continue;
        }
        out.push(Finding {
            at: c,
            flag,
            note: note.take(),
        });
    }
    out
}

/// Finding `f` as a browser shows it, `on` the place in its file's hunks:
/// `who` raised it in a desktop review's words ("AI review", "Your comment").
fn finding_of(f: &Finding, on: Option<(usize, usize)>) -> FindingOf {
    let words = crate::feature::review_items::words(f.flag.of);
    FindingOf {
        who: (if f.flag.yours { words.own_head } else { words.by }).to_owned(),
        id: f.flag.id.clone(),
        severity: f.flag.severity,
        state: f.flag.state,
        yours: f.flag.yours,
        on,
        text: f.at.text.clone(),
        note: f.note.clone(),
    }
}

/// The user's comment `c`, at place `at` in the review, `on` the place in
/// its file's hunks.
fn line_comment(at: usize, c: &Comment, on: Option<(usize, usize)>) -> LineComment {
    LineComment {
        at,
        on,
        first: c.lines.first().map(|q| q.number),
        last: c.lines.last().map(|q| q.number),
        lines: !c.lines.is_empty(),
        quote: c.lines.first().map(|q| q.text.trim().to_owned()),
        text: c.text.clone(),
    }
}

/// Whether `file`'s diff is of a binary file: listed, not shown.
pub(crate) fn binary(file: &FileDiff) -> bool {
    file.notes.iter().any(|n| n == "Binary file")
}

/// File `diff`'s hunks, each line coloured, with the user's comments `mine`
/// (by their place in the review) and the findings `theirs` at the lines
/// they are on: none past `FILE_LINES`.
fn file_open(diff: Option<&FileDiff>, mine: &[(usize, &Comment)], theirs: &[&Finding]) -> FileOpen {
    let Some(diff) = diff else {
        return FileOpen::default();
    };
    let lines: usize = diff.hunks.iter().map(|h| h.lines.len()).sum();
    let too_big = lines > FILE_LINES;
    let at = |c: &Comment| review::locate(diff, c);
    FileOpen {
        too_big,
        lines,
        comments: (mine.iter()).map(|(n, c)| line_comment(*n, c, at(c))).collect(),
        findings: (theirs.iter()).map(|f| finding_of(f, at(&f.at))).collect(),
        hunks: if too_big || binary(diff) {
            Vec::new()
        } else {
            hunks(diff)
        },
    }
}

/// File `diff`'s hunks as a browser shows them, each line coloured.
pub(crate) fn hunks(diff: &FileDiff) -> Vec<Hunk> {
    (diff.hunks.iter())
        .map(|h| Hunk {
            context: h.context.clone(),
            lines: (h.lines.iter())
                .map(|l| HunkLine {
                    mark: match l.kind {
                        LineKind::Added => Mark::Added,
                        LineKind::Removed => Mark::Removed,
                        LineKind::Context => Mark::Context,
                    },
                    old: (l.kind != LineKind::Added).then_some(l.old),
                    new: (l.kind != LineKind::Removed).then_some(l.number),
                    number: l.number,
                    text: l.text.clone(),
                    html: crate::text::markdown_html::spans_html(&l.text, &l.syntax),
                })
                .collect(),
        })
        .collect()
}

impl crate::flow::view::View {
    /// The command for a browser's change to feature `slug`'s Code review
    /// comments (`args`, as `/api/code-review` sends them: `op` add, edit,
    /// delete or clear; to add, `repo` and `path` with the `lines` it is on
    /// as `DiffOf` gave them, none of either for the change as a whole), or
    /// why it can't be made.
    pub(crate) fn web_code_comment(
        &self,
        project: &str,
        slug: &str,
        args: &Value,
    ) -> Result<crate::flow::Act, String> {
        use crate::git::repos::review::Quoted;
        let feature = self
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        let n = |k: &str| args[k].as_u64().and_then(|n| usize::try_from(n).ok());
        let t = |k: &str| args[k].as_str().unwrap_or_default().to_owned();
        let change = match (args["op"].as_str(), n("at")) {
            (Some("add"), _) => {
                let repo = t("repo");
                let root = (feature.touched())
                    .find(|r| repo.is_empty() || r.key() == repo)
                    .ok_or(NOT_ITS_REPO)?
                    .worktree
                    .clone();
                let lines = (args["lines"].as_array().into_iter().flatten())
                    .map(|l| Quoted {
                        kind: serde_json::from_value(l["kind"].clone()).unwrap_or_default(),
                        number: (l["number"].as_u64()).map_or(0, |n| n as usize),
                        text: l["text"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect();
                let comment = Comment {
                    root,
                    path: if repo.is_empty() {
                        String::new()
                    } else {
                        t("path")
                    },
                    lines,
                    text: t("text").trim().to_owned(),
                    ..Comment::default()
                };
                DocCommentChange::Insert { comment }
            }
            (Some("edit"), Some(at)) => DocCommentChange::Edit {
                at,
                was: t("was"),
                text: t("text"),
            },
            (Some("delete"), Some(at)) => DocCommentChange::Delete { at, was: t("was") },
            (Some("clear"), _) => DocCommentChange::Clear,
            _ => return Err("Bad request".into()),
        };
        Ok(crate::flow::Act::CodeComment { change })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::stages::code_review::{COMMENTS, FEATURE_CLOSED, REVIEW_DONE};
    use crate::{
        feature::{Repo, Status},
        git::runner::{self, Reach},
    };

    /// A temporary folder for test `name`, empty.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    /// Where `stage` is among the stages.
    fn stage(stage: Stage) -> usize {
        Stage::ALL.iter().position(|s| *s == stage).expect("stage")
    }

    fn feature(worktree: &Path) -> Feature {
        Feature {
            project: "p".into(),
            slug: "f".into(),
            title: "Login".into(),
            repos: vec![Repo {
                name: "api".into(),
                main: worktree.to_path_buf(),
                base: "main".into(),
                base_commit: String::new(),
                worktree: worktree.to_path_buf(),
                touched: true,
                branch: Some("feature/f".into()),
                project: None,
            }],
            ..Feature::default()
        }
    }

    #[test]
    fn drafts_are_added_edited_deleted_and_cleared_with_no_desktop() {
        use crate::git::repos::review::Quoted;
        let dir = temp("code-drafts");
        let path = dir.join(COMMENTS);
        let f = feature(&dir.join("api"));
        let line = |text: &str| Quoted {
            kind: LineKind::Added,
            number: 3,
            text: text.into(),
        };
        let on = |text: &str, lines| Comment {
            root: dir.join("api"),
            path: "src/a.rs".into(),
            lines,
            text: text.into(),
            ..Comment::default()
        };
        let insert = |c| DocCommentChange::Insert { comment: c };
        let write = |change| write_code_comment(&f, &path, change);
        let texts = || {
            (review::load_file(&path).comments.iter())
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
        };
        write(insert(on("Name it", vec![line("let x = 1;")]))).expect("a line's");
        // On the change as a whole: no file, no line.
        let general = Comment {
            root: dir.join("api"),
            text: "Split it".into(),
            ..Comment::default()
        };
        write(insert(general)).expect("general");
        assert_eq!(texts(), ["Name it", "Split it"]);
        // Not a repository it changed, or nothing said: refused.
        let elsewhere = Comment {
            root: dir.join("web"),
            ..on("x", Vec::new())
        };
        assert_eq!(write(insert(elsewhere)), Err(NOT_ITS_REPO.into()));
        assert!(write(insert(on("  ", Vec::new()))).is_err());
        // A browser's Add names a doc's lines: none here.
        let add = DocCommentChange::Add {
            first: 1,
            last: 1,
            text: "x".into(),
        };
        assert!(write(add).is_err());
        // Changed elsewhere first: refused, nothing lost.
        let edit = |was: &str| DocCommentChange::Edit {
            at: 0,
            was: was.into(),
            text: "Name it better".into(),
        };
        assert_eq!(
            write(edit("other")),
            Err(super::super::doc_review::COMMENT_CHANGED.into())
        );
        write(edit("Name it")).expect("edited");
        let gone = |was: &str| DocCommentChange::Delete {
            at: 1,
            was: was.into(),
        };
        assert!(write(gone("Split it later")).is_err());
        write(gone("Split it")).expect("deleted");
        assert_eq!(texts(), ["Name it better"]);
        write(DocCommentChange::Clear).expect("cleared");
        assert!(texts().is_empty());
        // A closed feature's take none.
        let closed = Feature {
            status: Status::Done,
            ..f.clone()
        };
        assert_eq!(
            write_code_comment(&closed, &path, DocCommentChange::Clear),
            Err(FEATURE_CLOSED.into())
        );
        // Nor does one past Code review, till it is reopened; in a fix round
        // it does again.
        let mut done = Feature {
            repos: f.repos.clone(),
            ..crate::features::fixtures::feature("f", Vec::new(), stage(Stage::ManualTest))
        };
        for change in [
            insert(on("Late", Vec::new())),
            edit("Name it better"),
            gone("Name it better"),
            DocCommentChange::Clear,
        ] {
            assert_eq!(
                write_code_comment(&done, &path, change),
                Err(REVIEW_DONE.into())
            );
        }
        done.fix_round = Some(crate::feature::fix_round::FixRound::new(
            1,
            "1 comment",
            PathBuf::new(),
            Stage::ManualTest,
            0,
        ));
        write_code_comment(&done, &path, insert(on("In a round", Vec::new()))).expect("a round's");
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    /// A repository at `dir` on `feature/f` from `main`: a changed source
    /// file, an image and a big file.
    fn repo_with_changes(dir: &Path) {
        std::fs::create_dir_all(dir).expect("dir");
        let run = |args: &[&str]| runner::run(dir, args, Reach::Local).expect("git");
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "t@t"]);
        run(&["config", "user.name", "t"]);
        let context: String = (1..=20).map(|n| format!("// line {n}\n")).collect();
        std::fs::write(dir.join("a.rs"), format!("fn a() {{}}\n{context}")).expect("a");
        std::fs::write(dir.join("big.txt"), "one\n").expect("big");
        run(&["add", "."]);
        run(&["commit", "-qm", "base"]);
        run(&["checkout", "-qb", "feature/f"]);
        std::fs::write(
            dir.join("a.rs"),
            format!("fn a() {{ 1 }}\n{context}fn b() {{}}\n"),
        )
        .expect("a");
        std::fs::write(dir.join("img.png"), [0x89, b'P', b'N', b'G', 0, 0, 1, 2]).expect("png");
        let big: String = (0..FILE_LINES + 10).map(|n| format!("{n}\n")).collect();
        std::fs::write(dir.join("big.txt"), big).expect("big");
        run(&["add", "."]);
        run(&["commit", "-qm", "work"]);
    }

    #[test]
    fn diff_of_lists_files_and_pages_one_files_hunks_binary_and_big_ones_not_shown() {
        let dir = temp("diff-of");
        let api = dir.join("api");
        repo_with_changes(&api);
        // At Code review: the stages before it done.
        let at = stage(Stage::CodeReview);
        let f = Feature {
            repos: feature(&api).repos,
            ..crate::features::fixtures::feature("f", Vec::new(), at)
        };
        let store = crate::projects::Store::default();
        let list = diff_of(&f, &store, None, None);
        let files = &list.repos[0].files;
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.rs", "big.txt", "img.png"], "{list:?}");
        // The list alone has no hunks.
        assert!(files.iter().all(|f| f.open.is_none()));
        let png = &files[2];
        assert_eq!((png.binary, png.key.as_str()), (true, "api/img.png"));
        assert_eq!(list.counts.files, 3);
        assert_eq!(list.counts.viewed, 0);
        // Not all viewed: the gate says so, as a desktop's does.
        let refusal = list.refusal.clone().unwrap_or_default();
        assert!(refusal.starts_with("3 files not viewed"), "{refusal}");
        let approve = |x: &DiffPage| {
            (x.buttons.iter())
                .find(|b| b.button == ReposButton::Approve)
                .map(|b| b.refusal.clone())
        };
        assert_eq!(approve(&list), Some(list.refusal.clone()));
        // One file's hunks, each line numbered old and new, coloured.
        let one = |path: &str| {
            let got = diff_of(&f, &store, Some("api"), Some(path));
            (got.repos[0].files.iter())
                .find(|x| x.path == path)
                .and_then(|x| x.open.clone())
                .expect("file")
        };
        let a = one("a.rs");
        let lines: Vec<HunkLine> = a.hunks.into_iter().flat_map(|h| h.lines).collect();
        let first_added = lines.iter().find(|l| l.mark == Mark::Added).expect("added");
        assert_eq!((first_added.old, first_added.new), (None, Some(1)));
        assert!(first_added.html.contains("c-keyword"), "{first_added:?}");
        let removed = lines.iter().find(|l| l.mark == Mark::Removed).expect("removed");
        assert_eq!((removed.old, removed.new), (Some(1), None));
        // Binary: listed, not shown; past the cap: said, not sent.
        assert_eq!(one("img.png").hunks, []);
        let big = one("big.txt");
        assert_eq!((big.too_big, big.hunks), (true, Vec::new()));
        assert!(big.lines > FILE_LINES);
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[test]
    fn a_file_ticked_by_what_the_diff_gave_reads_viewed() {
        use crate::features::stages::code_review::RepoOf;
        let mut fe = FeatureOf {
            stage: Some(Stage::CodeReview),
            repos: vec![RepoOf {
                name: "api".into(),
                root: "/w/api".into(),
                ..RepoOf::default()
            }],
            ..FeatureOf::default()
        };
        let read = viewed::Read {
            since: crate::git::runner::Since {
                changes: vec![crate::git::Change {
                    path: "a.rs".into(),
                    orig: None,
                    code: 'M',
                }],
                ..Default::default()
            },
            blobs: [("a.rs".to_owned(), "b1".to_owned())].into(),
            ..viewed::Read::default()
        };
        fe.repos[0].take_read("api".into(), Ok(read));
        let own = Review::default();
        let file = |fe: &FeatureOf| diff_page(fe, &own, None).repos[0].files[0].clone();
        let f = file(&fe);
        assert_eq!(f.tick, viewed::Tick::No);
        // What a browser sends back for its tick, as the daemon takes it.
        let ticked = fe.viewed.toggle(&f.key, f.blob.as_deref(), f.dirty);
        assert_eq!(ticked, Ok(true));
        assert_eq!(file(&fe).tick, viewed::Tick::Yes);
        let all = diff_page(&fe, &own, None);
        assert_eq!(all.counts.viewed, 1);
        assert_eq!(all.refusal, None);
    }

    /// The user's own finding on no file is listed with the general
    /// comments, as a desktop's review lists it, in its words.
    #[test]
    fn a_finding_of_the_users_on_no_file_is_a_general_comment_on_the_web() {
        use crate::feature::review_import::{Finding, FindingState};
        use crate::features::stages::code_review::RepoOf;
        let fe = FeatureOf {
            stage: Some(Stage::CodeReview),
            repos: vec![RepoOf {
                name: "api".into(),
                root: "/w/api".into(),
                ..RepoOf::default()
            }],
            findings: vec![Finding {
                id: "u1".into(),
                title: "Name the file in errors".into(),
                state: FindingState::Fixed,
                yours: true,
                ..Finding::default()
            }],
            ..FeatureOf::default()
        };
        let all = diff_page(&fe, &Review::default(), None);
        let got = &all.general_findings;
        assert_eq!(got.len(), 1, "{all:?}");
        assert_eq!(
            (got[0].who.as_str(), got[0].id.as_str(), got[0].text.as_str()),
            ("Your comment", "u1", "Name the file in errors")
        );
    }

    /// A finding on a file the diff doesn't hold is listed under the
    /// desktop's heading, by its repository and place.
    #[test]
    fn a_finding_on_no_line_of_the_diff_is_listed_apart_on_the_web() {
        use crate::feature::review_import::Finding;
        use crate::features::stages::code_review::RepoOf;
        let fe = FeatureOf {
            stage: Some(Stage::CodeReview),
            repos: vec![RepoOf {
                name: "api".into(),
                root: "/w/api".into(),
                ..RepoOf::default()
            }],
            findings: vec![Finding {
                id: "r1-1".into(),
                title: "Gone file".into(),
                repo: "api".into(),
                file: "src/gone.rs".into(),
                line: Some(3),
                ..Finding::default()
            }],
            ..FeatureOf::default()
        };
        let all = diff_page(&fe, &Review::default(), None);
        let got = &all.off_diff;
        assert_eq!(got.len(), 1, "{all:?}");
        assert_eq!(got[0].1.id, "r1-1");
        assert!(got[0].0.starts_with("api \u{203a} src/gone.rs"), "{all:?}");
        assert_eq!(all.general_findings, []);
    }
}
