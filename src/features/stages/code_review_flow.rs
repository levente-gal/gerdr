//! Code review as the flow daemon holds it (ADR 0020): the user's comments
//! on the code, written only by the daemon (`Act::CodeComment`, a desktop's
//! and a browser's alike), the fixes they go to (`Act::CodeReviewFixes`),
//! and the diff a browser reads (`Request::DiffOf`), with the same gate a
//! desktop's Approve asks (`FeatureOf::gate`).

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::code_review::{
    COMMENTS, FEATURE_CLOSED, FeatureOf, NO_OWN_COMMENT, POSTED_LATER, approve_refusal, next_step,
    stage_refusal,
};
use super::doc_review::{DocCommentChange, changed_comments};
use crate::{
    feature::{Feature, Stage, Status, store, viewed},
    git::diff::{FileDiff, LineKind},
    git::repos::review::{self, Comment, Review},
};

/// The most lines of one file's diff sent to a browser: a bigger one is
/// listed, its hunks not sent.
pub const FILE_LINES: usize = 3000;

/// Why a comment names a repository the feature didn't change.
const NOT_ITS_REPO: &str = "That repository isn't one the feature changed";

impl crate::flow::engine::Engine {
    /// Change feature `slug`'s Code review comments (see `DocCommentChange`):
    /// the daemon is the one that writes them, so a desktop and a browser
    /// see the same. Why not, if not.
    pub(crate) fn change_code_comments(
        &mut self,
        project: &str,
        slug: &str,
        change: DocCommentChange,
    ) -> Option<String> {
        let Some(feature) = self.feature(project, slug) else {
            return Some(format!("No feature {slug} in {project}"));
        };
        let path = store::dir(None, project, slug).join(COMMENTS);
        if let Err(why) = write_code_comment(feature, &path, change) {
            return Some(why);
        }
        self.code_comments_changed(project, slug);
        None
    }

