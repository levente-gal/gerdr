//! Review comments on the repositories panel's diff, for an AI agent: each
//! on a run of a file's diff lines, kept with a copy of those lines, so it
//! finds them again as the diff changes under it (and says so when it
//! can't). The panel copies them all as one Markdown text to paste into an
//! agent. Kept per project in `~/.local/share/gerdr/reviews/<id>.json`,
//! written atomically (see `projects::write_atomic`); a file that can't be
//! read reads as empty, and is set aside. Those on worktrees' diffs (see
//! `worktree_diff`) are kept by worktree in `reviews/worktrees.json`, and
//! dropped once the worktree is gone, on another branch, left alone for
//! `WORKTREE_DAYS`, or past the `WORKTREE_MOST` saved last.

use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::git::diff::{FileDiff, LineKind};

/// The file's format version.
pub const VERSION: u32 = 1;

/// How long a worktree's review is kept after it was last saved.
pub const WORKTREE_DAYS: u64 = 30;
/// How many worktrees' reviews are kept at most: those saved last.
pub const WORKTREE_MOST: usize = 50;

/// A diff line as a comment quotes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quoted {
    pub kind: LineKind,
    /// `diff::Line::number`.
    pub number: usize,
    pub text: String,
}

impl Quoted {
    pub fn of(line: &crate::git::diff::Line) -> Quoted {
        Quoted {
            kind: line.kind,
            number: line.number,
            text: line.text.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// The repository's top folder.
    pub root: PathBuf,
    /// From `root`.
    pub path: String,
    /// The lines it is on, as they were when it was written; none for a
    /// comment on the whole file.
    pub lines: Vec<Quoted>,
    /// What it says; lines broken with `\n`.
    pub text: String,
    /// Which of a file's tab's panes it was written in: in Split, each pane
    /// shows its own comments whole and the other's as a dim dot.
    #[serde(default, skip_serializing_if = "MadeIn::is_source")]
    pub made_in: MadeIn,
    /// An AI review finding shown as a comment (see `feature_diff`): not
    /// the user's, never saved or copied, decided with its own keys.
    #[serde(skip)]
    pub flag: Option<Flag>,
}

/// The pane of a file's tab a comment was written in (`Comment::made_in`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MadeIn {
    /// The review of its text, or anywhere but a file's tab.
    #[default]
    Source,
    /// The file's rendered page.
    Preview,
}

impl MadeIn {
    pub fn is_source(&self) -> bool {
        *self == MadeIn::Source
    }
}

/// What makes a comment an AI review finding (`Comment::flag`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flag {
    /// `Finding::id`.
    pub id: String,
    pub severity: crate::feature::review_import::Severity,
    pub state: crate::feature::review_import::FindingState,
    /// Sent to Build and its fix made (`Finding::fix_made`).
    pub made: bool,
    /// The user wrote it, on the stage's page or in the diff: it has no
    /// severity, and is theirs to edit or drop.
    pub yours: bool,
    /// It is the user's comment on finding `id`, the comment right before
    /// it in the review: shown inside that finding's card, written in the
    /// diff's editor, kept in `Finding::note`. `severity` and `state` are the
    /// finding's.
    pub note: bool,
    /// It isn't a finding but a comment of the user's that went to Build: to
    /// see, not to decide or change. Its id is what the agent has it by.
    pub sent: bool,
    /// Which stage's item it is: AI review's finding, or Plan review's
    /// suggestion flagged in the plan. Its words come from it
    /// (`review_items::words`), and its signals carry it.
    pub of: crate::feature::review_items::ItemOf,
    /// It can't be decided or changed now, and this says why (the final plan
    /// is being written, the stage is done); none when it can.
    pub frozen: Option<&'static str>,
    /// It is a question with no answer yet (`Suggestion::unanswered`): `f`
    /// can't accept it, `c` writes the answer first.
    pub unanswered: bool,
    /// It is a question (`plan_review::Kind::Question`): the user's note on
    /// it is their answer, and says so.
    pub question: bool,
    /// Its review posts to GitHub (`Feature::posts_review`): wanting it
    /// comments, in those words (`review_items::words_in`).
    pub pr: bool,
    /// Sent, its fix plan is still made or waits for the user: it says "in
    /// fix plan", not "being fixed" (`review_import::sent_word`).
    pub planning: bool,
    /// A comment that went to Build, its fix made: the commit its round
    /// ended at, short, so its head says where the fix is ("fix made in
    /// 1a2b3c4") though the line it is on didn't change.
    pub fixed_in: Option<String>,
}

