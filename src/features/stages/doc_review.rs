//! Reviewing a stage's file (`brief.md`, `plan.md`) in the diff view: the
//! file held as all added lines and shown as a plain page (the view's
//! `plain`), so line comments work as on code, with
//! Approve and Send back on its header (see `feature_agents`).
//!
//! It shows in the file's tab (see `doc_tab`), with the same diff a worktree
//! has (see `diff::DocOf`). The diff's vim edits change the file
//! while its agent isn't writing it (`locked`); a restore has nothing to put
//! back.
//! Sending it back tells the agent when the user edited it since it was
//! written (`artifacts::edited_since_written`). The file is read again with every
//! Git status read, so an agent writing it again shows; the comments find
//! their lines again, or say they are outdated. They are kept in the
//! feature's data dir (`<stage>-comments.json`), so closing its tab and
//! opening it again keeps them, and deleted once the file is approved or
//! sent back.
//!
//! Once its stage is done the file is only read: the header says so and
//! offers Reopen and going on to the current stage, or only going on once
//! the next stage has made something (`Feature::standing`, `stage_lock`).
//!
//! Verify's `evidence.md` shows in the same view, only read: no comments,
//! no Approve or Send back (`Gerdr::open_evidence`).

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Gerdr,
    feature::{
        Feature, Stage, Standing, Status, artifacts,
        filing::{Origin, Progress},
        fix_round::{self, FixPhase},
        page::Docs,
        review_import, store,
        verify::EVIDENCE,
    },
    features::{Job, lock_why},
    flow::client::Unsent,
    git::diff::{self, FileDiff, Hunk, Line, LineKind},
    git::repos::review::{self, Review},
    git::worktrees::diff::{ChatPlanOf, DocOf, EVIDENCE_READ_ONLY, FileOwner},
    ui::toast::Level,
};

/// Which of a feature's files a review shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DocFile {
    /// The file a stage's agent writes: `brief.md`, `plan.md`.
    Stage(Stage),
    /// Verify's `evidence.md`, only read: no comments, no Approve or Send
    /// back.
    Evidence,
    /// Discover's decision log (`artifacts::DECISIONS`), only read as the
    /// evidence is: its agent keeps it.
    Decisions,
    /// Build's log (`build.md`), only read: its agent keeps it. Opened at
    /// its `Blocked:` line while Build is blocked.
    BuildLog,
    /// The answer to research question `.0` (`artifacts::research_path`),
    /// only read as the evidence is: its agent wrote it.
    Research(u32),
    /// The fix round's plan, open or the last: reviewed as a stage's file
    /// is, and Make fixes where that has Approve.
    FixPlan,
    /// The final plan Plan review wrote, as changes to the plan: only read,
    /// as the evidence is.
    PlanChanges,
    /// Draft `k` of a stage's file, as changes to the draft before: only
    /// read, as the evidence is (see `feature::drafts`).
    DraftChanges(Stage, u32),
    /// Plan review's suggestions, flagged where they apply in Plan's
    /// `plan.md`: the plan is approved and only read, the suggestions are
    /// decided on it.
    Suggestions,
    /// Ship's plan of how to resolve conflicts with a base, of turn `.0`
    /// (`conflicts-<n>.md`): Approve resolves as planned, Send back has its
    /// agent write it again with the comments.
    ConflictPlan(u32),
    /// AI review's findings as a page (`review_import::markdown`), written
    /// by gerdr as it opens: only read, as the evidence is; they are
    /// decided on AI review's page.
    Findings,
    /// A plan card of an agent chat, by `chat::plan_review::key` of its
    /// item: a snapshot of its text, only commented on, its comments sent
    /// to the pane's agent (see `DocOf::chat`). It has no feature: every
    /// feature path returns first for it.
    ChatPlan(u64),
    /// A shipped feature's retro (`feature_retro::FILE`): Approve makes it a
    /// new feature, Send back has its agent write it again.
    Retro,
    /// A project run's proposals, by its id (`project_run`): of no
    /// feature, its files in the run's folder. Approve files them for the
    /// team or makes them a feature; Send back has a new agent write them.
    Proposal(u64),
}

impl DocFile {
    /// The stage it belongs to.
    pub fn stage(self) -> Stage {
        match self {
            DocFile::Stage(stage) => stage,
            DocFile::Evidence => Stage::Verify,
            DocFile::Decisions | DocFile::Research(_) => Stage::Discover,
            DocFile::FixPlan | DocFile::BuildLog => Stage::Build,
            DocFile::PlanChanges | DocFile::Suggestions => Stage::PlanReview,
            DocFile::ConflictPlan(_) => Stage::Ship,
            DocFile::DraftChanges(stage, _) => stage,
            DocFile::Findings => Stage::AiReview,
            DocFile::Retro | DocFile::Proposal(_) => Stage::Ship,
            // Never read for it: its paths return before any stage lookup.
            DocFile::ChatPlan(_) => Stage::Plan,
        }
    }

    /// Where its review comments are, under feature data dir `dir`.
    pub fn comments(self, dir: &Path) -> PathBuf {
        match self {
            DocFile::FixPlan => fix_round::comments_path(dir),
            // Its own: the final plan's review has Plan review's.
            DocFile::Suggestions => dir.join(SUGGESTIONS_COMMENTS),
            DocFile::ConflictPlan(n) => dir.join(format!("conflicts-{n}-comments.json")),
            // It takes none, but must not share the brief's.
            DocFile::Decisions => dir.join("decisions-comments.json"),
            DocFile::BuildLog => dir.join("build-log-comments.json"),
            DocFile::Findings => dir.join("findings-comments.json"),
            DocFile::Retro => dir.join("retro-comments.json"),
            DocFile::Proposal(id) => crate::features::project_run::comments_path(id),
            // Not under a feature's dir: by its key, as its snapshot is.
            DocFile::ChatPlan(key) => crate::chat::plan_review::comments_path(key),
            DocFile::Research(id) => dir.join(format!("research-R{id}-comments.json")),
            _ => comments_path(dir, self.stage()),
        }
    }

    /// Its name, if it has a file at all.
    pub fn name(self) -> Option<&'static str> {
        match self {
            DocFile::Stage(stage) => artifacts::name(stage),
            DocFile::Evidence => Some(EVIDENCE),
            DocFile::Decisions => Some(artifacts::DECISIONS),
            DocFile::BuildLog => artifacts::name(Stage::Build),
            DocFile::FixPlan => Some(fix_round::FILE),
            DocFile::PlanChanges => artifacts::name(Stage::PlanReview),
            DocFile::DraftChanges(stage, _) => artifacts::name(stage),
            DocFile::Suggestions => artifacts::name(Stage::Plan),
            DocFile::Findings => Some(review_import::FINDINGS),
            DocFile::Retro => Some(crate::features::retro::FILE),
            DocFile::Proposal(_) => Some(crate::features::project_run::FILE),
            // Its snapshot is named by its key: its comments say "your plan".
            DocFile::ChatPlan(_) => Some(CHAT_PLAN_NAME),
            // Named by its turn or its number: its path says it.
            DocFile::ConflictPlan(_) | DocFile::Research(_) => None,
        }
    }

    /// Where it stands, as the review's header says it, `docs` the files
    /// last read; `running`: its checks run again.
    pub fn state(self, feature: Option<&Feature>, running: bool, docs: &Docs, now: u64) -> String {
        match self {
            DocFile::Stage(stage) => state(feature, stage, docs, now),
            DocFile::Evidence => evidence_state(feature, running),
            DocFile::Decisions => decisions_state(docs.decisions),
            DocFile::BuildLog => build_log_state(feature),
            DocFile::Research(id) => research_state(feature, id),
            DocFile::FixPlan => fix_plan_state(feature, now),
            DocFile::DraftChanges(_, k) => format!("draft {k} against draft {}", k - 1),
            DocFile::PlanChanges => format!(
                "against {} \u{b7} {}",
                artifacts::name(Stage::Plan).unwrap_or("the plan"),
                state(feature, Stage::PlanReview, docs, now)
            ),
            DocFile::Suggestions => suggestions_state(feature),
            DocFile::ConflictPlan(n) => conflict_plan_state(feature, n),
            DocFile::Findings => match feature.and_then(|f| f.review.as_ref()) {
                Some(review) => format!("review {}", review.n),
                None => "no review yet".into(),
            },
            // Said from the pane's live ask, not a feature (`chat_plan_state`).
            DocFile::ChatPlan(_) => String::new(),
            DocFile::Retro => crate::features::retro::state(feature),
            DocFile::Proposal(id) => crate::features::project_run::state(id),
        }
    }

    /// Why it can't be edited now. None: it can.
    pub fn locked(self, feature: Option<&Feature>, docs: &Docs) -> Option<&'static str> {
        if feature.is_some_and(|f| f.writer.is_some()) {
            return Some(WRITTEN_ELSEWHERE);
        }
        match self {
            DocFile::Stage(stage) => locked(feature, stage, docs),
            DocFile::Evidence => Some(EVIDENCE_READ_ONLY),
            DocFile::Decisions => Some(DECISIONS_READ_ONLY),
            DocFile::BuildLog => Some(BUILD_LOG_READ_ONLY),
            DocFile::Research(_) => Some(RESEARCH_READ_ONLY),
            DocFile::Findings => Some(FINDINGS_READ_ONLY),
            DocFile::PlanChanges => Some(PLAN_CHANGES_READ_ONLY),
            DocFile::DraftChanges(..) => Some(DRAFT_CHANGES_READ_ONLY),
            DocFile::Suggestions => Some(SUGGESTIONS_READ_ONLY),
            DocFile::FixPlan => fix_plan_locked(feature),
            DocFile::ConflictPlan(n) => {
                (conflict_plan_open(feature, n).is_none()).then_some(CONFLICT_PLAN_PAST)
            }
            DocFile::ChatPlan(_) => Some(CHAT_PLAN_READ_ONLY),
            DocFile::Retro | DocFile::Proposal(_) => {
                let (origin, progress) = self.filing(feature, None)?;
                origin.locked(progress)
            }
        }
    }

    /// How far a retro's or run's proposals, written as `text`, are filed,
    /// and whose they are; none for any other file.
    pub fn filing(
        self,
        feature: Option<&Feature>,
        text: Option<&str>,
    ) -> Option<(Origin, Progress)> {
        let (origin, filing) = match self {
            DocFile::Retro => feature.map(|f| (f.retro_origin(), f.retro_filing()))?,
            DocFile::Proposal(id) => {
                crate::features::project_run::load(id).map(|r| (r.origin(), r.filing()))?
            }
            _ => return None,
        };
        let progress = filing.progress(&origin, text);
        Some((origin, progress))
    }

    /// Whether it is closed for good and why. The evidence is only read
    /// however Verify stands, and has no actions to change.
    pub fn standing(self, feature: Option<&Feature>, docs: &Docs) -> Standing {
        // Written elsewhere, it is only read here, whichever stage it is at.
        if !(self.only_read() || self.shows_changes())
            && let Some(feature) = feature.filter(|f| f.writer.is_some())
        {
            return Standing::Locked(feature.current().unwrap_or(Stage::Ship));
        }
        match (self, feature) {
            (DocFile::Stage(stage), Some(feature)) => {
                feature.standing(stage, |s| docs.written.contains(&s))
            }
            // Its suggestions are decided only while the page can decide
            // them; else it is a record.
            (DocFile::Suggestions, Some(feature))
                if !crate::features::stages::review_cards::can_decide(
                    feature,
                    Stage::PlanReview,
                ) =>
            {
                match feature.standing(Stage::PlanReview, |s| docs.written.contains(&s)) {
                    Standing::Open => Standing::Locked(Stage::PlanReview),
                    standing => standing,
                }
            }
            _ => Standing::Open,
        }
    }

    /// Where it is, under feature data dir `dir`.
    pub fn path(self, dir: &Path) -> Option<PathBuf> {
        match self {
            DocFile::DraftChanges(stage, k) => crate::feature::drafts::path(dir, stage, k),
            DocFile::ConflictPlan(n) => Some(dir.join(format!("conflicts-{n}.md"))),
            DocFile::Research(id) => Some(artifacts::research_path(dir, id)),
            DocFile::Findings => Some(findings_path(dir)),
            DocFile::ChatPlan(_) => None,
            DocFile::Proposal(id) => Some(crate::features::project_run::path(id)),
            _ => Some(dir.join(self.name()?)),
        }
    }

    /// Whether it is a file only to read, with no actions of its own: the
    /// evidence, the decision log, AI review's findings.
    pub fn only_read(self) -> bool {
        matches!(
            self,
            DocFile::Evidence
                | DocFile::Decisions
                | DocFile::BuildLog
                | DocFile::Research(_)
                | DocFile::Findings
        )
    }

    /// Whether it shows a file as changes to another, only to read: the
    /// final plan's to the plan, a draft's to the one before.
    pub fn shows_changes(self) -> bool {
        matches!(self, DocFile::PlanChanges | DocFile::DraftChanges(..))
    }
}

