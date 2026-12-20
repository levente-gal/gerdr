//! AI review's findings: what the reviewer agent wrote to `review.json`,
//! read in and kept in the feature record (`Feature::review`), and what
//! the user decided of each.
//!
//! `review.json` (the reviewer writes it in the feature data dir):
//!
//! ```json
//! {"findings": [{"id": "r1-2", "severity": "high", "repo": "api",
//!   "file": "src/a.rs", "line": 12, "title": "…", "body": "…", "fix": "…"}]}
//! ```
//!
//! - `severity`: `high`, `medium` or `low`.
//! - `repo`: the repository's key (`Repo::key`: its folder name, or
//!   `<project>:<name>` in a linked project); may be left out for a
//!   feature over one repository.
//! - `file`: from the repository's top folder. `line`: on the new side of
//!   the diff, 1-based; may be left out for the whole file.
//! - `id`: only to raise a finding of an earlier run again (the prompt
//!   lists them); gerdr gives new ones their own, `r<run>-<k>`.
//! - `axis`: `spec` (against the brief, its scope and decisions) or
//!   `standards` (against the guidance files): its title then starts
//!   `Spec: ` or `Standards: `. Anything else is left out.
//!
//! Beside the findings, `"danger"`: what merging the whole change risks,
//! `{"door": "one-way", "blast": "small", "why": "…"}` (`Danger`), kept
//! on the review until a later one says it again; left out, it is none.
//!
//! The file is untrusted: it is capped (`MAX_BYTES`, `MAX_FINDINGS`, each
//! text `MAX_TEXT` characters), control characters and HTML tags are taken
//! out, and a finding on a file or line not in the diff is kept but not
//! `placed`.
//!
//! What the user decides (`Decision`): Fix, or Dismiss with a reason. They
//! may also reword a finding's fix and comment on it (`edit`), and add an
//! item of their own (`add`), which they can delete again (`delete_own`). Once
//! none is `Open`, the ones to fix go to the Build agent together (state
//! `Sent`); its fix changes the code, the feature goes back to Build, and
//! after Verify the reviewer runs again on what changed since it last
//! read the code (`AiReview::reviewed`), told which findings were sent to
//! be fixed. A sent finding it doesn't raise again is `Fixed`. AI review
//! holds once no finding is `Open`, `Fix` or `Sent`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Feature,
    layout::base_ref,
    patch::{self, Reading},
    review_items::{RunItem, merge_run},
};

use crate::git::runner::{self, Reach};

/// The file the reviewer writes, in the feature data dir.
pub const REVIEW: &str = "review.json";
/// The largest `review.json` read.
pub const MAX_BYTES: u64 = 256 * 1024;
/// The most findings kept of one run.
pub const MAX_FINDINGS: usize = 100;
/// The most characters kept of a finding's title, body or fix.
pub const MAX_TEXT: usize = 4000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    High,
    #[default]
    Medium,
    Low,
}

impl Severity {
    /// As the diff and panel show it: `high`.
    pub fn label(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

/// Where a finding stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FindingState {
    /// Not decided yet.
    #[default]
    Open,
    /// The user wants it fixed; not sent yet.
    Fix,
    /// Sent to the Build agent to fix.
    Sent,
    /// Sent, and the next review didn't raise it again.
    Fixed,
    /// Sent, and the Build agent changed nothing for it, saying why in its
    /// build log (`Kept:`); the next review didn't raise it again.
    Kept,
    /// The user dismissed it (`Finding::reason` says why).
    Dismissed,
    /// It went to GitHub as a comment of a review the user submitted, of
    /// someone else's pull request (see `pr_submit`).
    Posted,
}

impl FindingState {
    /// As the web's diff shows it: `open`, as it is written.
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fix => "fix",
            Self::Sent => "sent",
            Self::Fixed => "fixed",
            Self::Kept => "kept",
            Self::Dismissed => "dismissed",
            Self::Posted => "posted",
        }
    }

    /// Whether AI review still waits on it.
    pub fn holds_up(self) -> bool {
        matches!(self, Self::Open | Self::Fix | Self::Sent)
    }
}

/// One finding of the reviewer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// `r<run>-<k>`: unique within the feature.
    pub id: String,
    pub severity: Severity,
    /// The repository's `Repo::key`.
    pub repo: String,
    /// From the repository's top folder.
    pub file: String,
    /// On the new side of the diff, 1-based; none for the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// What the reviewer suggests doing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
    #[serde(default)]
    pub state: FindingState,
    /// Why it was dismissed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The user's wording of the fix, in place of `fix`, which stays the
    /// reviewer's: a run raising the finding again rewrites that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub my_fix: Option<String>,
    /// The user's comment on it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The user added it: no reviewer raised it, and it may have no file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
    /// Sent to Build, and its agent ticked its fix in the build log. Only
    /// the next review can say it is fixed. Going to Build clears it, and it
    /// means nothing unless `state` is `Sent` (see `fix_made`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made: bool,
    /// Made, as `made`, by changing nothing: the agent's note on its box
    /// says `Kept:` and why. Cleared with `made`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// The review run that raised it last.
    pub run: u32,
    /// Its file (and line) is in the diff it was read against.
    #[serde(default)]
    pub placed: bool,
    /// The run that raised it last (`run`) raised it again in other words:
    /// its card says it changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
}

impl Finding {
    /// Whether it went to Build and its agent says the fix is made.
    pub fn fix_made(&self) -> bool {
        self.state == FindingState::Sent && self.made
    }

    /// The fix to make: the user's wording, else the reviewer's.
    pub fn fix_text(&self) -> &str {
        self.my_fix.as_deref().unwrap_or(&self.fix)
    }
}

/// What the user decides of a finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Fix,
    /// Dismissed, with the reason (not empty).
    Dismiss(String),
    /// Back to undecided (from Fix or Dismissed).
    Reopen,
}

/// Why a finding sent to be fixed isn't decided again.
pub const SENT: &str = "That finding went to the Build agent to fix";
/// Why a fixed finding isn't decided again.
pub const FIXED: &str = "That finding is fixed";
/// Why a finding posted to GitHub isn't decided again.
pub const POSTED: &str = "That finding is on GitHub, in the review you submitted";

/// A review as the user last saw it, kept when the next one is read: the
/// findings of the record change as later runs raise them again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRound {
    /// The run it came from: 1, 2…
    pub n: u32,
    /// What its page listed, each with the words and the decision it had.
    /// One sent to Build says how that went: fixed, or still sent when the
    /// next run raised it again.
    pub findings: Vec<Finding>,
}

/// The feature's AI review, kept in its record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiReview {
    /// The latest run read in: 1, 2…
    pub n: u32,
    /// Every finding of every run, in the order raised.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
    /// Per touched repository, the commit its code was at when the last
    /// run read it: the next run reviews what changed since.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reviewed: BTreeMap<String, String>,
    /// The feature's patch-id the last run was read on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    /// The reviews before the latest, oldest first; none with nothing to
    /// show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<ReviewRound>,
    /// The highest `u<k>` given to an item of the user's own: a deleted
    /// item's id is never given again, as `rounds` and the build log go by
    /// ids.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub own_made: u32,
    /// Its findings go to GitHub as a review's comments, someone else's
    /// pull request's (`Feature::posts_review`): one wanted waits for the
    /// review to be submitted, not for AI review.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub posts: bool,
    /// What the latest review that said it says merging the change risks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<Danger>,
}

/// What merging a feature's change risks, as its reviewer says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Danger {
    /// Whether it can't be walked back once merged: data gone, mail sent.
    pub one_way: bool,
    pub blast: Blast,
    /// Why, in a sentence.
    pub why: String,
}

/// How much goes wrong if a change does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Blast {
    Small,
    Medium,
    Large,
}

impl Danger {
    /// It, for the pages and the summary: “one-way door, small blast
    /// radius: …”.
    pub fn said(&self) -> String {
        let door = if self.one_way { "one-way" } else { "two-way" };
        let blast = match self.blast {
            Blast::Small => "small",
            Blast::Medium => "medium",
            Blast::Large => "large",
        };
        match self.why.is_empty() {
            true => format!("{door} door, {blast} blast radius"),
            false => format!("{door} door, {blast} blast radius: {}", self.why),
        }
    }

    /// Whether it asks for a close look: one-way, or a large blast radius.
    pub fn grave(&self) -> bool {
        self.one_way || self.blast == Blast::Large
    }
}

/// The `"danger"` of `review.json` reading `text`, cleaned; none when it
/// isn't there or doesn't read as one.
pub fn danger(text: &str) -> Option<Danger> {
    let value: Value = serde_json::from_str(text).ok()?;
    let obj = value.get("danger")?.as_object()?;
    let word = |key: &str| obj.get(key)?.as_str().map(str::to_lowercase);
    let one_way = match word("door")?.replace([' ', '_'], "-").as_str() {
        "one-way" => true,
        "two-way" => false,
        _ => return None,
    };
    let blast = match word("blast")?.as_str() {
        "small" => Blast::Small,
        "medium" => Blast::Medium,
        "large" => Blast::Large,
        _ => return None,
    };
    let why = obj.get("why").and_then(Value::as_str).unwrap_or("");
    let why: String = clean(why, false).chars().take(400).collect();
    Some(Danger {
        one_way,
        blast,
        why,
    })
}

/// `title` under its axis, once: `Spec: …`.
fn on_axis(axis: &str, title: String) -> String {
    match title
        .strip_prefix(axis)
        .is_some_and(|t| t.starts_with(": "))
    {
        true => title,
        false => format!("{axis}: {title}"),
    }
}

/// Where `f` goes in a review's list, the findings of a run being stable
/// within this: the user's own first, then by severity.
pub fn list_rank(f: &Finding) -> (bool, Severity) {
    super::review_items::rank(f.yours, f.severity)
}

impl AiReview {
    /// What the latest review lists: every finding but those fixed that an
    /// earlier review in `rounds` shows. Those still to decide, still with
    /// Build and dismissed carry on from earlier runs, as they can be acted
    /// on only here.
    pub fn shown(&self) -> Vec<&Finding> {
        let kept =
            |id: &str| (self.rounds.iter()).any(|round| round.findings.iter().any(|f| f.id == id));
        (self.findings.iter())
            .filter(|f| f.state != FindingState::Fixed || !kept(&f.id))
            .collect()
    }