/// A project's review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    pub version: u32,
    pub comments: Vec<Comment>,
}

impl Default for Review {
    fn default() -> Self {
        Review {
            version: VERSION,
            comments: Vec::new(),
        }
    }
}

/// Whether `comment` is on no line and no file: on the change as a whole.
pub fn is_general(comment: &Comment) -> bool {
    comment.path.is_empty() && comment.lines.is_empty()
}

impl Review {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty()
    }

    /// How many of its comments are the user's: not findings.
    pub fn own(&self) -> usize {
        self.comments.iter().filter(|c| c.flag.is_none()).count()
    }

    /// It without the findings: what is saved and sent.
    pub fn without_findings(&self) -> Review {
        Review {
            version: self.version,
            comments: (self.comments.iter())
                .filter(|c| c.flag.is_none())
                .cloned()
                .collect(),
        }
    }
}

/// Where in `file` the last line `comment` is on is now, by hunk and line:
/// the same line where it was, else the same line nearest it; `None` when
/// it is gone.
pub fn locate(file: &FileDiff, comment: &Comment) -> Option<(usize, usize)> {
    find(file, comment.lines.last()?)
}

/// Where in `file` line `quoted` is now, as `locate` finds it.
pub fn find(file: &FileDiff, quoted: &Quoted) -> Option<(usize, usize)> {
    let last = quoted;
    let same = |l: &crate::git::diff::Line| l.kind == last.kind && l.text == last.text;
    let all = file.hunks.iter().enumerate().flat_map(|(h, hunk)| {
        hunk.lines
            .iter()
            .enumerate()
            .map(move |(l, line)| (h, l, line))
    });
    all.filter(|(_, _, line)| same(line))
        .min_by_key(|(_, _, line)| line.number.abs_diff(last.number))
        .map(|(h, l, _)| (h, l))
}

/// The line `n` of `file` as it is now, when its diff shows it: not a
/// removed one.
pub fn line_at(file: &FileDiff, n: usize) -> Option<&crate::git::diff::Line> {
    let mut lines = file.hunks.iter().flat_map(|h| &h.lines);
    lines.find(|l| l.number == n && l.kind != LineKind::Removed)
}

/// `text` broken into rows of at most `cols` characters, as byte ranges:
/// at its line breaks (left out of the rows), and where a line is longer,
/// after the last space that fits, else within the word. Always a row,
/// empty for no text.
pub fn wrap(text: &str, cols: usize) -> Vec<std::ops::Range<usize>> {
    let cols = cols.max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        let mut from = start;
        loop {
            let rest = &text[from..end];
            let Some((cut, _)) = rest.char_indices().nth(cols) else {
                rows.push(from..end);
                break;
            };
            // After the last space that fits, else at the edge.
            let at = rest[..cut]
                .char_indices()
                .rev()
                .find(|(_, c)| *c == ' ')
                .map_or(cut, |(i, _)| i + 1);
            let at = if at == 0 { cut } else { at };
            rows.push(from..from + at);
            from += at;
        }
        start = end + 1;
    }
    rows
}

/// The lines `comment` is on, as `path:12` or `path:12-14`.
pub fn place(comment: &Comment) -> String {
    let numbers = comment.lines.iter().map(|q| q.number);
    let (from, to) = (numbers.clone().min(), numbers.max());
    match (from, to) {
        (Some(from), Some(to)) if from != to => format!("{}:{from}-{to}", comment.path),
        (Some(from), _) => format!("{}:{from}", comment.path),
        _ => comment.path.clone(),
    }
}

/// `review` as Markdown for an agent: per repository (named by `label`,
/// with its folder) its files' comments, each with the lines it is on as
/// a diff. Those whose lines `outdated` says are gone say so. The
/// repositories come in `order`'s order, then any others; the comments by
/// path and line.
pub fn markdown(
    review: &Review,
    order: &[PathBuf],
    label: impl Fn(&Path) -> String,
    outdated: impl Fn(&Comment) -> bool,
) -> String {
    write_markdown(review, order, label, outdated, false)
}

/// `markdown` with each comment headed by its id (`comment_id`): what goes to
/// a feature's Build agent, whose plan must then speak of each. None says the
/// code changed since: the agent reads the code as it is.
pub fn numbered_markdown(
    review: &Review,
    order: &[PathBuf],
    label: impl Fn(&Path) -> String,
) -> String {
    write_markdown(review, order, label, |_| false, true)
}