/// Why a chat's plan can't be edited in its review.
pub const CHAT_PLAN_READ_ONLY: &str = "A chat's plan takes comments only";
/// What a chat's plan is called in its review and its comments: not a
/// file's name, which its agent would write.
const CHAT_PLAN_NAME: &str = "your plan";
/// What Approve does to a chat's plan nothing waits on: it refuses.
pub const CHAT_PLAN_NOTHING_WAITS: &str =
    "Nothing waits on this plan: Send back sends your comments";

/// The header's state of a chat's plan whose agent `waits` on it or not:
/// what Approve and Send back come to.
pub fn chat_plan_state(waits: bool) -> String {
    match waits {
        true => "waiting for your answer".into(),
        false => "comments go to the agent as a message".into(),
    }
}

/// The title of a chat's plan `text`: its first heading, else "Plan".
pub fn chat_plan_title(text: &str) -> String {
    (text.lines())
        .find(|line| line.starts_with('#'))
        .map(|line| line.trim_start_matches('#').trim())
        .filter(|title| !title.is_empty())
        .unwrap_or("Plan")
        .to_owned()
}

/// The review of plan item `chat.item_id` of a chat in `project`'s
/// workspace, keyed `key`, its agent in folder `dir`: only commented on,
/// never closed, of no feature. It is no file: its text is the card's, and
/// its links go from `dir`.
pub fn chat_plan_doc(project: &str, key: u64, chat: ChatPlanOf, text: &str, dir: &Path) -> DocOf {
    let file = DocFile::ChatPlan(key);
    DocOf {
        project: project.to_owned(),
        slug: String::new(),
        file,
        path: dir.join(CHAT_PLAN_NAME),
        comments: crate::chat::plan_review::comments_path(key),
        title: chat_plan_title(text),
        state: chat_plan_state(chat.waits),
        text: None,
        locked: Some(CHAT_PLAN_READ_ONLY),
        filing: None,
        standing: Standing::Open,
        current: None,
        base: None,
        suggestions: None,
        chat: Some(chat),
    }
}

/// The review of project run `run`'s proposals, written as `text`: of no
/// feature, its comments in the run's folder.
pub fn proposal_doc(run: &crate::features::project_run::Run, text: &str) -> DocOf {
    let file = DocFile::Proposal(run.id);
    let origin = run.origin();
    let progress = run.filing().progress(&origin, Some(text));
    DocOf {
        project: run.project.clone(),
        slug: String::new(),
        file,
        path: crate::features::project_run::path(run.id),
        comments: crate::features::project_run::comments_path(run.id),
        title: run.what().to_owned(),
        state: crate::features::project_run::state(run.id),
        text: None,
        locked: origin.locked(progress),
        filing: Some(progress),
        standing: Standing::Open,
        current: None,
        base: None,
        suggestions: None,
        chat: None,
    }
}

/// Why a plan of conflicts no agent waits on any more takes no comment.
pub const CONFLICT_PLAN_PAST: &str = "This plan of the conflicts is past: only read";

/// The conflicts feature `feature` takes on while their plan of turn `n` is
/// written and waits for the user; none once that turn is past.
fn conflict_plan_open(feature: Option<&Feature>, n: u32) -> Option<&crate::feature::Resolving> {
    (feature?.shipping.resolving.as_ref()).filter(|r| r.n == n && r.planning)
}

/// How a plan of conflicts stands, as its review's header says it.
fn conflict_plan_state(feature: Option<&Feature>, n: u32) -> String {
    match conflict_plan_open(feature, n) {
        Some(r) => {
            let each: Vec<String> = (r.repos.iter())
                .map(|t| format!("{}: {}", t.repo, t.files.join(", ")))
                .collect();
            format!("{} with {}", each.join("; "), r.onto())
        }
        None => "past".to_owned(),
    }
}

/// Where the comments of `DocFile::Suggestions` would be kept: it takes
/// none, as it is only read, but it has a file of its own.
const SUGGESTIONS_COMMENTS: &str = "suggestions-comments.json";

/// Why the plan shown with its suggestions takes no edit or comment.
pub const SUGGESTIONS_READ_ONLY: &str =
    "This shows the approved plan with the suggestions on it, only to read";

/// How Plan review's suggestions stand, as the header of
/// `DocFile::Suggestions` says it: "2 to decide · 1 accepted", or why they
/// are only to read.
fn suggestions_state(feature: Option<&Feature>) -> String {
    use crate::feature::plan_review::State;
    let Some(feature) = feature else {
        return "feature gone".into();
    };
    let Some(review) = feature.plan_review.as_ref() else {
        return "no suggestions yet".into();
    };
    if feature.is_done(Stage::PlanReview) {
        return "Plan review done \u{b7} only to read".into();
    }
    if review.writing {
        return "the final plan is being written from these".into();
    }
    if crate::features::stages::plan_doc::frozen(Some(feature)).is_some() {
        return "only to read".into();
    }
    let open = review.open();
    let accepted = review.count(State::Accepted);
    let rejected = review.count(State::Rejected);
    let mut said = vec![format!("{open} to decide"), format!("{accepted} accepted")];
    if rejected > 0 {
        said.push(format!("{rejected} rejected"));
    }
    said.join(" \u{b7} ")
}

/// The user's comments in `review`, as a draft's card lists them: where each
/// is, by its first line quoted, and what it says.
pub fn drafts_comments(review: &Review) -> Vec<crate::feature::fix_round::Asked> {
    (review.comments.iter())
        .filter(|c| c.flag.is_none())
        .enumerate()
        .map(|(i, c)| crate::feature::fix_round::Asked {
            id: format!("C{}", i + 1),
            title: (c.lines.first())
                .map(|q| format!("line {}: {}", q.number, q.text.trim()))
                .unwrap_or_default(),
            note: c.text.clone(),
            shots: 0,
        })
        .collect()
}

/// Why a file can't be opened: what is said about it, and how loudly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    Warning(String),
    Error(String),
}

/// `text`, the file `name`, as a diff adding every line of it: one hunk,
/// lines numbered from 1, coloured as its language. An empty file has no
/// hunk.
pub fn added_file(name: &str, text: &str) -> FileDiff {
    let lines: Vec<Line> = text
        .lines()
        .enumerate()
        .map(|(i, raw)| {
            let text = diff::expand(raw);
            Line {
                kind: LineKind::Added,
                raw: (text != raw).then(|| raw.to_owned()),
                text,
                number: i + 1,
                old: 0,
                words: Vec::new(),
                syntax: Vec::new(),
            }
        })
        .collect();
    let added = lines.len();
    let hunks = match lines.is_empty() {
        true => Vec::new(),
        false => vec![Hunk {
            context: String::new(),
            lines,
            ..Hunk::default()
        }],
    };
    let mut file = FileDiff {
        path: name.to_owned(),
        code: 'A',
        hunks,
        added,
        ..FileDiff::default()
    };
    diff::colour_file(&mut file);
    file
}

pub use crate::feature::artifacts::comments_path;

/// Why the final plan's changes take no edit or comment.
pub const PLAN_CHANGES_READ_ONLY: &str =
    "This shows what the final plan changed in the plan, only to read";

/// The plan as approved, under feature data dir `dir`: what the final plan's
/// changes are against.
pub fn read_base(dir: &Path) -> Result<String, Failed> {
    let Some(path) = artifacts::path(dir, Stage::Plan) else {
        return Err(Failed::Warning("Plan has no file".into()));
    };
    std::fs::read_to_string(&path).map_err(|err| {
        tracing::warn!("reading {}: {err}", path.display());
        Failed::Error(format!("Couldn't read the plan: {err}"))
    })
}

/// Why a draft's changes take no edit or comment.
pub const DRAFT_CHANGES_READ_ONLY: &str = "This shows what a draft changed, only to read";

/// Draft `k` of `stage`'s file, under feature data dir `dir`.
fn read_draft(dir: &Path, stage: Stage, k: u32) -> Result<String, Failed> {
    let Some(path) = crate::feature::drafts::path(dir, stage, k) else {
        return Err(Failed::Warning(format!("{} has no file", stage.label())));
    };
    std::fs::read_to_string(&path).map_err(|err| match err.kind() {
        ErrorKind::NotFound => Failed::Warning(format!("Draft {k} wasn't kept")),
        _ => {
            tracing::warn!("reading {}: {err}", path.display());
            Failed::Error(format!("Couldn't read draft {k}: {err}"))
        }
    })
}