    /// Finding `id`, as the latest review has it, else the latest earlier one
    /// that does.
    pub fn find(&self, id: &str) -> Option<&Finding> {
        (self.findings.iter().find(|f| f.id == id)).or_else(|| {
            (self.rounds.iter().rev()).find_map(|round| round.findings.iter().find(|f| f.id == id))
        })
    }

    /// What `shown` lists, as the page does: the user's own first, then by
    /// severity, each group in the order raised. A decision doesn't move a
    /// finding here; the page groups them by decision (`review_cards`).
    pub fn in_order(&self) -> Vec<&Finding> {
        let mut list = self.shown();
        list.sort_by_key(|f| list_rank(f));
        list
    }

    /// How many findings AI review still waits on.
    pub fn open(&self) -> usize {
        (self.findings.iter())
            .filter(|f| f.state.holds_up() && !(self.posts && f.state == FindingState::Fix))
            .count()
    }

    /// The finding `id`.
    pub fn finding(&self, id: &str) -> Option<&Finding> {
        self.findings.iter().find(|f| f.id == id)
    }

    /// How many findings are in `state`.
    pub fn count(&self, state: FindingState) -> usize {
        self.findings.iter().filter(|f| f.state == state).count()
    }

    /// How many findings went to Build with their fix made since.
    pub fn fixes_made(&self) -> usize {
        self.findings.iter().filter(|f| f.fix_made()).count()
    }

    /// The code reads `heads` (by `Repo::key`), as the last run read it: no
    /// run comes to check the fixes made since (one outside the repositories,
    /// say), so each counts as fixed, or kept as its agent said. The ids of
    /// those settled.
    pub fn settle_unread(&mut self, heads: &BTreeMap<String, String>) -> Vec<String> {
        let unread = !self.reviewed.is_empty()
            && (self.reviewed.iter()).all(|(repo, head)| heads.get(repo) == Some(head));
        if !unread {
            return Vec::new();
        }
        let made = self.findings.iter_mut().filter(|f| f.fix_made());
        made.map(|f| {
            f.state = match f.kept {
                true => FindingState::Kept,
                false => FindingState::Fixed,
            };
            f.id.clone()
        })
        .collect()
    }

    /// The first finding not decided yet, as the page lists them.
    pub fn first_open(&self) -> Option<&Finding> {
        (self.in_order().into_iter()).find(|f| f.state == FindingState::Open)
    }
}

/// What a finding, or a comment of the user's, that went to Build is, in
/// the one set of words every surface uses: "in fix plan" while the plan is
/// written or waits for the user (`planning`, `fix_round::planning`),
/// "being fixed" once the fixes went, "fix made" once its agent ticked it.
/// Before it went: "to decide", "to fix"; after the next review: "fixed",
/// or raised again; refused: "dismissed".
pub fn sent_word(made: bool, planning: bool) -> &'static str {
    match (made, planning) {
        (true, _) => "fix made",
        (false, true) => "in fix plan",
        (false, false) => "being fixed",
    }
}

/// Whether `raw` says the same as `f`, an earlier finding, without its id:
/// the same file and title. A reviewer that leaves the id out of a repeat
/// still gets the earlier decision.
fn same_finding(f: &Finding, repo: &str, file: &str, title: &str) -> bool {
    let norm = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    !f.yours && f.repo == repo && f.file == file && norm(&f.title) == norm(title)
}

/// `n` fixes made, in words: "1 fix made", "3 fixes made".
pub fn fixes_made_words(n: usize) -> String {
    match n {
        1 => "1 fix made".to_owned(),
        n => format!("{n} fixes made"),
    }
}

/// Per touched repository, per file of its diff, the new side's line
/// ranges its hunks show (first and last, 1-based, context included).
pub type Diff = BTreeMap<String, BTreeMap<String, Vec<(usize, usize)>>>;

/// One finding as `review.json` has it, cleaned and capped; not placed
/// yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    /// An earlier finding's id, to raise it again.
    pub id: Option<String>,
    pub severity: Severity,
    pub repo: Option<String>,
    pub file: String,
    pub line: Option<usize>,
    pub title: String,
    pub body: String,
    pub fix: String,
}

/// The most lacks listed of a bad `review.json`.
const MAX_LACKS: usize = 8;

/// The findings of `review.json` reading `text`, cleaned (see `clean`)
/// and capped at `MAX_FINDINGS`; else what it lacks, one line each ("no
/// “findings” list", "finding 2 has no title"). An empty list is good.
pub fn parse(text: &str) -> Result<Vec<Raw>, Vec<String>> {
    if text.len() as u64 > MAX_BYTES {
        return Err(vec![format!(
            "{REVIEW} is larger than {} KiB",
            MAX_BYTES / 1024
        )]);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| vec![format!("it isn't JSON: {e}")])?;
    let Some(list) = value.get("findings").and_then(Value::as_array) else {
        return Err(vec!["no \u{201c}findings\u{201d} list".into()]);
    };
    let mut lacks = Vec::new();
    let mut out = Vec::new();
    for (i, item) in list.iter().take(MAX_FINDINGS).enumerate() {
        let k = i + 1;
        let Some(obj) = item.as_object() else {
            lacks.push(format!("finding {k} isn't an object"));
            continue;
        };
        let text_of = |key: &str| obj.get(key).and_then(Value::as_str).unwrap_or("");
        let title = clean(text_of("title"), false);
        if title.is_empty() {
            lacks.push(format!("finding {k} has no title"));
        }
        let file = clean(text_of("file"), false);
        if file.is_empty() {
            lacks.push(format!("finding {k} has no file"));
        }
        let severity = match obj.get("severity") {
            None | Some(Value::Null) => Severity::Medium,
            Some(v) => match v.as_str().map(str::to_lowercase).as_deref() {
                Some("high") => Severity::High,
                Some("medium") => Severity::Medium,
                Some("low") => Severity::Low,
                _ => {
                    lacks.push(format!("finding {k}'s severity isn't high, medium or low"));
                    Severity::Medium
                }
            },
        };
        let line = match obj.get("line") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_u64().filter(|n| *n >= 1) {
                Some(n) => Some(usize::try_from(n).unwrap_or(usize::MAX)),
                None => {
                    lacks.push(format!("finding {k}'s line isn't a number from 1"));
                    None
                }
            },
        };
        let title = match obj.get("axis").and_then(Value::as_str) {
            Some(a) if a.eq_ignore_ascii_case("spec") && !title.is_empty() => {
                on_axis("Spec", title)
            }
            Some(a) if a.eq_ignore_ascii_case("standards") && !title.is_empty() => {
                on_axis("Standards", title)
            }
            _ => title,
        };
        let some = |s: String| Some(s).filter(|s| !s.is_empty());
        out.push(Raw {
            id: some(clean(text_of("id"), false).chars().take(40).collect()),
            severity,
            repo: some(clean(text_of("repo"), false)),
            file,
            line,
            title,
            body: clean(text_of("body"), true),
            fix: clean(text_of("fix"), true),
        });
    }
    if lacks.len() > MAX_LACKS {
        let more = lacks.len() - MAX_LACKS;
        lacks.truncate(MAX_LACKS);
        lacks.push(format!("{more} more"));
    }
    if lacks.is_empty() {
        Ok(out)
    } else {
        Err(lacks)
    }
}