/// The id of the comment at `at` among those of a review sent to Build, the
/// findings not counted. Each round's start again from C1.
pub fn comment_id(at: usize) -> String {
    format!("C{}", at + 1)
}

fn write_markdown(
    review: &Review,
    order: &[PathBuf],
    label: impl Fn(&Path) -> String,
    outdated: impl Fn(&Comment) -> bool,
    numbered: bool,
) -> String {
    let mut by_root: BTreeMap<(usize, &Path), Vec<(usize, &Comment)>> = BTreeMap::new();
    // Findings aren't the user's: never copied.
    let own = review.comments.iter().filter(|c| c.flag.is_none());
    for (at, c) in own.enumerate() {
        let rank = order
            .iter()
            .position(|r| *r == c.root)
            .unwrap_or(order.len());
        by_root.entry((rank, &c.root)).or_default().push((at, c));
    }
    let n = review.own();
    let mut out = format!(
        "Review comments on uncommitted changes ({n} comment{}). \
         Each quotes the diff lines it is about; address each one.\n",
        if n == 1 { "" } else { "s" }
    );
    for ((_, root), mut comments) in by_root {
        comments.sort_by_key(|(_, c)| (&c.path, c.lines.first().map(|q| q.number)));
        out.push_str(&format!("\n## {} ({})\n", label(root), root.display()));
        for (at, c) in comments {
            let stale = if outdated(c) {
                " (the code changed since)"
            } else {
                ""
            };
            let id = match numbered {
                true => format!("{}: ", comment_id(at)),
                false => String::new(),
            };
            if is_general(c) {
                out.push_str(&format!("\n### {id}General comment{stale}\n\n"));
            // On the whole file: no lines to quote.
            } else if c.lines.is_empty() {
                out.push_str(&format!(
                    "\n### {id}`{}` (the whole file){stale}\n\n",
                    place(c)
                ));
            } else {
                out.push_str(&format!("\n### {id}`{}`{stale}\n\n", place(c)));
                out.push_str(&quote(c));
            }
            out.push_str(c.text.trim_end());
            out.push('\n');
        }
    }
    out
}

/// The diff lines `c` is about, fenced, and a blank line after.
fn quote(c: &Comment) -> String {
    let mut out = "```diff\n".to_owned();
    for q in &c.lines {
        let sign = match q.kind {
            LineKind::Added => '+',
            LineKind::Removed => '-',
            LineKind::Context => ' ',
        };
        out.push_str(&format!("{sign}{}\n", q.text));
    }
    out.push_str("```\n\n");
    out
}

/// `review`'s own comments as the fixes of a plan gerdr writes itself, one
/// `### C1: place` each (`comment_id`, as `numbered_markdown` counts them),
/// with the lines it is about and its words as written; `label` names the
/// repository of a root, said when there are many.
pub fn plan_items(review: &Review, label: impl Fn(&Path) -> Option<String>) -> String {
    let own: Vec<&Comment> = review
        .comments
        .iter()
        .filter(|c| c.flag.is_none())
        .collect();
    let many = own.iter().any(|c| c.root != own[0].root);
    let mut out = String::new();
    for (at, c) in own.iter().enumerate() {
        let place = match (is_general(c), c.lines.is_empty()) {
            (true, _) => "General comment".to_owned(),
            (false, true) => format!("`{}` (the whole file)", place(c)),
            (false, false) => format!("`{}`", place(c)),
        };
        out.push_str(&format!("\n### {}: {place}\n\n", comment_id(at)));
        if let Some(repo) = label(&c.root).filter(|_| many) {
            out.push_str(&format!("- Repository: {repo}\n\n"));
        }
        if !c.lines.is_empty() {
            out.push_str(&quote(c));
        }
        out.push_str(&crate::feature::review_import::no_headings(
            c.text.trim_end(),
        ));
        out.push('\n');
    }
    out
}

