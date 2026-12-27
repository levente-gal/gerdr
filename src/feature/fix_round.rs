//! A fix round: work sent back to a done Build agent goes through a plan the
//! user reviews first.
//!
//! Whatever asks for the fixes (Verify's failures, AI review's findings, Code
//! review's comments, Manual test's failures), the round goes the same way:
//! a fresh Build agent writes `fix-plan.md` and changes no code, the user
//! reads it, comments and sends it back as often as it takes, and then that
//! same agent makes the fixes. No chat grows over the rounds, so none is
//! compacted. A feature has one round open at a time.
//!
//! Make fixes skips the planning, beside Plan fixes wherever it is: gerdr
//! writes the plan from what was sent (AI review's findings, Code review's
//! comments, Verify's and Manual test's failures) and the fixes go at once,
//! what the user wrote as written. The rest of the round is the same.
//!
//! A round that is over keeps its plan to read, not to change. It can be
//! sent again only by its name, with nothing new to send where the feature
//! is: its boxes are unticked then, so it ends once the agent ticks them anew.
//!
//! The plan must speak of everything the round was sent. gerdr lists its
//! fixes in the build log, apart from the milestones, and the round is over
//! once every one is ticked: an agent resting before that is told to go on,
//! and one that won't is the user's to send again or drop. A tick also marks
//! the AI review findings it covers (`mark_made`), and Manual test's
//! failures (`mark_criteria_made`), so those pages show them made as they go.
//!
//! This is the round's record and what decides its next step. Gerdr's side
//! is `crate::features::stages::fix`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use super::{
    Stage, artifacts,
    manual::{ManualTest, Verdict},
    review_import::{AiReview, FindingState},
    verify::{Evidence, VerifyRun},
};
use crate::{
    ai_work::context::Context,
    config::FixesSettings,
    feature::watch::{Look, Presence, REST, Work},
};

/// The plan the agent writes, in the feature data dir.
pub const FILE: &str = "fix-plan.md";
/// The comments on it, in the feature data dir.
pub const COMMENTS: &str = "fix-plan-comments.json";
/// The section a plan must have, and not leave empty.
pub const FIXES: &str = "Fixes";
/// The section of a plan grouping its fixes, in the order to make them.
pub const GROUPS: &str = "Groups";
/// How many fixes a fix group holds where the plan doesn't group them.
pub const GROUP_SIZE: usize = 3;

/// The head of a fix plan gerdr writes itself for feature `title`, up to its
/// empty `FIXES` section: `from` says what it was written from and where to
/// look ("gerdr wrote this from …").
pub fn header(title: &str, from: &str) -> String {
    format!("# Fix plan of \u{201c}{title}\u{201d}\n\ngerdr wrote this from {from}\n\n## {FIXES}\n")
}

/// How a round stands once every fix of it is ticked in the build log.
pub const SENT: &str = "fixes made";
/// How many times an agent resting with no more fixes ticked is told to go
/// on before the user is asked.
pub const GO_ONS: u32 = 1;
/// What stands for a plan's fixes that it doesn't list one by one.
pub const ALL_FIXES: &str = "All the fixes of the plan";
/// What a round's heading in the build log says before its number.
const ROUND: &str = "Fix round";

/// Where a round stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FixPhase {
    /// The agent compacts its chat: only on a round saved before each round
    /// got a fresh agent.
    #[default]
    Compacting,
    /// The agent writes the plan.
    Planning,
    /// The plan waits for the user.
    Ready,
    /// The user said to make the fixes: the agent compacts its chat first.
    /// Only on a round saved before each round got a fresh agent.
    CompactingToFix,
    /// The agent makes the fixes.
    Fixing,
}

/// What a round took from where it came from, given back if it is dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GiveBack {
    /// Nothing: Verify's failures stay on its run.
    #[default]
    Nothing,
    /// AI review's findings marked sent, by id, and the user's comments
    /// taken with them, as they were kept (`comments`).
    Findings {
        ids: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comments: Option<PathBuf>,
    },
    /// Code review's comments, as they were kept, and the ids they went by.
    Comments {
        copy: PathBuf,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<String>,
    },
    /// Manual test's failures marked sent, by criterion id and text.
    Manual { checks: Vec<(String, String)> },
}

/// An open round, kept in `feature.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixRound {
    /// Counts the feature's rounds, from 1.
    pub n: u32,
    /// What it is about, for the log, the toasts and the prompts: "2
    /// findings", "Verify's failures".
    pub what: String,
    /// The file saying what to fix.
    pub input: PathBuf,
    /// The stage that asked: its page shows the round.
    pub stage: Stage,
    #[serde(default)]
    pub phase: FixPhase,
    /// How many times the plan was sent back.
    #[serde(default)]
    pub sent_back: u32,
    /// Unix seconds it was last told to write the plan: an older file
    /// doesn't count.
    #[serde(default)]
    pub asked: u64,
    /// Unix seconds the plan came to wait for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<u64>,
    /// Why the agent isn't getting on with the plan, as said to the user
    /// once: it stopped without one, or its tab is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled: Option<String>,
    #[serde(default)]
    pub give_back: GiveBack,
    /// What the agent must tick in the build log for the round to end: read
    /// from its plan once that waits, and settled when the fixes go.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    /// How many of them were ticked when last read.
    #[serde(default)]
    pub done: u32,
    /// Its fix groups, settled with `items`: none on a round from before
    /// they were kept, one group of every fix (`FixRound::group_items`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<FixGroup>,
    /// The group its agent makes now, from 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub group: usize,
    /// The user is asked who makes the next group, its agent being full:
    /// the feature waits for them (`GateKind::FixAgentFull`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<GroupAsk>,
    /// Unix seconds it was over, its fixes made: none while open, and on one
    /// over before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
    /// What it leaves to show once over (see `Trail`).
    #[serde(default, skip_serializing_if = "Trail::is_empty")]
    pub trail: Trail,
}

/// What a round leaves for the page of the stage that asked, over or not:
/// what it was asked to fix as that stage said it then, who made the fixes,
/// and where each repository's code stood before and after them, for its
/// diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trail {
    /// Unix seconds its fixes first went to the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub went: Option<u64>,
    /// The Build agent they went to, and its model; empty if not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Each touched repository's HEAD, by `Repo::key`, before the fixes: what
    /// the round's diff starts from. Empty until read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub from: BTreeMap<String, String>,
    /// The same once the round is over: where its diff ends. Empty until
    /// then, and its diff goes up to each HEAD.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub to: BTreeMap<String, String>,
    /// What it was asked to fix: Manual test's failures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<Asked>,
    /// Unix seconds the user dropped it, before its fixes were all made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
    /// Whether gerdr wrote its list of fixes, no agent planned them: it has
    /// no plan to open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unplanned: bool,
    /// The run of the stage that asked it was asked from: AI review's or
    /// Verify's. None on a round from before that was kept (`run_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u32>,
    /// The Build run started for it, which plans it and makes its fixes:
    /// work for the round goes there while it is the Build agent, else to a
    /// fresh one. None until one starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_run: Option<u32>,
    /// How full the context of the Build agent making its fixes was when
    /// last read: once it is over, how full it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<crate::ai_work::context::Context>,
    /// How full the context of the agent that wrote its plan was when its
    /// fixes first went: none on a round gerdr listed the fixes of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_context: Option<crate::ai_work::context::Context>,
    /// What each fix group sent cost its agent, in the order they went.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupTokens>,
}

/// A fix group: the fixes of a round its agent is given at once, the next
/// only once those are ticked, so a fresh agent can take over between them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixGroup {
    /// What the plan calls it: "api/prices"; empty where gerdr grouped them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its fixes, by their place in the round's `items`.
    pub items: Vec<usize>,
}

/// Once a group was done, who makes group `group` (from 0) is the user's
/// to say: with one agent for the fixes, that agent being full; with a
/// fresh one per group (`keep`), the agent there being small enough to
/// keep. Unanswered, it goes on as the fix switch says once `due`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupAsk {
    pub group: usize,
    /// Its agent's context then.
    pub context: Context,
    /// Unix seconds it was asked.
    pub at: u64,
    /// Whether it asks to keep the agent there, under `[fixes] keep_below`
    /// with a fresh agent per group: else to start a fresh one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// The user put it off (Esc): it waits for them, never going on alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

impl GroupAsk {
    /// Unix seconds from which it goes on unanswered: none when held, or
    /// with `[fixes] ask_wait` 0.
    pub fn due(&self, limits: FixesSettings) -> Option<u64> {
        (!self.held && limits.ask_wait > 0).then(|| self.at.saturating_add(limits.ask_wait))
    }

    /// What its countdown says at unix seconds `now`, `fresh` the fix
    /// switch: "a fresh agent in 1:42", or "waits for you" when held.
    pub fn countdown(&self, fresh: bool, limits: FixesSettings, now: u64) -> String {
        match self.due(limits) {
            None => "waits for you".to_owned(),
            Some(due) => format!(
                "{} in {}",
                fallback_said(fresh),
                clock(due.saturating_sub(now))
            ),
        }
    }
}

/// Who makes the next fixes unanswered, as the fix switch says (`fresh`).
pub fn fallback_said(fresh: bool) -> &'static str {
    match fresh {
        true => "a fresh agent",
        false => "this agent",
    }
}

/// `secs` as a countdown says it: "1:42".
pub fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// What a fix group cost the agent making it, read as `Feature::contexts_read`
/// reads the Build agent's context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTokens {
    /// The group, from 0.
    pub group: usize,
    /// The Build run making it.
    pub run: u32,
    /// Whether a fresh agent started on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// Tokens in the agent's context as it went: 0 for a fresh one, none
    /// where they weren't read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// Its agent's context as last read while it was the group at work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
    /// Whether that context shrank on the way: compacted, what the group
    /// cost can't be told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compacted: bool,
    /// Whether it went to its agent with the ask of who makes it left
    /// unanswered (`GroupAsk::due`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unanswered: bool,
}

impl GroupTokens {
    /// The tokens its group took: none when not known.
    pub fn used(&self) -> Option<u64> {
        let to = self.context?.used;
        (!self.compacted).then_some(())?;
        to.checked_sub(self.from?)
    }

    /// What its group's line says of it: " · run 10 (fresh) · 131k · 47k
    /// tokens".
    pub fn tail(&self) -> String {
        let mut line = format!(" \u{b7} run {}", self.run);
        if self.fresh {
            line.push_str(" (fresh)");
        }
        if self.unanswered {
            line.push_str(" (no answer)");
        }
        if let Some(c) = self.context {
            line.push_str(&format!(
                " \u{b7} {}",
                crate::ai_work::context::short(c.used)
            ));
        }
        if let Some(used) = self.used() {
            let used = crate::ai_work::context::short(used);
            line.push_str(&format!(" \u{b7} {used} tokens"));
        }
        line
    }
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Trail {
    pub fn is_empty(&self) -> bool {
        *self == Trail::default()
    }
}

/// One thing a round was asked to fix, as it was said then: a later word
/// on it (a criterion tried again) doesn't change what the round was for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Its id: `AC-2`.
    pub id: String,
    /// What it is: the criterion's text.
    pub title: String,
    /// What went wrong, in the user's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// How many screenshots went with it.
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub shots: usize,
}