/// HTML tags taken out of untrusted text, as plain lowercase tag names
/// have them (`<script>`, `</b>`, `<!-- -->`): code such as `Vec<String>`
/// or `a < b` stays.
fn strip_tags(text: &str) -> String {
    const TAGS: &[&str] = &[
        "a", "b", "body", "br", "button", "code", "details", "div", "em", "embed", "form", "h1",
        "h2", "h3", "h4", "h5", "h6", "head", "hr", "html", "i", "iframe", "img", "input", "li",
        "link", "meta", "object", "ol", "p", "pre", "script", "span", "strong", "style", "summary",
        "svg", "table", "td", "th", "title", "tr", "u", "ul",
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after
            .find('>')
            .filter(|end| !after[..*end].contains(['<', '\n']));
        let tag = end.is_some_and(|end| {
            let inner = &after[..end];
            if inner.starts_with('!') {
                return true;
            }
            let name: String = inner
                .trim_start_matches('/')
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            TAGS.contains(&name.as_str())
        });
        match end.filter(|_| tag) {
            Some(end) => rest = &after[end + 1..],
            None => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Untrusted text made safe to show: HTML tags and control characters
/// out (`lines`: line breaks stay, else they read as spaces), bidi
/// overrides out, trimmed and cut at `MAX_TEXT` characters.
pub fn clean(text: &str, lines: bool) -> String {
    scrub(&strip_tags(text), lines)
}

/// A line of code an agent quotes, made safe to keep: as `clean`, but what
/// looks like a tag is the code quoted. Of `</form>` nothing else would be left.
pub fn quoted(text: &str) -> String {
    scrub(text, false)
}

/// What the user wrote made safe to keep: as `clean`, but it is their text
/// and not an agent's, so what looks like a tag stays (a comment about a
/// `<div>`).
pub fn own_text(text: &str) -> String {
    scrub(text, true)
}

/// `text` without control characters (`lines`: line breaks stay, else they
/// read as spaces) and bidi overrides, trimmed and cut at `MAX_TEXT`
/// characters.
fn scrub(text: &str, lines: bool) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\n' if lines => out.push('\n'),
            '\n' | '\t' => out.push(' '),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let trimmed = out.trim();
    if trimmed.chars().count() <= MAX_TEXT {
        return trimmed.to_owned();
    }
    let mut cut: String = trimmed.chars().take(MAX_TEXT - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// What reading a run's findings in came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// Findings raised for the first time.
    pub new: usize,
    /// Earlier findings raised again (by their id).
    pub again: usize,
    /// Findings sent to be fixed that weren't raised again.
    pub fixed: usize,
}

/// The repository and file of a finding: an absolute path under a
/// touched repository's worktree (of `repos`, names and worktrees) is
/// taken as that repository's; without a repository, a feature over one
/// takes it.
fn place(repo: Option<String>, file: &str, repos: &[(String, PathBuf)]) -> (String, String) {
    // The deepest: a home repository's worktree holds the others'.
    let under = (repos.iter())
        .filter_map(|(name, w)| Some((name, Path::new(file).strip_prefix(w).ok()?)))
        .min_by_key(|(_, rest)| rest.components().count());
    if let Some((name, rest)) = under {
        return (name.clone(), rest.display().to_string());
    }
    let file = file.trim_start_matches("./").to_owned();
    match repo {
        // A linked project's repository by its plain name, when only one
        // has it.
        Some(repo) if !repos.iter().any(|(key, _)| *key == repo) => {
            let mut by_name = repos
                .iter()
                .filter(|(key, _)| key.rsplit(':').next() == Some(repo.as_str()));
            match (by_name.next(), by_name.next()) {
                (Some((key, _)), None) => (key.clone(), file),
                _ => (repo, file),
            }
        }
        Some(repo) => (repo, file),
        None if repos.len() == 1 => (repos[0].0.clone(), file),
        None => (String::new(), file),
    }
}

/// Whether `line` (none: the whole file) of `file` in `repo` is in `diff`.
fn placed(diff: &Diff, repo: &str, file: &str, line: Option<usize>) -> bool {
    let Some(ranges) = diff.get(repo).and_then(|files| files.get(file)) else {
        return false;
    };
    line.is_none_or(|l| ranges.iter().any(|(a, b)| (*a..=*b).contains(&l)))
}

/// Read run `run`'s findings (`raws`) into `review`, over the touched
/// `repos` (names and worktrees) whose code reads as `diff`:
///
/// - a finding naming an earlier one's id raises it again: its text and
///   run follow, and one sent or fixed is open again (one dismissed stays
///   dismissed, one undecided or to fix stays so); the user's own item, or
///   one posted to GitHub, keeps its words, and the reviewer's are new;
/// - any other is new, its id `r<run>-<k>`;
/// - an earlier one sent to be fixed and not raised again is fixed.
pub fn import(
    review: &mut AiReview,
    run: u32,
    raws: Vec<Raw>,
    repos: &[(String, PathBuf)],
    diff: &Diff,
) -> Imported {
    // Before this run rewrites them: what the user saw.
    let mut kept: Vec<Finding> = match run > review.n {
        true => review.shown().into_iter().cloned().collect(),
        false => Vec::new(),
    };
    let mut fixed = 0;
    let raws = raws.into_iter().map(|mut raw| {
        let (repo, file) = place(raw.repo.take(), &raw.file, repos);
        let at = placed(diff, &repo, &file, raw.line);
        (raw, repo, file, at)
    });
    let merged = merge_run(
        &mut review.findings,
        run,
        raws,
        |earlier, (raw, repo, file, _), raised| {
            (raw.id.as_ref())
                .filter(|id| !raised.contains(*id))
                .and_then(|id| earlier.iter().position(|f| f.id == *id))
                .or_else(|| {
                    earlier.iter().position(|f| {
                        !raised.contains(&f.id) && same_finding(f, repo, file, &raw.title)
                    })
                })
        },
        |f, (raw, repo, file, at)| {
            f.changed = (f.title.trim(), f.body.trim(), f.fix.trim())
                != (raw.title.trim(), raw.body.trim(), raw.fix.trim());
            f.severity = raw.severity;
            (f.repo, f.file, f.line) = (repo, file, raw.line);
            (f.title, f.body, f.fix) = (raw.title, raw.body, raw.fix);
            f.run = run;
            f.placed = at;
        },
        |id, (raw, repo, file, at)| Finding {
            id,
            severity: raw.severity,
            repo,
            file,
            line: raw.line,
            title: raw.title,
            body: raw.body,
            fix: raw.fix,
            state: FindingState::Open,
            run,
            placed: at,
            ..Finding::default()
        },
        // One raised again, the user's own too, is open again if it was sent
        // or fixed; one sent and not raised again is fixed.
        |f, raised| {
            f.state = match (f.state, raised) {
                (FindingState::Sent | FindingState::Fixed | FindingState::Kept, true) => {
                    FindingState::Open
                }
                (FindingState::Sent, false) if f.kept => FindingState::Kept,
                (FindingState::Sent, false) => {
                    fixed += 1;
                    FindingState::Fixed
                }
                (state, _) => state,
            };
        },
    );
    for f in &mut kept {
        if f.state == FindingState::Sent && !merged.raised.contains(&f.id) {
            f.state = match f.kept {
                true => FindingState::Kept,
                false => FindingState::Fixed,
            };
        }
    }
    if !kept.is_empty() {
        review.rounds.push(ReviewRound {
            n: review.n,
            findings: kept,
        });
    }
    review.n = run;
    Imported {
        new: merged.new,
        again: merged.again,
        fixed,
    }
}

impl RunItem for Finding {
    fn id(&self) -> &str {
        &self.id
    }

    fn own(&self) -> bool {
        self.yours || self.state == FindingState::Posted
    }
}

/// Decide finding `id` of `review`: what it is now, in words for the
/// log ("dismissed: not reachable"); else why not.
pub fn decide(review: &mut AiReview, id: &str, decision: &Decision) -> Result<String, String> {
    use FindingState as S;
    let Some(f) = review.findings.iter_mut().find(|f| f.id == id) else {
        return Err(format!("There's no finding {id}"));
    };
    match (decision, f.state) {
        (Decision::Dismiss(why), _) if why.trim().is_empty() => {
            Err(format!("Say why you dismiss {id}"))
        }
        (_, S::Fixed) => Err(format!("{id} is fixed already")),
        (_, S::Posted) => Err(format!("{id} is on GitHub already")),
        (Decision::Fix, S::Open | S::Dismissed | S::Kept) => {
            f.state = S::Fix;
            f.reason.clear();
            Ok("to fix".into())
        }
        (Decision::Fix, S::Fix) => Err(format!("{id} is to be fixed already")),
        (Decision::Fix | Decision::Reopen, S::Sent) => {
            Err(format!("{id} is being fixed: the next review checks it"))
        }
        (Decision::Dismiss(why), S::Open | S::Fix | S::Sent | S::Kept) => {
            f.state = S::Dismissed;
            f.reason = clean(why, true);
            Ok(format!("dismissed: {}", f.reason))
        }
        (Decision::Dismiss(_), S::Dismissed) => Err(format!("{id} is dismissed already")),
        (Decision::Reopen, S::Fix | S::Dismissed | S::Kept) => {
            f.state = S::Open;
            f.reason.clear();
            Ok("reopened".into())
        }
        (Decision::Reopen, S::Open) => Err(format!("{id} isn't decided yet")),
    }
}

/// Whether `f` can still be edited, undecided or to fix; else why not.
pub fn editable(f: &Finding) -> Result<(), String> {
    editable_state(&f.id, f.state)
}

/// Whether a finding `id` standing at `state` can be reworded or commented
/// on; else why not.
pub fn editable_state(id: &str, state: FindingState) -> Result<(), String> {
    super::review_items::editable(super::review_items::ItemOf::Finding, id, state)
}

/// Whether a comment of the user's on a finding standing at `state` can be
/// written, changed or deleted: a dismissed finding keeps its own, as saying
/// why is part of dismissing. Else why not.
pub fn note_editable(id: &str, state: FindingState) -> Result<(), String> {
    super::review_items::note_editable(super::review_items::ItemOf::Finding, id, state)
}

/// Reword finding `id`'s fix to `fix`: a fix left as the reviewer's, or
/// empty, is theirs again. Saved on an undecided finding it marks it to fix
/// too, as rewording a fix means wanting it. What it did, for the log; else
/// why it can't.
pub fn edit(review: &mut AiReview, id: &str, fix: &str) -> Result<String, String> {
    let Some(f) = review.findings.iter_mut().find(|f| f.id == id) else {
        return Err(format!("There's no finding {id}"));
    };
    editable(f)?;
    let fix = own_text(fix);
    f.my_fix = (!fix.is_empty() && fix != f.fix).then_some(fix);
    f.state = FindingState::Fix;
    Ok("edited, to fix".into())
}

/// Set the user's comment on finding `id` to `note`; empty deletes it. It
/// decides nothing: a remark isn't wanting the fix. What it did, for the log;
/// else why it can't.
pub fn set_note(review: &mut AiReview, id: &str, note: &str) -> Result<String, String> {
    let Some(f) = review.findings.iter_mut().find(|f| f.id == id) else {
        return Err(format!("There's no finding {id}"));
    };
    note_editable(&f.id, f.state)?;
    f.note = own_text(note);
    Ok(match f.note.is_empty() {
        true => "comment deleted",
        false => "commented on",
    }
    .into())
}

/// `text` as an item's title (its first line) and body (the rest).
fn title_and_body(text: &str) -> (String, String) {
    let text = own_text(text);
    match text.split_once('\n') {
        Some((title, body)) => (title.trim().to_owned(), body.trim().to_owned()),
        None => (text, String::new()),
    }
}

/// An item of the user's own, saying `text`, added to the review to be
/// fixed like a finding marked so. Its id, `u<k>`; else why it can't.
pub fn add(review: &mut AiReview, text: &str) -> Result<String, String> {
    let (title, body) = title_and_body(text);
    if title.is_empty() {
        return Err("Say what to fix".into());
    }
    let k = own_ids(review).max().unwrap_or(0).max(review.own_made) + 1;
    review.own_made = k;
    let id = format!("u{k}");
    review.findings.push(Finding {
        id: id.clone(),
        title,
        body,
        state: FindingState::Fix,
        run: review.n,
        yours: true,
        ..Finding::default()
    });
    Ok(id)
}

/// The `k` of every `u<k>` in `review`, earlier reviews too.
fn own_ids(review: &AiReview) -> impl Iterator<Item = u32> + '_ {
    let rounds = review.rounds.iter().flat_map(|round| &round.findings);
    (review.findings.iter().chain(rounds))
        .filter_map(|f| f.id.strip_prefix('u')?.parse::<u32>().ok())
}

/// Take item `id` of the user's own out of `review`: where it was and what
/// it was, to put it back (`restore_own`). One gone to Build stays: the next
/// review checks it. Else why it can't.
pub fn delete_own(review: &mut AiReview, id: &str) -> Result<(usize, Finding), String> {
    let Some(at) = (review.findings.iter()).position(|f| f.id == id && f.yours) else {
        return Err(format!("There's no item {id} of yours"));
    };
    match review.findings[at].state {
        FindingState::Sent => Err(SENT.to_owned()),
        FindingState::Fixed => Err(FIXED.to_owned()),
        _ => {
            // An older record has its ids only in its list: remember this one.
            review.own_made = own_ids(review).max().unwrap_or(0).max(review.own_made);
            Ok((at, review.findings.remove(at)))
        }
    }
}

/// Put back an item `delete_own` took out, where it was or as near as the
/// list now allows. An id already there means it came back some other way.
pub fn restore_own(review: &mut AiReview, at: usize, finding: Finding) {
    if review.finding(&finding.id).is_some() {
        return;
    }
    let at = at.min(review.findings.len());
    review.findings.insert(at, finding);
}

/// Rewrite item `id` of the user's own to say `text`. What it did, for the
/// log; else why it can't.
pub fn edit_own(review: &mut AiReview, id: &str, text: &str) -> Result<String, String> {
    let Some(f) = review.findings.iter_mut().find(|f| f.id == id && f.yours) else {
        return Err(format!("There's no item {id} of yours"));
    };
    editable(f)?;
    let (title, body) = title_and_body(text);
    if title.is_empty() {
        return Err("Say what to fix".into());
    }
    (f.title, f.body) = (title, body);
    f.state = FindingState::Fix;
    Ok("edited, to fix".into())
}

/// Where `f` is, as text: `api/src/a.rs:12`; the repository left out for
/// a feature over one (`multi` false).
pub fn location(f: &Finding, multi: bool) -> String {
    let mut at = if multi && !f.repo.is_empty() {
        format!("{}/{}", f.repo, f.file)
    } else {
        f.file.clone()
    };
    if let Some(line) = f.line {
        at.push_str(&format!(":{line}"));
    }
    at
}

/// The findings of `review` to fix, as Markdown for the Build agent of
/// feature `title` (`multi`: over several repositories), and how many.
pub fn fixes_markdown(review: &AiReview, title: &str, multi: bool) -> (usize, String) {
    let fix = to_fix(review);
    let mut md = format!(
        "# Findings to fix\n\nAI review of \u{201c}{title}\u{201d} found these, and the user wants each one fixed.\n"
    );
    for f in &fix {
        md.push_str(&format!("\n## {}: {}\n\n", f.id, f.title));
        md.push_str(&fix_details(f, multi));
    }
    (fix.len(), md)
}

/// The findings the user wants fixed.
fn to_fix(review: &AiReview) -> Vec<&Finding> {
    let mut fix: Vec<&Finding> = (review.findings.iter())
        .filter(|f| f.state == FindingState::Fix)
        .collect();
    fix.sort_by_key(|f| list_rank(f));
    fix
}

/// What `f` says, under its heading.
fn fix_details(f: &Finding, multi: bool) -> String {
    let mut md = String::new();
    if f.yours {
        md.push_str("- Added by the user, not by the review\n");
    } else {
        md.push_str(&format!("- Severity: {}\n", f.severity.label()));
        md.push_str(&format!("- Where: {}\n", location(f, multi)));
    }
    if !f.body.is_empty() {
        md.push_str(&format!("\n{}\n", f.body));
    }
    match f.my_fix.as_deref() {
        Some(fix) => md.push_str(&format!("\nThe fix, as the user wants it: {fix}\n")),
        None if !f.fix.is_empty() => {
            md.push_str(&format!("\nSuggested fix: {}\n", f.fix));
        }
        None => {}
    }
    if !f.note.is_empty() {
        md.push_str(&format!("\nThe user's comment: {}\n", f.note));
    }
    md
}

/// Why the fixes of `findings` are best planned, with `comments` of the
/// user's in the feature's diff, for the page to say: only what they wrote
/// can be misunderstood, so an edited fix, a comment on a finding and an item
/// of their own all do. None if they hold no word of theirs.
pub fn plan_why<'a>(
    findings: impl IntoIterator<Item = &'a Finding>,
    comments: usize,
) -> Option<String> {
    let mut why: Vec<String> = (findings.into_iter())
        .filter(|f| f.state == FindingState::Fix)
        .filter_map(|f| {
            let what = if f.yours {
                "your item"
            } else if f.my_fix.is_some() {
                "your fix of"
            } else if !f.note.is_empty() {
                "your comment on"
            } else {
                return None;
            };
            Some(format!("{what} {}", f.id))
        })
        .collect();
    match comments {
        0 => {}
        1 => why.push("1 comment of yours in the diff".to_owned()),
        n => why.push(format!("{n} comments of yours in the diff")),
    }
    (!why.is_empty()).then(|| own_words(&why.join(", ")))
}

/// Why fixes holding the user's own words (`what`: "your fix of r1-2") are
/// best planned, in plain words: the same on every page that sends fixes.
pub fn own_words(what: &str) -> String {
    format!("{OWN_WORDS} ({what}): Plan fixes lets you check the Build agent read them right")
}

/// How `own_words` starts.
pub const OWN_WORDS: &str = "Your own words are in these fixes";

/// `text` with no line a Markdown heading: a plan's sections go by those.
pub(crate) fn no_headings(text: &str) -> String {
    let heading = |line: &str| {
        let bare = line.trim_start_matches('#');
        bare.len() < line.len() && bare.starts_with(' ')
    };
    (text.lines())
        .map(|line| match heading(line) {
            true => format!("\\{line}"),
            false => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The fix plan gerdr writes itself for the findings to fix of `review`, when
/// the user makes the fixes with no plan: `fix_round::missing` passes it, and
/// each finding is one thing to tick.
pub fn fixes_plan(review: &AiReview, title: &str, multi: bool) -> String {
    let mut md = super::fix_round::header(
        title,
        "AI review's findings, sent to fix with no plan asked for: what the user wrote with them is theirs, as written. Find each one's cause in the code before you change it.",
    );
    for f in to_fix(review) {
        md.push_str(&format!("\n### {}: {}\n\n", f.id, f.title));
        md.push_str(&no_headings(&fix_details(f, multi)));
        md.push('\n');
    }
    md
}

/// What the reviewer's work is read against, off the UI thread (see
/// `read_code`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRead {
    /// The feature's patch-id and what isn't committed.
    pub reading: Reading,
    /// `review.json`'s text, or why it couldn't be read.
    pub text: Result<String, String>,
    /// The diff the findings are placed on.
    pub diff: Diff,
    /// Per touched repository, the commit it is at.
    pub heads: BTreeMap<String, String>,
}

/// Read `feature`'s code and its `review.json` at `path`: its patch-id,
/// per touched repository its diff against its base and its commit.
/// Runs git: call it off the UI thread (checklist D3).
pub fn read_code(feature: &Feature, path: &Path) -> Result<CodeRead, String> {
    let reading = patch::read(feature)?;
    let text = match std::fs::metadata(path) {
        Ok(meta) if meta.len() > MAX_BYTES => {
            Err(format!("{REVIEW} is larger than {} KiB", MAX_BYTES / 1024))
        }
        Ok(_) => std::fs::read_to_string(path).map_err(|e| format!("reading {REVIEW}: {e}")),
        Err(e) => Err(format!("reading {REVIEW}: {e}")),
    };
    let mut out = CodeRead {
        reading,
        text,
        diff: Diff::new(),
        heads: BTreeMap::new(),
    };
    for repo in feature.touched() {
        let name = &repo.key();
        let range = format!("{}...HEAD", base_ref(repo));
        let diff = runner::run(
            &repo.worktree,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "-U3",
                &range,
            ],
            Reach::Read,
        )
        .map_err(|err| format!("{name}: couldn't read its change: {err}"))?;
        out.diff.insert(name.clone(), hunks(&diff));
        let head = runner::run(&repo.worktree, &["rev-parse", "HEAD"], Reach::Read)
            .map_err(|err| format!("{name}: couldn't read its commit: {err}"))?;
        out.heads.insert(name.clone(), head.trim().to_owned());
    }
    Ok(out)
}

/// What changed in a feature's code since its last review read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SinceReview {
    /// Each touched repository's HEAD, by `Repo::key`.
    pub heads: BTreeMap<String, String>,
    /// The files changed since, from their repository's top folder.
    pub files: Vec<String>,
    /// A touched repository the last review didn't read: all of it is new.
    pub unreviewed: bool,
    /// How many touched repositories moved since: only those whose own
    /// change moved too have their files in `files`.
    pub moved: usize,
}

impl SinceReview {
    /// Whether the feature's own change is as the last review read it, in
    /// every repository that moved: only its base came in, by a merge or a
    /// rebase. Nothing for the reviewer to read.
    pub fn base_only(&self) -> bool {
        !self.unreviewed && self.moved > 0 && self.files.is_empty()
    }

    /// Whether only tests changed: nothing for the reviewer to read.
    pub fn tests_only(&self) -> bool {
        !self.unreviewed && !self.files.is_empty() && self.files.iter().all(|f| is_test_file(f))
    }
}

/// What changed in `feature`'s touched repositories since `reviewed`, the
/// HEADs its last review read: of a repository whose own change is the same
/// patch as then (its base came in, nothing else), none. Runs git: call it
/// off the UI thread (checklist D3).
pub fn since_review(
    feature: &Feature,
    reviewed: &BTreeMap<String, String>,
) -> Result<SinceReview, String> {
    let mut out = SinceReview::default();
    for repo in feature.touched() {
        let name = repo.key();
        let head = runner::run(&repo.worktree, &["rev-parse", "HEAD"], Reach::Read)
            .map_err(|err| format!("{name}: couldn't read its commit: {err}"))?;
        let head = head.trim().to_owned();
        match reviewed.get(&name) {
            Some(from) if *from == head => {}
            Some(from) => {
                out.moved += 1;
                // One that can't be read is taken as moved: the reviewer reads it.
                let same = matches!(
                    (patch::own_id(repo, from), patch::own_id(repo, &head)),
                    (Ok(then), Ok(now)) if then == now
                );
                if same {
                    out.heads.insert(name, head);
                    continue;
                }
                let files = runner::run(
                    &repo.worktree,
                    &["diff", "--name-only", from, &head],
                    Reach::Read,
                )
                .map_err(|err| format!("{name}: couldn't read what changed: {err}"))?;
                out.files.extend(files.lines().map(str::to_owned));
            }
            None => out.unreviewed = true,
        }
        out.heads.insert(name, head);
    }
    Ok(out)
}

/// Whether `path` is a test file by its name alone: in a `test`, `tests` or
/// `__tests__` folder, or named `test_*.py`, `*_test.*`, `*.test.*` or
/// `*.spec.*`.
pub fn is_test_file(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let in_tests = (dirs.split('/')).any(|d| matches!(d, "test" | "tests" | "__tests__"));
    let parts: Vec<&str> = name.split('.').collect();
    let middle = parts.get(1..parts.len().saturating_sub(1)).unwrap_or(&[]);
    in_tests
        || (name.starts_with("test_") && name.ends_with(".py"))
        || (parts.len() > 1 && parts[parts.len() - 2].ends_with("_test"))
        || middle.iter().any(|p| matches!(*p, "test" | "spec"))
}

/// The files of a `git diff` and, per file, the new side's line ranges
/// of its hunks.
fn hunks(diff: &str) -> BTreeMap<String, Vec<(usize, usize)>> {
    (crate::git::diff::outline(diff).into_iter())
        .map(|f| {
            let spans = f.hunks.iter().filter_map(|h| h.new_lines());
            (f.path, spans.map(|r| (*r.start(), *r.end())).collect())
        })
        .collect()
}

/// The findings `ids` of `review`, as a fix round keeps what it was asked:
/// each its title and place, and the user's word on it if any.
pub fn asked(review: Option<&AiReview>, ids: &[String]) -> Vec<super::fix_round::Asked> {
    let Some(review) = review else {
        return Vec::new();
    };
    (ids.iter())
        .filter_map(|id| review.find(id))
        .map(|f| {
            let place = match (f.file.is_empty(), f.line) {
                (true, _) => String::new(),
                (false, Some(line)) => format!(" ({}:{line})", f.file),
                (false, None) => format!(" ({})", f.file),
            };
            let note = match (&f.my_fix, f.note.is_empty()) {
                (_, false) => f.note.clone(),
                (Some(fix), true) => format!("Your fix: {fix}"),
                (None, true) => String::new(),
            };
            super::fix_round::Asked {
                id: f.id.clone(),
                title: format!("{}{place}", f.title),
                note,
                shots: 0,
            }
        })
        .collect()
}

/// The file gerdr writes AI review's findings to, to read in a tab (see
/// `markdown`): its own, never the agent's `REVIEW`.
pub const FINDINGS: &str = "findings.md";

/// AI review's findings of feature `title` as a page to read: those its page
/// lists, grouped by where they stand as the page says it, `planning` while
/// their fix plan is written.
pub fn markdown(title: &str, review: &AiReview, planning: bool) -> String {
    let mut out = format!(
        "# AI review of \u{201c}{title}\u{201d}\n\nReview {}",
        review.n
    );
    let shown = review.shown();
    if shown.is_empty() {
        out.push_str(": no findings\n");
        return out;
    }
    out.push('\n');
    let sent = match planning {
        true => "In the fix plan",
        false => "Being fixed",
    };
    let groups = [
        (FindingState::Open, "To decide"),
        (FindingState::Fix, "To fix"),
        (FindingState::Sent, sent),
        (FindingState::Fixed, "Fixed"),
        (FindingState::Dismissed, "Dismissed"),
        (FindingState::Posted, "On GitHub"),
    ];
    for (state, heading) in groups {
        let of: Vec<&&Finding> = shown.iter().filter(|f| f.state == state).collect();
        if of.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {heading} ({})\n", of.len()));
        for f in of {
            let place = match (f.file.as_str(), f.line) {
                ("", _) => String::new(),
                (file, Some(line)) => format!("`{file}:{line}`"),
                (file, None) => format!("`{file}`"),
            };
            let place = match (f.repo.as_str(), place.is_empty()) {
                (_, true) => place,
                ("", false) => format!(" \u{b7} {place}"),
                (repo, false) => format!(" \u{b7} {repo}: {place}"),
            };
            let made = match f.fix_made() {
                true => " \u{b7} fix made",
                false => "",
            };
            out.push_str(&format!(
                "\n### {}\n\n{} \u{b7} {}{place}{made}\n",
                f.title.trim(),
                f.id,
                f.severity.label()
            ));
            for (label, text) in [
                ("", f.body.as_str()),
                ("**Fix:** ", f.fix_text()),
                ("**Dismissed:** ", f.reason.as_str()),
                ("**Note:** ", f.note.as_str()),
            ] {
                if !text.trim().is_empty() {
                    out.push_str(&format!("\n{label}{}\n", text.trim()));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_read_as_a_page_grouped_as_their_page_has_them() {
        let finding = |id: &str, state, title: &str| Finding {
            id: id.into(),
            state,
            title: title.into(),
            repo: "api".into(),
            file: "src/a.rs".into(),
            line: Some(12),
            fix: "Check it".into(),
            ..Finding::default()
        };
        let review = AiReview {
            n: 2,
            findings: vec![
                finding("r2-1", FindingState::Open, "Off by one"),
                Finding {
                    reason: "Not ours".into(),
                    file: String::new(),
                    ..finding("r1-1", FindingState::Dismissed, "Whole feature")
                },
            ],
            ..AiReview::default()
        };
        let page = markdown("Logins", &review, false);
        assert!(page.starts_with("# AI review of \u{201c}Logins\u{201d}\n\nReview 2\n"));
        let open = page.find("## To decide (1)").unwrap();
        let dismissed = page.find("## Dismissed (1)").unwrap();
        assert!(open < dismissed);
        assert!(page.contains("### Off by one\n\nr2-1 \u{b7} medium \u{b7} api: `src/a.rs:12`\n"));
        assert!(page.contains("### Whole feature\n\nr1-1 \u{b7} medium\n"));
        assert!(page.contains("**Fix:** Check it"));
        assert!(page.contains("**Dismissed:** Not ours"));
        assert!(!page.contains("To fix"));
        let first = AiReview {
            n: 1,
            ..AiReview::default()
        };
        assert_eq!(
            markdown("Logins", &first, false),
            "# AI review of \u{201c}Logins\u{201d}\n\nReview 1: no findings\n"
        );
    }

    fn raw(id: Option<&str>, file: &str, line: Option<usize>, title: &str) -> Raw {
        Raw {
            id: id.map(str::to_owned),
            file: file.into(),
            line,
            title: title.into(),
            ..Raw::default()
        }
    }

    fn diff() -> Diff {
        let files = BTreeMap::from([("src/a.rs".to_owned(), vec![(10, 20)])]);
        BTreeMap::from([("api".to_owned(), files)])
    }

    fn repos() -> Vec<(String, PathBuf)> {
        vec![("api".into(), PathBuf::from("/w/f/api"))]
    }

    #[test]
    fn test_files_go_by_their_names() {
        for path in [
            "api/tests/test_a.py",
            "test/fixtures/a.json",
            "src/__tests__/a.ts",
            "test_a.py",
            "app/a_test.go",
            "src/a.test.ts",
            "src/A.spec.tsx",
        ] {
            assert!(is_test_file(path), "{path}");
        }
        for path in [
            "api/views.py",
            "src/testing.rs",
            "latest.py",
            "src/a.ts",
            "tests.md",
            "contest.py",
        ] {
            assert!(!is_test_file(path), "{path}");
        }
        let since = |files: &[&str], unreviewed| SinceReview {
            files: files.iter().map(|f| f.to_string()).collect(),
            unreviewed,
            ..SinceReview::default()
        };
        assert!(since(&["tests/test_a.py", "src/a.spec.ts"], false).tests_only());
        assert!(!since(&["tests/test_a.py", "src/a.ts"], false).tests_only());
        // Nothing changed, or a repository not read yet: not tests only.
        assert!(!since(&[], false).tests_only());
        assert!(!since(&["tests/test_a.py"], true).tests_only());
    }

    #[test]
    fn a_findings_axis_heads_its_title_once() {
        let text = r#"{"findings": [
            {"axis": "spec", "file": "a.rs", "title": "Builds the export too"},
            {"axis": "Standards", "file": "a.rs", "title": "Standards: any in a type"},
            {"axis": "taste", "file": "a.rs", "title": "Long name"}]}"#;
        let titles: Vec<String> = parse(text).unwrap().into_iter().map(|r| r.title).collect();
        assert_eq!(
            titles,
            [
                "Spec: Builds the export too",
                "Standards: any in a type",
                "Long name"
            ]
        );
    }

    #[test]
    fn a_reviews_danger_is_read_when_it_says_one() {
        let text = r#"{"findings": [], "danger": {"door": "One-way", "blast": "large", "why": "drops <b>the</b> old table"}}"#;
        let d = danger(text).unwrap();
        assert!(d.one_way && d.blast == Blast::Large && d.grave());
        assert_eq!(
            d.said(),
            "one-way door, large blast radius: drops the old table"
        );
        let two = r#"{"danger": {"door": "two-way", "blast": "small"}}"#;
        assert_eq!(
            danger(two).unwrap().said(),
            "two-way door, small blast radius"
        );
        assert!(!danger(two).unwrap().grave());
        for bad in [
            r#"{"findings": []}"#,
            r#"{"danger": {"door": "open", "blast": "small"}}"#,
            "x",
        ] {
            assert_eq!(danger(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_review_parses_and_an_empty_one_is_good() {
        assert_eq!(parse(r#"{"findings": []}"#), Ok(Vec::new()));
        let text = r#"{"findings": [{"severity": "HIGH", "repo": "api", "file": "src/a.rs",
            "line": 12, "title": "Off by one", "body": "x", "fix": "y", "id": "r1-2"}]}"#;
        let got = parse(text).unwrap();
        assert_eq!(
            got,
            [Raw {
                id: Some("r1-2".into()),
                severity: Severity::High,
                repo: Some("api".into()),
                file: "src/a.rs".into(),
                line: Some(12),
                title: "Off by one".into(),
                body: "x".into(),
                fix: "y".into(),
            }]
        );
        // Without a severity, medium.
        let one = parse(r#"{"findings": [{"file": "a", "title": "t"}]}"#).unwrap();
        assert_eq!(one[0].severity, Severity::Medium);
    }

    #[test]
    fn a_bad_review_says_what_it_lacks() {
        assert!(parse("nope").unwrap_err()[0].starts_with("it isn't JSON"));
        assert_eq!(
            parse(r#"{"found": []}"#).unwrap_err(),
            ["no \u{201c}findings\u{201d} list"]
        );
        let bad = r#"{"findings": [3, {"file": "a"}, {"title": "t", "file": "a",
            "severity": "dire", "line": 0}]}"#;
        assert_eq!(
            parse(bad).unwrap_err(),
            [
                "finding 1 isn't an object",
                "finding 2 has no title",
                "finding 3's severity isn't high, medium or low",
                "finding 3's line isn't a number from 1",
            ]
        );
        let big = format!(
            r#"{{"findings": [], "x": "{}"}}"#,
            "a".repeat(MAX_BYTES as usize)
        );
        assert!(parse(&big).unwrap_err()[0].contains("larger than 256 KiB"));
    }

    #[test]
    fn findings_are_capped_and_cleaned() {
        let one = r#"{"file": "a", "title": "t"}"#;
        let many = vec![one; MAX_FINDINGS + 5].join(",");
        let got = parse(&format!(r#"{{"findings": [{many}]}}"#)).unwrap();
        assert_eq!(got.len(), MAX_FINDINGS);

        assert_eq!(
            clean("<script>alert(1)</script> <b>bold</b>\u{7}", false),
            "alert(1) bold"
        );
        assert_eq!(
            clean("Vec<String> and a < b > c", false),
            "Vec<String> and a < b > c"
        );
        assert_eq!(clean("two\nlines\u{202e}", false), "two lines");
        assert_eq!(clean("two\nlines", true), "two\nlines");
        assert_eq!(clean("<!-- hidden -->shown", true), "shown");
        let long = clean(&"x".repeat(MAX_TEXT + 10), true);
        assert_eq!(long.chars().count(), MAX_TEXT);
        assert!(long.ends_with('\u{2026}'));
    }

    #[test]
    fn new_findings_get_ids_and_are_placed_on_the_diff() {
        let mut review = AiReview::default();
        let got = import(
            &mut review,
            1,
            vec![
                raw(None, "src/a.rs", Some(12), "in"),
                raw(None, "/w/f/api/src/a.rs", None, "absolute"),
                raw(None, "src/a.rs", Some(40), "out of the hunks"),
                raw(Some("r9-9"), "src/b.rs", None, "unknown id"),
            ],
            &repos(),
            &diff(),
        );
        assert_eq!(
            got,
            Imported {
                new: 4,
                ..Imported::default()
            }
        );
        let ids: Vec<&str> = review.findings.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["r1-1", "r1-2", "r1-3", "r1-4"]);
        let placed: Vec<bool> = review.findings.iter().map(|f| f.placed).collect();
        assert_eq!(placed, [true, true, false, false]);
        assert!(review.findings.iter().all(|f| f.repo == "api"));
        assert_eq!(review.findings[1].file, "src/a.rs");
        assert_eq!(review.n, 1);
        assert_eq!(review.open(), 4);
    }

    #[test]
    fn a_reviewer_raising_your_item_or_a_posted_one_adds_its_own() {
        let mut review = AiReview::default();
        let theirs = vec![raw(None, "src/a.rs", None, "theirs")];
        import(&mut review, 1, theirs, &repos(), &diff());
        review.findings[0].state = FindingState::Posted;
        let own = add(&mut review, "Mine").unwrap();
        review.findings.last_mut().unwrap().state = FindingState::Sent;
        let again = vec![
            raw(Some(&own), "src/a.rs", Some(12), "still broken"),
            raw(Some("r1-1"), "src/a.rs", Some(12), "reworded"),
        ];
        let got = import(&mut review, 2, again, &repos(), &diff());
        // Both count as raised again, though each adds an item of its own.
        assert_eq!((got.again, got.new, got.fixed), (2, 0, 0));
        let mine = review.finding(&own).unwrap();
        // Your words stay; named again, it isn't fixed but open.
        assert_eq!((&*mine.title, mine.state), ("Mine", FindingState::Open));
        let posted = review.finding("r1-1").unwrap();
        assert_eq!(posted.state, FindingState::Posted);
        assert_eq!(posted.title, "theirs");
        assert_eq!(review.finding("r2-1").unwrap().title, "still broken");
        assert_eq!(review.finding("r2-2").unwrap().title, "reworded");
    }

    #[test]
    fn the_next_run_keeps_the_review_as_the_user_saw_it() {
        let mut review = AiReview::default();
        let three = vec![
            raw(None, "src/a.rs", None, "one"),
            raw(None, "src/a.rs", None, "two"),
            raw(None, "src/a.rs", None, "three"),
        ];
        import(&mut review, 1, three, &repos(), &diff());
        assert!(review.rounds.is_empty());
        for id in ["r1-1", "r1-2"] {
            let f = review.findings.iter_mut().find(|f| f.id == id).unwrap();
            f.state = FindingState::Sent;
            f.my_fix = Some(format!("my fix of {id}"));
            f.note = format!("about {id}");
        }
        decide(&mut review, "r1-3", &Decision::Dismiss("by design".into())).unwrap();

        let again = vec![raw(Some("r1-2"), "src/a.rs", Some(11), "two, still")];
        import(&mut review, 2, again, &repos(), &diff());
        let [round] = review.rounds.as_slice() else {
            panic!("one round: {:?}", review.rounds);
        };
        assert_eq!(round.n, 1);
        let kept = |id: &str| round.findings.iter().find(|f| f.id == id).unwrap();
        // How it went, with what the user said of it.
        assert_eq!(kept("r1-1").state, FindingState::Fixed);
        assert_eq!(kept("r1-1").my_fix.as_deref(), Some("my fix of r1-1"));
        assert_eq!(kept("r1-1").note, "about r1-1");
        assert_eq!(kept("r1-3").reason, "by design");
        // Raised again: the words it had then, and still sent.
        assert_eq!(kept("r1-2").state, FindingState::Sent);
        assert_eq!(kept("r1-2").title, "two");
        assert_eq!(kept("r1-2").run, 1);
        assert_eq!(review.finding("r1-2").unwrap().title, "two, still");

        // The same run read again isn't another round; nor is a review
        // with nothing to show.
        import(&mut review, 2, Vec::new(), &repos(), &diff());
        assert_eq!(review.rounds.len(), 1);
        let mut empty = AiReview::default();
        import(&mut empty, 1, Vec::new(), &repos(), &diff());
        import(&mut empty, 2, Vec::new(), &repos(), &diff());
        assert!(empty.rounds.is_empty());
    }

    #[test]
    fn a_repeat_without_its_id_keeps_the_earlier_decision_and_says_it_changed() {
        let mut review = AiReview::default();
        let first = vec![
            raw(None, "src/a.rs", Some(12), "Off by one"),
            raw(None, "src/a.rs", Some(14), "Slow loop"),
        ];
        import(&mut review, 1, first, &repos(), &diff());
        decide(&mut review, "r1-1", &Decision::Dismiss("by design".into())).unwrap();
        // The same title on the same file, no id: the dismissed one again.
        let mut again = raw(None, "src/a.rs", Some(13), " off  by ONE");
        again.body = "worse now".into();
        let same = raw(Some("r1-2"), "src/a.rs", Some(14), "Slow loop");
        let got = import(&mut review, 2, vec![again, same], &repos(), &diff());
        assert_eq!((got.new, got.again), (0, 2));
        let f = review.finding("r1-1").unwrap();
        assert_eq!(
            (f.state, f.run, f.changed),
            (FindingState::Dismissed, 2, true)
        );
        // Raised again in the same words: not changed.
        assert!(!review.finding("r1-2").unwrap().changed);
        assert_eq!(sent_word(false, true), "in fix plan");
        assert_eq!(sent_word(false, false), "being fixed");
        assert_eq!(sent_word(true, true), "fix made");
    }

    #[test]
    fn only_a_fixed_finding_an_earlier_review_shows_leaves_the_list() {
        let state = |id: &str, state| Finding {
            id: id.into(),
            state,
            ..Finding::default()
        };
        let mut review = AiReview {
            n: 2,
            findings: vec![
                state("r1-1", FindingState::Fixed),
                state("r1-2", FindingState::Fixed),
                state("r1-3", FindingState::Open),
                state("r1-4", FindingState::Dismissed),
                state("r2-1", FindingState::Sent),
            ],
            ..AiReview::default()
        };
        let ids = |review: &AiReview| -> Vec<String> {
            review.shown().iter().map(|f| f.id.clone()).collect()
        };
        // From before rounds were kept: nowhere else to see it.
        assert_eq!(ids(&review).len(), 5);
        review.rounds.push(ReviewRound {
            n: 1,
            findings: vec![
                state("r1-1", FindingState::Fixed),
                state("r1-3", FindingState::Open),
                state("r1-4", FindingState::Dismissed),
            ],
        });
        assert_eq!(ids(&review), ["r1-2", "r1-3", "r1-4", "r2-1"]);
    }

    #[test]
    fn a_record_with_no_rounds_loads_and_none_are_written() {
        let review: AiReview = serde_json::from_str(r#"{"n": 1}"#).unwrap();
        assert!(review.rounds.is_empty());
        assert!(!serde_json::to_string(&review).unwrap().contains("rounds"));
    }

    #[test]
    fn a_sent_finding_kept_as_it_is_and_not_raised_again_is_kept() {
        let mut review = AiReview::default();
        import(
            &mut review,
            1,
            vec![raw(None, "src/a.rs", None, "one")],
            &repos(),
            &diff(),
        );
        let f = &mut review.findings[0];
        (f.state, f.made, f.kept) = (FindingState::Sent, true, true);
        import(&mut review, 2, Vec::new(), &repos(), &diff());
        let f = review.finding("r1-1").unwrap();
        assert_eq!(f.state, FindingState::Kept);
        assert!(!f.state.holds_up());
        // The user can still send it to be fixed.
        assert!(decide(&mut review, "r1-1", &Decision::Fix).is_ok());
    }

    #[test]
    fn fixes_made_on_the_code_the_review_read_settle_with_no_run() {
        let mut review = AiReview::default();
        let three = vec![
            raw(None, "src/a.rs", None, "one"),
            raw(None, "src/a.rs", None, "two"),
            raw(None, "src/a.rs", None, "three"),
        ];
        import(&mut review, 1, three, &repos(), &diff());
        let read = BTreeMap::from([("api".to_owned(), "a1".to_owned())]);
        review.reviewed = read.clone();
        let made = [(true, false), (true, true), (false, false)];
        for (f, (made, kept)) in review.findings.iter_mut().zip(made) {
            (f.state, f.made, f.kept) = (FindingState::Sent, made, kept);
        }
        // Other code: the next run checks them.
        let other = BTreeMap::from([("api".to_owned(), "a2".to_owned())]);
        assert!(review.settle_unread(&other).is_empty());
        assert_eq!(review.settle_unread(&read), ["r1-1", "r1-2"]);
        let state = |id| review.finding(id).unwrap().state;
        assert_eq!(state("r1-1"), FindingState::Fixed);
        assert_eq!(state("r1-2"), FindingState::Kept);
        // Not made yet: it waits for its fix.
        assert_eq!(state("r1-3"), FindingState::Sent);
    }

    #[test]
    fn a_sent_finding_not_raised_again_is_fixed_and_one_raised_is_open() {
        let mut review = AiReview::default();
        let three = vec![
            raw(None, "src/a.rs", None, "one"),
            raw(None, "src/a.rs", None, "two"),
            raw(None, "src/a.rs", None, "three"),
        ];
        import(&mut review, 1, three, &repos(), &diff());
        for id in ["r1-1", "r1-2"] {
            decide(&mut review, id, &Decision::Fix).unwrap();
            review
                .findings
                .iter_mut()
                .find(|f| f.id == id)
                .unwrap()
                .state = FindingState::Sent;
        }
        decide(&mut review, "r1-3", &Decision::Dismiss("by design".into())).unwrap();

        let again = vec![
            raw(Some("r1-2"), "src/a.rs", Some(11), "two, still"),
            raw(Some("r1-3"), "src/a.rs", None, "three, again"),
            raw(None, "src/a.rs", None, "four"),
        ];
        let got = import(&mut review, 2, again, &repos(), &diff());
        assert_eq!(
            got,
            Imported {
                new: 1,
                again: 2,
                fixed: 1
            }
        );
        let state = |id: &str| review.finding(id).unwrap().state;
        assert_eq!(state("r1-1"), FindingState::Fixed);
        assert_eq!(state("r1-2"), FindingState::Open);
        assert_eq!(review.finding("r1-2").unwrap().run, 2);
        assert_eq!(review.finding("r1-2").unwrap().title, "two, still");
        // Dismissed stays dismissed, with its reason.
        assert_eq!(state("r1-3"), FindingState::Dismissed);
        assert_eq!(review.finding("r1-3").unwrap().reason, "by design");
        assert_eq!(state("r2-1"), FindingState::Open);
        assert_eq!(review.open(), 2);
    }

    #[test]
    fn decisions_follow_the_state() {
        let mut review = AiReview::default();
        import(
            &mut review,
            1,
            vec![raw(None, "a", None, "t")],
            &repos(),
            &diff(),
        );
        let id = "r1-1";
        assert_eq!(
            decide(&mut review, "r7-1", &Decision::Fix),
            Err("There's no finding r7-1".into())
        );
        assert_eq!(
            decide(&mut review, id, &Decision::Dismiss("  ".into())),
            Err("Say why you dismiss r1-1".into())
        );
        assert_eq!(
            decide(&mut review, id, &Decision::Reopen),
            Err("r1-1 isn't decided yet".into())
        );
        assert_eq!(decide(&mut review, id, &Decision::Fix), Ok("to fix".into()));
        assert_eq!(review.count(FindingState::Fix), 1);
        assert_eq!(
            decide(
                &mut review,
                id,
                &Decision::Dismiss(" <b>dead</b> code ".into())
            ),
            Ok("dismissed: dead code".into())
        );
        assert_eq!(review.open(), 0);
        assert_eq!(
            decide(&mut review, id, &Decision::Reopen),
            Ok("reopened".into())
        );
        assert_eq!(review.finding(id).unwrap().reason, "");
        assert_eq!(review.first_open().unwrap().id, id);
        review.findings[0].state = FindingState::Sent;
        assert!(decide(&mut review, id, &Decision::Fix).is_err());
        review.findings[0].state = FindingState::Fixed;
        assert_eq!(
            decide(&mut review, id, &Decision::Reopen),
            Err("r1-1 is fixed already".into())
        );
    }

    fn one_finding(state: FindingState) -> AiReview {
        AiReview {
            n: 1,
            findings: vec![Finding {
                id: "r1-1".into(),
                title: "Off by one".into(),
                file: "src/a.rs".into(),
                fix: "Use ..=".into(),
                state,
                ..Finding::default()
            }],
            ..AiReview::default()
        }
    }

    #[test]
    fn an_edit_rewords_the_fix_keeps_the_reviewers_and_marks_it_to_fix() {
        let mut review = one_finding(FindingState::Open);
        edit(&mut review, "r1-1", "Use a range").unwrap();
        let f = &review.findings[0];
        assert_eq!(f.fix, "Use ..=");
        assert_eq!(f.fix_text(), "Use a range");
        assert_eq!(f.state, FindingState::Fix);
        // Left as the reviewer's, or empty, it is the reviewer's again.
        edit(&mut review, "r1-1", "Use ..=").unwrap();
        assert_eq!(review.findings[0].my_fix, None);
        edit(&mut review, "r1-1", "Mine").unwrap();
        edit(&mut review, "r1-1", "  ").unwrap();
        assert_eq!(review.findings[0].my_fix, None);
        assert_eq!(review.findings[0].fix_text(), "Use ..=");
    }

    #[test]
    fn a_comment_on_a_finding_decides_nothing_and_empty_deletes_it() {
        let mut review = one_finding(FindingState::Open);
        set_note(&mut review, "r1-1", " Mind the tests ").unwrap();
        assert_eq!(review.findings[0].note, "Mind the tests");
        assert_eq!(review.findings[0].state, FindingState::Open);
        // Rewording the fix leaves it alone.
        edit(&mut review, "r1-1", "Use a range").unwrap();
        assert_eq!(review.findings[0].note, "Mind the tests");
        set_note(&mut review, "r1-1", "  ").unwrap();
        assert_eq!(review.findings[0].note, "");
        assert_eq!(review.findings[0].state, FindingState::Fix);
        assert!(set_note(&mut review, "nope", "x").is_err());
        for state in [FindingState::Sent, FindingState::Fixed] {
            let mut review = one_finding(state);
            assert!(set_note(&mut review, "r1-1", "x").is_err(), "{state:?}");
        }
        // Dismissed, it keeps its comment, and still decides nothing.
        let mut review = one_finding(FindingState::Dismissed);
        set_note(&mut review, "r1-1", "Why not").unwrap();
        assert_eq!(review.findings[0].note, "Why not");
        set_note(&mut review, "r1-1", "").unwrap();
        assert_eq!(review.findings[0].note, "");
        assert_eq!(review.findings[0].state, FindingState::Dismissed);
    }

    /// Findings with these severities, ids `r1-1` on, all undecided.
    fn severities(of: &[Severity]) -> AiReview {
        let findings = (of.iter().enumerate())
            .map(|(i, severity)| Finding {
                id: format!("r1-{}", i + 1),
                title: format!("Finding {}", i + 1),
                severity: *severity,
                ..Finding::default()
            })
            .collect();
        AiReview {
            n: 1,
            findings,
            ..AiReview::default()
        }
    }

    fn ids(list: &[&Finding]) -> Vec<String> {
        list.iter().map(|f| f.id.clone()).collect()
    }

    #[test]
    fn the_list_goes_by_severity_and_a_decision_moves_nothing() {
        use Severity::{High, Low, Medium};
        let mut review = severities(&[Low, High, Medium, High]);
        let own = add(&mut review, "Mine").unwrap();
        let want = [own.as_str(), "r1-2", "r1-4", "r1-3", "r1-1"];
        assert_eq!(ids(&review.in_order()), want);
        // The most severe to decide comes first, past the user's own.
        assert_eq!(review.first_open().unwrap().id, "r1-2");
        decide(&mut review, "r1-2", &Decision::Fix).unwrap();
        decide(&mut review, "r1-4", &Decision::Dismiss("no".into())).unwrap();
        assert_eq!(ids(&review.in_order()), want);
        assert_eq!(review.first_open().unwrap().id, "r1-3");
    }

    #[test]
    fn fixes_reach_build_most_severe_first() {
        use Severity::{High, Low};
        let mut review = severities(&[Low, High]);
        decide(&mut review, "r1-1", &Decision::Fix).unwrap();
        decide(&mut review, "r1-2", &Decision::Fix).unwrap();
        let (n, md) = fixes_markdown(&review, "t", false);
        assert_eq!(n, 2);
        assert!(md.find("r1-2").unwrap() < md.find("r1-1").unwrap(), "{md}");
    }

    #[test]
    fn an_item_of_the_users_own_goes_for_good_until_it_is_sent() {
        let mut review = severities(&[Severity::High]);
        let id = add(&mut review, "Mine").unwrap();
        // A reviewer's finding is dismissed, not deleted.
        assert!(delete_own(&mut review, "r1-1").is_err());
        for state in [
            FindingState::Open,
            FindingState::Fix,
            FindingState::Dismissed,
        ] {
            review.findings[1].state = state;
            let (at, gone) = delete_own(&mut review, &id).unwrap();
            assert_eq!((at, gone.id.as_str()), (1, id.as_str()));
            assert!(review.finding(&id).is_none());
            restore_own(&mut review, at, gone);
            assert_eq!(review.findings[1].id, id);
            assert_eq!(review.findings[1].state, state);
        }
        for (state, why) in [(FindingState::Sent, SENT), (FindingState::Fixed, FIXED)] {
            review.findings[1].state = state;
            assert_eq!(delete_own(&mut review, &id), Err(why.to_owned()));
        }
    }

    #[test]
    fn restoring_an_item_fits_the_list_and_never_doubles_it() {
        let mut review = severities(&[]);
        let id = add(&mut review, "Mine").unwrap();
        let (_, gone) = delete_own(&mut review, &id).unwrap();
        restore_own(&mut review, 9, gone.clone());
        assert_eq!(review.findings.len(), 1);
        restore_own(&mut review, 0, gone);
        assert_eq!(review.findings.len(), 1);
    }

    #[test]
    fn an_id_of_the_users_own_is_never_given_twice() {
        let mut review = severities(&[]);
        let first = add(&mut review, "One").unwrap();
        delete_own(&mut review, &first).unwrap();
        assert_ne!(add(&mut review, "Two").unwrap(), first);
        // Nor one from a record older than `own_made`.
        let mut review = severities(&[]);
        let old = add(&mut review, "Old").unwrap();
        review.own_made = 0;
        delete_own(&mut review, &old).unwrap();
        assert_ne!(add(&mut review, "New").unwrap(), old);
        // Nor one only an earlier review still holds, in an older record.
        let mut review = severities(&[]);
        review.rounds.push(ReviewRound {
            n: 1,
            findings: vec![Finding {
                id: "u7".into(),
                yours: true,
                ..Finding::default()
            }],
        });
        assert_eq!(add(&mut review, "Next").unwrap(), "u8");
    }

    #[test]
    fn only_an_undecided_finding_or_one_to_fix_is_edited() {
        for state in [
            FindingState::Dismissed,
            FindingState::Sent,
            FindingState::Fixed,
        ] {
            let mut review = one_finding(state);
            assert!(edit(&mut review, "r1-1", "x").is_err(), "{state:?}");
            assert_eq!(review.findings[0].my_fix, None);
            assert_eq!(review.findings[0].state, state);
        }
        let mut review = one_finding(FindingState::Fix);
        assert!(edit(&mut review, "nope", "x").is_err());
        assert!(edit(&mut review, "r1-1", "x").is_ok());
    }

    #[test]
    fn what_the_user_wrote_stays_as_written_and_is_made_safe() {
        let mut review = one_finding(FindingState::Open);
        edit(&mut review, "r1-1", " keep <div> \u{202e}\u{7}here\n2nd ").unwrap();
        assert_eq!(
            review.findings[0].my_fix.as_deref(),
            Some("keep <div> here\n2nd")
        );
        // An agent's isn't.
        assert_eq!(clean("keep <div>here", false), "keep here");
    }

    #[test]
    fn the_users_words_survive_a_finding_raised_again() {
        let mut review = AiReview::default();
        let one = raw(None, "src/a.rs", Some(12), "Off by one");
        import(&mut review, 1, vec![one], &repos(), &diff());
        edit(&mut review, "r1-1", "Mine").unwrap();
        set_note(&mut review, "r1-1", "Careful").unwrap();
        review.findings[0].state = FindingState::Sent;
        let mut again = raw(Some("r1-1"), "src/a.rs", Some(12), "Still off by one");
        again.fix = "Reviewer's new".into();
        import(&mut review, 2, vec![again], &repos(), &diff());
        let f = &review.findings[0];
        assert_eq!(f.state, FindingState::Open);
        assert_eq!(f.title, "Still off by one");
        assert_eq!(f.fix, "Reviewer's new");
        assert_eq!(f.fix_text(), "Mine");
        assert_eq!(f.note, "Careful");
    }

    #[test]
    fn an_item_of_yours_is_to_fix_at_once_and_checked_by_the_next_review() {
        let mut review = AiReview {
            n: 1,
            ..AiReview::default()
        };
        assert_eq!(add(&mut review, " \n "), Err("Say what to fix".to_owned()));
        assert_eq!(
            add(&mut review, "Rename it\nIt reads badly\n").unwrap(),
            "u1"
        );
        assert_eq!(add(&mut review, "Another").unwrap(), "u2");
        let f = review.finding("u1").unwrap();
        assert_eq!(
            (f.title.as_str(), f.body.as_str()),
            ("Rename it", "It reads badly")
        );
        assert!(f.yours && f.file.is_empty());
        assert_eq!(f.state, FindingState::Fix);
        assert_eq!(review.open(), 2);
        edit_own(&mut review, "u2", "Better\nwords").unwrap();
        assert_eq!(review.finding("u2").unwrap().title, "Better");
        assert!(edit_own(&mut review, "u2", " ").is_err());
        assert!(
            edit_own(&mut review, "r1-1", "x").is_err(),
            "not the user's"
        );
        // Sent, and not raised again: fixed, like any other.
        for f in &mut review.findings {
            f.state = FindingState::Sent;
        }
        let got = import(&mut review, 2, Vec::new(), &repos(), &diff());
        assert_eq!(got.fixed, 2);
        assert_eq!(review.finding("u1").unwrap().state, FindingState::Fixed);
    }

    #[test]
    fn a_record_from_before_edits_reads_as_having_none() {
        let f: Finding = serde_json::from_str(
            r#"{"id": "r1-1", "severity": "high", "repo": "api", "file": "a", "title": "t", "run": 1}"#,
        )
        .unwrap();
        assert_eq!((f.my_fix, f.note.as_str(), f.yours), (None, "", false));
        // And nothing new is written for one with none.
        let text = serde_json::to_string(&one_finding(FindingState::Open).findings[0]).unwrap();
        for key in ["my_fix", "note", "yours"] {
            assert!(!text.contains(key), "{key}: {text}");
        }
    }

    #[test]
    fn the_fixes_carry_the_users_words_and_items() {
        let mut review = one_finding(FindingState::Open);
        edit(&mut review, "r1-1", "Use a range").unwrap();
        set_note(&mut review, "r1-1", "Mind the tests").unwrap();
        add(&mut review, "Rename it\nIt reads badly").unwrap();
        let (n, md) = fixes_markdown(&review, "Bulk edit", false);
        assert_eq!(n, 2);
        for words in [
            "The fix, as the user wants it: Use a range",
            "The user's comment: Mind the tests",
            "## u1: Rename it",
            "Added by the user",
            "It reads badly",
        ] {
            assert!(md.contains(words), "{words}: {md}");
        }
        assert!(!md.contains("Suggested fix: Use ..="), "{md}");
        assert!(!md.contains("Severity: medium\n- Where: \n"), "{md}");
    }

    #[test]
    fn only_the_users_words_ask_for_a_plan() {
        let fix = |edit: fn(&mut Finding)| {
            let mut f = Finding {
                id: "r1-1".into(),
                state: FindingState::Fix,
                ..Finding::default()
            };
            edit(&mut f);
            f
        };
        assert!(plan_why(&[fix(|_| {})], 0).is_none());
        assert!(
            plan_why(&[fix(|_| {})], 1).is_some(),
            "a comment in the diff"
        );
        assert!(plan_why(&[fix(|f| f.note = "Careful".into())], 0).is_some());
        assert!(plan_why(&[fix(|f| f.my_fix = Some("Mine".into()))], 0).is_some());
        assert!(plan_why(&[fix(|f| f.yours = true)], 0).is_some());
        // What doesn't go to the agent says nothing.
        let gone = fix(|f| {
            f.note = "Not this one".into();
            f.state = FindingState::Dismissed;
        });
        assert_eq!(plan_why(&[gone, fix(|_| {})], 0), None);
        // The page says why, naming what the user wrote.
        let noted = fix(|f| f.note = "Careful".into());
        let id = noted.id.clone();
        assert_eq!(
            plan_why(&[noted], 2),
            Some(own_words(&format!(
                "your comment on {id}, 2 comments of yours in the diff"
            )))
        );
    }

    #[test]
    fn a_plan_written_for_the_findings_has_each_as_a_fix() {
        let mut review = AiReview::default();
        let mut one = raw(None, "src/a.rs", Some(12), "Off by one");
        one.body =
            "It skips the last row.\n## Not a section\n### Nor a fix\n#[derive(Debug)]".into();
        one.fix = "Use ..=".into();
        import(
            &mut review,
            1,
            vec![
                one,
                raw(None, "b", None, "Too long"),
                raw(None, "c", None, "left"),
            ],
            &repos(),
            &diff(),
        );
        decide(&mut review, "r1-1", &Decision::Fix).unwrap();
        decide(&mut review, "r1-2", &Decision::Fix).unwrap();
        let plan = fixes_plan(&review, "Bulk edit", false);
        let ids = ["r1-1".to_owned(), "r1-2".to_owned()];
        assert_eq!(
            super::super::fix_round::missing(&plan, &ids),
            Vec::<String>::new()
        );
        assert_eq!(
            super::super::fix_round::items(&plan, &ids),
            ["r1-1: Off by one", "r1-2: Too long"]
        );
        for words in [
            "Suggested fix: Use ..=",
            "\\## Not a section",
            "#[derive(Debug)]",
        ] {
            assert!(plan.contains(words), "{words}: {plan}");
        }
        assert!(!plan.contains("left"), "{plan}");
    }

    #[test]
    fn the_fixes_read_as_markdown() {
        let mut review = AiReview::default();
        let mut one = raw(None, "src/a.rs", Some(12), "Off by one");
        one.severity = Severity::High;
        one.body = "The loop skips the last row.".into();
        one.fix = "Use ..=".into();
        import(
            &mut review,
            1,
            vec![one, raw(None, "b", None, "left open")],
            &repos(),
            &diff(),
        );
        decide(&mut review, "r1-1", &Decision::Fix).unwrap();
        let (n, md) = fixes_markdown(&review, "Bulk edit", true);
        assert_eq!(n, 1);
        for words in [
            "AI review of \u{201c}Bulk edit\u{201d}",
            "## r1-1: Off by one",
            "- Severity: high",
            "- Where: api/src/a.rs:12",
            "The loop skips the last row.",
            "Suggested fix: Use ..=",
        ] {
            assert!(md.contains(words), "{words}: {md}");
        }
        assert!(!md.contains("left open"));
        assert_eq!(location(&review.findings[0], false), "src/a.rs:12");
    }

    #[test]
    fn hunks_give_the_new_sides_ranges() {
        let diff = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +1,4 @@\n x\n++++ b/fake\n@@ -10 +11 @@ fn\n-a\n+b\ndiff --git a/gone b/gone\ndeleted file mode 100644\n--- a/gone\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n";
        let got = hunks(diff);
        assert_eq!(got["src/a.rs"], [(1, 4), (11, 11)]);
        assert_eq!(got["gone"], []);
        assert!(!got.contains_key("fake"));
    }

    #[test]
    fn the_code_is_read_with_its_diff_and_commits() {
        use crate::feature::tests::{Temp, commit, feature_over};
        let t = Temp::new();
        let f = feature_over(&t, &["api", "web"], &["web"]);
        let wt = f.repos[0].worktree.clone();
        commit(&wt, "login", "log in");
        let path = t.0.join("review.json");
        std::fs::write(&path, r#"{"findings": []}"#).unwrap();
        let read = read_code(&f, &path).unwrap();
        assert_eq!(read.text.as_deref(), Ok(r#"{"findings": []}"#));
        assert_eq!(read.diff["api"]["login"], [(1, 1)]);
        assert_eq!(read.heads["api"].len(), 40);
        assert!(!read.diff.contains_key("web"));
    }

    #[test]
    fn a_linked_projects_repository_is_placed_by_its_key() {
        let repos = vec![
            ("api".to_owned(), PathBuf::from("/w/f/api")),
            ("admin:ui".to_owned(), PathBuf::from("/a/.features/f/ui")),
            ("admin:api".to_owned(), PathBuf::from("/a/.features/f/api")),
        ];
        let at = |repo: Option<&str>, file: &str| place(repo.map(str::to_owned), file, &repos);
        assert_eq!(
            at(None, "/a/.features/f/ui/src/b.rs"),
            ("admin:ui".into(), "src/b.rs".into())
        );
        assert_eq!(
            at(Some("admin:ui"), "src/b.rs"),
            ("admin:ui".into(), "src/b.rs".into())
        );
        // A plain name only one repository has.
        assert_eq!(
            at(Some("ui"), "src/b.rs"),
            ("admin:ui".into(), "src/b.rs".into())
        );
        // `api` is the home one's key: it stays.
        assert_eq!(
            at(Some("api"), "src/b.rs"),
            ("api".into(), "src/b.rs".into())
        );
    }
}