/// `review`'s comments on document `name` (a feature stage's `brief.md`
/// or `plan.md`, held as all added lines) as Markdown for the agent that
/// wrote it: each quotes its lines as they are in the file, in a fence
/// longer than any run of backticks in them. Those whose lines `outdated`
/// says are gone say so. By line.
pub fn doc_markdown(review: &Review, name: &str, outdated: impl Fn(&Comment) -> bool) -> String {
    let mut comments: Vec<&Comment> = review.comments.iter().collect();
    comments.sort_by_key(|c| c.lines.first().map(|q| q.number));
    let n = comments.len();
    let mut out = format!(
        "Review comments on {name} ({n} comment{}). \
         Each quotes the lines it is about; address each one and write it again.\n",
        if n == 1 { "" } else { "s" }
    );
    for c in comments {
        let stale = match outdated(c) {
            true => " (the file changed since)",
            false => "",
        };
        if c.lines.is_empty() {
            out.push_str(&format!("\n### `{}` (the whole file){stale}\n\n", place(c)));
        } else {
            let fence = fence(c.lines.iter().map(|q| q.text.as_str()));
            out.push_str(&format!("\n### `{}`{stale}\n\n{fence}\n", place(c)));
            for q in &c.lines {
                out.push_str(&q.text);
                out.push('\n');
            }
            out.push_str(&format!("{fence}\n\n"));
        }
        out.push_str(c.text.trim_end());
        out.push('\n');
    }
    out
}

/// A code fence longer than any run of backticks in `lines`: three at
/// least.
fn fence<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let longest = lines
        .flat_map(|line| line.split(|c| c != '`').map(str::len))
        .max()
        .unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

/// The review kept in the file at `path`; empty when there is none or it
/// can't be read (then set aside, as `load` does).
pub fn load_file(path: &Path) -> Review {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Review::default(),
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            crate::projects::set_aside(path);
            return Review::default();
        }
    };
    serde_json::from_slice(&raw).unwrap_or_else(|err| {
        tracing::warn!("reading {}: {err}", path.display());
        crate::projects::set_aside(path);
        Review::default()
    })
}

/// Save `review` to the file at `path`, atomically; an empty one removes
/// the file.
pub fn save_file(path: &Path, review: &Review) -> std::io::Result<()> {
    if review.is_empty() {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    let bytes = serde_json::to_vec_pretty(review).map_err(std::io::Error::other)?;
    crate::projects::write_atomic(path, &bytes)
}

/// Project `project`'s file under `root` (`None`: gerdr's data folder,
/// `projects::data_dir`).
pub fn file(root: Option<&Path>, project: &str) -> PathBuf {
    let root = root.map_or_else(crate::projects::data_dir, Path::to_path_buf);
    root.join("reviews").join(format!("{project}.json"))
}

/// Project `project`'s review, as saved under `root`; empty when there is
/// none or it can't be read. One that can't be read is set aside as
/// `<id>.json.bad-<unix time>`, so the next save doesn't lose it.
pub fn load(root: Option<&Path>, project: &str) -> Review {
    let path = file(root, project);
    let raw = match std::fs::read(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Review::default(),
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            crate::projects::set_aside(&path);
            return Review::default();
        }
    };
    serde_json::from_slice(&raw).unwrap_or_else(|err| {
        tracing::warn!("reading {}: {err}", path.display());
        crate::projects::set_aside(&path);
        Review::default()
    })
}

/// Save project `project`'s review under `root`, atomically; an empty one
/// removes the file.
pub fn save(root: Option<&Path>, project: &str, review: &Review) -> std::io::Result<()> {
    let path = file(root, project);
    if review.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    let bytes = serde_json::to_vec_pretty(review).map_err(std::io::Error::other)?;
    crate::projects::write_atomic(&path, &bytes)
}

/// The reviews written on worktrees' diffs, by worktree folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktrees {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub worktrees: BTreeMap<PathBuf, Kept>,
}

impl Default for Worktrees {
    fn default() -> Self {
        Worktrees {
            version: VERSION,
            worktrees: BTreeMap::new(),
        }
    }
}

/// A worktree's review, with the branch it was on and when it was saved
/// (seconds since the Unix epoch).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub branch: Option<String>,
    pub saved: u64,
    pub review: Review,
}

impl Worktrees {
    /// The review of the worktree at `path`, on `branch`: none kept for
    /// another branch (the folder used again for another worktree).
    pub fn get(&self, path: &Path, branch: Option<&str>) -> Review {
        match self.worktrees.get(path) {
            Some(kept) if kept.branch.as_deref() == branch => kept.review.clone(),
            _ => Review::default(),
        }
    }

    /// Keep `review` for the worktree at `path`, on `branch`, saved at
    /// `now`; an empty one drops what was kept.
    pub fn put(&mut self, path: &Path, branch: Option<&str>, review: &Review, now: u64) {
        if review.is_empty() {
            self.worktrees.remove(path);
            return;
        }
        let kept = Kept {
            branch: branch.map(str::to_owned),
            saved: now,
            review: review.clone(),
        };
        self.worktrees.insert(path.to_path_buf(), kept);
    }