/// How many rounds over a feature keeps (`Feature::past_rounds`): the oldest
/// go first.
pub const PAST_KEPT: usize = 40;

/// Keep `round`, over or dropped, in `past`: in place of an earlier record of
/// it (a round sent again ends again), the oldest past `PAST_KEPT` gone.
pub fn keep_past(past: &mut Vec<FixRound>, round: FixRound) {
    past.retain(|r| r.n != round.n);
    past.push(round);
    past.sort_by_key(|r| r.n);
    let extra = past.len().saturating_sub(PAST_KEPT);
    past.drain(..extra);
}

/// Where the code stood before and after the fixes of `round`, per
/// repository: `(key, from, to)`, `to` none while it goes on (up to HEAD).
/// Repositories whose code didn't move are left out once it is over.
pub fn span(round: &FixRound) -> Vec<(String, String, Option<String>)> {
    let trail = &round.trail;
    let over = round.over_at().is_some();
    (trail.from.iter())
        .filter_map(|(key, from)| {
            let to = trail.to.get(key).cloned();
            match (over, &to) {
                (true, None) if !trail.to.is_empty() => None,
                (_, Some(to)) if to == from => None,
                _ => Some((key.clone(), from.clone(), to)),
            }
        })
        .collect()
}

/// Whether `round`, the feature's open fix round, still has its plan to
/// make for what `stage` asked: what went to it waits on the plan, not on
/// the agent's fixes ("in fix plan", not "being fixed").
pub fn planning(round: Option<&FixRound>, stage: Stage) -> bool {
    round.is_some_and(|r| {
        r.stage == stage
            && matches!(
                r.phase,
                FixPhase::Compacting | FixPhase::Planning | FixPhase::Ready
            )
    })
}

impl FixRound {
    /// Unix seconds it was over: its fixes made, or dropped.
    pub fn over_at(&self) -> Option<u64> {
        self.ended.or(self.trail.dropped)
    }

    /// The code reads `heads` (by `Repo::key`) at unix seconds `at`: where its
    /// diff ends, once over, if not known yet and read since. Whether it took
    /// them.
    pub fn code_read(&mut self, heads: &BTreeMap<String, String>, at: u64) -> bool {
        let over = self.over_at().is_some_and(|over| at >= over);
        if !over || self.trail.from.is_empty() || !self.trail.to.is_empty() || heads.is_empty() {
            return false;
        }
        self.trail.to = heads.clone();
        true
    }

    /// Whether it asks who makes its next group with the feature waiting
    /// on it (sidebar, inbox): one agent full. The ask to keep a small
    /// agent with a fresh one per group goes on alone, quietly.
    pub fn asks_loud(&self) -> bool {
        self.asking.is_some_and(|a| !a.keep)
    }

    /// How the round stands, as a stage's card and rail say it: lowercase.
    pub fn line(&self) -> String {
        let total = self.items.len();
        match (self.phase, self.stalled.is_some()) {
            // Its chat compacted first is the agent's housekeeping: the
            // activity says it, the stage's status says what it is for.
            (FixPhase::Compacting, _) => "planning fixes".into(),
            (FixPhase::CompactingToFix, _) => "making fixes".into(),
            (FixPhase::Planning, true) => "fix plan stalled".into(),
            (FixPhase::Planning, false) => "planning fixes".into(),
            (FixPhase::Ready, _) => "fix plan ready".into(),
            (FixPhase::Fixing, true) => {
                format!("fixes stopped \u{b7} {} of {total} made", self.done)
            }
            (FixPhase::Fixing, false) if self.asking.is_some_and(|a| a.keep) => {
                format!("keep agent? \u{b7} {} of {total} made", self.done)
            }
            (FixPhase::Fixing, false) if self.asking.is_some() => {
                format!("agent full \u{b7} {} of {total} made", self.done)
            }
            (FixPhase::Fixing, false) if total == 0 => "making fixes".into(),
            (FixPhase::Fixing, false) => {
                format!("making fixes \u{b7} {} of {total} made", self.done)
            }
        }
    }

    /// How far its fixes got, once over, as its card says it: "2 of 2 made".
    pub fn made(&self) -> String {
        match self.items.len() {
            0 => SENT.to_owned(),
            total => format!("{} of {total} made", (self.done as usize).min(total)),
        }
    }

    /// Whether it still waits for the agent's plan or the user's word: the
    /// code isn't being changed for it yet.
    pub fn before_fixing(&self) -> bool {
        !matches!(self.phase, FixPhase::CompactingToFix | FixPhase::Fixing)
    }

    /// Whether its agent stopped with fixes left: the user's turn.
    pub fn fixes_stopped(&self) -> bool {
        self.phase == FixPhase::Fixing && self.stalled.is_some()
    }

    /// The fixes its plan lists, to show ahead of the build log: none while
    /// the plan is being written, as an older reading no longer holds then.
    pub fn planned(&self) -> &[String] {
        match self.phase {
            FixPhase::Compacting | FixPhase::Planning => &[],
            FixPhase::Ready | FixPhase::CompactingToFix | FixPhase::Fixing => &self.items,
        }
    }

    /// Whether the user can tell the agent to make the fixes now.
    pub fn can_make_fixes(&self) -> bool {
        self.phase == FixPhase::Ready || self.fixes_stopped()
    }

    /// Whether the user can drop it now: not with the agent making fixes.
    pub fn can_drop(&self) -> bool {
        self.before_fixing() || self.fixes_stopped() || self.asking.is_some()
    }

    /// Whether an agent wrote it a plan by now: none while it plans, nor on
    /// a round gerdr listed the fixes of.
    pub fn has_plan(&self) -> bool {
        !self.trail.unplanned && !matches!(self.phase, FixPhase::Compacting | FixPhase::Planning)
    }

    /// What dropping it is called: its plan once there is one, else the
    /// round itself.
    pub fn drop_label(&self) -> &'static str {
        match self.has_plan() {
            true => "Drop plan\u{2026}",
            false => "Drop fix round\u{2026}",
        }
    }

    /// How many fix groups it has: one where they weren't kept.
    pub fn group_count(&self) -> usize {
        self.groups.len().max(1)
    }

    /// Whether its agent makes fixes with groups after the current one:
    /// its rest then isn't news, gerdr sends it on or asks.
    pub fn more_groups(&self) -> bool {
        self.phase == FixPhase::Fixing
            && self.ended.is_none()
            && self.group + 1 < self.group_count()
    }

    /// The fixes of group `g`: every one on a round from before groups.
    pub fn group_items(&self, g: usize) -> Vec<&str> {
        match self.groups.get(g) {
            Some(group) => (group.items.iter())
                .filter_map(|&i| self.items.get(i))
                .map(String::as_str)
                .collect(),
            None if self.groups.is_empty() => self.items.iter().map(String::as_str).collect(),
            None => Vec::new(),
        }
    }

    /// How group `g` is named for the user: "api/prices (F1, F3)", or its
    /// fixes where the plan gave no name.
    pub fn group_said(&self, g: usize) -> String {
        let items = self.group_items(g);
        let ids: Vec<&str> = (items.iter())
            .map(|item| item_id(item).unwrap_or(item))
            .collect();
        match self.groups.get(g).map(|group| group.name.as_str()) {
            Some(name) if !name.is_empty() => format!("{name} ({})", ids.join(", ")),
            _ => items.join("; "),
        }
    }

    /// The first group with fixes in `left` (those not ticked), from 0.
    pub fn first_open_group(&self, left: &[String]) -> Option<usize> {
        (0..self.group_count()).find(|&g| {
            self.group_items(g)
                .iter()
                .any(|item| left.iter().any(|l| l == item))
        })
    }

    /// Which of `left` are its current group's.
    pub fn group_left<'a>(&self, left: &'a [String]) -> Vec<&'a str> {
        let mine = self.group_items(self.group);
        (left.iter())
            .filter(|l| mine.contains(&l.as_str()))
            .map(String::as_str)
            .collect()
    }

    /// A line per fix group, for its card: "Group 2 · api/prices (F1, F3)
    /// · run 10 (fresh) · 131k · 47k tokens"; none with one group. The
    /// group asked of says so, and `wait`, its countdown.
    pub fn group_lines(&self, wait: Option<&str>) -> Vec<String> {
        if self.group_count() < 2 {
            return Vec::new();
        }
        (0..self.group_count())
            .map(|g| {
                let mut line = format!("Group {} \u{b7} {}", g + 1, self.group_said(g));
                if let Some(t) = self.trail.groups.iter().rev().find(|t| t.group == g) {
                    line.push_str(&t.tail());
                }
                match self.asking.filter(|a| a.group == g) {
                    Some(a) if a.keep => line.push_str(" \u{b7} asks: keep its agent?"),
                    Some(_) => line.push_str(" \u{b7} waits: its agent is full"),
                    None => {}
                }
                if let Some(wait) = wait.filter(|_| self.asking.is_some_and(|a| a.group == g)) {
                    line.push_str(&format!(" \u{b7} {wait}"));
                }
                line
            })
            .collect()
    }

    /// The ids of what it was asked to fix, where those have ids: its plan
    /// must speak of each.
    pub fn ids(&self) -> Vec<String> {
        match &self.give_back {
            GiveBack::Findings { ids, .. } => ids.clone(),
            GiveBack::Comments { ids, .. } => ids.clone(),
            GiveBack::Manual { checks } => checks.iter().map(|(id, _)| id.clone()).collect(),
            GiveBack::Nothing => Vec::new(),
        }
    }
}

/// A fix round Code review's comments started, kept for that stage's page once
/// the round is gone, as `FixRound` only holds the latest. The comments are in
/// the round's copy (`comments_copy`); a dropped round leaves no record, as they
/// went back to the diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentFix {
    /// `FixRound::n`.
    pub round: u32,
    /// The ids of the comments whose fix the Build agent made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
}

/// Where the comments round `n` took from Code review are kept, under feature
/// data dir `dir`.
pub fn comments_copy(dir: &Path, n: u32) -> PathBuf {
    dir.join("prompts")
        .join(format!("fix-plan-{n}-comments.json"))
}

/// How many lines saying why a check failed a `VerifyFix` keeps.
const WHY_LINES: usize = 2;

/// A fix round Verify's failures started, kept for Build's page once the run
/// and the round are gone: `VerifyRun` and `FixRound` only hold the latest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyFix {
    /// `FixRound::n`.
    pub round: u32,
    /// The Verify run that failed.
    pub run: u32,
    /// Unix seconds that run ended.
    pub at: u64,
    /// The Build agent it went to; empty if it has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    /// What failed (`VerifyRun::failures`), the check `why` explains first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<String>,
    /// The first lines saying why the first failure failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
    /// The user dropped the round.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    /// The last run since that said something of the code, and whether it
    /// passed. It stays as it was once a newer round came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<(u32, bool)>,
}