    /// Every desktop's open review of feature `slug` takes its Code review
    /// comments in again.
    fn code_comments_changed(&mut self, project: &str, slug: &str) {
        self.out.push(crate::flow::engine::Effect::CodeComments {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// Send feature `slug`'s Code review comments to the Build agent, as a
    /// desktop's review does (`Gerdr::feature_send_back`): to plan their
    /// fixes, or, `unplanned`, to make them from a plan gerdr writes of
    /// them. Sent, they are kept for the round and deleted. Why not, if not;
    /// none too when the flow said why itself, or asked which agent first.
    pub(crate) fn code_review_fixes(
        &mut self,
        project: &str,
        slug: &str,
        unplanned: bool,
    ) -> Option<String> {
        use crate::features::stages::fix::FixStart;
        let Some(f) = self.feature(project, slug).cloned() else {
            return Some(format!("No feature {slug} in {project}"));
        };
        if f.posts_review() {
            return Some(POSTED_LATER.into());
        }
        if let Some(why) = stage_refusal(f.current()) {
            return Some(why);
        }
        let path = store::dir(None, project, slug).join(COMMENTS);
        let own = review::load_file(&path).without_findings();
        if own.is_empty() {
            return Some(NO_OWN_COMMENT.into());
        }
        let names = self.projects.names(&f);
        let branch = f.branch();
        let repo = |root: &Path| f.touched().find(|r| r.worktree == root);
        let order: Vec<PathBuf> = f.touched().map(|r| r.worktree.clone()).collect();
        // Each repository with its branch, as a desktop's review names it.
        let label = |root: &Path| match repo(root) {
            Some(r) => {
                let on = r.branch.clone().unwrap_or_else(|| branch.clone());
                format!("{} \u{b7} {on}", names.label(r))
            }
            None => root.display().to_string(),
        };
        // shortcut: no comment is marked outdated (a desktop checks each
        // against the diff it shows); read the diff here if that bites.
        let text = review::numbered_markdown(&own, &order, label, |_| false);
        let again = Some(FixStart::CodeReview {
            text: text.clone(),
            unplanned,
        });
        let what = "review comments";
        let started = match unplanned {
            true => {
                let mut plan = crate::feature::fix_round::header(
                    &f.title,
                    "Code review's comments, sent to fix with no plan asked for: each is the user's, as written. Read the code each is about before you change it.",
                );
                plan.push_str(&review::plan_items(&own, |root| {
                    repo(root).map(|r| names.label(r))
                }));
                self.fix_input(project, slug, what, &text, again)
                    .is_some_and(|input| {
                        self.start_unplanned_fix_round(
                            project,
                            slug,
                            Stage::CodeReview,
                            what,
                            input,
                            &plan,
                        )
                    })
            }
            false => self.send_to_build(project, slug, Stage::CodeReview, what, text, again),
        };
        if !started {
            return None;
        }
        if let Some(copy) = self.keep_comments(project, slug) {
            let ids = (0..review::load_file(&copy).comments.len())
                .map(review::comment_id)
                .collect();
            let back = crate::feature::fix_round::GiveBack::Comments { copy, ids };
            self.fix_round_gives_back(project, slug, back);
            self.comment_fix_round(project, slug);
        }
        if let Err(err) = review::save_file(&path, &Review::default()) {
            tracing::warn!("deleting {}: {err}", path.display());
            self.show_warning(format!("Couldn't delete the sent comments: {err}"));
        }
        self.code_comments_changed(project, slug);
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
        None
    }
}

/// Make `change` to `feature`'s Code review comments, kept at `path`: why
/// not, if not.
fn write_code_comment(
    feature: &Feature,
    path: &Path,
    change: DocCommentChange,
) -> Result<(), String> {
    if feature.status != Status::Open {
        return Err(FEATURE_CLOSED.into());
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
) -> Value {
    let mut fe = FeatureOf::of(feature, &store.names(feature));
    for (r, of) in feature.touched().zip(fe.repos.iter_mut()) {
        let kept = kept(&fe.viewed, &r.key());
        let read = viewed::read(r, &kept, None).unwrap_or_else(|| Err("Not read".into()));
        of.take_read(r.key(), read);
    }
    let own = review::load_file(&fe.comments).without_findings();
    let only = repo.zip(file);
    let mut out = diff_json(&fe, &own, only);
    out["fresh_fixes"] = feature.fresh_fixes.into();
    out
}

/// The blobs each file of repository `key` was viewed on, by path.
fn kept(viewed: &viewed::Viewed, key: &str) -> BTreeMap<String, String> {
    let prefix = format!("{key}/");
    (viewed.0.iter())
        .filter_map(|(k, blob)| Some((k.strip_prefix(&prefix)?.to_owned(), blob.clone())))
        .collect()
}

/// `fe`, read, as a browser shows it, the user's comments `own`; the hunks
/// of file `only` (a repository's name and the file's path).
pub(crate) fn diff_json(fe: &FeatureOf, own: &Review, only: Option<(&str, &str)>) -> Value {
    let gate = fe.gate(fe.stage, false, true, own.own());
    let counts = fe.counts(own.own());
    let (next, approve) = next_step(&gate, counts.files, counts.changed);
    let diffs: HashMap<PathBuf, (Option<crate::git::diff_read::Seen>, Vec<FileDiff>)> =
        (fe.repos.iter())
            .map(|r| (r.root.clone(), (None, r.files.clone())))
            .collect();
    let findings = findings_of(fe, &diffs);
    let general: Vec<Value> = (own.comments.iter().enumerate())
        .filter(|(_, c)| review::is_general(c))
        .map(|(at, c)| json!({ "at": at, "text": c.text }))
        .collect();
    // The user's own findings on no file, listed with the general comments
    // as a desktop's review lists them.
    let general_findings: Vec<Value> = (findings.iter())
        .filter(|f| review::is_general(&f.at))
        .map(|f| finding_json(f, Value::Null))
        .collect();
    // Findings on a file but on no line of its diff, under one heading as a
    // desktop's review has them, each by its repository and place.
    let off_diff: Vec<Value> = (findings.iter())
        .filter(|f| !review::is_general(&f.at))
        .filter_map(|f| {
            let repo = fe.repos.iter().find(|r| r.root == f.at.root);
            let diff = (repo.into_iter().flat_map(|r| &r.files)).find(|d| d.path == f.at.path);
            if diff.is_some_and(|d| review::locate(d, &f.at).is_some()) {
                return None;
            }
            let mut out = finding_json(f, Value::Null);
            let label = repo.map_or("", |r| r.shown());
            out["place"] = format!("{label} \u{203a} {}", review::place(&f.at)).into();
            Some(out)
        })
        .collect();
    let repos: Vec<Value> = (fe.repos.iter())
        .map(|r| {
            let files: Vec<Value> = (r.since.changes.iter())
                .map(|change| {
                    let path = change.path.as_str();
                    let diff = r.files.iter().find(|f| f.path == path);
                    let on = |c: &&Comment| c.root == r.root && c.path == path;
                    let mine: Vec<(usize, &Comment)> = (own.comments.iter().enumerate())
                        .filter(|(_, c)| on(c))
                        .collect();
                    let theirs: Vec<&Finding> = findings.iter().filter(|f| on(&&f.at)).collect();
                    let tick = match fe.tick(&r.root, path) {
                        viewed::Tick::Yes => "yes",
                        viewed::Tick::No => "no",
                        viewed::Tick::Changed => "changed",
                    };
                    let mut out = json!({
                        "path": path,
                        "orig": change.orig,
                        "code": change.code.to_string(),
                        "key": viewed::key(&r.name, path),
                        "blob": r.blobs.get(path),
                        "dirty": r.dirty.contains(path),
                        "tick": tick,
                        "note": fe.note(&r.root, path),
                        "added": diff.map_or(0, |d| d.added),
                        "removed": diff.map_or(0, |d| d.removed),
                        "binary": diff.is_some_and(binary),
                        "comments": mine.len(),
                        "findings": theirs.len(),
                    });
                    if only == Some((r.name.as_str(), path)) {
                        file_json(&mut out, diff, &mine, &theirs);
                    }
                    out
                })
                .collect();
            json!({
                "name": r.name,
                "label": r.shown(),
                "error": r.error,
                "files": files,
            })
        })
        .collect();
    json!({
        "title": fe.title,
        "state": fe.state,
        "stage": fe.stage.map(Stage::label),
        "refusal": approve_refusal(&gate),
        "next": next,
        "approve": approve,
        "counts": {
            "files": counts.files,
            "viewed": counts.viewed,
            "changed": counts.changed,
            "comments": counts.comments,
        },
        "general": general,
        "general_findings": general_findings,
        "off_diff": off_diff,
        "off_diff_head": crate::git::diff_view::OFF_DIFF,
        "repos": repos,
        "posts": fe.posts,
    })
}

/// A finding as a browser shows it on its line: the comment that places
/// it, and the user's note on it.
struct Finding {
    at: Comment,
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
        let Some(flag) = c.flag.as_ref().filter(|f| !f.sent) else {
            continue;
        };
        // A note comes right before the finding it is on.
        if flag.note {
            note = Some(c.text.clone());
            continue;
        }
        out.push(Finding {
            at: c,
            note: note.take(),
        });
    }
    out
}

/// Finding `f` as a browser shows it, `on` the place in its file's hunks:
/// `who` raised it in a desktop review's words ("AI review", "Your comment").
fn finding_json(f: &Finding, on: Value) -> Value {
    let flag = f.at.flag.as_ref();
    let words = flag.map(|f| crate::feature::review_items::words(f.of));
    let yours = flag.is_some_and(|f| f.yours);
    json!({
        "who": words.map(|w| if yours { w.own_head } else { w.by }),
        "id": flag.map(|f| f.id.clone()),
        "severity": flag.map(|f| f.severity.label()),
        "state": flag.map(|f| f.state),
        "yours": yours,
        "on": on,
        "text": f.at.text,
        "note": f.note,
    })
}

/// Whether `file`'s diff is of a binary file: listed, not shown.
pub(crate) fn binary(file: &FileDiff) -> bool {
    file.notes.iter().any(|n| n == "Binary file")
}

/// Put file `diff`'s hunks on `out`, each line coloured, with the user's
/// comments `mine` (by their place in the review) and the findings
/// `theirs` at the lines they are on: none past `FILE_LINES`.
fn file_json(
    out: &mut Value,
    diff: Option<&FileDiff>,
    mine: &[(usize, &Comment)],
    theirs: &[&Finding],
) {
    let Some(diff) = diff else {
        out["hunks"] = json!([]);
        return;
    };
    out["notes"] = diff.notes.clone().into();
    let lines: usize = diff.hunks.iter().map(|h| h.lines.len()).sum();
    let big = lines > FILE_LINES;
    out["too_big"] = big.into();
    out["lines"] = lines.into();
    let at = |c: &Comment| -> Value {
        match review::locate(diff, c) {
            Some((h, l)) => json!({ "hunk": h, "line": l }),
            None => Value::Null,
        }
    };
    let span = |c: &Comment| {
        (
            c.lines.first().map(|q| q.number),
            c.lines.last().map(|q| q.number),
        )
    };
    out["comments"] = (mine.iter())
        .map(|(n, c)| {
            let (first, last) = span(c);
            json!({
                "at": n,
                "on": at(c),
                "first": first,
                "last": last,
                "lines": !c.lines.is_empty(),
                "quote": c.lines.first().map(|q| q.text.trim()),
                "text": c.text,
            })
        })
        .collect::<Vec<_>>()
        .into();
    out["findings"] = (theirs.iter())
        .map(|f| finding_json(f, at(&f.at)))
        .collect::<Vec<_>>()
        .into();
    if big || binary(diff) {
        out["hunks"] = json!([]);
        return;
    }
    out["hunks"] = hunks_json(diff);
}

/// File `diff`'s hunks as a browser shows them, each line coloured.
pub(crate) fn hunks_json(diff: &FileDiff) -> Value {
    (diff.hunks.iter())
        .map(|h| {
            let lines: Vec<Value> = (h.lines.iter())
                .map(|l| {
                    let kind = match l.kind {
                        LineKind::Added => "a",
                        LineKind::Removed => "r",
                        LineKind::Context => "c",
                    };
                    json!({
                        "k": kind,
                        "o": (l.kind != LineKind::Added).then_some(l.old),
                        "n": (l.kind != LineKind::Removed).then_some(l.number),
                        // The line as a comment quotes it.
                        "number": l.number,
                        "t": l.text,
                        "h": crate::text::markdown_html::spans_html(&l.text, &l.syntax),
                    })
                })
                .collect();
            json!({ "context": h.context, "lines": lines })
        })
        .collect::<Vec<_>>()
        .into()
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
    use crate::{
        feature::Repo,
        git::runner::{self, Reach},
    };

    /// A temporary folder for test `name`, empty.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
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
        let at = Stage::ALL
            .iter()
            .position(|s| *s == Stage::CodeReview)
            .expect("stage");
        let f = Feature {
            repos: feature(&api).repos,
            ..crate::features::fixtures::feature("f", Vec::new(), at)
        };
        let store = crate::projects::Store::default();
        let list = diff_of(&f, &store, None, None);
        let files = list["repos"][0]["files"].as_array().expect("files").clone();
        let paths: Vec<&str> = files.iter().filter_map(|f| f["path"].as_str()).collect();
        assert_eq!(paths, ["a.rs", "big.txt", "img.png"], "{list}");
        // The list alone has no hunks.
        assert!(files.iter().all(|f| f.get("hunks").is_none()));
        let png = &files[2];
        assert_eq!(
            (png["binary"].as_bool(), png["key"].as_str()),
            (Some(true), Some("api/img.png"))
        );
        assert_eq!(list["counts"]["files"], 3);
        assert_eq!(list["counts"]["viewed"], 0);
        // Not all viewed: the gate says so, as a desktop's does.
        let refusal = list["refusal"].as_str().unwrap_or_default();
        assert!(refusal.starts_with("3 files not viewed"), "{refusal}");
        assert_eq!(list["approve"], false);
        // One file's hunks, each line numbered old and new, coloured.
        let one = |path: &str| {
            let got = diff_of(&f, &store, Some("api"), Some(path));
            got["repos"][0]["files"]
                .as_array()
                .expect("files")
                .iter()
                .find(|x| x["path"] == path)
                .cloned()
                .expect("file")
        };
        let a = one("a.rs");
        let lines = a["hunks"]
            .as_array()
            .expect("hunks")
            .iter()
            .flat_map(|h| h["lines"].as_array().cloned().unwrap_or_default())
            .collect::<Vec<_>>();
        let first_added = lines.iter().find(|l| l["k"] == "a").expect("added");
        assert_eq!(
            (first_added["o"].clone(), first_added["n"].clone()),
            (Value::Null, json!(1))
        );
        assert!(
            first_added["h"]
                .as_str()
                .unwrap_or_default()
                .contains("c-keyword"),
            "{first_added}"
        );
        let removed = lines.iter().find(|l| l["k"] == "r").expect("removed");
        assert_eq!(
            (removed["o"].clone(), removed["n"].clone()),
            (json!(1), Value::Null)
        );
        // Binary: listed, not shown; past the cap: said, not sent.
        assert_eq!(one("img.png")["hunks"], json!([]));
        let big = one("big.txt");
        assert_eq!(
            (big["too_big"].as_bool(), big["hunks"].clone()),
            (Some(true), json!([]))
        );
        assert!(big["lines"].as_u64().unwrap_or(0) as usize > FILE_LINES);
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
        let file = |fe: &FeatureOf| diff_json(fe, &own, None)["repos"][0]["files"][0].clone();
        let f = file(&fe);
        assert_eq!(f["tick"], "no");
        // What a browser sends back for its tick, as the daemon takes it.
        let key = f["key"].as_str().expect("key");
        let ticked = fe
            .viewed
            .toggle(key, f["blob"].as_str(), f["dirty"] == true);
        assert_eq!(ticked, Ok(true));
        assert_eq!(file(&fe)["tick"], "yes");
        let all = diff_json(&fe, &own, None);
        assert_eq!(
            (all["counts"]["viewed"].clone(), all["approve"].clone()),
            (json!(1), json!(true))
        );
        assert_eq!(all["refusal"], Value::Null);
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
        let all = diff_json(&fe, &Review::default(), None);
        let got = &all["general_findings"];
        assert_eq!(got.as_array().map(Vec::len), Some(1), "{all}");
        assert_eq!(
            (
                got[0]["who"].clone(),
                got[0]["id"].clone(),
                got[0]["text"].clone()
            ),
            (
                json!("Your comment"),
                json!("u1"),
                json!("Name the file in errors")
            )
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
        let all = diff_json(&fe, &Review::default(), None);
        assert_eq!(all["off_diff_head"], "Findings not on a line of the diff");
        let got = &all["off_diff"];
        assert_eq!(got.as_array().map(Vec::len), Some(1), "{all}");
        assert_eq!(got[0]["id"], "r1-1");
        assert!(
            got[0]["place"]
                .as_str()
                .is_some_and(|p| p.starts_with("api \u{203a} src/gone.rs")),
            "{all}"
        );
        assert_eq!(all["general_findings"], json!([]));
    }
}