    /// Drop the review of the worktree at `path`, deleted; whether there
    /// was one.
    pub fn forget(&mut self, path: &Path) -> bool {
        self.worktrees.remove(path).is_some()
    }

    /// Drop the reviews of worktrees no longer there (by `exists`), those
    /// saved more than `WORKTREE_DAYS` before `now`, and past the
    /// `WORKTREE_MOST` saved last; whether any went.
    pub fn prune(&mut self, now: u64, exists: impl Fn(&Path) -> bool) -> bool {
        let before = self.worktrees.len();
        let oldest = now.saturating_sub(WORKTREE_DAYS * 24 * 60 * 60);
        self.worktrees
            .retain(|path, kept| kept.saved >= oldest && !kept.review.is_empty() && exists(path));
        if self.worktrees.len() > WORKTREE_MOST {
            let mut by_age: Vec<(u64, PathBuf)> = (self.worktrees.iter())
                .map(|(path, kept)| (kept.saved, path.clone()))
                .collect();
            by_age.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (_, path) in by_age.into_iter().skip(WORKTREE_MOST) {
                self.worktrees.remove(&path);
            }
        }
        self.worktrees.len() != before
    }
}

/// Where the worktrees' reviews are kept, under `root` (gerdr's data
/// folder by default).
pub fn worktrees_file(root: Option<&Path>) -> PathBuf {
    let root = root.map_or_else(crate::projects::data_dir, Path::to_path_buf);
    root.join("reviews").join("worktrees.json")
}

/// The worktrees' reviews, as saved under `root`; none when there are
/// none or they can't be read (then set aside, as `load` does).
pub fn load_worktrees(root: Option<&Path>) -> Worktrees {
    let path = worktrees_file(root);
    let raw = match std::fs::read(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Worktrees::default(),
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            crate::projects::set_aside(&path);
            return Worktrees::default();
        }
    };
    serde_json::from_slice(&raw).unwrap_or_else(|err| {
        tracing::warn!("reading {}: {err}", path.display());
        crate::projects::set_aside(&path);
        Worktrees::default()
    })
}

/// Save the worktrees' reviews under `root`; with none, the file goes.
pub fn save_worktrees(root: Option<&Path>, reviews: &Worktrees) -> std::io::Result<()> {
    let path = worktrees_file(root);
    if reviews.worktrees.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    let bytes = serde_json::to_vec_pretty(reviews).map_err(std::io::Error::other)?;
    crate::projects::write_atomic(&path, &bytes)
}

/// What a client asks of the review files the flow daemon keeps
/// (ADR 0026): the repositories panel's, by project, and the worktrees'
/// diffs'.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Project `project`'s review.
    Project { project: String },
    /// Keep `review` as project `project`'s.
    KeepProject { project: String, review: Review },
    /// The review of the worktree at `path`, on `branch`.
    Worktree {
        path: PathBuf,
        branch: Option<String>,
    },
    /// Keep `review` for the worktree at `path`, on `branch`.
    KeepWorktree {
        path: PathBuf,
        branch: Option<String>,
        review: Review,
    },
    /// Drop the reviews of the worktrees at `paths`, deleted.
    ForgetWorktrees { paths: Vec<PathBuf> },
}

/// Answer `ask` with the files under `root` (gerdr's data folder by
/// default), at `now`: the review asked for, empty for a keep. The
/// worktrees' reviews of worktrees gone, on another branch or too old are
/// dropped on the way.
pub fn answer(root: Option<&Path>, ask: Ask, now: u64) -> Result<Review, String> {
    let saved = |reviews: &Worktrees| {
        save_worktrees(root, reviews).map_err(|err| format!("saving the worktrees' reviews: {err}"))
    };
    match ask {
        Ask::Project { project } => Ok(load(root, &project)),
        Ask::KeepProject { project, review } => save(root, &project, &review)
            .map(|()| Review::default())
            .map_err(|err| format!("saving the review: {err}")),
        Ask::Worktree { path, branch } => {
            let mut reviews = load_worktrees(root);
            if reviews.prune(now, Path::is_dir)
                && let Err(err) = saved(&reviews)
            {
                tracing::warn!("{err}");
            }
            Ok(reviews.get(&path, branch.as_deref()))
        }
        Ask::KeepWorktree {
            path,
            branch,
            review,
        } => {
            let mut reviews = load_worktrees(root);
            reviews.put(&path, branch.as_deref(), &review, now);
            reviews.prune(now, Path::is_dir);
            saved(&reviews).map(|()| Review::default())
        }
        Ask::ForgetWorktrees { paths } => {
            let mut reviews = load_worktrees(root);
            let mut gone = false;
            for path in &paths {
                gone |= reviews.forget(path);
            }
            if gone {
                saved(&reviews)?;
            }
            Ok(Review::default())
        }
    }
}