impl VerifyFix {
    /// What round `round` keeps of failed run `run`, going to `agent`.
    pub fn new(round: u32, run: &VerifyRun, agent: String) -> VerifyFix {
        let mut failures = run.failures.clone();
        // Not every failed check prints a line that says why.
        let explained = (run.checks.iter())
            .filter_map(|check| check.outcome.as_ref())
            .filter(|outcome| !outcome.passed() && !outcome.excerpt.is_empty())
            .find_map(|outcome| {
                let own = format!("{}: `{}`", outcome.repo, outcome.command);
                let at = failures.iter().position(|f| f.starts_with(&own))?;
                Some((at, &outcome.excerpt))
            });
        let why = explained.map_or_else(Vec::new, |(at, excerpt)| {
            failures[..=at].rotate_right(1);
            excerpt.iter().take(WHY_LINES).cloned().collect()
        });
        VerifyFix {
            round,
            run: run.n,
            at: run.finished.unwrap_or(run.started),
            agent,
            failures,
            why,
            dropped: false,
            next: None,
        }
    }
}

/// Note on the newest of `fixes` how Verify's run `n` went, if that says
/// something of the code: not when nothing ran, or a check was cut short.
pub fn verify_ended(fixes: &mut [VerifyFix], n: u32, evidence: &Evidence) {
    if evidence.outcomes.is_empty() || evidence.interrupted() {
        return;
    }
    // Only the newest: what fixed an older one is told by the run after it.
    // Its fixes can go again, so a later run replaces an earlier one's word.
    if let Some(fix) = fixes.last_mut().filter(|fix| fix.run < n) {
        fix.next = Some((n, evidence.passed()));
    }
}

/// Where the plan is, under feature data dir `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Where the comments on the plan are, under feature data dir `dir`.
pub fn comments_path(dir: &Path) -> PathBuf {
    dir.join(COMMENTS)
}

/// Where round `n`'s plan goes once the next round starts.
pub fn archive_path(dir: &Path, n: u32) -> PathBuf {
    dir.join("prompts").join(format!("fix-plan-{n}.md"))
}

/// Whether `text` names `id` as a whole word: `r1-1` isn't in `r1-11`.
fn names(text: &str, id: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .any(|word| word == id)
}

/// What a plan's `text` lacks: nothing when it can be reviewed. It must
/// speak of each of `ids`, what the round was asked to fix.
pub fn missing(text: &str, ids: &[String]) -> Vec<String> {
    let Some(lines) = artifacts::section(text, FIXES).filter(|l| !l.is_empty()) else {
        return vec![format!("a filled `## {FIXES}` section")];
    };
    let left: Vec<&str> = (ids.iter())
        .filter(|id| !lines.iter().any(|line| names(line, id)))
        .map(String::as_str)
        .collect();
    match left.is_empty() {
        true => Vec::new(),
        false => vec![format!("a fix for {}", left.join(", "))],
    }
}

/// What the agent must tick for a plan reading `text`: each heading under
/// its `## Fixes` at the top level found there, and then each of `ids` no
/// heading names. A plan with neither has one item, standing for all of it.
pub fn items(text: &str, ids: &[String]) -> Vec<String> {
    let lines = artifacts::section(text, FIXES).unwrap_or_default();
    let level = |line: &str| line.len() - line.trim_start_matches('#').len();
    let is_heading = |line: &&&str| {
        let n = level(line);
        n > 0 && line[n..].starts_with(' ')
    };
    let top = lines.iter().filter(is_heading).map(|l| level(l)).min();
    let mut items: Vec<String> = (lines.iter())
        .filter(is_heading)
        .filter(|line| Some(level(line)) == top)
        .map(|line| line.trim_start_matches('#').trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect();
    let bare: Vec<String> = (ids.iter())
        .filter(|id| !items.iter().any(|item| names(item, id)))
        .cloned()
        .collect();
    items.extend(bare);
    if items.is_empty() {
        items.push(ALL_FIXES.to_owned());
    }
    items
}

/// The fix groups of a plan reading `text`, of its fixes `items`: one per
/// line of its `## Groups` section, in order, holding the fixes the line
/// names, by id or by heading. A fix no line names goes in a last group.
/// With no such section, or none of its lines naming a fix, the fixes go
/// `GROUP_SIZE` at a time in order.
/// The id fix `item` starts with, like "F1" of "F1: Off by one": its first
/// word when that has a digit.
fn item_id(item: &str) -> Option<&str> {
    let word = item.split_whitespace().next().unwrap_or_default();
    let word = word.trim_matches(|c: char| !(c.is_alphanumeric() || c == '-'));
    word.chars().any(|c| c.is_ascii_digit()).then_some(word)
}

pub fn groups(text: &str, items: &[String]) -> Vec<FixGroup> {
    let lines = artifacts::section(text, GROUPS).unwrap_or_default();
    let named = |line: &str, item: &str| match item_id(item) {
        Some(id) => names(line, id),
        None => line.to_lowercase().contains(&item.to_lowercase()),
    };
    let mut taken = vec![false; items.len()];
    let mut out: Vec<FixGroup> = Vec::new();
    for line in &lines {
        let Some(rest) = line.trim_start().strip_prefix(['-', '*']) else {
            continue;
        };
        let rest = rest.trim();
        let name = (rest.split_once(':'))
            .map(|(name, _)| name.trim().trim_matches('*').trim().to_owned())
            .filter(|name| !name.is_empty() && !items.iter().any(|i| named(name, i)))
            .unwrap_or_default();
        let mine: Vec<usize> = (0..items.len())
            .filter(|&i| !taken[i] && named(rest, &items[i]))
            .collect();
        if mine.is_empty() {
            continue;
        }
        for &i in &mine {
            taken[i] = true;
        }
        out.push(FixGroup { name, items: mine });
    }
    if out.is_empty() {
        return (0..items.len())
            .collect::<Vec<_>>()
            .chunks(GROUP_SIZE)
            .map(|chunk| FixGroup {
                name: String::new(),
                items: chunk.to_vec(),
            })
            .collect();
    }
    let rest: Vec<usize> = (0..items.len()).filter(|&i| !taken[i]).collect();
    if !rest.is_empty() {
        out.push(FixGroup {
            name: String::new(),
            items: rest,
        });
    }
    out
}

/// The build log's heading for round `n`'s fixes.
pub fn heading(n: u32) -> String {
    format!("{ROUND} {n}")
}

/// The acceptance criteria round `n`'s agent says its fixes changed the
/// behaviour of, by id, from its `Criteria: AC-1, AC-3` line under the
/// round's section of build log `log`: none when it wrote `none`, or no
/// such line.
pub fn criteria_named(log: &str, n: u32) -> Vec<String> {
    let lines = artifacts::lines_under(log, &heading(n));
    let Some(named) = lines.iter().rev().find_map(|line| {
        let bare = line.trim_start_matches(['-', '*', ' ']).replace("**", "");
        let (word, rest) = bare.split_once(':')?;
        (word.trim().eq_ignore_ascii_case("criteria")).then(|| rest.to_owned())
    }) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = Vec::new();
    for word in named.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let id = word.trim_matches(|c: char| !(c.is_alphanumeric() || c == '-'));
        if !id.is_empty() && !id.eq_ignore_ascii_case("none") && !ids.iter().any(|i| i == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// What round `n` is called everywhere: its card, its plan's tab, its
/// buttons, the activity and the rows it changed all say "Fix round N".
pub fn label(n: u32) -> String {
    heading(n)
}

/// Which stage asked for round `n`, as `fixes` and `asked` keep it: none for
/// a round from before that was kept.
pub fn asker(n: u32, fixes: &[VerifyFix], asked: &BTreeMap<u32, Stage>) -> Option<Stage> {
    match fixes.iter().any(|fix| fix.round == n) {
        true => Some(Stage::Verify),
        false => asked.get(&n).copied(),
    }
}

/// The run `round` was asked from: as it kept it, else Verify's failed run
/// in `fixes`, else, for AI review's, the newest run among the ids of the
/// findings it took (`r<run>-<k>`): a finding raised again keeps its first.
pub fn run_of(round: &FixRound, fixes: &[VerifyFix]) -> Option<u32> {
    let verify = fixes
        .iter()
        .find(|fix| fix.round == round.n)
        .map(|fix| fix.run);
    let ids = (round.trail.asked.iter().map(|a| a.id.as_str())).chain(match &round.give_back {
        GiveBack::Findings { ids, .. } => ids.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    });
    let found = ids
        .filter_map(|id| id.strip_prefix('r')?.split_once('-')?.0.parse::<u32>().ok())
        .max();
    round.trail.run.or(verify).or(found)
}

/// The number of round whose section `line` of a build log heads.
fn round_of(line: &str) -> Option<u32> {
    let rest = line.trim().strip_prefix("## ")?.strip_prefix(ROUND)?;
    rest.trim().parse().ok()
}

/// What each round listed in build log `log`, oldest first: its number, and
/// each box's text and whether it is ticked. A section with no box is left
/// out.
pub fn rounds(log: &str) -> Vec<(u32, Vec<(bool, String)>)> {
    let mut found: Vec<u32> = log.lines().filter_map(round_of).collect();
    found.sort_unstable();
    found.dedup();
    (found.into_iter())
        .map(|n| (n, artifacts::items_under(log, &heading(n))))
        .filter(|(_, items)| !items.is_empty())
        .collect()
}

/// Whether `line`, what a box in the log says, is `item`: an agent may add
/// to it, as long as it keeps what gerdr wrote. `r1-1` isn't `r1-10`.
fn is_item(line: &str, item: &str) -> bool {
    (line.strip_prefix(item))
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '-'))
}

/// Build log `log` with round `n`'s section holding a box for each of
/// `items`: those there already stay as they are, ticked or not.
pub fn with_items(log: &str, n: u32, items: &[String]) -> String {
    let heading = heading(n);
    let there = artifacts::items_under(log, &heading);
    let new: Vec<String> = (items.iter())
        .filter(|item| !there.iter().any(|(_, line)| is_item(line, item)))
        .map(|item| format!("- [ ] {item}"))
        .collect();
    if new.is_empty() {
        return log.to_owned();
    }
    let own = format!("## {heading}");
    let lines: Vec<&str> = log.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim() == own) else {
        let log = log.trim_end();
        let gap = if log.is_empty() { "" } else { "\n\n" };
        return format!("{log}{gap}{own}\n\n{}\n", new.join("\n"));
    };
    // After what the section holds, before the next section.
    let next = (lines[start + 1..].iter())
        .position(|line| line.starts_with("# ") || line.starts_with("## "))
        .map_or(lines.len(), |i| start + 1 + i);
    let end = (start + 1..next)
        .rev()
        .find(|i| !lines[*i].trim().is_empty())
        .map_or(start + 1, |i| i + 1);
    let mut out: Vec<&str> = lines[..end].to_vec();
    if end == start + 1 {
        out.push("");
    }
    out.extend(new.iter().map(String::as_str));
    out.extend_from_slice(&lines[end..]);
    format!("{}\n", out.join("\n"))
}

/// Which of `items` build log `log` doesn't tick for round `n`.
pub fn left(log: &str, n: u32, items: &[String]) -> Vec<String> {
    let there = artifacts::items_under(log, &heading(n));
    (items.iter())
        .filter(|item| {
            !there
                .iter()
                .any(|(ticked, line)| *ticked && is_item(line, item))
        })
        .cloned()
        .collect()
}