/// The lines `new` has against `old`, the file `name`, as one diff: every line
/// of `new` in one hunk, those not in `old` added, those gone from it removed,
/// as the longest run of lines in common leaves them. Past `MAX_CELLS` of
/// work, `old` is all removed and `new` all added.
pub fn changed_file(name: &str, old: &str, new: &str) -> FileDiff {
    const MAX_CELLS: usize = 4_000_000;
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let (n, m) = (a.len(), b.len());
    let mut ops: Vec<(char, &str)> = Vec::with_capacity(n + m);
    if n.saturating_mul(m) <= MAX_CELLS {
        // lcs[i][j]: the longest run in common of a[i..] and b[j..].
        let mut lcs = vec![0u32; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[at(i, j)] = match a[i] == b[j] {
                    true => lcs[at(i + 1, j + 1)] + 1,
                    false => lcs[at(i + 1, j)].max(lcs[at(i, j + 1)]),
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if a[i] == b[j] {
                ops.push((' ', a[i]));
                (i, j) = (i + 1, j + 1);
            } else if lcs[at(i + 1, j)] >= lcs[at(i, j + 1)] {
                ops.push(('-', a[i]));
                i += 1;
            } else {
                ops.push(('+', b[j]));
                j += 1;
            }
        }
        ops.extend(a[i..].iter().map(|l| ('-', *l)));
        ops.extend(b[j..].iter().map(|l| ('+', *l)));
    } else {
        ops.extend(a.iter().map(|l| ('-', *l)));
        ops.extend(b.iter().map(|l| ('+', *l)));
    }
    let mut text = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
    if !ops.is_empty() {
        text.push_str(&format!("@@ -1,{n} +1,{m} @@\n"));
        for (op, line) in ops {
            text.push(op);
            text.push_str(line);
            text.push('\n');
        }
    }
    let mut file = diff::parse(&text).pop().unwrap_or_default();
    file.path = name.to_owned();
    file.code = 'M';
    diff::colour_file(&mut file);
    file
}

/// Why an edit, a comment or Send back do nothing on an approved file.
pub const APPROVED_FILE: &str = "An approved file can't be edited: reopen it first";
/// Why those do nothing on a file of a feature another machine writes.
pub const WRITTEN_ELSEWHERE: &str =
    "This feature is written on another machine: take it over on its page to change it";
/// Why those, and Reopen, do nothing on a locked one.
pub const LOCKED_FILE: &str = "This file is locked: start over the stages after it first";

/// Where `stage` of `feature` stands, as the review's header says it:
/// lowercase, `ready for review`; `docs` is what its files were last read
/// as.
pub fn state(feature: Option<&Feature>, stage: Stage, docs: &Docs, now: u64) -> String {
    let Some(feature) = feature else {
        return "feature gone".into();
    };
    if let Some(mark) = feature.marks.get(&stage) {
        let word = match stage {
            Stage::Discover | Stage::Plan | Stage::PlanReview => "approved",
            _ => "done",
        };
        let mut state = match feature.locked_by(stage, |s| docs.written.contains(&s)) {
            Some(by) => format!("{word} \u{b7} locked: {}", lock_why(feature, by)),
            None => format!(
                "{word} {} by {}",
                crate::sys::clock::ago(now, mark.at),
                mark.by
            ),
        };
        if docs.changed.contains(&stage) {
            let name = artifacts::name(stage).unwrap_or("its file");
            state.push_str(&format!(" \u{b7} {name} changed since"));
        }
        return state;
    }
    let Some(run) = feature.runs.get(&stage) else {
        return "ready for review".into();
    };
    let state = match run.ready() {
        Some(_) => "ready for review",
        None => "agent still working",
    };
    match run.sent_back {
        0 => state.into(),
        1 => format!("{state} · sent back once"),
        n => format!("{state} · sent back {n} times"),
    }
}

/// Why `stage`'s file of `feature` can't be edited in its review now:
/// its agent is writing it, it's approved or locked, the feature is closed.
/// None: it can.
pub fn locked(feature: Option<&Feature>, stage: Stage, docs: &Docs) -> Option<&'static str> {
    let Some(feature) = feature else {
        return Some("That feature is gone");
    };
    if feature.is_done(stage) {
        return Some(
            match feature.locked_by(stage, |s| docs.written.contains(&s)) {
                Some(_) => LOCKED_FILE,
                None => APPROVED_FILE,
            },
        );
    }
    if feature.status != Status::Open {
        return Some("The feature is closed");
    }
    match feature.runs.get(&stage) {
        Some(run) if run.ready().is_none() => Some("The agent is still writing the file"),
        _ => None,
    }
}

/// Where the fix plan of `feature` stands at `now`, as its review's header
/// says it: which round's it is first.
pub fn fix_plan_state(feature: Option<&Feature>, now: u64) -> String {
    let Some(feature) = feature else {
        return "feature gone".into();
    };
    // Which round, and who asked it: the Build agent makes every round's
    // fixes, whichever stage's page it is followed on.
    let label = |round: &fix_round::FixRound| {
        let name = fix_round::label(round.n);
        match fix_round::asker(round.n, &feature.verify_fixes, &feature.fix_asked) {
            Some(stage) => format!("{name} \u{b7} asked by {}", stage.label()),
            None => name,
        }
    };
    let Some(round) = &feature.fix_round else {
        return match &feature.last_fix_round {
            Some(round) => {
                let mut said = vec![label(round), round.made()];
                let ago = |at| crate::sys::clock::ago(now, at);
                said.extend(round.ended.map(|at| format!("finished {}", ago(at))));
                said.join(" \u{b7} ")
            }
            None => "no fix plan open".into(),
        };
    };
    let state = match round.phase {
        FixPhase::Fixing if round.stalled.is_some() => STOPPED,
        FixPhase::Planning if round.stalled.is_some() => "fix plan stalled",
        FixPhase::Ready => "ready for review",
        FixPhase::CompactingToFix => "agent compacting its chat before the fixes",
        FixPhase::Fixing => "agent making the fixes",
        FixPhase::Compacting | FixPhase::Planning => "agent still working",
    };
    let mut said = vec![label(round), state.to_owned()];
    match round.sent_back {
        0 => {}
        1 => said.push("sent back once".to_owned()),
        n => said.push(format!("sent back {n} times")),
    }
    if let Some(at) = round.ready.filter(|_| round.phase == FixPhase::Ready) {
        said.push(format!("written {}", crate::sys::clock::ago(now, at)));
    }
    said.join(" \u{b7} ")
}

/// Why a fix plan can't be edited while its fixes are being made.
pub const FIXING_THEM: &str = "The agent is making these fixes";
/// Why the plan of a round that is over can't be edited.
pub const FIXES_MADE: &str =
    "These fixes are made: for more, add a comment or a finding where the feature is";
/// How a plan whose agent stopped with fixes left stands: Make fixes sends it
/// on, and it can't go back to be planned again.
pub const STOPPED: &str = "agent stopped with fixes left";

/// Why the fix plan of `feature` can't be edited in its review now.
fn fix_plan_locked(feature: Option<&Feature>) -> Option<&'static str> {
    let Some(feature) = feature else {
        return Some("That feature is gone");
    };
    match feature.fix_round.as_ref().map(|r| r.phase) {
        Some(FixPhase::Ready) => None,
        Some(FixPhase::Fixing)
            if feature
                .fix_round
                .as_ref()
                .is_some_and(|r| r.fixes_stopped()) =>
        {
            None
        }
        Some(FixPhase::Compacting | FixPhase::Planning) => {
            Some("The agent is still writing the file")
        }
        Some(FixPhase::CompactingToFix | FixPhase::Fixing) => Some(FIXING_THEM),
        None if feature.last_fix_round.is_some() => Some(FIXES_MADE),
        None => Some("No fix plan is open"),
    }
}

/// Where Verify of `feature` stands, as its evidence's header says it;
/// `running` while its checks run again.
/// Why the decision log takes no edit or comment.
pub const DECISIONS_READ_ONLY: &str = "The decisions are only read: Discover's agent keeps them";
pub const BUILD_LOG_READ_ONLY: &str = "The build log is only read: Build's agent keeps it";

/// Why a research answer takes no edit or comment.
pub const RESEARCH_READ_ONLY: &str = "The answer is only read: its research agent wrote it";

/// Why AI review's findings page takes no edit or comment.
pub const FINDINGS_READ_ONLY: &str =
    "The findings are only read here: decide them on AI review's page";

/// Where AI review's findings of the feature in data folder `dir` are written
/// to be read: in the runtime folder, as the folder of a feature another
/// machine writes is a copy that its next copy wipes; there without one.
fn findings_path(dir: &Path) -> PathBuf {
    let runtime = crate::panes::herdr::runtime_dir().map(|r| r.join("gerdr").join("findings"));
    let project = dir.parent().and_then(Path::file_name);
    match (runtime, project, dir.file_name()) {
        (Some(runtime), Some(project), Some(slug)) => {
            let name = format!("{}-{}", slug.to_string_lossy(), review_import::FINDINGS);
            runtime.join(project).join(name)
        }
        _ => dir.join(review_import::FINDINGS),
    }
}

/// What research answer `id` of `feature` answers, as its tab's header says
/// it.
fn research_state(feature: Option<&Feature>, id: u32) -> String {
    let question = feature.and_then(|f| f.research.iter().find(|r| r.id == id));
    match question {
        Some(run) => format!("R{id} \u{b7} {}", run.question),
        None => format!("R{id}"),
    }
}

/// How the decision log stands, as its tab's header says it: how many
/// decisions it holds, as last read.
/// Where Build stands, as its log's header says it.
fn build_log_state(feature: Option<&Feature>) -> String {
    let run = feature.and_then(|f| f.runs.get(&Stage::Build));
    match run.and_then(|r| r.blocked()) {
        Some(blocked) => format!("blocked: {}", blocked.why.trim_end_matches('.')),
        None => "Build's log".to_owned(),
    }
}

fn decisions_state(n: usize) -> String {
    match n {
        1 => "1 decision".to_owned(),
        n => format!("{n} decisions"),
    }
}

pub fn evidence_state(feature: Option<&Feature>, running: bool) -> String {
    let Some(feature) = feature else {
        return "feature gone".into();
    };
    let Some(run) = &feature.verify else {
        return "no run yet".into();
    };
    if running {
        let shown = run.n.saturating_sub(1);
        return format!("checks running again \u{b7} this is run {shown}");
    }
    match run.passed {
        Some(true) => format!("run {} passed", run.n),
        Some(false) => format!("run {} failed", run.n),
        None => format!("run {}", run.n),
    }
}