#[cfg(test)]
mod numbered_tests {
    use super::*;

    #[test]
    fn numbered_comments_go_by_their_place_in_the_saved_list() {
        let comment = |path: &str, text: &str| Comment {
            root: "/w/api".into(),
            path: path.into(),
            text: text.into(),
            ..Comment::default()
        };
        let review = Review {
            comments: vec![
                comment("z.rs", "Second in the file, first saved"),
                // A finding takes no number.
                Comment {
                    flag: Some(Flag::default()),
                    ..comment("f.rs", "A finding")
                },
                comment("a.rs", "First in the file, second saved"),
                comment("", "On the whole change"),
            ],
            ..Review::default()
        };
        let text = numbered_markdown(&review, &[], |_| "api".into());
        assert!(text.contains("### C1: `z.rs` (the whole file)"), "{text}");
        assert!(text.contains("### C2: `a.rs` (the whole file)"), "{text}");
        assert!(text.contains("### C3: General comment"), "{text}");
        assert!(!text.contains("A finding"), "{text}");
        // What is only copied has none.
        let plain = markdown(&review, &[], |_| "api".into(), |_| false);
        assert!(!plain.contains("C1"), "{plain}");
        // A plan gerdr writes has one fix each, by the same ids, as written.
        let mut review = review;
        review.comments[0].text = "Rename it\n## Not a section".into();
        let plan = format!("## Fixes\n{}", plan_items(&review, |_| Some("api".into())));
        assert_eq!(
            crate::feature::fix_round::items(&plan, &[]),
            [
                "C1: `z.rs` (the whole file)",
                "C2: `a.rs` (the whole file)",
                "C3: General comment"
            ]
        );
        assert!(plan.contains("Rename it\n\\## Not a section"), "{plan}");
        // One repository: not named.
        assert!(!plan.contains("Repository"), "{plan}");
        review.comments[3].root = "/w/web".into();
        let plan = plan_items(&review, |r| Some(r.display().to_string()));
        assert!(plan.contains("- Repository: /w/web"), "{plan}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_saved_before_made_in_reads_as_written_in_the_source() {
        let old = r#"{"root":"/r","path":"a.md","lines":[],"text":"why"}"#;
        let c: Comment = serde_json::from_str(old).unwrap();
        assert_eq!(c.made_in, MadeIn::Source);
        // Written in the source, it saves as before: no new field.
        assert_eq!(serde_json::to_string(&c).unwrap(), old);
        let page = Comment {
            made_in: MadeIn::Preview,
            ..c
        };
        let back: Comment = serde_json::from_str(&serde_json::to_string(&page).unwrap()).unwrap();
        assert_eq!(back.made_in, MadeIn::Preview);
    }
    use crate::git::diff::{Hunk, Line};

    fn line(kind: LineKind, number: usize, text: &str) -> Line {
        Line {
            kind,
            text: text.into(),
            raw: None,
            number,
            old: number,
            words: Vec::new(),
            syntax: Vec::new(),
        }
    }

    fn file_of(lines: Vec<Line>) -> FileDiff {
        FileDiff {
            path: "src/a.rs".into(),
            code: 'M',
            hunks: vec![Hunk {
                context: String::new(),
                lines,
                ..Hunk::default()
            }],
            ..FileDiff::default()
        }
    }

    fn comment(lines: &[Line], text: &str) -> Comment {
        Comment {
            root: "/r/api".into(),
            path: "src/a.rs".into(),
            lines: lines.iter().map(Quoted::of).collect(),
            text: text.into(),
            made_in: Default::default(),
            flag: None,
        }
    }

    #[test]
    fn a_line_is_found_by_its_number_never_a_removed_one() {
        let file = FileDiff {
            hunks: vec![Hunk {
                lines: vec![
                    line(LineKind::Removed, 4, "old"),
                    line(LineKind::Added, 4, "new"),
                    line(LineKind::Removed, 9, "gone"),
                ],
                ..Hunk::default()
            }],
            ..FileDiff::default()
        };
        assert_eq!(line_at(&file, 4).map(|l| l.text.as_str()), Some("new"));
        assert_eq!(line_at(&file, 9), None);
        assert_eq!(line_at(&file, 5), None);
    }

    #[test]
    fn a_comment_finds_its_line_where_it_was_moved_or_not_at_all() {
        let ctx = line(LineKind::Context, 3, "fn a() {");
        let added = line(LineKind::Added, 4, "    b();");
        let c = comment(&[ctx.clone(), added.clone()], "why b?");
        let file = file_of(vec![ctx.clone(), added.clone()]);
        assert_eq!(locate(&file, &c), Some((0, 1)));
        // Lines added above move it down; the same text elsewhere is
        // farther off.
        let moved = line(LineKind::Added, 9, "    b();");
        let far = line(LineKind::Added, 40, "    b();");
        let file = file_of(vec![far, line(LineKind::Context, 8, "fn a() {"), moved]);
        assert_eq!(locate(&file, &c), Some((0, 2)));
        // Changed, or no longer added, it is gone.
        let file = file_of(vec![line(LineKind::Context, 4, "    b();")]);
        assert_eq!(locate(&file, &c), None);
    }

    #[test]
    fn copies_as_markdown_by_repository_and_file() {
        let a = line(LineKind::Removed, 7, "old();");
        let b = line(LineKind::Added, 7, "new();");
        let mut first = comment(&[a, b], "Is new right here?\nCheck callers.");
        first.path = "src/z.rs".into();
        let second = comment(&[line(LineKind::Context, 2, "use x;")], "unused");
        let review = Review {
            comments: vec![first, second],
            ..Review::default()
        };
        let text = markdown(&review, &[], |_| "api".into(), |c| c.text == "unused");
        assert_eq!(
            text,
            "Review comments on uncommitted changes (2 comments). \
             Each quotes the diff lines it is about; address each one.\n\
             \n## api (/r/api)\n\
             \n### `src/a.rs:2` (the code changed since)\n\n```diff\n use x;\n```\n\nunused\n\
             \n### `src/z.rs:7`\n\n```diff\n-old();\n+new();\n```\n\n\
             Is new right here?\nCheck callers.\n"
        );
    }

    #[test]
    fn copies_a_documents_comments_for_the_agent_that_wrote_it() {
        let mut first = comment(
            &[
                line(LineKind::Added, 3, "## Outcome"),
                line(LineKind::Added, 4, "```sh"),
            ],
            "Say who it is for.",
        );
        first.path = "brief.md".into();
        let mut second = comment(&[], "Too long overall");
        second.path = "brief.md".into();
        let mut third = comment(&[line(LineKind::Added, 1, "# Title")], "gone");
        third.path = "brief.md".into();
        let review = Review {
            comments: vec![first, second, third],
            ..Review::default()
        };
        let text = doc_markdown(&review, "brief.md", |c| c.text == "gone");
        assert_eq!(
            text,
            "Review comments on brief.md (3 comments). \
             Each quotes the lines it is about; address each one and write it again.\n\
             \n### `brief.md` (the whole file)\n\nToo long overall\n\
             \n### `brief.md:1` (the file changed since)\n\n```\n# Title\n```\n\ngone\n\
             \n### `brief.md:3-4`\n\n````\n## Outcome\n```sh\n````\n\nSay who it is for.\n"
        );
    }

    #[test]
    fn a_review_saves_to_and_loads_from_its_own_file() {
        let dir = std::env::temp_dir().join(format!("gerdr-doc-review-{}", std::process::id()));
        let path = dir.join("discover-comments.json");
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        assert!(load_file(&path).is_empty());
        save_file(&path, &review).unwrap();
        assert_eq!(load_file(&path), review);
        save_file(&path, &Review::default()).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wraps_at_line_breaks_then_spaces_then_anywhere() {
        let rows = |text: &str, cols| -> Vec<String> {
            wrap(text, cols)
                .into_iter()
                .map(|r| text[r].to_owned())
                .collect()
        };
        assert_eq!(rows("", 10), [""]);
        assert_eq!(rows("ab\n\ncd", 10), ["ab", "", "cd"]);
        assert_eq!(rows("one two three", 8), ["one two ", "three"]);
        assert_eq!(rows("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows("éé éé", 3), ["éé ", "éé"]);
    }

    #[test]
    fn saves_and_loads_and_an_empty_one_removes_its_file() {
        let dir = std::env::temp_dir().join(format!("gerdr-review-{}", std::process::id()));
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        save(Some(&dir), "web", &review).unwrap();
        assert_eq!(load(Some(&dir), "web"), review);
        save(Some(&dir), "web", &Review::default()).unwrap();
        assert!(!file(Some(&dir), "web").exists());
        assert_eq!(load(Some(&dir), "web"), Review::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn worktrees_keep_their_review_on_their_branch() {
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        let wt = Path::new("/r/.wt/x");
        let mut reviews = Worktrees::default();
        reviews.put(wt, Some("feat/x"), &review, 100);
        assert_eq!(reviews.get(wt, Some("feat/x")), review);
        // The folder used again for another branch: not its comments.
        assert!(reviews.get(wt, Some("feat/y")).is_empty());
        assert!(reviews.get(Path::new("/r/.wt/z"), None).is_empty());
        // Emptied, or deleted, it is dropped.
        reviews.put(wt, Some("feat/x"), &Review::default(), 200);
        assert!(reviews.worktrees.is_empty());
        reviews.put(wt, Some("feat/x"), &review, 200);
        assert!(reviews.forget(wt));
        assert!(!reviews.forget(wt));
    }

    #[test]
    fn worktree_reviews_gone_old_or_too_many_are_pruned() {
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        let day = 24 * 60 * 60;
        let now = 100 * day;
        let mut reviews = Worktrees::default();
        reviews.put(Path::new("/gone"), None, &review, now);
        reviews.put(
            Path::new("/old"),
            None,
            &review,
            now - (WORKTREE_DAYS + 1) * day,
        );
        reviews.put(Path::new("/recent"), None, &review, now - day);
        let exists = |p: &Path| p != Path::new("/gone");
        assert!(reviews.prune(now, exists));
        let kept: Vec<&Path> = reviews.worktrees.keys().map(PathBuf::as_path).collect();
        assert_eq!(kept, [Path::new("/recent")]);
        assert!(!reviews.prune(now, exists));
        // Past the most kept, those saved first go.
        for n in 0..WORKTREE_MOST + 5 {
            let path = PathBuf::from(format!("/wt/{n:03}"));
            reviews.put(&path, None, &review, now - 1000 + n as u64);
        }
        assert!(reviews.prune(now, |_| true));
        assert_eq!(reviews.worktrees.len(), WORKTREE_MOST);
        assert!(!reviews.worktrees.contains_key(Path::new("/recent")));
        assert!(!reviews.worktrees.contains_key(Path::new("/wt/004")));
        assert!(reviews.worktrees.contains_key(Path::new("/wt/005")));
    }

    #[test]
    fn worktree_reviews_save_and_load() {
        let dir = std::env::temp_dir().join(format!("gerdr-wt-review-{}", std::process::id()));
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        let mut reviews = Worktrees::default();
        reviews.put(Path::new("/r/.wt/x"), Some("x"), &review, 5);
        save_worktrees(Some(&dir), &reviews).unwrap();
        assert_eq!(load_worktrees(Some(&dir)), reviews);
        save_worktrees(Some(&dir), &Worktrees::default()).unwrap();
        assert!(!worktrees_file(Some(&dir)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_daemon_keeps_and_answers_the_panel_and_worktree_reviews() {
        let dir = std::env::temp_dir().join(format!("gerdr-review-ask-{}", std::process::id()));
        let wt = dir.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        let review = Review {
            comments: vec![comment(&[line(LineKind::Added, 1, "x")], "y")],
            ..Review::default()
        };
        let ask = |ask: Ask| answer(Some(&dir), ask, 100).unwrap();
        let project = || Ask::Project {
            project: "p".into(),
        };
        assert!(ask(project()).is_empty());
        ask(Ask::KeepProject {
            project: "p".into(),
            review: review.clone(),
        });
        assert_eq!(ask(project()), review);
        let worktree = |branch: &str| Ask::Worktree {
            path: wt.clone(),
            branch: Some(branch.into()),
        };
        ask(Ask::KeepWorktree {
            path: wt.clone(),
            branch: Some("x".into()),
            review: review.clone(),
        });
        assert_eq!(ask(worktree("x")), review);
        assert!(ask(worktree("y")).is_empty());
        ask(Ask::ForgetWorktrees {
            paths: vec![wt.clone()],
        });
        assert!(ask(worktree("x")).is_empty());
        assert!(!worktrees_file(Some(&dir)).exists());
        // The wire carries what is asked.
        let text = serde_json::to_string(&project()).unwrap();
        assert!(matches!(
            serde_json::from_str(&text).unwrap(),
            Ask::Project { .. }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