/// Build log `log` with round `n`'s boxes unticked, as its fixes are sent
/// again: it is over only once the agent ticks each anew. What it wrote
/// after a box stays.
pub fn untick(log: &str, n: u32) -> String {
    let own = format!("## {}", heading(n));
    let mut inside = false;
    let out: Vec<String> = (log.lines())
        .map(|line| {
            if line.starts_with("# ") || line.starts_with("## ") {
                inside = line.trim() == own;
            }
            match artifacts::checkbox(line.trim_start()) {
                Some(mark) if inside && mark != "[ ]" => line.replacen(mark, "[ ]", 1),
                _ => line.to_owned(),
            }
        })
        .collect();
    format!("{}\n", out.join("\n"))
}

/// Build log `log` without the unticked boxes its agent added under
/// `## Milestones` past the plan's `planned`: the round's own section has
/// the fixes, and those would hold Build up as milestones never to be built.
pub fn without_added_milestones(log: &str, planned: usize) -> String {
    if planned == 0 {
        return log.to_owned();
    }
    let mut out = Vec::new();
    let (mut inside, mut boxes) = (false, 0);
    for line in log.lines() {
        if line.starts_with("# ") || line.starts_with("## ") {
            inside = line
                .trim_start_matches('#')
                .trim()
                .eq_ignore_ascii_case("Milestones");
        }
        if inside && let Some(mark) = artifacts::checkbox(line.trim_start()) {
            boxes += 1;
            if boxes > planned && !artifacts::ticked(mark) {
                continue;
            }
        }
        out.push(line);
    }
    format!("{}\n", out.join("\n"))
}

/// Build log `log` without the unticked boxes of round `n`, dropped: what
/// was made of it stays, as its commits do, and with nothing made its section
/// goes too.
pub fn without_unticked(log: &str, n: u32) -> String {
    let own = format!("## {}", heading(n));
    let lines: Vec<&str> = log.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim() == own) else {
        return log.to_owned();
    };
    let next = (lines[start + 1..].iter())
        .position(|line| line.starts_with("# ") || line.starts_with("## "))
        .map_or(lines.len(), |i| start + 1 + i);
    let body: Vec<&str> = (lines[start + 1..next].iter().copied())
        .filter(|line| artifacts::checkbox(line.trim_start()).is_none_or(artifacts::ticked))
        .collect();
    let mut out: Vec<&str> = lines[..start].to_vec();
    if body.iter().all(|line| line.trim().is_empty()) {
        // The blank line before it goes with it.
        if next == lines.len() {
            while out.last().is_some_and(|line| line.trim().is_empty()) {
                out.pop();
            }
        }
    } else {
        out.push(lines[start]);
        out.extend(body);
    }
    out.extend_from_slice(&lines[next..]);
    format!("{}\n", out.join("\n"))
}

/// What a fixing agent comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixes {
    Wait,
    /// It works on them.
    Worked,
    /// It rests with every fix ticked: the round is over.
    Done,
    /// It rests with every fix of its group ticked, and fixes left in
    /// others: the next group goes, to it or a fresh agent.
    GroupDone,
    /// It rests with fixes left, and more were ticked since it was last
    /// told: tell it to go on.
    GoOn,
    /// It rests with fixes left, as it says, because of the plan.
    Blocked,
    /// It rests with fixes left, told to go on already: the user's turn.
    Stopped,
    /// It is gone with fixes left.
    Gone,
}

/// The next step of an agent making a round's fixes, as its watch sees it
/// (`look.still`: since it last worked, touched the build log or was told),
/// with `left` fixes not ticked, `group_left` of them in the group it makes,
/// `blocked` why the log says it is.
pub fn fixes_next(look: Look, left: usize, group_left: usize, blocked: Option<&str>) -> Fixes {
    let rest = match look.presence {
        Presence::Here if look.working() => return Fixes::Worked,
        Presence::Leaving => return Fixes::Wait,
        // Gone past `STABLE` already: it isn't coming back.
        Presence::Gone => Duration::ZERO,
        Presence::Here if look.resting() => REST,
        Presence::Here => Work::Fixes.quiet(),
    };
    match () {
        () if look.still < rest => Fixes::Wait,
        () if left == 0 => Fixes::Done,
        () if !look.alive() => Fixes::Gone,
        () if blocked.is_some() => Fixes::Blocked,
        () if group_left == 0 => Fixes::GroupDone,
        () if look.told >= GO_ONS => Fixes::Stopped,
        () => Fixes::GoOn,
    }
}

/// AI review's findings `ids` go back to waiting to be sent.
pub fn findings_back(review: &mut AiReview, ids: &[String]) {
    for finding in &mut review.findings {
        if finding.state == FindingState::Sent && ids.contains(&finding.id) {
            finding.state = FindingState::Fix;
        }
    }
}

/// Mark the findings `round` was sent as `left` says: a finding's fix is made
/// once every item naming it is ticked, and `items` gives each one at least
/// one; made by changing nothing when every item naming it is in `kept`. Says
/// whether any changed. By its items, as a round sent again keeps no ids.
pub fn mark_made(
    review: &mut AiReview,
    round: &FixRound,
    left: &[String],
    kept: &[String],
) -> bool {
    if round.stage != Stage::AiReview {
        return false;
    }
    let mut changed = false;
    for finding in &mut review.findings {
        if finding.state != FindingState::Sent {
            continue;
        }
        let id = &finding.id;
        if !round.items.iter().any(|item| names(item, id)) {
            continue;
        }
        let mut named = round.items.iter().filter(|item| names(item, id)).peekable();
        let made = named.peek().is_some() && !named.any(|item| left.contains(item));
        // Kept only when no item naming it changed anything.
        let unchanged = made
            && (round.items.iter())
                .filter(|i| names(i, id))
                .all(|i| kept.contains(i));
        changed |= (finding.made, finding.kept) != (made, unchanged);
        finding.made = made;
        finding.kept = unchanged;
    }
    changed
}

/// The sent findings `round`'s items name, when its agent kept every one
/// as it is: settled as kept, since no code changed for a review to read.
/// Says whether it did; a round that changed anything waits for the
/// review. By its items, as a round sent again keeps no ids.
pub fn settle_kept(review: &mut AiReview, round: &FixRound) -> bool {
    if round.stage != Stage::AiReview {
        return false;
    }
    let sent = |f: &&mut super::review_import::Finding| {
        f.state == FindingState::Sent && round.items.iter().any(|i| names(i, &f.id))
    };
    let mut those: Vec<_> = review.findings.iter_mut().filter(sent).collect();
    if those.is_empty() || !those.iter().all(|f| f.made && f.kept) {
        return false;
    }
    for f in &mut those {
        f.state = FindingState::Kept;
    }
    true
}

/// Round `n`'s items of `items` the agent ticked in build log `log` with a
/// note saying `Kept:`: it changed nothing for them, and says why.
pub fn kept(log: &str, n: u32, items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at: Option<&String> = None;
    for line in artifacts::lines_under(log, &heading(n)) {
        if let Some(mark) = artifacts::checkbox(&line) {
            let rest = (artifacts::list_item(&line))
                .and_then(|l| l.strip_prefix(mark))
                .unwrap_or_default()
                .trim();
            at = (artifacts::ticked(mark))
                .then(|| items.iter().find(|i| is_item(rest, i)))
                .flatten();
            if rest.contains("Kept:")
                && let Some(item) = at
            {
                out.push(item.clone());
                at = None;
            }
            continue;
        }
        let note = line.trim_start_matches(['-', '*', ' ']);
        if note.starts_with("Kept:")
            && let Some(item) = at.take()
        {
            out.push(item.clone());
        }
    }
    out
}

/// Mark Manual test's failures `round` was sent in `test` as `left` says,
/// as `mark_made` does findings: a made fix waits to be tried again. Says
/// whether any changed. A round sent again keeps no checks: its items name
/// them.
pub fn mark_criteria_made(test: &mut ManualTest, round: &FixRound, left: &[String]) -> bool {
    let checks = match &round.give_back {
        GiveBack::Manual { checks } => Some(checks),
        GiveBack::Nothing if round.stage == Stage::ManualTest => None,
        _ => return false,
    };
    let mut changed = false;
    for k in &mut test.checks {
        let sent = match checks {
            Some(checks) => (checks.iter()).any(|(id, text)| *id == k.id && *text == k.text),
            None => round.items.iter().any(|item| names(item, &k.id)),
        };
        if !sent || !k.sent || k.state != Verdict::Fail {
            continue;
        }
        let mut named = round
            .items
            .iter()
            .filter(|item| names(item, &k.id))
            .peekable();
        let made = named.peek().is_some() && !named.any(|item| left.contains(item));
        changed |= k.made != made;
        k.made = made;
    }
    changed
}

/// Mark the comments `round` was sent in `fix` as `left` says, as `mark_made`
/// does findings. Says whether any changed. A round sent again keeps no
/// ids: its items name them (`review::comment_id`).
pub fn mark_comments_made(fix: &mut CommentFix, round: &FixRound, left: &[String]) -> bool {
    let ids: Vec<String> = match &round.give_back {
        GiveBack::Comments { ids, .. } => ids.clone(),
        GiveBack::Nothing if round.stage == Stage::CodeReview => {
            let mut ids: Vec<String> = Vec::new();
            let words = (round.items.iter())
                .flat_map(|item| item.split(|c: char| !(c.is_alphanumeric() || c == '-')));
            for w in words {
                let comment = w
                    .strip_prefix('C')
                    .is_some_and(|n| n.parse::<u32>().is_ok());
                if comment && !ids.iter().any(|id| id == w) {
                    ids.push(w.to_owned());
                }
            }
            ids
        }
        _ => return false,
    };
    let made: Vec<String> = (ids.iter())
        .filter(|id| {
            let mut named = round.items.iter().filter(|item| names(item, id)).peekable();
            named.peek().is_some() && !named.any(|item| left.contains(item))
        })
        .cloned()
        .collect();
    let changed = fix.made != made;
    fix.made = made;
    changed
}

/// What a compacting agent comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compact {
    Wait,
    /// It works on it.
    Worked,
    /// Done, or it never will be: the plan's prompt goes.
    Go,
}

/// The next step of an agent told to compact, as its watch sees it.
pub fn compact_next(look: Look) -> Compact {
    match look.presence {
        Presence::Gone => Compact::Go,
        Presence::Leaving => Compact::Wait,
        Presence::Here if look.working() => Compact::Worked,
        _ if look.worked || look.since >= Work::Compact.starts() => Compact::Go,
        _ => Compact::Wait,
    }
}

/// What a planning agent comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Wait,
    /// It works on it.
    Worked,
    /// It rests with a new file there: read it.
    Read,
    /// It rests with no new file: it stopped without a plan.
    Stopped,
    /// It is gone.
    Gone,
}