/// AI review's findings of `feature` written to `path` as a page to read;
/// with no review read in yet, nothing is, and it says so.
fn write_findings(feature: &Feature, path: &Path) -> Result<(), Failed> {
    let Some(review) = feature.review.as_ref() else {
        let title = &feature.title;
        let text = format!("No AI review yet for \u{201c}{title}\u{201d}");
        return Err(Failed::Warning(text));
    };
    let planning = fix_round::planning(feature.fix_round.as_ref(), Stage::AiReview);
    let text = review_import::markdown(&feature.title, review, planning);
    let wrote = (path.parent().map_or(Ok(()), std::fs::create_dir_all))
        .and_then(|()| std::fs::write(path, text));
    wrote.map_err(|err| {
        tracing::warn!("writing {}: {err}", path.display());
        Failed::Error(format!("Couldn't write the findings: {err}"))
    })
}

/// The file `path` read, or why it couldn't be, as the review says it.
fn read(path: &Path, name: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| match err.kind() {
        ErrorKind::NotFound => format!("{name} is gone"),
        _ => {
            tracing::warn!("reading {}: {err}", path.display());
            format!("Couldn't read {name}: {err}")
        }
    })
}

/// How a feature's file stands, as its tab shows it (see `DocOf`).
struct DocStands {
    state: String,
    locked: Option<&'static str>,
    filing: Option<Progress>,
    standing: Standing,
    current: Option<Stage>,
}

impl Gerdr {
    /// How `file` of feature `slug`, as `text` when read, stands now, by the
    /// latest probe of its files.
    fn doc_stands(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
        text: Option<&str>,
    ) -> DocStands {
        let feature = self.feature(project, slug);
        let none = Docs::default();
        let docs = self.feature_docs(project, slug).unwrap_or(&none);
        let running = self.busy_with(project, slug, Job::Verify).is_some();
        // Its agent working on it again: nothing to approve or send back yet.
        let writing =
            file == DocFile::Retro && feature.is_some_and(|f| self.view.retro_agent(f).busy());
        let filing = file.filing(feature, text);
        DocStands {
            // A retro's text says whether any of it is left to file.
            state: match file {
                DocFile::Retro => {
                    let progress = filing.as_ref().map(|(_, p)| *p);
                    crate::features::retro::state_as(feature, progress, writing)
                }
                _ => file.state(feature, running, docs, crate::feature::now()),
            },
            // Comments wait while its agent writes it again: none filed yet.
            locked: match &filing {
                Some((_, Progress::Open)) if writing => Some(crate::features::retro::WRITING),
                Some((origin, progress)) => origin.locked(*progress),
                None => file.locked(feature, docs),
            },
            filing: filing.map(|(_, progress)| progress),
            standing: file.standing(feature, docs),
            current: feature.and_then(Feature::current),
        }
    }

    /// Bring what the shown file's tab says of its stage up to date: the
    /// next stage may have just locked it.
    pub(crate) fn doc_stand(&mut self) {
        let Some(doc) = self.doc_of() else {
            return;
        };
        // A chat's plan stands by its agent's ask, not a feature.
        if let Some(chat) = &doc.chat {
            let waits = self.plan_ask_waits(&chat.pane_id, &chat.item_id);
            if let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut())
                && let Some(chat) = doc.chat.as_mut()
                && chat.waits != waits
            {
                chat.waits = waits;
                doc.state = chat_plan_state(waits);
            }
            return;
        }
        let stands = self.doc_stands(&doc.project, &doc.slug, doc.file, doc.text.as_deref());
        if let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut()) {
            doc.state = stands.state;
            doc.locked = stands.locked;
            doc.filing = stands.filing;
            doc.standing = stands.standing;
            doc.current = stands.current;
        }
    }

    /// `file` of feature `slug` read, as a review shows it.
    pub(crate) fn read_doc(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
    ) -> Result<(DocOf, String), Failed> {
        // Of no feature: it opens from its chat (`open_chat_plan`).
        if let DocFile::ChatPlan(_) = file {
            return Err(Failed::Warning("A chat's plan opens from its chat".into()));
        }
        if let DocFile::Proposal(_) = file {
            return Err(Failed::Warning(
                "Proposals open from the Features menu".into(),
            ));
        }
        let dir = store::dir(None, project, slug);
        let Some(path) = file.path(&dir) else {
            let stage = file.stage().label();
            return Err(Failed::Warning(format!("{stage} has no file to review")));
        };
        let Some(feature) = self.feature(project, slug) else {
            return Err(Failed::Warning("That feature is gone".into()));
        };
        let title = feature.title.clone();
        // Named by its path when its kind has no one name.
        let name = (file.name().map(str::to_owned))
            .or_else(|| Some(path.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        if file == DocFile::Findings {
            write_findings(feature, &path)?;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Err(match file {
                    DocFile::Evidence => {
                        Failed::Warning("No evidence yet: Run checks first".into())
                    }
                    DocFile::Research(id) => {
                        Failed::Warning(format!("Research R{id} isn't answered yet"))
                    }
                    DocFile::Decisions => {
                        Failed::Warning(format!("No decisions yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::BuildLog => {
                        Failed::Warning(format!("No build log yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::PlanChanges => {
                        Failed::Warning(format!("No final plan yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::Suggestions => {
                        Failed::Warning(format!("No plan yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::DraftChanges(_, k) => {
                        Failed::Warning(format!("Draft {k} of {name} wasn't kept"))
                    }
                    DocFile::Findings => {
                        Failed::Warning(format!("No AI review yet for \u{201c}{title}\u{201d}"))
                    }
                    DocFile::ConflictPlan(_) => {
                        Failed::Warning("The plan isn't written yet".into())
                    }
                    DocFile::Retro => Failed::Warning(crate::features::retro::NONE_YET.into()),
                    DocFile::Proposal(_) => {
                        Failed::Warning("Its agent hasn't written the proposals yet".into())
                    }
                    DocFile::ChatPlan(_) => {
                        Failed::Warning("A chat's plan opens from its chat".into())
                    }
                    DocFile::Stage(_) | DocFile::FixPlan => {
                        Failed::Error(format!("No {name} yet for \u{201c}{title}\u{201d}"))
                    }
                });
            }
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                return Err(Failed::Error(format!("Couldn't read {name}: {err}")));
            }
        };
        let stands = self.doc_stands(project, slug, file, Some(&text));
        let base = match file {
            DocFile::PlanChanges => Some(read_base(&dir)?),
            DocFile::DraftChanges(stage, k) => Some(read_draft(&dir, stage, k - 1)?),
            _ => None,
        };
        let doc = DocOf {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file,
            path,
            comments: file.comments(&dir),
            title,
            state: stands.state,
            text: None,
            locked: stands.locked,
            filing: stands.filing,
            standing: stands.standing,
            current: stands.current,
            base,
            // Laid on the plan once it is read (`place_suggestions`).
            suggestions: (file == DocFile::Suggestions)
                .then(|| crate::features::stages::plan_doc::SuggestionsOf::of(Some(feature), None)),
            chat: None,
        };
        Ok((doc, text))
    }

    /// Say why a file couldn't be opened.
    pub(crate) fn show_failed(&mut self, failed: Failed) {
        match failed {
            Failed::Warning(text) => self.show_warning(text),
            Failed::Error(text) => self.show_error(text),
        }
    }

    /// Show feature `slug`'s `evidence.md` (see `feature::verify`) in the
    /// same view, read-only, without Approve or Send back.
    pub fn open_evidence(&mut self, project: &str, slug: &str) {
        self.open_doc_tab(project, slug, DocFile::Evidence);
    }

    /// The file under review, if one is open.
    fn doc_of(&self) -> Option<&DocOf> {
        self.wd()?.doc()
    }

    /// Read the file under review again, and where its stage stands: a
    /// new text is shown where it stood, its comments found again.
    pub(crate) fn doc_review_read(&mut self) {
        let Some(doc) = self.doc_of() else {
            return;
        };
        // Written again from the record: its findings may be decided since.
        if doc.file == DocFile::Findings
            && let Some(feature) = self.feature(&doc.project, &doc.slug)
            && let Err(failed) = write_findings(feature, &doc.path)
        {
            return self.show_failed(failed);
        }
        let Some(doc) = self.doc_of() else {
            return;
        };
        // A chat's plan is its card's text: no file to read again.
        if let DocFile::ChatPlan(_) = doc.file {
            return self.doc_stand();
        }
        let read = read(&doc.path, &doc.name());
        // The plan the changes are against may have changed too.
        let base = (doc.file == DocFile::PlanChanges).then(|| {
            let dir = store::dir(None, &doc.project, &doc.slug);
            read_base(&dir).ok()
        });
        self.doc_stand();
        if let Some(Some(base)) = base
            && let Some(doc) = self.wd_mut().and_then(|wd| wd.doc_mut())
            && doc.base.as_ref() != Some(&base)
        {
            doc.base = Some(base);
            doc.text = None;
        }
        let env = self.worktree_env();
        let Some(wd) = self.wd_mut() else {
            return;
        };
        wd.set_doc(read, env);
        // A comment made in a browser shows here too.
        wd.take_saved_review();
    }

    /// Save the review comments on the file under review, if they
    /// changed; a failure says so. A feature's go to the flow daemon, which
    /// writes them (`Act::DocComment`), each change as its own command, and
    /// the tab then shows what it has; those of no feature (a chat's plan,
    /// a run's proposals) are written here.
    pub(crate) fn doc_save_review(&mut self) {
        let Some(wd) = self
            .wd_mut()
            .filter(|wd| wd.diff.review_dirty && wd.doc().is_some())
        else {
            return;
        };
        wd.diff.review_dirty = false;
        let Some(doc) = wd.doc().cloned() else {
            return;
        };
        if !is_feature_file(&doc.slug, doc.file) {
            let review = wd.diff.review.clone();
            return self.doc_write_review(&doc.comments, &review);
        }
        let file = doc.file;
        self.send_comment_changes(&doc.project, &doc.slug, |change| {
            crate::flow::Act::DocComment { file, change }
        });
    }

    /// Send the user's changes to the comments in the open review, each as
    /// the command `act` makes of it, then show the flow daemon's comments.
    /// A change refused keeps its words in the tab, as a comment still to
    /// send; one never done (the daemon down) keeps all the tab's comments,
    /// to send at the next save.
    pub(crate) fn send_comment_changes(
        &mut self,
        project: &str,
        slug: &str,
        act: impl Fn(DocCommentChange) -> crate::flow::Act,
    ) {
        let Some(wd) = self.wd_mut() else {
            return;
        };
        let (own, saved) = (wd.diff.review.without_findings().comments, wd.saved.clone());
        let sent = send_changes(saved, &own, |change| {
            self.comment_act(project, slug, act(change))
        });
        let Some(wd) = self.wd_mut() else {
            return;
        };
        if sent.failed {
            wd.saved = sent.saved;
            wd.diff.review_dirty = true;
        } else {
            wd.take_saved_keeping(sent.kept);
        }
    }

    /// Have the flow daemon make a change to a feature's comments by `act`:
    /// done, or why not, said.
    pub(crate) fn comment_act(
        &mut self,
        project: &str,
        slug: &str,
        act: crate::flow::Act,
    ) -> Result<(), Unsent> {
        let Some(why) = self.flow_try::<Option<String>>(project, slug, act)? else {
            return Ok(());
        };
        match why == COMMENT_CHANGED {
            true => self.show_warning(why),
            false => self.toast(why, Level::Error),
        }
        Err(Unsent::Refused)
    }

    /// Keep `review` as the comments at `path` (an empty one deletes it),
    /// saying so when that fails: of a file of no feature, kept here.
    fn doc_write_review(&mut self, path: &Path, review: &Review) {
        if let Err(err) = review::save_file(path, review) {
            tracing::warn!("saving {}: {err}", path.display());
            let what = match review.is_empty() {
                true => "delete",
                false => "save",
            };
            self.toast(format!("Couldn't {what} the review: {err}"), Level::Error);
        }
    }

    /// Approve the file under review: asked first when comments on it
    /// would go unsent.
    pub(crate) fn doc_approve(&mut self) {
        let Some(wd) = self.wd() else {
            return;
        };
        let Some(doc) = wd.doc().cloned() else {
            return;
        };
        let count = wd.diff.review.comments.len();
        // A project run's proposals, or a feature's retro: filed for the
        // team, or a feature.
        let proposals = match doc.owner() {
            // A chat's plan: allowed as the chat's Allow, while its agent waits.
            FileOwner::Chat(chat) => {
                let (pane, item) = (chat.pane_id.clone(), chat.item_id.clone());
                if !self.plan_ask_waits(&pane, &item) {
                    return self.show_warning(CHAT_PLAN_NOTHING_WAITS.into());
                }
                if count > 0 {
                    return self.ask_allow_plan_unsent(pane, item, count);
                }
                return self.allow_chat_plan_now(&pane, &item);
            }
            FileOwner::Run(_) => true,
            FileOwner::Feature { .. } => doc.file == DocFile::Retro,
        };
        if proposals {
            if let Some(origin) = self.proposals_origin(&doc.project, &doc.slug, doc.file) {
                self.approve_proposals(origin);
            }
            return;
        }
        if doc.file == DocFile::FixPlan {
            if let Some(why) = self.fixes_refusal(&doc.project, &doc.slug) {
                return self.show_warning(why);
            }
            if count > 0 {
                let back = !doc.state.contains(STOPPED);
                return self.ask_make_fixes_unsent(doc.project, doc.slug, count, back);
            }
            return self.make_fixes_now(&doc.project, &doc.slug);
        }
        // The plan is approved already: what its suggestions come to is the
        // final plan.
        if doc.file == DocFile::Suggestions {
            return self.flow_act::<()>(&doc.project, &doc.slug, crate::flow::Act::WriteFinalPlan);
        }
        // A plan of conflicts approved: resolved as planned.
        if let DocFile::ConflictPlan(_) = doc.file {
            return self.approve_conflict_plan(&doc.project, &doc.slug, doc.file);
        }
        self.approve_doc(&doc.project, &doc.slug, doc.file.stage());
    }

    /// Allow the plan of item `item_id` pane `pane_id`'s agent waits on,
    /// from its review: its comments deleted, the pane's tab shown.
    pub(crate) fn allow_chat_plan_now(&mut self, pane_id: &str, item_id: &str) {
        if !self.plan_ask_waits(pane_id, item_id) {
            return self.show_warning(CHAT_PLAN_NOTHING_WAITS.into());
        }
        self.allow_plan(pane_id);
        self.chat_plan_done(item_id);
    }

    /// The comments on plan item `item_id` went to its agent, or were let
    /// go: deleted, as a feature's file's are once done with (`doc_done`).
    fn chat_plan_done(&mut self, item_id: &str) {
        let file = DocFile::ChatPlan(crate::chat::plan_review::key(item_id));
        let project = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .filter_map(|tab| tab.review()?.wd.doc())
            .find(|d| d.file == file)
            .map(|d| d.project.clone());
        self.doc_done(&project.unwrap_or_default(), "", file);
    }

    /// Approve `stage`'s file of feature `slug`, from its review or from
    /// the stage's page: asked first when comments on it would go unsent,
    /// refused while its tab has one being written.
    pub(crate) fn approve_doc(&mut self, project: &str, slug: &str, stage: Stage) {
        let count = match self.doc_comments(project, slug, DocFile::Stage(stage)) {
            Ok(review) => review.comments.len(),
            Err(why) => return self.show_warning(why.into()),
        };
        // Not ready: said before its comments are asked about.
        if let Some(why) = self.view.approve_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        if count > 0 {
            let name = artifacts::name(stage).unwrap_or("its file");
            let (project, slug) = (project.to_owned(), slug.to_owned());
            return self.ask_approve_unsent(project, slug, stage, name, count);
        }
        self.approve_doc_now(project, slug, stage);
    }

    /// The comments on `file` of feature `slug`: its open review's, else
    /// those saved with it. Refused while its tab has one being written.
    pub(crate) fn doc_comments(
        &self,
        project: &str,
        slug: &str,
        file: DocFile,
    ) -> Result<Review, &'static str> {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        let tab = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .filter_map(|tab| tab.review())
            .map(|r| &r.wd)
            .find(|wd| wd.doc().is_some_and(is_it));
        match tab {
            Some(wd) if wd.diff.editing.is_some() => Err(crate::git::worktrees::diff::DRAFT_OPEN),
            Some(wd) => Ok(wd.diff.review.clone()),
            None => {
                let dir = store::dir(None, project, slug);
                Ok(review::load_file(&file.comments(&dir)))
            }
        }
    }

    /// Approve `stage` of feature `slug`: the stage marked done, then its
    /// review comments deleted and its review closed if open. A refused
    /// approval keeps both.
    pub(crate) fn approve_doc_now(&mut self, project: &str, slug: &str, stage: Stage) {
        if self.flow_act::<bool>(project, slug, crate::flow::Act::Approve { stage }) {
            self.doc_done(project, slug, DocFile::Stage(stage));
        }
    }

    /// The fix plan of feature `slug` is approved: the fixes go, then its
    /// comments are deleted and its review closed; the agent shows only if
    /// it waits for its prompt (`show_build_agent`). A refusal keeps them all.
    pub(crate) fn make_fixes_now(&mut self, project: &str, slug: &str) {
        if let Some(why) = self.fixes_refusal(project, slug) {
            return self.show_warning(why);
        }
        if self.flow_act::<bool>(project, slug, crate::flow::Act::MakeFixes) {
            self.doc_done(project, slug, DocFile::FixPlan);
            self.close_done_doc_tabs(project, slug, |file| file == DocFile::FixPlan);
            self.show_build_agent(project, slug);
        }
    }

    /// See `View::fixes_refusal`.
    fn fixes_refusal(&self, project: &str, slug: &str) -> Option<String> {
        self.view.fixes_refusal(project, slug)
    }

    /// Send the file under review back to its agent with `comments`
    /// (Markdown): its comments deleted, the review closed.
    pub(crate) fn doc_send_back(&mut self, comments: String) {
        let Some(doc) = self.doc_of().cloned() else {
            return;
        };
        // A chat's plan: to its agent, as why its ask is denied or a line.
        // One refused keeps the comments.
        if let Some(chat) = doc.chat {
            return match self.send_plan_back(&chat.pane_id, &chat.item_id, &comments) {
                Ok(()) => self.chat_plan_done(&chat.item_id),
                Err(why) => {
                    tracing::warn!("sending plan {} back: {why}", chat.item_id);
                    self.show_error(format!("Couldn't send the comments: {why}"))
                }
            };
        }
        let sent = (self.wd())
            .map(|wd| drafts_comments(&wd.diff.review))
            .unwrap_or_default();
        self.send_back_doc(&doc.project, &doc.slug, doc.file, comments, sent);
    }

    /// Send `file` of feature `slug` back to its agent with `comments`
    /// (Markdown), from its review or the phone: its comments deleted, its
    /// review closed. `sent`: the comments it holds, kept with the draft
    /// they are on, for its card.
    pub(crate) fn send_back_doc(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
        comments: String,
        sent: Vec<crate::feature::fix_round::Asked>,
    ) {
        // Of no feature: its review sends it (`doc_send_back`).
        if let DocFile::ChatPlan(_) = file {
            return;
        }
        if matches!(file, DocFile::Proposal(_) | DocFile::Retro) {
            if let Some(origin) = self.proposals_origin(project, slug, file) {
                self.send_back_proposals(origin, comments);
            }
            return;
        }
        if file == DocFile::FixPlan {
            return self.flow_act::<()>(
                project,
                slug,
                crate::flow::Act::FixPlanSendBack { comments },
            );
        }
        // The suggestions' notes go back to their reviewer.
        if file == DocFile::Suggestions {
            return self.flow_act::<()>(project, slug, crate::flow::Act::AskReviewer);
        }
        if let DocFile::ConflictPlan(_) = file {
            return self.send_back_conflict_plan(project, slug, file, comments);
        }
        // One no longer waiting is refused there: the comments stay.
        let waiting = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(file.stage()));
        if waiting {
            self.doc_done(project, slug, file);
        }
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::SendBack {
                stage: file.stage(),
                comments,
            },
        );
        let stage = file.stage();
        let act = crate::flow::Act::SentBackComments { stage, sent };
        self.flow_act::<()>(project, slug, act);
    }

    /// `file` of feature `slug` is approved or sent back: its comments
    /// deleted, in the file and in its tab if it has one, and that tab, if
    /// it shows, gives way to the feature's. The tab stays, for the next
    /// look at the file; a run's proposals, of no feature, close theirs.
    pub(crate) fn doc_done(&mut self, project: &str, slug: &str, file: DocFile) {
        let dir = store::dir(None, project, slug);
        if is_feature_file(slug, file) {
            let act = crate::flow::Act::DocComment {
                file,
                change: DocCommentChange::Clear,
            };
            // Why not is said; the comments then stay, to look at again.
            self.comment_act(project, slug, act).ok();
        } else {
            self.doc_write_review(&file.comments(&dir), &Review::default());
        }
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        let tabs = self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs);
        for wd in tabs.filter_map(|tab| tab.review_mut()).map(|r| &mut r.wd) {
            if wd.doc().is_some_and(is_it) {
                wd.diff.review = Review::default();
                wd.diff.review_dirty = false;
                wd.saved.clear();
            }
        }
        let shown = self.doc_of().filter(|d| is_it(d));
        let Some((run, to)) = shown.map(|d| {
            (
                matches!(d.owner(), FileOwner::Run(_)),
                d.owner().gives_way(),
            )
        }) else {
            return;
        };
        self.doc_review_read();
        // A run's proposals are done with: their tab closes, and gives way
        // as it does.
        if run {
            if let Some(t) = self.workspace().map(|ws| ws.active_tab) {
                self.close_tab(t);
            }
        } else {
            self.give_way(to);
        }
    }

    /// Read `file` of feature `slug` again if its tab shows.
    pub(crate) fn doc_reread_shown(&mut self, project: &str, slug: &str, file: DocFile) {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file == file;
        if self.doc_of().is_some_and(is_it) {
            self.doc_review_read();
        }
    }
}

/// A change to the line comments on one of a feature's files
/// (`Act::DocComment`): the flow daemon writes them, for every client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocCommentChange {
    /// A comment on lines `first` to `last` (from 1) of the file as it is now.
    Add {
        first: usize,
        last: usize,
        text: String,
    },
    /// Comment `at` says `text` now, if it still says `was`.
    Edit {
        at: usize,
        was: String,
        text: String,
    },
    /// Comment `at` goes, if it still says `was`.
    Delete { at: usize, was: String },
    /// A comment on the whole file, on no line.
    OnFile { text: String },
    /// A desktop's Add: `comment` as its review wrote it (removed lines
    /// quoted, the pane it was made in); in Code review, a browser's too,
    /// quoting the diff's lines as `DiffOf` gave them.
    Insert { comment: review::Comment },
    /// The file is done with (approved, sent back): its comments all go.
    Clear,
}

/// Whether `a` and `b` are on the same lines, made in the same pane.
fn same_place(a: &review::Comment, b: &review::Comment) -> bool {
    (&a.root, &a.path, &a.lines, a.made_in) == (&b.root, &b.path, &b.lines, b.made_in)
}

/// The changes that make the user's comments `was` into `now`, made in
/// order: what a desktop's review sends after each change of the user's.
pub(crate) fn comment_changes(
    was: &[review::Comment],
    now: &[review::Comment],
) -> Vec<DocCommentChange> {
    let (mut changes, mut at, mut j) = (Vec::new(), 0, 0);
    for (i, old) in was.iter().enumerate() {
        let new = now.get(j);
        if new == Some(old) {
            (at, j) = (at + 1, j + 1);
        } else if let Some(new) = new.filter(|n| was.get(i + 1) != Some(*n) && same_place(n, old)) {
            let (was, text) = (old.text.clone(), new.text.clone());
            changes.push(DocCommentChange::Edit { at, was, text });
            (at, j) = (at + 1, j + 1);
        } else {
            let was = old.text.clone();
            changes.push(DocCommentChange::Delete { at, was });
        }
    }
    let added = now[j..].iter().cloned();
    changes.extend(added.map(|comment| DocCommentChange::Insert { comment }));
    changes
}

/// What became of the user's comment changes sent one by one
/// (`send_changes`).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sent {
    /// The comments as the flow daemon has them after what was done.
    pub(crate) saved: Vec<review::Comment>,
    /// The user's words in a change refused, still to send.
    pub(crate) kept: Vec<review::Comment>,
    /// One never got done (the daemon down): none after it was sent.
    pub(crate) failed: bool,
}

/// Send the changes from `saved` to `own` in turn by `send`: what came of
/// them. A refused one goes on to the next, its words kept; one not done
/// stops there.
pub(crate) fn send_changes(
    mut saved: Vec<review::Comment>,
    own: &[review::Comment],
    mut send: impl FnMut(DocCommentChange) -> Result<(), Unsent>,
) -> Sent {
    let mut kept = Vec::new();
    for change in comment_changes(&saved, own) {
        let mine = match &change {
            DocCommentChange::Insert { comment } => Some(comment.clone()),
            DocCommentChange::Edit { at, text, .. } => saved.get(*at).map(|c| review::Comment {
                text: text.clone(),
                ..c.clone()
            }),
            _ => None,
        };
        match send(change.clone()) {
            Ok(()) => {
                let was = Review {
                    comments: std::mem::take(&mut saved),
                    ..Review::default()
                };
                saved = changed_comments(was.clone(), None, change)
                    .unwrap_or(was)
                    .comments;
            }
            Err(Unsent::Refused) => kept.extend(mine),
            Err(Unsent::Failed) => {
                return Sent {
                    saved,
                    kept,
                    failed: true,
                };
            }
        }
    }
    Sent {
        saved,
        kept,
        failed: false,
    }
}

/// Whether `file` of feature `slug` is a feature's, its comments the flow
/// daemon's to write: a chat's plan and a run's proposals are of none.
fn is_feature_file(slug: &str, file: DocFile) -> bool {
    !slug.is_empty() && !matches!(file, DocFile::ChatPlan(_) | DocFile::Proposal(_))
}

/// Why a comment wasn't changed: another client changed it first.
pub const COMMENT_CHANGED: &str = "That comment changed since: look again";

/// `file` of feature dir `dir`, as a comment on its lines names it: its
/// review's top folder and its name there, as a desktop's review has them.
fn comment_place(file: DocFile, dir: &Path) -> Option<(PathBuf, String)> {
    let path = file.path(dir)?;
    let root = path.parent()?.to_path_buf();
    let name = match file.name() {
        Some(name) => name.to_owned(),
        None => path.file_name()?.to_string_lossy().into_owned(),
    };
    Some((root, name))
}

/// `review` changed by `change`, `file` of feature dir `dir` read for the
/// lines a new comment quotes; why not, if not.
pub(crate) fn changed_doc_comments(
    review: Review,
    file: DocFile,
    dir: &Path,
    change: DocCommentChange,
) -> Result<Review, String> {
    changed_comments(review, Some((file, dir)), change)
}

/// `review` changed by `change`: of `doc` (a file and its feature dir), read
/// for the lines a new comment quotes; of none, Code review's, where only a
/// comment quoting its lines (`Insert`) is added. Why not, if not.
pub(crate) fn changed_comments(
    mut review: Review,
    doc: Option<(DocFile, &Path)>,
    change: DocCommentChange,
) -> Result<Review, String> {
    // Before the findings, as a desktop's review puts them.
    let before_flags = |review: &Review| {
        (review.comments.iter().position(|c| c.flag.is_some())).unwrap_or(review.comments.len())
    };
    let place = || {
        let (file, dir) = doc.ok_or("Comment on the diff's lines")?;
        comment_place(file, dir).ok_or("It has no file to comment on")
    };
    let same = |review: &Review, at: usize, was: &str| {
        (review.comments.get(at)).is_some_and(|c| c.flag.is_none() && c.text == was)
    };
    match change {
        DocCommentChange::Clear => return Ok(Review::default()),
        DocCommentChange::Insert { comment } => {
            if comment.text.trim().is_empty() {
                return Err("Write the comment first".into());
            }
            review.comments.insert(before_flags(&review), comment);
        }
        DocCommentChange::OnFile { text } => {
            let (root, name) = place()?;
            if text.trim().is_empty() {
                return Err("Write the comment first".into());
            }
            let comment = review::Comment {
                root,
                path: name,
                text: text.trim_end().to_owned(),
                ..review::Comment::default()
            };
            review.comments.insert(before_flags(&review), comment);
        }
        DocCommentChange::Add { first, last, text } => {
            let (root, name) = place()?;
            if text.trim().is_empty() {
                return Err("Write the comment first".into());
            }
            let read = read(&root.join(&name), &name)?;
            let lines: Vec<&str> = read.lines().collect();
            if first == 0 || first > last || last > lines.len() {
                return Err(format!("{name} has no such lines now: look again"));
            }
            let quoted = (first..=last)
                .map(|n| review::Quoted {
                    kind: LineKind::Added,
                    number: n,
                    text: diff::expand(lines[n - 1]),
                })
                .collect();
            let comment = review::Comment {
                root,
                path: name,
                lines: quoted,
                text: text.trim_end().to_owned(),
                ..review::Comment::default()
            };
            review.comments.insert(before_flags(&review), comment);
        }
        DocCommentChange::Edit { at, was, text } => {
            if !same(&review, at, &was) {
                return Err(COMMENT_CHANGED.into());
            }
            if text.trim().is_empty() {
                return Err("Write the comment first".into());
            }
            review.comments[at].text = text.trim_end().to_owned();
        }
        DocCommentChange::Delete { at, was } => {
            if !same(&review, at, &was) {
                return Err(COMMENT_CHANGED.into());
            }
            review.comments.remove(at);
        }
    }
    Ok(review)
}

impl crate::flow::engine::Engine {
    /// Change the line comments on `file` of feature `slug` (see
    /// `DocCommentChange`): the daemon is the one that writes them, so a
    /// desktop and a browser see the same. Why not, if not.
    pub(crate) fn change_doc_comments(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
        change: DocCommentChange,
    ) -> Option<String> {
        if self.feature(project, slug).is_none() {
            return Some(format!("No feature {slug} in {project}"));
        }
        // Of no feature: a desktop keeps those itself.
        if matches!(file, DocFile::ChatPlan(_) | DocFile::Proposal(_)) {
            return Some("Not a feature's file".into());
        }
        let dir = store::dir(None, project, slug);
        let path = file.comments(&dir);
        let review = match changed_doc_comments(review::load_file(&path), file, &dir, change) {
            Ok(review) => review,
            Err(why) => return Some(why),
        };
        if let Err(err) = review::save_file(&path, &review) {
            tracing::warn!("saving {}: {err}", path.display());
            return Some(format!("Couldn't save the comments: {err}"));
        }
        // Every desktop showing it takes them in at once.
        self.doc_reread_shown(project, slug, file);
        None
    }

    /// `stage`'s file of feature `slug` is approved or sent back: the line
    /// comments saved on it go, as a desktop's review deletes them, for a
    /// client that has none.
    pub(crate) fn drop_doc_comments(&mut self, project: &str, slug: &str, stage: Stage) {
        let path = DocFile::Stage(stage).comments(&store::dir(None, project, slug));
        if let Err(err) = review::save_file(&path, &Review::default()) {
            tracing::warn!("deleting {}: {err}", path.display());
            self.show_warning(format!("Couldn't delete the comments on it: {err}"));
        }
    }

    /// Keep comments `sent` with feature `slug`'s `stage` draft just sent
    /// back, for its card.
    pub(crate) fn sent_back_comments(
        &mut self,
        project: &str,
        slug: &str,
        stage: crate::feature::Stage,
        sent: Vec<crate::feature::fix_round::Asked>,
    ) {
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(draft) = crate::feature::drafts::latest(&mut f.drafts, stage)
                .filter(|d| d.sent_back.is_some() && d.comments.is_empty())
        {
            draft.comments = sent;
            self.save_feature(project, slug);
        }
    }
}

impl crate::flow::view::View {
    /// Why feature `slug`'s fixes can't be made now, as `make_fixes_now`
    /// says it: asked first, so nothing is asked in vain.
    pub(crate) fn fixes_refusal(&self, project: &str, slug: &str) -> Option<String> {
        // Planned while the checks run: what they fail later goes in first.
        let planned_early = (self.feature(project, slug)).is_some_and(|f| {
            (f.fix_round.as_ref()).is_some_and(|r| {
                r.stage == Stage::Verify && r.trail.run == f.verify.as_ref().map(|v| v.n)
            })
        });
        if planned_early && self.checks_under_way(project, slug) {
            let title = (self.feature(project, slug)).map_or("", |f| f.title.as_str());
            return Some(format!(
                "The checks of \u{201c}{title}\u{201d} still run: make the fixes once they end, as what fails later joins the plan"
            ));
        }
        self.checks_refusal(project, slug)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::agents::StageRun;

    #[test]
    fn line_comments_are_added_edited_and_deleted_with_no_desktop() {
        let dir = std::env::temp_dir().join(format!("gerdr-doc-comments-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("brief.md"), "# Goal\n\nOne\n\tTwo\n").expect("file");
        let file = DocFile::Stage(Stage::Discover);
        let change = |review, change| changed_doc_comments(review, file, &dir, change);
        let add = |first, last, text: &str| DocCommentChange::Add {
            first,
            last,
            text: text.into(),
        };
        let review = change(Review::default(), add(3, 4, "Say why")).expect("added");
        let c = &review.comments[0];
        // As a desktop's review quotes a doc: its lines all added, tabs expanded.
        assert_eq!(
            (c.root.as_path(), c.path.as_str()),
            (dir.as_path(), "brief.md")
        );
        let lines: Vec<(usize, &str)> = c
            .lines
            .iter()
            .map(|q| (q.number, q.text.as_str()))
            .collect();
        assert_eq!(lines, [(3, "One"), (4, &diff::expand("\tTwo"))]);
        assert!(c.lines.iter().all(|q| q.kind == LineKind::Added));
        assert!(change(review.clone(), add(4, 9, "x")).is_err());
        assert!(change(review.clone(), add(1, 1, "  ")).is_err());
        let edit = |was: &str| DocCommentChange::Edit {
            at: 0,
            was: was.into(),
            text: "Say why, with a case".into(),
        };
        // Changed elsewhere first: refused, nothing lost.
        assert_eq!(
            change(review.clone(), edit("other")),
            Err(COMMENT_CHANGED.into())
        );
        let review = change(review, edit("Say why")).expect("edited");
        assert_eq!(review.comments[0].text, "Say why, with a case");
        let gone = DocCommentChange::Delete {
            at: 0,
            was: "Say why, with a case".into(),
        };
        let review = change(review, gone).expect("deleted");
        assert!(review.comments.is_empty());
        let review = change(review, add(1, 1, "Keep")).expect("added");
        assert_eq!(
            change(review, DocCommentChange::Clear),
            Ok(Review::default())
        );
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[test]
    fn a_desktops_changes_go_one_at_a_time_and_keep_a_browsers() {
        let dir = std::env::temp_dir().join(format!("gerdr-desk-comments-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("brief.md"), "# Goal\n\nOne\n").expect("file");
        let file = DocFile::Stage(Stage::Discover);
        let send = |review: Review, was: &[review::Comment], now: &[review::Comment]| {
            (comment_changes(was, now).into_iter())
                .try_fold(review, |r, c| changed_doc_comments(r, file, &dir, c))
        };
        let texts = |r: &Review| {
            r.comments
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
        };
        let mine = review::Comment {
            root: dir.clone(),
            path: "brief.md".into(),
            text: "Mine".into(),
            made_in: review::MadeIn::Preview,
            ..review::Comment::default()
        };
        // The desktop adds its comment, as written.
        let daemon = send(Review::default(), &[], std::slice::from_ref(&mine)).expect("added");
        assert_eq!(daemon.comments, [mine.clone()]);
        let saved = daemon.comments.clone();
        // A browser adds one before the desktop's next change.
        let theirs = DocCommentChange::Add {
            first: 3,
            last: 3,
            text: "Theirs".into(),
        };
        let daemon = changed_doc_comments(daemon, file, &dir, theirs).expect("theirs");
        let mut now = saved.clone();
        now[0].text = "Mine, longer".into();
        let daemon = send(daemon, &saved, &now).expect("edited");
        assert_eq!(texts(&daemon), ["Mine, longer", "Theirs"]);
        assert_eq!(daemon.comments[0].made_in, review::MadeIn::Preview);
        // The browser deletes the desktop's: its edit is refused, not put back.
        let saved = daemon.comments.clone();
        let gone = DocCommentChange::Delete {
            at: 0,
            was: "Mine, longer".into(),
        };
        let daemon = changed_doc_comments(daemon, file, &dir, gone).expect("deleted");
        let mut now = saved.clone();
        now[0].text = "Mine again".into();
        assert_eq!(
            send(daemon.clone(), &saved, &now),
            Err(COMMENT_CHANGED.into())
        );
        assert_eq!(texts(&daemon), ["Theirs"]);
        std::fs::remove_dir_all(&dir).expect("clean");
        // Deletes, a middle one and all, name what they drop where it is then.
        let c = |text: &str| review::Comment {
            text: text.into(),
            ..review::Comment::default()
        };
        let del = |at, was: &str| DocCommentChange::Delete {
            at,
            was: was.into(),
        };
        let (a, b, x) = (c("a"), c("b"), c("x"));
        let abx = [a.clone(), b.clone(), x.clone()];
        assert_eq!(
            comment_changes(&abx, &[a.clone(), x.clone()]),
            [del(1, "b")]
        );
        assert_eq!(
            comment_changes(&abx, &[]),
            [del(0, "a"), del(0, "b"), del(0, "x")]
        );
        assert_eq!(comment_changes(&abx, &abx), []);
    }

    #[test]
    fn comment_changes_not_done_keep_the_users_words() {
        let c = |text: &str| review::Comment {
            text: text.into(),
            ..review::Comment::default()
        };
        let saved = vec![c("a"), c("b")];
        let own = [c("a, edited"), c("b"), c("new")];
        // The daemon out of reach: nothing after the first is sent, the
        // tab keeps its own, and its next save sends all again.
        let mut asked = 0;
        let sent = send_changes(saved.clone(), &own, |_| {
            asked += 1;
            Err(Unsent::Failed)
        });
        assert_eq!(asked, 1);
        assert!(sent.failed);
        assert_eq!(sent.saved, saved);
        assert_eq!(comment_changes(&sent.saved, &own).len(), 2);
        // The edit refused (changed since): its words are kept, still to
        // send, and the rest goes on.
        let sent = send_changes(saved.clone(), &own, |change| match change {
            DocCommentChange::Edit { .. } => Err(Unsent::Refused),
            _ => Ok(()),
        });
        assert!(!sent.failed);
        assert_eq!(sent.kept, [c("a, edited")]);
        assert_eq!(sent.saved, [c("a"), c("b"), c("new")]);
        // A new one refused is kept too; all done, nothing is.
        let sent = send_changes(saved.clone(), &own, |change| match change {
            DocCommentChange::Insert { .. } => Err(Unsent::Refused),
            _ => Ok(()),
        });
        assert_eq!(sent.kept, [c("new")]);
        let sent = send_changes(saved, &own, |_| Ok(()));
        assert_eq!((sent.saved, sent.kept), (own.to_vec(), vec![]));
    }

    #[test]
    fn the_suggestions_show_on_the_plan_only_read_decided_while_they_can_be() {
        use crate::feature::plan_review::{PlanReview, State, Suggestion};
        let file = DocFile::Suggestions;
        let docs = Docs::default();
        assert_eq!(file.stage(), Stage::PlanReview);
        assert_eq!(file.name(), Some("plan.md"));
        let dir = Path::new("/d");
        assert_eq!(file.path(dir), Some(PathBuf::from("/d/plan.md")));
        assert_eq!(file.comments(dir), dir.join(SUGGESTIONS_COMMENTS));
        let mut f = crate::features::tests::feature("login", Vec::new(), 2);
        // The plan is approved: never edited here.
        assert_eq!(file.locked(Some(&f), &docs), Some(SUGGESTIONS_READ_ONLY));
        assert_eq!(file.state(Some(&f), false, &docs, 0), "no suggestions yet");
        let one = |id: &str, state| Suggestion {
            id: id.into(),
            state,
            ..Suggestion::default()
        };
        f.plan_review = Some(PlanReview {
            n: 1,
            stamp: Some((1, 1)),
            suggestions: vec![
                one("r1-1", State::Open),
                one("r1-2", State::Accepted),
                one("r1-3", State::Rejected),
            ],
            ..PlanReview::default()
        });
        // Open, and said how they stand, only while the page decides them.
        let open = crate::features::stages::review_cards::can_decide(&f, Stage::PlanReview);
        assert_eq!(file.standing(Some(&f), &docs) == Standing::Open, open);
        let state = file.state(Some(&f), false, &docs, 0);
        match open {
            true => assert_eq!(state, "1 to decide \u{b7} 1 accepted \u{b7} 1 rejected"),
            false => assert_eq!(state, "only to read"),
        }
        f.plan_review.as_mut().unwrap().writing = true;
        assert_eq!(
            file.standing(Some(&f), &docs),
            Standing::Locked(Stage::PlanReview)
        );
        assert_eq!(
            file.state(Some(&f), false, &docs, 0),
            "the final plan is being written from these"
        );
        let mut done = crate::features::tests::feature("login", Vec::new(), 3);
        done.plan_review = f.plan_review.clone();
        assert_ne!(file.standing(Some(&done), &docs), Standing::Open);
        assert_eq!(
            file.state(Some(&done), false, &docs, 0),
            "Plan review done \u{b7} only to read"
        );
    }

    #[test]
    fn the_last_fix_plan_is_only_read() {
        let mut f = crate::feature::tests::feature("a", 1);
        assert_eq!(fix_plan_state(Some(&f), 100), "no fix plan open");
        assert_eq!(fix_plan_locked(Some(&f)), Some("No fix plan is open"));
        f.last_fix_round = Some(crate::feature::fix_round::FixRound {
            n: 1,
            what: "1 finding".into(),
            input: "/d/a.md".into(),
            stage: Stage::Verify,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 1,
            ready: None,
            stalled: None,
            give_back: Default::default(),
            items: Vec::new(),
            done: 0,
            ended: None,
            trail: Default::default(),
        });
        assert_eq!(
            fix_plan_state(Some(&f), 100),
            "Fix round 1 \u{b7} fixes made"
        );
        f.last_fix_round.as_mut().unwrap().items = vec!["One".into(), "Two".into()];
        f.last_fix_round.as_mut().unwrap().done = 2;
        f.last_fix_round.as_mut().unwrap().ended = Some(880);
        assert_eq!(
            fix_plan_state(Some(&f), 1_000),
            "Fix round 1 \u{b7} 2 of 2 made \u{b7} finished 2m ago"
        );
        assert_eq!(fix_plan_locked(Some(&f)), Some(FIXES_MADE));
    }

    #[test]
    fn a_file_shows_as_one_hunk_of_added_lines() {
        let file = added_file("brief.md", "# Brief\n\n\tTabbed\n");
        assert_eq!(
            (file.path.as_str(), file.code, file.added),
            ("brief.md", 'A', 3)
        );
        assert_eq!(file.hunks.len(), 1);
        let lines = &file.hunks[0].lines;
        assert!(
            lines
                .iter()
                .all(|l| l.kind == LineKind::Added && l.old == 0)
        );
        let numbers: Vec<usize> = lines.iter().map(|l| l.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(lines[2].text, "    Tabbed");
        assert_eq!(lines[2].raw(), "\tTabbed");
        assert_eq!(lines[0].raw, None);
        // Nothing in it: no hunk.
        let empty = added_file("plan.md", "");
        assert!(empty.hunks.is_empty() && empty.added == 0);
    }

    #[test]
    fn comments_are_kept_per_stage_in_the_feature_dir() {
        let dir = Path::new("/data/features/p/login");
        assert_eq!(
            comments_path(dir, Stage::Discover),
            dir.join("discover-comments.json")
        );
        assert_eq!(
            comments_path(dir, Stage::Plan),
            dir.join("plan-comments.json")
        );
    }

    #[test]
    fn the_header_says_where_the_stage_stands() {
        let mut f = crate::features::tests::feature("login", Vec::new(), 0);
        let docs = Docs::default();
        let state = |f: Option<&Feature>, docs: &Docs| state(f, Stage::Discover, docs, 0);
        assert_eq!(state(None, &docs), "feature gone");
        assert_eq!(state(Some(&f), &docs), "ready for review");
        let run = StageRun {
            n: 1,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Discover, run);
        assert_eq!(state(Some(&f), &docs), "agent still working");
        let run = f.runs.get_mut(&Stage::Discover).unwrap();
        run.phase = crate::feature::run::Phase::Gate { at: 5 };
        run.sent_back = 2;
        assert_eq!(
            state(Some(&f), &docs),
            "ready for review · sent back 2 times"
        );
    }

    #[test]
    fn an_approved_file_says_so_and_what_holds_it() {
        let f = crate::features::tests::feature("login", Vec::new(), 1);
        let by = &f.marks[&Stage::Discover].by;
        let state = |docs: &Docs| state(Some(&f), Stage::Discover, docs, 0);
        let mut docs = Docs::default();
        assert!(state(&docs).starts_with("approved "));
        assert!(state(&docs).ends_with(&format!(" by {by}")));
        assert_eq!(
            DocFile::Stage(Stage::Discover).standing(Some(&f), &docs),
            Standing::Approved
        );
        assert_eq!(
            locked(Some(&f), Stage::Discover, &docs),
            Some(APPROVED_FILE)
        );
        docs.changed.insert(Stage::Discover);
        assert!(state(&docs).ends_with("\u{b7} brief.md changed since"));
        docs.changed.clear();
        docs.written.insert(Stage::Plan);
        assert_eq!(state(&docs), "approved \u{b7} locked: Plan has plan.md");
        assert_eq!(
            DocFile::Stage(Stage::Discover).standing(Some(&f), &docs),
            Standing::Locked(Stage::Plan)
        );
        assert_eq!(locked(Some(&f), Stage::Discover, &docs), Some(LOCKED_FILE));
        // The evidence has no actions to close.
        assert_eq!(DocFile::Evidence.standing(Some(&f), &docs), Standing::Open);
        // What another machine writes is only read here, at any stage.
        let mut seen = f.clone();
        seen.writer = Some("m1".into());
        let file = DocFile::Stage(Stage::Discover);
        assert!(matches!(
            file.standing(Some(&seen), &docs),
            Standing::Locked(_)
        ));
        assert_eq!(file.locked(Some(&seen), &docs), Some(WRITTEN_ELSEWHERE));
    }

    #[test]
    fn the_file_is_edited_only_while_its_agent_isnt_writing_it() {
        let mut f = crate::features::tests::feature("login", Vec::new(), 0);
        let docs = Docs::default();
        let locked = |f: Option<&Feature>| locked(f, Stage::Discover, &docs);
        assert_eq!(locked(None), Some("That feature is gone"));
        assert_eq!(locked(Some(&f)), None);
        let run = StageRun {
            n: 1,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Discover, run);
        let writing = Some("The agent is still writing the file");
        assert_eq!(locked(Some(&f)), writing);
        f.runs.get_mut(&Stage::Discover).unwrap().phase =
            crate::feature::run::Phase::Gate { at: 5 };
        assert_eq!(locked(Some(&f)), None);
        f.status = Status::Abandoned;
        assert_eq!(locked(Some(&f)), Some("The feature is closed"));
    }

    #[test]
    fn a_chat_plan_is_of_no_feature_and_says_what_its_comments_come_to() {
        let chat = |waits| ChatPlanOf {
            pane_id: "w1-1".into(),
            item_id: "toolu_1".into(),
            waits,
        };
        let dir = Path::new("/w/app");
        let doc = chat_plan_doc("p", 7, chat(false), "Intro\n## Cache the tokens\n", dir);
        assert_eq!(doc.file, DocFile::ChatPlan(7));
        assert_eq!((doc.project.as_str(), doc.slug.as_str()), ("p", ""));
        assert_eq!(doc.title, "Cache the tokens");
        assert_eq!(doc.state, "comments go to the agent as a message");
        assert_eq!(doc.locked, Some(CHAT_PLAN_READ_ONLY));
        assert_eq!(doc.standing, Standing::Open);
        assert_eq!(doc.path.parent(), Some(dir));
        assert_eq!(DocFile::ChatPlan(7).path(dir), None);
        assert_eq!(doc.comments, crate::chat::plan_review::comments_path(7));
        assert_eq!(doc.name(), "your plan");
        assert!(!doc.only_read() && !doc.closed());
        let waiting = chat_plan_doc("p", 7, chat(true), "", dir);
        assert_eq!(waiting.state, "waiting for your answer");
        assert_eq!(waiting.title, "Plan");
        assert_eq!(chat_plan_title("#\n# \n"), "Plan");
    }

    #[test]
    fn the_findings_page_is_only_read_and_kept_out_of_the_feature_folder() {
        let file = DocFile::Findings;
        let f = crate::features::tests::feature("login", Vec::new(), 4);
        let docs = Docs::default();
        assert!(file.only_read());
        assert_eq!(file.stage(), Stage::AiReview);
        assert_eq!(file.locked(Some(&f), &docs), Some(FINDINGS_READ_ONLY));
        assert_eq!(file.state(Some(&f), false, &docs, 0), "no review yet");
        let dir = Path::new("/data/features/home/login");
        let path = file.path(dir).unwrap();
        match crate::panes::herdr::runtime_dir() {
            Some(run) => assert_eq!(path, run.join("gerdr/findings/home/login-findings.md")),
            None => assert_eq!(path, dir.join("findings.md")),
        }
        assert_ne!(file.comments(dir), comments_path(dir, Stage::AiReview));
    }

    #[test]
    fn the_evidence_header_says_how_the_run_went() {
        let mut f = crate::features::tests::feature("login", Vec::new(), 4);
        assert_eq!(evidence_state(None, false), "feature gone");
        assert_eq!(evidence_state(Some(&f), false), "no run yet");
        f.verify = Some(crate::feature::verify::VerifyRun {
            n: 2,
            passed: Some(false),
            ..Default::default()
        });
        assert_eq!(evidence_state(Some(&f), false), "run 2 failed");
        assert_eq!(
            evidence_state(Some(&f), true),
            "checks running again \u{b7} this is run 1"
        );
        f.verify.as_mut().unwrap().passed = Some(true);
        assert_eq!(evidence_state(Some(&f), false), "run 2 passed");
    }

    #[test]
    fn the_final_plans_changes_show_against_the_plan() {
        let old = "# Plan\nKeep\nGone\nAlso kept\n";
        let new = "# Plan\nKeep\nNew line\nAlso kept\nAt the end\n";
        let file = changed_file("final-plan.md", old, new);
        let kinds: Vec<(LineKind, &str)> = (file.hunks.iter())
            .flat_map(|h| &h.lines)
            .map(|l| (l.kind, l.text.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (LineKind::Context, "# Plan"),
                (LineKind::Context, "Keep"),
                (LineKind::Removed, "Gone"),
                (LineKind::Added, "New line"),
                (LineKind::Context, "Also kept"),
                (LineKind::Added, "At the end"),
            ]
        );
        assert_eq!((file.added, file.removed), (2, 1));
        assert_eq!(file.path, "final-plan.md");
        // The same text has no change to show.
        let same = changed_file("final-plan.md", old, old);
        assert_eq!((same.added, same.removed), (0, 0));
    }

    #[test]
    fn a_drafts_changes_are_against_the_draft_before_only_to_read() {
        let file = DocFile::DraftChanges(Stage::Plan, 3);
        let dir = Path::new("/d");
        assert_eq!(file.path(dir), Some(PathBuf::from("/d/drafts/plan-3.md")));
        assert_eq!(file.name(), Some("plan.md"));
        assert_eq!(file.stage(), Stage::Plan);
        assert!(file.shows_changes() && DocFile::PlanChanges.shows_changes());
        assert!(!DocFile::Stage(Stage::Plan).shows_changes());
        assert_eq!(
            file.locked(None, &Docs::default()),
            Some(DRAFT_CHANGES_READ_ONLY)
        );
        assert_eq!(
            file.state(None, false, &Docs::default(), 0),
            "draft 3 against draft 2"
        );
        // What goes back is listed by where it is and what it says.
        let review = Review {
            comments: vec![review::Comment {
                lines: vec![review::Quoted {
                    number: 4,
                    text: "  Run nightly ".into(),
                    ..Default::default()
                }],
                text: "Hourly?".into(),
                ..Default::default()
            }],
            ..Review::default()
        };
        let sent = drafts_comments(&review);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].id.as_str(), sent[0].title.as_str()),
            ("C1", "line 4: Run nightly")
        );
        assert_eq!(sent[0].note, "Hourly?");
    }
}