/// The next step of an agent told to write the plan, as its watch sees it
/// (`look.still`: since it was last seen at work or told), `written` a file
/// newer than its telling is there. herdr can show one idle for a moment
/// between two steps: it stopped only once it rested `REST` with no file.
pub fn plan_next(look: Look, written: bool) -> Plan {
    let gone = look.presence == Presence::Gone;
    match look.presence {
        Presence::Here if look.working() => Plan::Worked,
        Presence::Leaving => Plan::Wait,
        _ if written && (look.worked || gone || look.since >= Work::PlanFixes.starts()) => {
            Plan::Read
        }
        _ if gone => Plan::Gone,
        _ if look.worked && look.still >= REST => Plan::Stopped,
        _ => Plan::Wait,
    }
}

/// What the context of the open Build agent says of the agent picked for
/// the next fix round, by the `[fixes]` settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentHint {
    /// It is kept and its context is past `fresh_above`: a fresh agent may
    /// fix better.
    Full(Context),
    /// A fresh one is picked and the open one's context is under
    /// `same_below`: it could take the fixes, knowing the code.
    Small(Context),
}

/// Whether an agent at `context` is full for fixes: within `ask_within`
/// percent of `fresh_above` (135k of 150k with 10).
pub fn full(context: &Context, limits: FixesSettings) -> bool {
    let within = limits.ask_within.min(100);
    context.used >= limits.fresh_above.saturating_mul(100 - within) / 100
}

/// How `context`, full (`full`), stands to `[fixes] fresh_above`: "past
/// the 150k set", or "within 10% of the 150k set" short of it.
pub fn full_said(context: &Context, limits: FixesSettings) -> String {
    let set = crate::ai_work::context::short(limits.fresh_above);
    match context.used >= limits.fresh_above {
        true => format!("past the {set} set"),
        false => format!("within {}% of the {set} set", limits.ask_within.min(100)),
    }
}

/// The hint for the next round's pick: `fresh` the feature's `fresh_fixes`,
/// `context` the open Build agent's, none when there is none or it couldn't
/// be read.
pub fn agent_hint(
    fresh: bool,
    context: Option<&Context>,
    limits: FixesSettings,
) -> Option<AgentHint> {
    let context = *context?;
    match fresh {
        false if full(&context, limits) => Some(AgentHint::Full(context)),
        true if context.used < limits.same_below => Some(AgentHint::Small(context)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panes::herdr::AgentStatus;

    #[test]
    fn the_hint_follows_the_context_of_the_agent_open() {
        let limits = FixesSettings::default();
        let at = |used| Context {
            used,
            window: Some(200_000),
        };
        // Kept: full from 135k on, within 10% of 150k.
        assert_eq!(agent_hint(false, Some(&at(134_999)), limits), None);
        assert_eq!(
            agent_hint(false, Some(&at(135_000)), limits),
            Some(AgentHint::Full(at(135_000)))
        );
        // A fresh one picked: the open one is small under 50k.
        assert_eq!(
            agent_hint(true, Some(&at(49_999)), limits),
            Some(AgentHint::Small(at(49_999)))
        );
        assert_eq!(agent_hint(true, Some(&at(50_000)), limits), None);
        assert_eq!(full_said(&at(145_000), limits), "within 10% of the 150k set");
        assert_eq!(full_said(&at(150_000), limits), "past the 150k set");
        // No agent open, or none read: nothing to say.
        assert_eq!(agent_hint(false, None, limits), None);
        assert_eq!(agent_hint(true, None, limits), None);
        // The settings' figures are the ones taken.
        let set = FixesSettings {
            fresh_above: 10,
            same_below: 5,
            ask_within: 0,
            ..FixesSettings::default()
        };
        assert_eq!(
            agent_hint(false, Some(&at(10)), set),
            Some(AgentHint::Full(at(10)))
        );
        assert_eq!(
            agent_hint(true, Some(&at(4)), set),
            Some(AgentHint::Small(at(4)))
        );
    }

    #[test]
    fn a_round_names_the_criteria_its_fixes_changed() {
        let log = "## Milestones\n\n- [x] Build it\n\n## Fix round 2\n\n- [x] One\nCriteria: none\n\n## Fix round 3\n\n- [x] Two\n- **Criteria:** `AC-1`, AC-3; AC-1.\n\n## Fix round 4\n\n- [x] Three\n";
        assert!(criteria_named(log, 2).is_empty());
        assert_eq!(criteria_named(log, 3), ["AC-1", "AC-3"]);
        assert!(criteria_named(log, 4).is_empty());
        assert!(criteria_named(log, 5).is_empty());
    }

    #[test]
    fn a_round_sent_again_is_unticked_and_not_over() {
        let log = "## Milestones\n\n- [x] Build it\n\n## Fix round 2\n\n- [x] `a.rs:3` committed 1a2b\n- [X] Second\n- [ ] Third\n\n## Fix round 3\n\n- [x] Other\n";
        let items = ["`a.rs:3`", "Second", "Third"].map(str::to_owned);
        assert_eq!(left(log, 2, &items), ["Third"]);
        let again = untick(log, 2);
        assert_eq!(left(&again, 2, &items), items);
        // What the agent wrote stays, and other sections are as they were.
        assert!(again.contains("- [ ] `a.rs:3` committed 1a2b"));
        assert!(again.contains("- [x] Build it") && again.contains("- [x] Other"));
        // Its boxes stand as they are, so nothing is added.
        assert_eq!(with_items(&again, 2, &items), again);
    }

    #[test]
    fn a_group_ask_counts_down_to_what_the_switch_says_unless_held() {
        let mut ask = GroupAsk {
            group: 0,
            context: Context {
                used: 1,
                window: None,
            },
            at: 100,
            keep: true,
            held: false,
        };
        let limits = FixesSettings::default();
        assert_eq!(ask.due(limits), Some(220));
        assert_eq!(ask.countdown(true, limits, 118), "a fresh agent in 1:42");
        assert_eq!(ask.countdown(false, limits, 300), "this agent in 0:00");
        let never = FixesSettings {
            ask_wait: 0,
            ..limits
        };
        assert_eq!(ask.due(never), None);
        ask.held = true;
        assert_eq!(ask.due(limits), None);
        assert_eq!(ask.countdown(true, limits, 118), "waits for you");
    }

    #[test]
    fn an_agent_is_full_within_ask_within_of_fresh_above() {
        let at = |used| Context {
            used,
            window: Some(256_000),
        };
        let limits = FixesSettings::default();
        assert!(!full(&at(134_999), limits));
        assert!(full(&at(135_000), limits));
        let none = FixesSettings {
            ask_within: 0,
            ..limits
        };
        assert!(!full(&at(149_999), none) && full(&at(150_000), none));
        // The hint at a round's start goes by the same rule.
        assert_eq!(
            agent_hint(false, Some(&at(135_000)), limits),
            Some(AgentHint::Full(at(135_000)))
        );
    }

    #[test]
    fn a_plan_groups_its_fixes_and_gerdr_the_rest() {
        let items: Vec<String> = [
            "F1 Price cache",
            "F2 Rounding",
            "F3 Cache key",
            "F4 Docs",
            "Tidy names",
        ]
        .map(str::to_owned)
        .into();
        let plan = "## Fixes\n\n### F1 Price cache\n\n## Groups\n\n- api/prices: F1, F3\n- F2\n";
        let got = groups(plan, &items);
        assert_eq!(
            got,
            [
                FixGroup {
                    name: "api/prices".into(),
                    items: vec![0, 2]
                },
                FixGroup {
                    name: String::new(),
                    items: vec![1]
                },
                // Named by no line: a last group.
                FixGroup {
                    name: String::new(),
                    items: vec![3, 4]
                },
            ]
        );
        // A fix with no id is named by its heading; one named twice stays first.
        let plan = "## Groups\n\n- F4, tidy names\n- F1, F2, F3, F4\n";
        let got = groups(plan, &items);
        assert_eq!(got[0].items, [3, 4]);
        assert_eq!(got[1].items, [0, 1, 2]);
        assert_eq!(got.len(), 2);
        // No section: 3 at a time in order.
        let chunks: Vec<Vec<usize>> = groups("## Fixes\n", &items)
            .into_iter()
            .map(|g| g.items)
            .collect();
        assert_eq!(chunks, [vec![0, 1, 2], vec![3, 4]]);
        // `r1-1` isn't `r1-10`.
        let ids: Vec<String> = ["r1-1 a", "r1-10 b"].map(str::to_owned).into();
        let got = groups("## Groups\n\n- r1-10\n", &ids);
        assert_eq!(got[0].items, [1]);
        assert_eq!(got[1].items, [0]);
    }

    #[test]
    fn a_round_goes_group_by_group() {
        let items: Vec<String> = ["F1 a", "F2 b", "F3 c"].map(str::to_owned).into();
        let mut round = FixRound {
            n: 4,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::AiReview,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: GiveBack::Nothing,
            items: items.clone(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        // From before groups: one of every fix.
        assert_eq!(round.group_count(), 1);
        assert_eq!(round.group_items(0), ["F1 a", "F2 b", "F3 c"]);
        assert!(round.group_lines(None).is_empty());
        assert!(!round.more_groups());
        round.groups = vec![
            FixGroup {
                name: "api".into(),
                items: vec![0, 2],
            },
            FixGroup {
                name: String::new(),
                items: vec![1],
            },
        ];
        // Its agent's rest before the last group isn't news.
        assert!(round.more_groups());
        round.group = 1;
        assert!(!round.more_groups());
        round.group = 0;
        let left: Vec<String> = vec!["F2 b".into()];
        assert_eq!(round.group_left(&left), Vec::<&str>::new());
        assert_eq!(round.first_open_group(&left), Some(1));
        assert_eq!(round.group_said(0), "api (F1, F3)");
        assert_eq!(round.group_said(1), "F2 b");
        // Its ids as the plan's headings write them, "C5: …", and none.
        let said = |items: &[&str]| {
            FixRound {
                items: items.iter().map(|&i| i.into()).collect(),
                groups: vec![FixGroup {
                    name: "g".into(),
                    items: (0..items.len()).collect(),
                }],
                ..round.clone()
            }
            .group_said(0)
        };
        assert_eq!(said(&["C5: as raised", "C6: too"]), "g (C5, C6)");
        assert_eq!(said(&["Off by one"]), "g (Off by one)");
        round.trail.groups.push(GroupTokens {
            group: 0,
            run: 10,
            fresh: true,
            from: Some(0),
            context: Some(Context {
                used: 47_000,
                window: None,
            }),
            compacted: false,
            unanswered: false,
        });
        round.asking = Some(GroupAsk {
            group: 1,
            context: Context {
                used: 140_000,
                window: None,
            },
            at: 5,
            keep: false,
            held: false,
        });
        assert_eq!(
            round.group_lines(None),
            [
                "Group 1 \u{b7} api (F1, F3) \u{b7} run 10 (fresh) \u{b7} 47k \u{b7} 47k tokens",
                "Group 2 \u{b7} F2 b \u{b7} waits: its agent is full",
            ]
        );
        assert!(round.can_drop());
        // An old record loads as one group, none asking.
        let json = serde_json::to_string(&FixRound {
            groups: Vec::new(),
            group: 0,
            asking: None,
            ..round.clone()
        })
        .unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["groups"].is_null() && value["asking"].is_null() && value["group"].is_null());
        let back: FixRound = serde_json::from_str(&json).unwrap();
        assert_eq!(back.group_count(), 1);
    }

    #[test]
    fn a_group_s_tokens_are_unknown_once_compacted() {
        let mut t = GroupTokens {
            from: Some(90_000),
            context: Some(Context {
                used: 130_000,
                window: None,
            }),
            ..GroupTokens::default()
        };
        assert_eq!(t.used(), Some(40_000));
        t.compacted = true;
        assert_eq!(t.used(), None);
        // Not read as it went: not known.
        let t = GroupTokens { from: None, ..t };
        assert_eq!(t.used(), None);
    }

    #[test]
    fn a_group_done_is_the_next_group_s_turn() {
        use AgentStatus::Idle;
        let long = REST + Duration::from_secs(1);
        let l = look(seen(true, Some(Idle), true), long, long);
        assert_eq!(fixes_next(l, 2, 0, None), Fixes::GroupDone);
        assert_eq!(fixes_next(l, 2, 1, None), Fixes::GoOn);
        assert_eq!(fixes_next(l, 0, 0, None), Fixes::Done);
        // Blocked on a later group's fix: the user's to settle.
        assert_eq!(fixes_next(l, 2, 0, Some("why")), Fixes::Blocked);
    }

    #[test]
    fn a_rounds_label_is_its_number_and_its_asker_kept_apart() {
        let asked = BTreeMap::from([(1, Stage::AiReview), (2, Stage::CodeReview)]);
        assert_eq!(label(2), "Fix round 2");
        assert_eq!(asker(1, &[], &asked), Some(Stage::AiReview));
        assert_eq!(asker(2, &[], &asked), Some(Stage::CodeReview));
        assert_eq!(asker(9, &[], &asked), None);
        let kept = VerifyFix {
            round: 9,
            ..VerifyFix::default()
        };
        assert_eq!(asker(9, &[kept], &asked), Some(Stage::Verify));
    }

    #[test]
    fn a_comments_fix_is_made_once_each_item_naming_it_is_ticked() {
        let ids: Vec<String> = ["C1", "C2", "C10"].map(str::to_owned).into();
        let items: Vec<String> = ["C1 and C2: one cause", "C2: its test", "C10: a typo"]
            .map(str::to_owned)
            .into();
        let round = FixRound {
            n: 1,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::CodeReview,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: GiveBack::Comments {
                copy: PathBuf::new(),
                ids,
            },
            items: items.clone(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        let mut fix = CommentFix {
            round: 1,
            made: Vec::new(),
        };
        assert!(!mark_comments_made(&mut fix, &round, &items));
        assert!(fix.made.is_empty());
        // C10's tick says nothing of C1.
        assert!(mark_comments_made(&mut fix, &round, &items[..2]));
        assert_eq!(fix.made, ["C10"]);
        assert!(mark_comments_made(&mut fix, &round, &items[1..2]));
        assert_eq!(fix.made, ["C1", "C10"]);
        assert!(!mark_comments_made(&mut fix, &round, &items[1..2]));
        assert!(mark_comments_made(&mut fix, &round, &[]));
        assert_eq!(fix.made, ["C1", "C2", "C10"]);
        // Sent again, unticked: its items name its comments.
        let again = FixRound {
            give_back: GiveBack::Nothing,
            ..round.clone()
        };
        assert!(mark_comments_made(&mut fix, &again, &items[2..]));
        assert_eq!(fix.made, ["C1", "C2"]);
        // A round of something else marks nothing.
        let other = FixRound {
            stage: Stage::Verify,
            ..again
        };
        assert!(!mark_comments_made(&mut fix, &other, &[]));
    }

    #[test]
    fn a_round_finds_the_run_it_was_asked_from() {
        let ids = |ids: &[&str]| GiveBack::Findings {
            ids: ids.iter().map(|id| id.to_string()).collect(),
            comments: None,
        };
        let mut round = FixRound {
            n: 4,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::AiReview,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: ids(&["r1-2", "r3-1", "u2"]),
            items: Vec::new(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        // Not kept: the newest run among its findings' ids.
        assert_eq!(run_of(&round, &[]), Some(3));
        // Kept, that says it.
        round.trail.run = Some(5);
        assert_eq!(run_of(&round, &[]), Some(5));
        // Verify's kept its failed run.
        round.trail.run = None;
        round.give_back = GiveBack::Nothing;
        let fix = VerifyFix {
            round: 4,
            run: 11,
            ..VerifyFix::default()
        };
        assert_eq!(run_of(&round, &[fix]), Some(11));
        // Neither: not known.
        round.give_back = ids(&["u1", "C2"]);
        assert_eq!(run_of(&round, &[]), None);
    }

    #[test]
    fn a_plan_must_speak_of_each_comment_and_an_old_round_of_none() {
        let round = |back| FixRound {
            n: 1,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::CodeReview,
            phase: FixPhase::Planning,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: back,
            items: Vec::new(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        let ids: Vec<String> = ["C1", "C10"].map(str::to_owned).into();
        let new = round(GiveBack::Comments {
            copy: PathBuf::new(),
            ids: ids.clone(),
        });
        assert_eq!(new.ids(), ids);
        let plan = "## Fixes\n### C10: rename\n";
        assert_eq!(missing(plan, &new.ids()), ["a fix for C1"]);
        // One saved before there were ids reads, and asks for none.
        let saved = r#"{"comments":{"copy":"/d/c.json"}}"#;
        let old: GiveBack = serde_json::from_str(saved).unwrap();
        assert_eq!(round(old).ids(), Vec::<String>::new());
    }

    #[test]
    fn a_compact_before_the_fixes_is_past_the_users_word() {
        let round = |phase| FixRound {
            n: 1,
            what: "1 finding".into(),
            input: "/d/a.md".into(),
            stage: Stage::Verify,
            phase,
            sent_back: 0,
            asked: 1,
            ready: None,
            stalled: None,
            give_back: GiveBack::Nothing,
            items: Vec::new(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        let compacting = round(FixPhase::CompactingToFix);
        assert!(!compacting.before_fixing());
        assert_eq!(compacting.line(), "making fixes");
        assert!(round(FixPhase::Compacting).before_fixing());
        // Kept in `feature.json`: a restart goes on from it.
        let kept = serde_json::to_string(&compacting).unwrap();
        let back: FixRound = serde_json::from_str(&kept).unwrap();
        assert_eq!(back.phase, FixPhase::CompactingToFix);
    }

    const SOON: Duration = Duration::from_secs(1);
    const LATE: Duration = Duration::from_secs(60);

    fn seen(
        worked: bool,
        status: Option<AgentStatus>,
        alive: bool,
    ) -> (bool, Option<AgentStatus>, bool) {
        (worked, status, alive)
    }

    /// An agent as `seen`, told `since` ago and still for `still`.
    fn look(
        (worked, status, alive): (bool, Option<AgentStatus>, bool),
        since: Duration,
        still: Duration,
    ) -> Look {
        let resting = matches!(status, Some(AgentStatus::Done | AgentStatus::Idle));
        Look {
            status,
            presence: if alive {
                Presence::Here
            } else {
                Presence::Gone
            },
            worked,
            since,
            still,
            rested: resting.then_some(still),
            told: 0,
        }
    }

    /// One rule set over every fix round work: at work is at work, a pane
    /// only just gone waits, one gone for good goes on.
    #[test]
    fn every_fix_work_reads_the_watch_alike() {
        let working = Some(AgentStatus::Blocked);
        let leaving = Look {
            presence: Presence::Leaving,
            ..look(seen(true, None, false), LATE, LATE)
        };
        let gone = look(seen(true, None, false), LATE, LATE);
        let busy = look(seen(true, working, true), LATE, LATE);
        let table = [
            (
                Work::Compact,
                compact_next(busy) == Compact::Worked,
                compact_next(leaving) == Compact::Wait,
                compact_next(gone) == Compact::Go,
            ),
            (
                Work::PlanFixes,
                plan_next(busy, true) == Plan::Worked,
                plan_next(leaving, false) == Plan::Wait,
                plan_next(gone, false) == Plan::Gone,
            ),
            (
                Work::Fixes,
                fixes_next(busy, 1, 1, None) == Fixes::Worked,
                fixes_next(leaving, 1, 1, None) == Fixes::Wait,
                fixes_next(gone, 1, 1, None) == Fixes::Gone,
            ),
        ];
        for (work, at_work, waits, goes) in table {
            assert!(
                at_work && waits && goes,
                "{work:?}: {at_work} {waits} {goes}"
            );
        }
    }

    #[test]
    fn a_compact_goes_on_once_done_or_if_nothing_comes_of_it() {
        let idle = Some(AgentStatus::Idle);
        let working = Some(AgentStatus::Working);
        assert_eq!(
            compact_next(look(seen(false, idle, true), SOON, SOON)),
            Compact::Wait
        );
        assert_eq!(
            compact_next(look(seen(false, working, true), SOON, SOON)),
            Compact::Worked
        );
        assert_eq!(
            compact_next(look(seen(true, working, true), LATE, LATE)),
            Compact::Worked
        );
        assert_eq!(
            compact_next(look(seen(true, idle, true), SOON, SOON)),
            Compact::Go
        );
        // "Not enough messages to compact": it never works, and goes on.
        assert_eq!(
            compact_next(look(seen(false, idle, true), LATE, LATE)),
            Compact::Go
        );
        assert_eq!(
            compact_next(look(seen(false, None, false), SOON, SOON)),
            Compact::Go
        );
    }

    #[test]
    fn a_plan_counts_once_the_agent_rests_with_a_new_file() {
        let idle = Some(AgentStatus::Idle);
        let working = Some(AgentStatus::Working);
        let blocked = Some(AgentStatus::Blocked);
        assert_eq!(
            plan_next(look(seen(false, idle, true), SOON, LATE), false),
            Plan::Wait
        );
        assert_eq!(
            plan_next(look(seen(false, working, true), SOON, LATE), false),
            Plan::Worked
        );
        // Still writing it, or asking something.
        assert_eq!(
            plan_next(look(seen(true, working, true), SOON, LATE), true),
            Plan::Worked
        );
        assert_eq!(
            plan_next(look(seen(true, blocked, true), SOON, LATE), true),
            Plan::Worked
        );
        assert_eq!(
            plan_next(look(seen(true, idle, true), SOON, LATE), true),
            Plan::Read
        );
        assert_eq!(
            plan_next(look(seen(true, idle, true), SOON, LATE), false),
            Plan::Stopped
        );
        // Idle for a moment between two steps: not stopped yet.
        assert_eq!(
            plan_next(look(seen(true, idle, true), SOON, SOON), false),
            Plan::Wait
        );
        // A file just written, the agent not seen working yet: not at once.
        assert_eq!(
            plan_next(look(seen(false, idle, true), SOON, LATE), true),
            Plan::Wait
        );
        assert_eq!(
            plan_next(look(seen(false, idle, true), LATE, LATE), true),
            Plan::Read
        );
        assert_eq!(
            plan_next(look(seen(true, None, false), SOON, LATE), false),
            Plan::Gone
        );
        assert_eq!(
            plan_next(look(seen(false, None, false), SOON, LATE), true),
            Plan::Read
        );
    }

    #[test]
    fn a_plan_must_speak_of_everything_it_was_asked_to_fix() {
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let plan = "## Fixes\n\n### r1-11: Off by one\n\nChange a.\n\n### r1-2\n\nAlso r1-3.\n\n## Questions\n\nr1-4?\n";
        assert!(missing(plan, &ids(&["r1-11", "r1-2", "r1-3"])).is_empty());
        // Not a part of another's id, nor elsewhere in the file.
        assert_eq!(
            missing(plan, &ids(&["r1-1", "r1-4"])),
            vec!["a fix for r1-1, r1-4".to_owned()]
        );
    }

    #[test]
    fn a_plans_items_are_its_headings_and_what_they_leave_out() {
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let plan = "## Fixes\n\nEach below.\n\n### r1-1 and r1-2\n\n#### Why\n\n### Review comment\n\nAlso r1-3.\n\n## Questions\n\n### Not this\n";
        assert_eq!(
            items(plan, &ids(&["r1-1", "r1-2", "r1-3"])),
            ["r1-1 and r1-2", "Review comment", "r1-3"]
        );
        // Nothing to go by: one box stands for it all.
        assert_eq!(items("## Fixes\n\n- a\n", &[]), [ALL_FIXES]);
    }

    #[test]
    fn a_fix_ticked_with_a_kept_note_changed_nothing() {
        let items: Vec<String> = vec!["r1-1: a".into(), "r1-2: b".into(), "r1-3: c".into()];
        let log = "# T\n\n## Fix round 1\n\n- [x] r1-1: a\n  - Fix: done.\n\
                   - [x] r1-2: b\n  - Kept: the line is meant.\n- [ ] r1-3: c\n  - Kept: no.\n";
        assert_eq!(kept(log, 1, &items), ["r1-2: b"]);
        // On its box's own line too.
        let inline = "## Fix round 1\n\n- [x] r1-1: a. Kept: right as it is.\n";
        assert_eq!(kept(inline, 1, &items), ["r1-1: a"]);
    }

    #[test]
    fn items_go_in_their_rounds_section_once_and_keep_their_ticks() {
        let items: Vec<String> = vec!["r1-1: a".into(), "r1-2: b".into()];
        let log = "# T\n\n## Milestones\n\n- [x] One\n";
        let with = with_items(log, 1, &items);
        assert_eq!(
            with,
            "# T\n\n## Milestones\n\n- [x] One\n\n## Fix round 1\n\n- [ ] r1-1: a\n- [ ] r1-2: b\n"
        );
        // They aren't milestones: Build's count is as it was.
        assert_eq!(artifacts::milestones(&with), (1, 1));
        assert_eq!(left(&with, 1, &items), items);
        // Ticked with a note, it stays so when they are written again.
        let ticked = with.replace("- [ ] r1-1: a", "- [x] r1-1: a, commit abc\n\n  Note.");
        assert_eq!(with_items(&ticked, 1, &items), ticked);
        assert_eq!(left(&ticked, 1, &items), ["r1-2: b"]);
        // One more goes after them, before the next section.
        let more: Vec<String> = vec!["r1-1: a".into(), "r1-2: b".into(), "r1-3: c".into()];
        let later = format!("{ticked}\n## Notes\n\nHi\n");
        let grown = with_items(&later, 1, &more);
        assert!(
            grown.contains("- [ ] r1-2: b\n- [ ] r1-3: c\n\n## Notes"),
            "{grown}"
        );
        // Another round has its own.
        assert_eq!(left(&ticked, 2, &items), items);
        // A box gone counts as not done, and so does a box of another text.
        assert_eq!(left("## Fix round 1\n\n- [x] other\n", 1, &items), items);
        // `r1-10` ticked isn't `r1-1` ticked.
        let bare: Vec<String> = vec!["r1-1".into(), "r1-10".into()];
        let log = "## Fix round 1\n\n- [ ] r1-1\n- [x] r1-10, commit abc\n";
        assert_eq!(left(log, 1, &bare), ["r1-1"]);
        assert_eq!(with_items(log, 1, &bare), log);
    }

    #[test]
    fn milestones_an_agent_added_go_once_past_the_plans() {
        let log = "## Milestones\n\n- [x] One\n\n  Note.\n\n- [x] r1-1\n\n- [ ] r1-2\n\n## Fix round 1\n\n- [ ] r1-9\n";
        let tidy = without_added_milestones(log, 1);
        assert_eq!(artifacts::milestones(&tidy), (2, 2));
        assert!(tidy.contains("- [ ] r1-9"), "{tidy}");
        // A plan's own unticked milestone stays, and an unread plan leaves all.
        assert_eq!(
            artifacts::milestones(&without_added_milestones(log, 3)),
            (2, 3)
        );
        assert_eq!(without_added_milestones(log, 0), log);
    }

    #[test]
    fn each_rounds_list_is_read_oldest_first() {
        let ticked = |text: &str| (true, text.to_owned());
        let open = |text: &str| (false, text.to_owned());
        let log = "## Milestones\n\n- [x] One\n\n## Fix round 10\n\n- [ ] r10-1\n\n## Fix round 2\n\n- [x] r2-1: a, commit abc\n\n  Note.\n\n- [ ] r2-2\n\n## Fix round 3\n\nNo box.\n\n## Fix round x\n\n- [ ] no\n";
        assert_eq!(
            rounds(log),
            [
                (2, vec![ticked("r2-1: a, commit abc"), open("r2-2")]),
                (10, vec![open("r10-1")]),
            ]
        );
        assert!(rounds("## Milestones\n- [ ] One\n").is_empty());
        let fixes = [VerifyFix {
            round: 3,
            ..VerifyFix::default()
        }];
        assert_eq!(asker(2, &fixes, &BTreeMap::new()), None);
        assert_eq!(asker(3, &fixes, &BTreeMap::new()), Some(Stage::Verify));
    }

    #[test]
    fn a_dropped_round_keeps_only_what_was_made() {
        let log = "## Milestones\n\n- [ ] One\n\n## Fix round 1\n\n- [x] r1-1, abc\n\n  Note.\n\n- [ ] r1-2\n\n## Fix round 2\n\n- [ ] r2-1\n";
        let tidy = without_unticked(log, 1);
        assert_eq!(
            tidy,
            "## Milestones\n\n- [ ] One\n\n## Fix round 1\n\n- [x] r1-1, abc\n\n  Note.\n\n\n## Fix round 2\n\n- [ ] r2-1\n"
        );
        // Nothing made: the section goes, and the rest is as it was.
        assert_eq!(
            without_unticked(&tidy, 2),
            "## Milestones\n\n- [ ] One\n\n## Fix round 1\n\n- [x] r1-1, abc\n\n  Note.\n"
        );
        let between = without_unticked("## Fix round 1\n\n- [ ] a\n\n## Notes\n\nHi\n", 1);
        assert_eq!(between, "## Notes\n\nHi\n");
        // No such round: as it was.
        assert_eq!(without_unticked(log, 9), log);
        // A round between others: theirs stay, ticked or not.
        let three = "## Fix round 1\n\n- [x] r1-1\n- [ ] r1-2\n\n## Fix round 2\n\n- [ ] r2-1\n\n## Fix round 3\n\n- [ ] r3-1\n- [x] r3-2\n";
        assert_eq!(
            without_unticked(three, 2),
            "## Fix round 1\n\n- [x] r1-1\n- [ ] r1-2\n\n## Fix round 3\n\n- [ ] r3-1\n- [x] r3-2\n"
        );
    }

    #[test]
    fn a_finding_is_made_once_every_item_naming_it_is_ticked() {
        use super::super::review_import::Finding;
        let finding = |id: &str, state| Finding {
            id: id.to_owned(),
            state,
            ..Finding::default()
        };
        let mut review = AiReview {
            findings: vec![
                finding("r1-1", FindingState::Sent),
                finding("r1-2", FindingState::Sent),
                finding("r1-3", FindingState::Sent),
                // r1-11 isn't r1-1, and this one went in no round of these.
                finding("r1-11", FindingState::Sent),
                finding("r1-4", FindingState::Open),
            ],
            ..AiReview::default()
        };
        let ids: Vec<String> = ["r1-1", "r1-2", "r1-3", "r1-4"].map(str::to_owned).into();
        let items: Vec<String> = ["r1-1 and r1-2: one cause", "r1-2: its test", "r1-3: a typo"]
            .map(str::to_owned)
            .into();
        let round = FixRound {
            n: 1,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::AiReview,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: GiveBack::Findings {
                ids,
                comments: None,
            },
            items: items.clone(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        let made = |review: &AiReview| -> Vec<String> {
            (review.findings.iter())
                .filter(|f| f.fix_made())
                .map(|f| f.id.clone())
                .collect()
        };
        assert!(!mark_made(&mut review, &round, &items, &[]));
        assert!(made(&review).is_empty());
        // One item of two for r1-2, the only one for r1-1.
        assert!(mark_made(&mut review, &round, &items[1..], &[]));
        assert_eq!(made(&review), ["r1-1"]);
        // As it was: nothing to save.
        assert!(!mark_made(&mut review, &round, &items[1..], &[]));
        assert!(mark_made(&mut review, &round, &[], &[]));
        assert_eq!(made(&review), ["r1-1", "r1-2", "r1-3"]);
        // Made by changing nothing, said so.
        assert!(mark_made(&mut review, &round, &[], &items[..1]));
        assert!(review.findings.iter().filter(|f| f.kept).count() == 1);
        assert!(mark_made(&mut review, &round, &[], &[]));
        assert!(review.findings.iter().all(|f| !f.kept));
        // A box unticked again takes it back.
        assert!(mark_made(&mut review, &round, &items[2..], &[]));
        assert_eq!(made(&review), ["r1-1", "r1-2"]);
        // Past Build, the word goes whatever the flag says.
        review.findings[0].state = FindingState::Fixed;
        assert_eq!(made(&review), ["r1-2"]);
        // A round of something else marks nothing.
        let other = FixRound {
            stage: Stage::CodeReview,
            ..round.clone()
        };
        assert!(!mark_made(&mut review, &other, &[], &[]));
        // A round sent again keeps no ids: its items still mark them.
        let again = FixRound {
            give_back: GiveBack::Nothing,
            ..round
        };
        assert!(mark_made(&mut review, &again, &[], &[]));
        assert_eq!(made(&review), ["r1-2", "r1-3"]);
        // Every finding a round sent kept as it is: settled with no review.
        let round = FixRound {
            items: vec!["r1-3: a typo".into()],
            ..again
        };
        (review.findings[2].made, review.findings[2].kept) = (true, false);
        assert!(!settle_kept(&mut review, &round));
        review.findings[2].kept = true;
        assert!(settle_kept(&mut review, &round));
        assert_eq!(review.findings[2].state, FindingState::Kept);
    }

    #[test]
    fn ticks_mark_manual_failures_made() {
        use super::super::manual::{Check, ManualTest};
        let check = |id: &str, state, sent| Check {
            id: id.into(),
            text: format!("Given {id}, when b, then c."),
            state,
            note: "x".into(),
            at: 1,
            sent,
            patch: "p".into(),
            made: false,
            shots: Vec::new(),
            again: false,
        };
        let mut test = ManualTest {
            patch: "p".into(),
            checks: vec![
                check("AC-1", Verdict::Fail, true),
                check("AC-2", Verdict::Fail, true),
                check("AC-3", Verdict::Fail, false),
            ],
            ..ManualTest::default()
        };
        let sent = |id: &str| (id.to_owned(), format!("Given {id}, when b, then c."));
        let items: Vec<String> = ["AC-1: save the form", "AC-2: its test", "AC-3: not sent"]
            .map(str::to_owned)
            .into();
        let round = FixRound {
            n: 1,
            what: String::new(),
            input: PathBuf::new(),
            stage: Stage::ManualTest,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: GiveBack::Manual {
                checks: vec![sent("AC-1"), sent("AC-2")],
            },
            items: items.clone(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: Default::default(),
        };
        let made = |test: &ManualTest| -> Vec<String> {
            (test.checks.iter())
                .filter(|k| k.fix_made())
                .map(|k| k.id.clone())
                .collect()
        };
        assert!(!mark_criteria_made(&mut test, &round, &items));
        assert!(mark_criteria_made(&mut test, &round, &items[1..]));
        assert_eq!(made(&test), ["AC-1"]);
        // Not sent in the round: never made, even when its item is ticked.
        assert!(mark_criteria_made(&mut test, &round, &[]));
        assert_eq!(made(&test), ["AC-1", "AC-2"]);
        assert!(!mark_criteria_made(&mut test, &round, &[]));
        // Sent again, unticked: its items name what it was sent.
        let again = FixRound {
            give_back: GiveBack::Nothing,
            ..round
        };
        assert!(mark_criteria_made(&mut test, &again, &items[1..]));
        assert_eq!(made(&test), ["AC-1"]);
    }

    #[test]
    fn a_fixing_agent_is_told_to_go_on_until_all_is_ticked() {
        use AgentStatus::{Idle, Working};
        let long = REST + Duration::from_secs(1);
        let next = |status, alive, rested, left, blocked: bool, told| {
            let mut l = look(seen(false, status, alive), rested, rested);
            l.told = told;
            fixes_next(l, left, left, blocked.then_some("why"))
        };
        assert_eq!(next(Some(Working), true, long, 3, false, 0), Fixes::Worked);
        // Idle for a moment between two steps is no rest.
        assert_eq!(
            next(Some(Idle), true, Duration::ZERO, 3, false, 0),
            Fixes::Wait
        );
        assert_eq!(next(Some(Idle), true, long, 0, false, 0), Fixes::Done);
        assert_eq!(next(Some(Idle), true, long, 3, false, 0), Fixes::GoOn);
        // Told once with nothing more ticked: the user's turn.
        assert_eq!(
            next(Some(Idle), true, long, 3, false, GO_ONS),
            Fixes::Stopped
        );
        assert_eq!(next(Some(Idle), true, long, 3, true, 0), Fixes::Blocked);
        assert_eq!(next(None, false, long, 3, false, 0), Fixes::Gone);
        assert_eq!(next(None, false, long, 0, false, 0), Fixes::Done);
        // Gone for good, it doesn't wait out a rest as well.
        assert_eq!(next(None, false, Duration::ZERO, 3, false, 0), Fixes::Gone);
        // herdr can't say: only a long quiet counts.
        assert_eq!(next(None, true, long, 3, false, 0), Fixes::Wait);
        assert_eq!(
            next(None, true, Work::Fixes.quiet(), 3, false, 0),
            Fixes::GoOn
        );
    }

    #[test]
    fn a_verify_fix_puts_the_failure_it_explains_first() {
        let failed =
            |repo: &str, command: &str, excerpt: &[&str]| crate::feature::verify::CheckRun {
                outcome: Some(crate::feature::verify::Outcome {
                    repo: repo.into(),
                    command: command.into(),
                    exit: Some(1),
                    excerpt: excerpt.iter().map(|l| (*l).to_owned()).collect(),
                    ..Default::default()
                }),
                ..Default::default()
            };
        let run = VerifyRun {
            n: 4,
            started: 100,
            finished: Some(160),
            failures: vec![
                "uncommitted changes in web".to_owned(),
                "api: `lint` exited with 1".to_owned(),
                "web: `test` exited with 1".to_owned(),
            ],
            checks: vec![
                failed("api", "lint", &[]),
                failed("web", "test", &["one", "two", "three"]),
            ],
            ..Default::default()
        };
        let fix = VerifyFix::new(3, &run, "Claude Code".to_owned());
        assert_eq!((fix.round, fix.run, fix.at), (3, 4, 160));
        assert_eq!(
            fix.failures,
            [
                "web: `test` exited with 1",
                "uncommitted changes in web",
                "api: `lint` exited with 1"
            ]
        );
        assert_eq!(fix.why, ["one", "two"]);
        // Nothing says why: they stay as they were.
        let run = VerifyRun {
            checks: vec![failed("api", "lint", &[])],
            ..run
        };
        let fix = VerifyFix::new(3, &run, String::new());
        assert_eq!(fix.failures[0], "uncommitted changes in web");
        assert!(fix.why.is_empty());
    }

    #[test]
    fn only_a_run_that_says_something_of_the_code_counts_as_the_next() {
        let outcome = |exit| crate::feature::verify::Outcome {
            exit,
            ..Default::default()
        };
        let evidence = |outcomes| Evidence {
            outcomes,
            ..Evidence::default()
        };
        let fix = |round, run| VerifyFix {
            round,
            run,
            ..VerifyFix::default()
        };
        let mut fixes = vec![fix(1, 2)];
        // Nothing ran: uncommitted changes, say.
        verify_ended(&mut fixes, 3, &evidence(Vec::new()));
        assert_eq!(fixes[0].next, None);
        let cut = crate::feature::verify::Outcome {
            interrupted: true,
            ..outcome(None)
        };
        verify_ended(&mut fixes, 3, &evidence(vec![cut]));
        assert_eq!(fixes[0].next, None);
        // The run it came from says nothing of what it fixed.
        verify_ended(&mut fixes, 2, &evidence(vec![outcome(Some(0))]));
        assert_eq!(fixes[0].next, None);
        verify_ended(&mut fixes, 3, &evidence(vec![outcome(Some(1))]));
        assert_eq!(fixes[0].next, Some((3, false)));
        // Its fixes sent again: the later run says.
        verify_ended(&mut fixes, 4, &evidence(vec![outcome(Some(1))]));
        assert_eq!(fixes[0].next, Some((4, false)));
        // Later ones go to the newer round.
        fixes.push(fix(2, 3));
        verify_ended(&mut fixes, 4, &evidence(vec![outcome(Some(0))]));
        assert_eq!(fixes[0].next, Some((4, false)));
        assert_eq!(fixes[1].next, Some((4, true)));
        // An older round left without a next doesn't take a later run's.
        let mut fixes = vec![
            fix(1, 2),
            VerifyFix {
                next: Some((4, true)),
                ..fix(2, 3)
            },
        ];
        verify_ended(&mut fixes, 5, &evidence(vec![outcome(Some(0))]));
        assert_eq!(fixes[0].next, None);
    }

    #[test]
    fn a_plan_needs_its_fixes_section_filled() {
        assert!(missing("## Fixes\n- Stop at n in src/a.rs\n", &[]).is_empty());
        // One subheading a fix, with no line of its own above them.
        assert!(missing("## Fixes\n\n### r1-1: Drops it\n\nCause.\n", &[]).is_empty());
        assert_eq!(missing("# Plan\n\nNothing.\n", &[]).len(), 1);
        assert_eq!(missing("## Fixes\n\n## Questions\n- Why?\n", &[]).len(), 1);
    }

    #[test]
    fn a_round_written_before_a_field_came_still_reads() {
        let round: FixRound = serde_json::from_str(
            r#"{"n":2,"what":"2 findings","input":"/d/a.md","stage":"verify"}"#,
        )
        .unwrap();
        assert_eq!(round.phase, FixPhase::Compacting);
        assert_eq!(round.give_back, GiveBack::Nothing);
        assert_eq!(round.line(), "planning fixes");
    }

    fn over(n: u32, from: &[(&str, &str)], to: &[(&str, &str)]) -> FixRound {
        let heads = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        FixRound {
            n,
            what: "1 failure".into(),
            input: "/i".into(),
            stage: Stage::ManualTest,
            phase: FixPhase::Fixing,
            sent_back: 0,
            asked: 0,
            ready: None,
            stalled: None,
            give_back: GiveBack::Nothing,
            items: Vec::new(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: Some(100),
            trail: Trail {
                went: Some(50),
                from: heads(from),
                to: heads(to),
                ..Trail::default()
            },
        }
    }

    #[test]
    fn a_rounds_span_leaves_out_what_its_fixes_didnt_move() {
        let round = over(
            1,
            &[("api", "a1"), ("web", "w1")],
            &[("api", "a2"), ("web", "w1")],
        );
        assert_eq!(
            span(&round),
            [("api".to_owned(), "a1".to_owned(), Some("a2".to_owned()))]
        );
        // Going on, it goes up to each HEAD.
        let going = FixRound {
            ended: None,
            trail: Trail {
                to: BTreeMap::new(),
                ..round.trail.clone()
            },
            ..round.clone()
        };
        assert_eq!(span(&going).len(), 2);
        assert!(span(&going).iter().all(|(_, _, to)| to.is_none()));
    }

    #[test]
    fn a_round_over_takes_where_its_code_ends_from_a_later_reading_once() {
        let mut round = over(1, &[("api", "a1")], &[]);
        let heads = BTreeMap::from([("api".to_owned(), "a2".to_owned())]);
        // Read before it was over: not where it ends.
        assert!(!round.code_read(&heads, 99));
        assert!(round.code_read(&heads, 100));
        assert_eq!(round.trail.to, heads);
        let later = BTreeMap::from([("api".to_owned(), "a3".to_owned())]);
        assert!(!round.code_read(&later, 200));
        // One whose start wasn't read has no end either.
        let mut blind = over(2, &[], &[]);
        assert!(!blind.code_read(&heads, 200));
    }

    #[test]
    fn past_rounds_keep_each_once_by_number_and_the_newest_few() {
        let mut past = Vec::new();
        keep_past(&mut past, over(2, &[], &[]));
        keep_past(&mut past, over(1, &[], &[]));
        let mut again = over(2, &[], &[]);
        again.done = 5;
        keep_past(&mut past, again);
        let kept: Vec<(u32, u32)> = past.iter().map(|r| (r.n, r.done)).collect();
        assert_eq!(kept, [(1, 0), (2, 5)]);
        for n in 3..(PAST_KEPT as u32 + 5) {
            keep_past(&mut past, over(n, &[], &[]));
        }
        assert_eq!(past.len(), PAST_KEPT);
        assert_eq!(past.last().map(|r| r.n), Some(PAST_KEPT as u32 + 4));
    }
}
