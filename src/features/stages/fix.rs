//! Fix rounds, gerdr's side (see `feature::fix_round`): a fresh Build agent
//! for each round, its plan asked for and watched, sent back, and the fixes
//! made once the user says so. Whatever sends work to a done Build agent
//! comes in through `Gerdr::send_to_build`.
//!
//! An agent that can't be reached is not a dead end: a fresh Build agent
//! takes the round on, as the plan and what it fixes are in files.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::{
    ai_work::SendKind,
    feature::{
        self, Feature, Stage, Status,
        fix_round::{
            self, AgentHint, Asked, Compact, FixPhase, FixRound, Fixes, GiveBack, GroupAsk,
            GroupTokens, Plan, VerifyFix,
        },
        store,
        watch::Work,
    },
    features::{
        page_actions::stage_works,
        prompts,
        stages::{
            agents::{Stamp, Watch, WatchKey, vars, write_prompt},
            build::FRESH_BUILD_AGENT,
            doc_review::DocFile,
        },
    },
    flow::watching::{FixesSeen, Watches},
    git::repos::review,
};

/// A fix round the user started, as their press started it: it starts so
/// again once they picked its agent (`Gerdr::ask_fix_agent`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixStart {
    /// AI review's findings (`findings_go`).
    Findings { unplanned: bool },
    /// Verify's failures (`verify_fixes_go`).
    Verify { unplanned: bool },
    /// Manual test's failures (`send_manual_fixes`).
    ManualTest { unplanned: bool },
    /// Code review's comments, as sent (`feature_send_back`).
    CodeReview { text: String, unplanned: bool },
    /// Ship's failed CI (`fix_ship_ci`).
    ShipCi { planning: bool },
    /// What stopped shipping (`fix_ship_problem`).
    ShipProblem { planning: bool },
}

impl FixStart {
    /// The command that starts it again, alike on every client.
    pub(crate) fn act(&self) -> crate::flow::Act {
        use crate::{features::shipping::run::ShipRun, flow::Act};
        let ship = |run| Act::ShipRun { run: Box::new(run) };
        match *self {
            Self::Findings { unplanned } => Act::FindingsGo { unplanned },
            Self::Verify { unplanned } => Act::VerifyFixesGo { unplanned },
            Self::ManualTest { unplanned } => Act::ManualFixesGo { unplanned },
            Self::ShipCi { planning } => ship(ShipRun::FixCi { planning }),
            Self::ShipProblem { planning } => ship(ShipRun::FixProblem { planning }),
            Self::CodeReview { unplanned, .. } => Act::CodeReviewFixes { unplanned },
        }
    }
}

/// Where feature data dir `data` has its build log.
pub(crate) fn build_log(data: &Path) -> PathBuf {
    data.join(feature::artifacts::name(Stage::Build).unwrap_or("build.md"))
}

/// Put round `n`'s `items` in the build log under `data`, without the
/// `Blocked:` lines of work before.
fn write_items(data: &Path, n: u32, items: &[String]) -> Result<(), String> {
    let path = build_log(data);
    let log = match std::fs::read_to_string(&path) {
        Ok(log) => log,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.to_string()),
    };
    // The round's work settles what its agents were blocked on before.
    let unblocked = feature::artifacts::without_blocked(&log);
    let with = fix_round::with_items(&unblocked, n, items);
    if with == log {
        return Ok(());
    }
    crate::projects::write_atomic(&path, with.as_bytes()).map_err(|err| err.to_string())
}

/// How the fixes of a round go to the Build agent (`Gerdr::fixes_go`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Go {
    /// Its plan approved.
    Approved,
    /// The plan gerdr wrote, with nothing to approve.
    Unplanned,
    /// Again, its agent having stopped with fixes left.
    Stopped,
    /// The last round's, over, once more: its ticks cleared.
    Again,
    /// The last round's, from Build's Continue: its ticks as they are.
    Continue,
    /// The next fix group, its agent having been full once the last was
    /// done (`FixRound::asking`).
    Next,
}

/// A feature's key among the watches.
/// Why a round's work starts a fresh Build agent rather than going to the
/// one there, for the log.
const NEW_ROUND: &str = "each fix round gets a fresh Build agent";
/// The same, when the user picked a fresh one for the fixes of a plan.
const PICKED_FRESH: &str = "the user picked a fresh agent for the fixes";

/// Whether fixes go to `feature`'s Build agent as it is: one open while the
/// user keeps the agent (`fresh_fixes` off), else only the one its open or
/// last round started. A fresh one per round grows no chat over the rounds.
fn own_agent(feature: &Feature) -> bool {
    let build = feature.runs.get(&Stage::Build);
    if !feature.fresh_fixes && build.is_some_and(|r| r.live()) {
        return true;
    }
    let round = (feature.fix_round.as_ref()).or(feature.last_fix_round.as_ref());
    round
        .and_then(|r| r.trail.build_run)
        .is_some_and(|n| Some(n) == build.map(|r| r.n))
}

/// Make `feature`'s Build agent its open round's own, a kept one too: the
/// round's card and steps follow it from then on.
fn claim_build(feature: &mut Feature) {
    let n = feature.runs.get(&Stage::Build).map(|r| r.n);
    if let Some(round) = feature.fix_round.as_mut() {
        round.trail.build_run = n.or(round.trail.build_run);
    }
}

/// The key of feature `slug`'s Build agent's watch: a fix round's is its.
fn build_key(project: &str, slug: &str) -> WatchKey {
    (project.to_owned(), slug.to_owned(), Stage::Build)
}

/// Move the plan of round `n` out of the way of the next one, its comments
/// with it: nothing to do when it has none.
fn archive_plan(data: &Path, n: u32) -> Result<(), String> {
    let plan = fix_round::path(data);
    if plan.exists() {
        let to = fix_round::archive_path(data, n);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&plan, &to).map_err(|e| e.to_string())?;
    }
    match std::fs::remove_file(fix_round::comments_path(data)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
        _ => Ok(()),
    }
}

impl crate::flow::engine::Engine {
    /// The watch of feature `slug`'s Build agent, given `work` by its fix
    /// round: a fresh one when it had other work.
    fn fix_watch(&mut self, project: &str, slug: &str, work: Work) -> &mut Watch {
        (self.watching).fix_watch(build_key(project, slug), work, Instant::now())
    }

    /// Feature `slug`'s Build agent was told something new by its fix
    /// round, or the round is over: its watch starts again.
    pub(crate) fn forget_fix_watch(&mut self, project: &str, slug: &str) {
        let key = build_key(project, slug);
        if (self.watching.watch(&key)).is_some_and(|w| w.agent.work() != Work::Stage) {
            self.watching.start_over(&key);
        }
    }

    /// Whether feature `slug`'s Build agent makes a round's fixes and its
    /// code wasn't read since it rested: Verify's checks wait for it.
    pub(crate) fn fixing(&self, project: &str, slug: &str) -> bool {
        (self.watching.watch(&build_key(project, slug)))
            .is_some_and(|w| w.agent.work() == Work::Fixes && !w.probed)
    }

    /// Move `feature`'s last plan out of the way of a new round. A failure
    /// says so.
    fn keep_last_plan(&mut self, feature: &Feature) -> bool {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let data = store::dir(None, project, slug);
        match archive_plan(&data, feature.fix_rounds) {
            Ok(()) => true,
            Err(why) => {
                tracing::warn!("keeping the last fix plan of {project}/{slug}: {why}");
                self.show_error(format!("Couldn't keep the last fix plan: {why}"));
                false
            }
        }
    }

    /// Each touched repository's HEAD of feature `slug`, as its code was last
    /// read, if it could be.
    fn last_heads(&self, project: &str, slug: &str) -> Option<BTreeMap<String, String>> {
        let reading = self.feature_reading(project, slug)?;
        (!reading.heads.is_empty()).then(|| reading.heads.clone())
    }

    /// Say what the open round of feature `slug` was asked to fix, as the
    /// stage asking says it now (see `fix_round::Trail::asked`).
    pub(crate) fn fix_round_asked(&mut self, project: &str, slug: &str, asked: Vec<Asked>) {
        let Some(round) = (self.feature_mut(project, slug)).and_then(|f| f.fix_round.as_mut())
        else {
            return;
        };
        round.trail.asked = asked;
    }

    /// Say what the open round of feature `slug` gives back if it is
    /// dropped: what its starter took, known once that took it.
    pub(crate) fn fix_round_gives_back(&mut self, project: &str, slug: &str, back: GiveBack) {
        let Some(round) = self
            .feature_mut(project, slug)
            .and_then(|f| f.fix_round.as_mut())
        else {
            return;
        };
        round.give_back = back;
        self.save_feature(project, slug);
    }

    /// Why the round of feature `slug` isn't getting on, said once.
    fn fix_round_stalled(&mut self, project: &str, slug: &str, why: String) {
        self.show_warning(why.clone());
        self.fix_round_stalled_quietly(project, slug, why);
    }

    /// The same, already said.
    fn fix_round_stalled_quietly(&mut self, project: &str, slug: &str, why: String) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let now = feature::now();
        f.log(now, format!("Fix plan stalled: {why}"));
        if let Some(round) = f.fix_round.as_mut() {
            round.phase = FixPhase::Planning;
            round.stalled = Some(why);
        }
        self.save_feature(project, slug);
    }

    /// The agent works on a plan again.
    fn fix_round_going(&mut self, project: &str, slug: &str) {
        if let Some(round) = self
            .feature_mut(project, slug)
            .and_then(|f| f.fix_round.as_mut())
        {
            round.stalled = None;
        }
        self.save_feature(project, slug);
    }

    /// What follows once the fixes of feature `slug`'s round went as `go`
    /// says: a round sent again takes nothing to give back, as it took
    /// nothing, and is over only once each of its fixes is ticked anew.
    fn fixes_went(&mut self, project: &str, slug: &str, go: Go) {
        if go != Go::Again {
            return;
        }
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(round) = f.fix_round.as_mut() else {
            return;
        };
        round.give_back = GiveBack::Nothing;
        round.done = 0;
        let n = round.n;
        self.save_feature(project, slug);
        let path = build_log(&store::dir(None, project, slug));
        let unticked = std::fs::read_to_string(&path)
            .map(|log| fix_round::untick(&log, n))
            .and_then(|log| crate::projects::write_atomic(&path, log.as_bytes()));
        if let Err(err) = unticked {
            tracing::warn!("unticking round {n} in {}: {err}", path.display());
            self.show_error(format!(
                "Couldn't untick the fixes in the build log: the round may end at once ({err})"
            ));
        }
    }

    /// Take dropped round `n`'s fixes not made from the build log: Build's
    /// page would list them as still to do for good.
    fn drop_unticked(&mut self, project: &str, slug: &str, n: u32) {
        let path = build_log(&store::dir(None, project, slug));
        let log = match std::fs::read_to_string(&path) {
            Ok(log) => log,
            // No log, no list: a round dropped before its fixes went.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                self.show_error(format!("Couldn't read {}: {err}", path.display()));
                return;
            }
        };
        let tidy = fix_round::without_unticked(&log, n);
        if tidy != log
            && let Err(err) = crate::projects::write_atomic(&path, tidy.as_bytes())
        {
            tracing::warn!("writing {}: {err}", path.display());
            self.show_error(format!("Couldn't tidy {}: {err}", path.display()));
        }
    }

    /// What feature `slug`'s Verify run failed for its code that its open
    /// round, planned while the checks ran, wasn't sent: none while they run,
    /// or once the fixes go. They are added to the round's input as they are
    /// told.
    fn late_verify_failures(&self, feature: &Feature) -> Vec<String> {
        let round =
            (feature.fix_round.as_ref()).filter(|r| r.stage == Stage::Verify && r.before_fixing());
        let run = (feature.verify.as_ref()).filter(|v| v.finished.is_some());
        let (Some(round), Some(run)) = (round, run) else {
            return Vec::new();
        };
        if round.trail.run != Some(run.n) {
            return Vec::new();
        }
        let sent = std::fs::read_to_string(&round.input).unwrap_or_else(|err| {
            tracing::warn!("reading {}: {err}", round.input.display());
            String::new()
        });
        (feature::verify::code_failures(run).into_iter())
            .filter(|failure| !sent.contains(failure.as_str()))
            .collect()
    }
}

impl crate::flow::engine::Engine {
    /// Why feature's fix work can't go to its Build agent now. None: it can.
    pub(crate) fn fix_round_refusal(&self, feature: &Feature) -> Option<String> {
        let title = &feature.title;
        // Someone else's pull request is fixed on GitHub unless asked here.
        if let Some(pull) = feature.pulls().iter().find(|p| !p.works_here()) {
            return Some(format!(
                "Fixes here are off for #{}: Alt+W turns them on",
                pull.number
            ));
        }
        if feature.fix_round.is_some() {
            return Some(format!(
                "\u{201c}{title}\u{201d} has a fix plan open: make the fixes or drop it first"
            ));
        }
        if self.build_agent_busy(feature) {
            return Some(format!(
                "The Build agent of \u{201c}{title}\u{201d} is busy: try again once it rests"
            ));
        }
        None
    }

    /// Whether feature's Build agent is at work or asks something: a line
    /// typed now would land in the middle of it.
    fn build_agent_busy(&self, feature: &Feature) -> bool {
        (feature.runs.get(&Stage::Build))
            .filter(|run| !run.unsent())
            .and_then(|run| run.agent_key())
            .is_some_and(|key| {
                feature::watch::working(self.agent_key_state(&feature.project, &key).0)
            })
    }
}

impl crate::flow::engine::Engine {
    /// Record `feature`'s new round, sent by `asked`, at `phase`.
    fn open_fix_round(
        &mut self,
        feature: &Feature,
        asked: Stage,
        what: &str,
        input: PathBuf,
        phase: FixPhase,
    ) -> bool {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let n = feature.fix_rounds + 1;
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return false;
        };
        f.fix_rounds = n;
        f.fix_asked.insert(n, asked);
        f.last_fix_round = None;
        // Asked from Manual test, its fixes leave the feature there: the user
        // goes on trying it as they land.
        if feature.current() == Some(Stage::ManualTest) {
            f.carry = Some(n);
        }
        f.fix_round = Some(FixRound {
            n,
            what: what.to_owned(),
            input,
            stage: feature.current().unwrap_or(Stage::Build),
            phase,
            sent_back: 0,
            asked: now,
            ready: (phase == FixPhase::Ready).then_some(now),
            stalled: None,
            give_back: GiveBack::Nothing,
            items: Vec::new(),
            done: 0,
            groups: Vec::new(),
            group: 0,
            asking: None,
            ended: None,
            trail: feature::fix_round::Trail {
                run: match asked {
                    Stage::AiReview => feature.review.as_ref().map(|r| r.n),
                    Stage::Verify => feature.verify.as_ref().map(|r| r.n),
                    _ => None,
                },
                ..Default::default()
            },
        });
        f.log(now, format!("Fix round {n} started: {what}"));
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        true
    }

    /// Start a fix round on feature `slug` that asks for no plan: gerdr wrote
    /// `plan`, and it waits as an agent's would until `make_unplanned_fixes`.
    /// Nothing is told to the agent yet. A failure says so.
    pub(crate) fn start_unplanned_fix_round(
        &mut self,
        project: &str,
        slug: &str,
        asked: Stage,
        what: &str,
        input: PathBuf,
        plan: &str,
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        if !self.keep_last_plan(&feature) {
            return false;
        }
        let path = fix_round::path(&store::dir(None, project, slug));
        if let Err(err) = crate::projects::write_atomic(&path, plan.as_bytes()) {
            tracing::warn!("writing {}: {err}", path.display());
            self.show_error(format!("Couldn't write {}: {err}", fix_round::FILE));
            return false;
        }
        if !self.open_fix_round(&feature, asked, what, input, FixPhase::Ready) {
            return false;
        }
        if let Some(round) = self
            .feature_mut(project, slug)
            .and_then(|f| f.fix_round.as_mut())
        {
            round.items = fix_round::items(plan, &[]);
            round.trail.unplanned = true;
        }
        self.save_feature(project, slug);
        true
    }

    /// Fixes that couldn't go after the compact: the plan waits again.
    fn fix_plan_waits_again(&mut self, project: &str, slug: &str) {
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if let Some(round) = f.fix_round.as_mut() {
            round.phase = FixPhase::Ready;
            round.ready = Some(now);
        }
        f.log(now, "Fixes not sent: the fix plan waits again");
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
    }

    /// The agent won't get on with the round's fixes, as `why` says: the
    /// user is told, once, and can send it again or drop the plan.
    fn fixes_stopped(&mut self, feature: &Feature, why: String) {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let pane = feature.runs.get(&Stage::Build).and_then(|r| r.pane.clone());
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        f.log(feature::now(), format!("Fixes stopped: {why}"));
        if let Some(round) = f.fix_round.as_mut() {
            round.stalled = Some(why.clone());
        }
        self.save_feature(project, slug);
        self.notify_feature(project, slug, pane, &why);
        self.show_warning(why);
    }

    /// Put Code review's comments kept at `copy` back with the ones there:
    /// in its file, and in its review if it is open.
    fn comments_back(&mut self, project: &str, slug: &str, copy: &Path) {
        let to =
            store::dir(None, project, slug).join(crate::features::stages::code_review::COMMENTS);
        let kept = review::load_file(copy);
        let mut now = review::load_file(&to);
        now.comments.extend(kept.comments.iter().cloned());
        match review::save_file(&to, &now) {
            Ok(()) => {
                if let Err(err) = std::fs::remove_file(copy) {
                    tracing::warn!("deleting {}: {err}", copy.display());
                }
                self.code_review_comments_back(project, slug, kept.comments, now.own());
            }
            Err(err) => {
                tracing::warn!("giving back {}: {err}", copy.display());
                self.show_error(format!(
                    "Couldn't put the comments back: they are in {}",
                    copy.display()
                ));
            }
        }
    }

    /// Put back what a dropped round took.
    fn give_back(&mut self, project: &str, slug: &str, back: GiveBack) {
        match back {
            GiveBack::Nothing => {}
            GiveBack::Findings { ids, comments } => {
                if let Some(review) = self
                    .feature_mut(project, slug)
                    .and_then(|f| f.review.as_mut())
                {
                    fix_round::findings_back(review, &ids);
                }
                self.save_feature(project, slug);
                if let Some(copy) = comments {
                    self.comments_back(project, slug, &copy);
                }
            }
            GiveBack::Comments { copy, .. } => self.comments_back(project, slug, &copy),
            GiveBack::Manual { checks } => {
                if let Some(test) = self
                    .feature_mut(project, slug)
                    .and_then(|f| f.manual.as_mut())
                {
                    feature::manual::unmark_sent(test, &checks);
                }
                self.save_feature(project, slug);
            }
        }
        self.probe_feature(project, slug);
    }

    /// End the round of feature `slug`, giving back what it took if `back`.
    pub(crate) fn end_fix_round(&mut self, project: &str, slug: &str, back: bool) {
        // The criteria its agent says its fixes changed: Manual test tries
        // them again.
        let changed = match back {
            true => Vec::new(),
            false => {
                let n = (self.feature(project, slug)).and_then(|f| f.fix_round.as_ref());
                let path = build_log(&store::dir(None, project, slug));
                match (n.map(|r| r.n), std::fs::read_to_string(&path)) {
                    (Some(n), Ok(log)) => fix_round::criteria_named(&log, n),
                    (_, Err(err)) => {
                        tracing::warn!("reading {}: {err}", path.display());
                        Vec::new()
                    }
                    (None, _) => Vec::new(),
                }
            }
        };
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(round) = f.fix_round.take() else {
            return;
        };
        let now = feature::now();
        let n = round.n;
        let mut kept = round.clone();
        match back {
            true => kept.trail.dropped = Some(now),
            false => kept.ended = Some(now),
        }
        fix_round::keep_past(&mut f.past_rounds, kept);
        match back {
            true => {
                f.log(now, format!("Fix round {n} dropped"));
                if let Some(fix) = f.verify_fixes.iter_mut().find(|fix| fix.round == n) {
                    fix.dropped = true;
                }
                f.comment_fixes.retain(|fix| fix.round != n);
            }
            false => {
                f.log(now, format!("Fix round {n} over"));
                let again = feature::manual::retest(&mut f.manual, &changed, n, now);
                if !again.is_empty() {
                    let ids = again.join(", ");
                    let what = format!("Fix round {n} changed {ids}: Manual test to try again");
                    f.log(now, what);
                }
                f.last_fix_round = Some(FixRound {
                    ended: Some(now),
                    ..round.clone()
                });
            }
        }
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        self.fix_plan_done(project, slug, round.stage == Stage::CodeReview);
        if back {
            self.drop_unticked(project, slug, n);
            self.give_back(project, slug, round.give_back);
        }
    }

    /// Drop the open round of feature `slug`, as the user asked.
    pub(crate) fn drop_fix_plan(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let Some(round) = feature.fix_round.as_ref() else {
            return;
        };
        // Named as the dialog asking named it.
        let what = match round.has_plan() {
            true => "fix plan",
            false => "fix round",
        };
        self.end_fix_round(project, slug, true);
        self.show_success(format!("Dropped the {what} of \u{201c}{title}\u{201d}"));
    }

    /// Every fix of the round is ticked and its agent rests: the round is
    /// over, boxes its agent added as milestones are gone from the log, and
    /// its code is read.
    fn fixes_made(&mut self, feature: &Feature) {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let data = store::dir(None, project, slug);
        let names = self.projects.names(feature);
        let values = vars(feature, &names, &data, Stage::Build);
        let path = build_log(&data);
        if let (Some(planned), Ok(log)) = (
            crate::features::stages::build::planned_milestones(&values),
            std::fs::read_to_string(&path),
        ) {
            let tidy = fix_round::without_added_milestones(&log, planned);
            if tidy != log
                && let Err(err) = crate::projects::write_atomic(&path, tidy.as_bytes())
            {
                tracing::warn!("writing {}: {err}", path.display());
                self.show_error(format!("Couldn't tidy {}: {err}", path.display()));
            }
        }
        // Each is ticked: the count read last may be from before the last.
        if let Some(round) = (self.feature_mut(project, slug)).and_then(|f| f.fix_round.as_mut()) {
            round.done = round.items.len() as u32;
        }
        // Verify's failures fixed, its checks run again once this read of the
        // code is in, whether the fixes changed it or not (a test database
        // rebuilt): see `due_checks_read`. Saved with the round's end.
        let n = feature.fix_round.as_ref().map_or(0, |r| r.n);
        if fix_round::asker(n, &feature.verify_fixes, &feature.fix_asked) == Some(Stage::Verify)
            && let Some(f) = self.feature_mut(project, slug)
        {
            f.checks_due = true;
        }
        // Every finding kept as it is: no code changed for a review to read.
        if let Some(round) = feature.fix_round.as_ref()
            && let Some(f) = self.feature_mut(project, slug)
            && let Some(review) = f.review.as_mut()
            && fix_round::settle_kept(review, round)
        {
            f.log(
                feature::now(),
                format!("Fix round {} kept every finding as it is", round.n),
            );
            self.feature_findings_changed(project, slug);
        }
        self.end_fix_round(project, slug, false);
        self.probe_feature(project, slug);
        let title = &feature.title;
        self.show_success(format!("Every fix of \u{201c}{title}\u{201d} is made"));
    }

    /// Tell the agent resting with fixes `open` to go on.
    fn fixes_go_on(&mut self, feature: &Feature, round: &FixRound, open: &str) {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let title = &feature.title;
        let data = store::dir(None, project, slug);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, Stage::Build);
        let plan = fix_round::path(&data).display().to_string();
        values.insert("fix_plan.path".into(), plan);
        values.insert("fixes.section".into(), fix_round::heading(round.n));
        values.insert("fixes.left".into(), open.to_owned());
        if round.group_count() > 1 {
            let group = format!("{} of {}", round.group + 1, round.group_count());
            values.insert("fixes.group".into(), group);
        }
        let sent = prompts::render_builtin("fix-on", &values)
            .map_err(|e| e.to_string())
            .and_then(|line| self.tell_build_agent(feature, SendKind::FixOn, line.trim()));
        if let Err(why) = sent {
            tracing::info!("telling {project}/{slug}'s Build agent to go on with fixes: {why}");
            return self.fixes_stopped(
                feature,
                format!(
                    "Couldn't tell the Build agent of \u{201c}{title}\u{201d} to go on with its fixes: {why}"
                ),
            );
        }
        let watch = self.fix_watch(project, slug, Work::Fixes);
        watch.agent.tell(Instant::now());
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(
                feature::now(),
                format!("Fixes not all made: told to go on with {open}"),
            );
        }
        self.save_feature(project, slug);
    }

    /// What the agent making the fixes of feature `slug`'s round came to
    /// (`fixes`): it goes on until every one is ticked in the build log,
    /// whatever it stops for on the way, and the round ends then. One that
    /// won't is the user's to settle.
    pub(crate) fn fixes_seen(&mut self, project: &str, slug: &str, fixes: FixesSeen) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(round) = feature.fix_round.clone() else {
            return;
        };
        let (feature, round) = (&feature, &round);
        let FixesSeen {
            look,
            left,
            kept,
            blocked,
            probe,
        } = fixes;
        if probe {
            self.probe_feature(project, slug);
        }
        let done = u32::try_from(round.items.len() - left.len()).unwrap_or(u32::MAX);
        // AI review's page says which of its findings are made by now.
        let made = (self.feature_mut(project, slug))
            .and_then(|f| f.review.as_mut())
            .is_some_and(|review| fix_round::mark_made(review, round, &left, &kept));
        if made {
            self.feature_findings_changed(project, slug);
        }
        // So does Code review's of its comments.
        let noted = (self.feature_mut(project, slug))
            .and_then(|f| f.comment_fixes.iter_mut().find(|fix| fix.round == round.n))
            .is_some_and(|fix| fix_round::mark_comments_made(fix, round, &left));
        // And Manual test's of its failures.
        let tried = (self.feature_mut(project, slug))
            .and_then(|f| f.manual.as_mut())
            .is_some_and(|test| fix_round::mark_criteria_made(test, round, &left));
        if done != round.done || made || noted || tried {
            if let Some(round) =
                (self.feature_mut(project, slug)).and_then(|f| f.fix_round.as_mut())
            {
                round.done = done;
            }
            self.save_feature(project, slug);
            // Build's page lists them, ticks and all.
            self.probe_feature(project, slug);
        }
        let title = &feature.title;
        let open = left.join("; ");
        let group_left = round.group_left(&left);
        let n = match left.len() {
            1 => "1 fix".to_owned(),
            n => format!("{n} fixes"),
        };
        match fix_round::fixes_next(look, left.len(), group_left.len(), blocked.as_deref()) {
            Fixes::Wait => {}
            Fixes::Worked => {
                if round.stalled.is_some() {
                    self.fix_round_going(project, slug);
                }
            }
            Fixes::Done => self.fixes_made(feature),
            // Said once: it stays stopped until the user sends them again.
            _ if round.stalled.is_some() => {}
            Fixes::GroupDone => self.group_done(feature, round, &left, probe),
            Fixes::GoOn => self.fixes_go_on(feature, round, &group_left.join("; ")),
            Fixes::Blocked => self.fixes_stopped(
                feature,
                format!(
                    "The Build agent of \u{201c}{title}\u{201d} is blocked with {n} left: {}",
                    blocked.unwrap_or_default()
                ),
            ),
            Fixes::Stopped => self.fixes_stopped(
                feature,
                format!("The Build agent of \u{201c}{title}\u{201d} stopped with {n} left: {open}"),
            ),
            Fixes::Gone => self.fixes_stopped(
                feature,
                format!("The Build agent of \u{201c}{title}\u{201d} is gone with {n} left: {open}"),
            ),
        }
    }
}

impl crate::flow::engine::Engine {
    /// Every fix of the group the agent of `feature`'s `round` made is
    /// ticked, `left` still open in others: the next group goes to it, or,
    /// with its context full (`fix_round::full`), the user is asked who
    /// makes it. Its context is the one read once it rested: until that
    /// probe (`probe`, or one running) is back, it waits.
    fn group_done(&mut self, feature: &Feature, round: &FixRound, left: &[String], probe: bool) {
        if round.asking.is_some() {
            return;
        }
        let key = (feature.project.clone(), feature.slug.clone());
        if probe || (self.view.features.probes.get(&key)).is_some_and(|p| p.running) {
            return;
        }
        let Some(next) = round.first_open_group(left) else {
            return;
        };
        let context = (self.last_probe(&feature.project, &feature.slug))
            .and_then(|p| p.context_of(feature, Stage::Build))
            .copied();
        match context.filter(|c| fix_round::full(c, self.view.fixes)) {
            None => {
                self.send_group(feature, next, false);
            }
            Some(context) => self.ask_group_agent(feature, round, next, context),
        }
    }

    /// The agent of `feature`'s `round` is full with group `next` to make:
    /// the feature waits for the user to say who makes it. Its workspace
    /// asks, its sidebar row and the inbox say it waits, and the user is
    /// told once.
    fn ask_group_agent(
        &mut self,
        feature: &Feature,
        round: &FixRound,
        next: usize,
        context: crate::ai_work::context::Context,
    ) {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let pane = feature.runs.get(&Stage::Build).and_then(|r| r.pane.clone());
        let now = feature::now();
        let ask = GroupAsk {
            group: next,
            context,
            at: now,
        };
        let (title, body) = group_ask_words(feature, round, &ask, self.view.fixes);
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        f.log(now, format!("{title}: {body}"));
        if let Some(round) = f.fix_round.as_mut() {
            round.asking = Some(ask);
        }
        self.save_feature(project, slug);
        self.notify_feature(project, slug, pane, &format!("{title}: {body}"));
    }

    /// Send fix group `g` of `feature`'s round to its Build agent, or to a
    /// fresh one (`fresh`, or that one can't be told): what it is to make
    /// is the group's fixes not ticked yet. Whether it went; if not it said
    /// why and changed nothing.
    pub(crate) fn send_group(&mut self, feature: &Feature, g: usize, fresh: bool) -> bool {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let title = &feature.title;
        let Some(round) = feature.fix_round.as_ref() else {
            return false;
        };
        let data = store::dir(None, project, slug);
        let path = fix_round::path(&data);
        let plan = match std::fs::read_to_string(&path) {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                self.show_error(format!("Couldn't read {}: {err}", fix_round::FILE));
                return false;
            }
        };
        let log = std::fs::read_to_string(build_log(&data)).unwrap_or_default();
        let left = fix_round::left(&log, round.n, &round.items);
        let mut open: Vec<&str> = (round.group_items(g).into_iter())
            .filter(|item| left.iter().any(|l| l == item))
            .collect();
        if open.is_empty() {
            open = round.group_items(g);
        }
        let open = open.join("; ");
        let group = format!("{} of {}", g + 1, round.group_count());
        let shown = path.display().to_string();
        let section = fix_round::heading(round.n);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, Stage::Build);
        values.insert("fix_plan.path".into(), shown.clone());
        values.insert("fixes.section".into(), section.clone());
        values.insert("fixes.left".into(), open.clone());
        values.insert("fixes.group".into(), group.clone());
        let sent = match fresh {
            true => Err(PICKED_FRESH.to_owned()),
            false => prompts::render_builtin("fix-on", &values)
                .map_err(|e| e.to_string())
                .and_then(|line| self.tell_build_agent(feature, SendKind::FixOn, line.trim())),
        };
        let from = (round.trail.context).map(|c| c.used);
        let (mut to, mut from, mut fresh) = ("the Build agent", from, false);
        if let Err(why) = sent {
            tracing::info!("sending fix group {group} of {project}/{slug}: {why}");
            let extra = [
                ("fixes", plan),
                ("fixes.path", shown),
                ("fixes.what", "fixes of the approved plan".to_owned()),
                ("fixes.section", section),
                ("fixes.group", group.clone()),
                ("fixes.left", open),
            ];
            if !self.launch_fresh_build(project, slug, &extra) {
                return false;
            }
            (to, from, fresh) = (FRESH_BUILD_AGENT, Some(0), true);
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return false;
        };
        claim_build(f);
        let run = f.runs.get(&Stage::Build).map_or(0, |r| r.n);
        if let Some(round) = f.fix_round.as_mut() {
            round.group = g;
            round.asking = None;
            round.stalled = None;
            round.trail.groups.push(GroupTokens {
                group: g,
                run,
                fresh,
                from,
                ..GroupTokens::default()
            });
        }
        f.log(now, format!("Fix group {group} sent to {to}"));
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        self.probe_feature(project, slug);
        if fresh {
            self.show_success(format!(
                "Sent fix group {group} of \u{201c}{title}\u{201d} to {to}"
            ));
        }
        true
    }
}

/// What the ask for who makes fix group `ask.group` of `feature`'s `round`
/// says: a title naming the feature, round and group, and why it asks.
pub(crate) fn group_ask_words(
    feature: &Feature,
    round: &FixRound,
    ask: &GroupAsk,
    limits: crate::config::FixesSettings,
) -> (String, String) {
    let short = crate::ai_work::context::short;
    let count = round.group_count();
    let title = format!(
        "\u{201c}{}\u{201d}: fix round {}, group {} of {count}",
        feature.title,
        round.n,
        ask.group + 1
    );
    let agent = (feature.runs.get(&Stage::Build))
        .map(|r| r.agent.as_str())
        .filter(|a| !a.is_empty())
        .map_or_else(
            || "The Build agent".to_owned(),
            |a| format!("The Build agent ({a})"),
        );
    let left = count - ask.group;
    let groups = match left {
        1 => "the last group".to_owned(),
        n => format!("{n} groups left"),
    };
    let body = format!(
        "{agent} is at {}, within {}% of the {} limit. Next: {}, {groups}.",
        short(ask.context.used),
        limits.ask_within,
        short(limits.fresh_above),
        round.group_said(ask.group),
    );
    (title, body)
}

impl crate::flow::engine::Engine {
    /// Tell the round's own Build agent of feature `slug` to write its plan,
    /// or start a fresh one on it: a new round always does.
    pub(crate) fn ask_fix_plan(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(round) = feature.fix_round.clone() else {
            return;
        };
        let data = store::dir(None, project, slug);
        let plan = fix_round::path(&data).display().to_string();
        let input = round.input.display().to_string();
        let names = self.projects.names(&feature);
        let mut values = vars(&feature, &names, &data, Stage::Build);
        values.insert("fixes.what".into(), round.what.clone());
        values.insert("fixes.path".into(), input.clone());
        values.insert("fix_plan.path".into(), plan.clone());
        // A kept agent at work gets no line typed into it: a fresh one plans.
        let sent = if own_agent(&feature) && !self.build_agent_busy(&feature) {
            prompts::render_builtin("fix-plan", &values)
                .map_err(|e| e.to_string())
                .and_then(|line| self.tell_build_agent(&feature, SendKind::FixPlan, line.trim()))
        } else {
            Err(NEW_ROUND.into())
        };
        let title = &feature.title;
        let text = match sent {
            Ok(()) => format!("The Build agent of \u{201c}{title}\u{201d} plans the fixes"),
            Err(why) => {
                tracing::info!("asking {project}/{slug}'s Build agent for a fix plan: {why}");
                let fixes = match std::fs::read_to_string(&round.input) {
                    Ok(fixes) => fixes,
                    Err(err) => {
                        tracing::warn!("reading {input}: {err}");
                        return self.fix_round_stalled(
                            project,
                            slug,
                            format!("Couldn't read {input}: {err}"),
                        );
                    }
                };
                let extra = [
                    ("fixes", fixes),
                    ("fixes.path", input),
                    ("fixes.what", round.what.clone()),
                    ("fix_plan.path", plan),
                ];
                if !self.launch_fresh_build(project, slug, &extra) {
                    // It said why.
                    return self.fix_round_stalled_quietly(
                        project,
                        slug,
                        "the Build agent couldn't start".into(),
                    );
                }
                format!("Planning the fixes of \u{201c}{title}\u{201d} went to {FRESH_BUILD_AGENT}")
            }
        };
        let now = feature::now();
        if let Some(f) = self.feature_mut(project, slug) {
            claim_build(f);
        }
        if let Some(round) = self
            .feature_mut(project, slug)
            .and_then(|f| f.fix_round.as_mut())
        {
            round.phase = FixPhase::Planning;
            round.asked = now;
            round.ready = None;
            round.stalled = None;
        }
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        self.show_success(text);
    }

    /// Send the plan of feature `slug` back with the user's `comments`.
    pub(crate) fn fix_plan_send_back(&mut self, project: &str, slug: &str, comments: String) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = &feature.title;
        if (feature.fix_round.as_ref()).is_some_and(FixRound::fixes_stopped) {
            return self.show_warning(format!(
                "The Build agent of \u{201c}{title}\u{201d} stopped with fixes left: Make fixes sends it on"
            ));
        }
        let Some(round) = feature.fix_round.clone().filter(FixRound::before_fixing) else {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} has no fix plan waiting for review"
            ));
        };
        if self.build_agent_busy(&feature) {
            return self.show_warning(format!(
                "The Build agent of \u{201c}{title}\u{201d} is busy: try again once it rests"
            ));
        }
        let data = store::dir(None, project, slug);
        let plan = fix_round::path(&data).display().to_string();
        let back = round.sent_back + 1;
        let comments = format!(
            "{comments}\n\nThe user may have edited the file: read it again and keep their edits.\n"
        );
        let name = format!("fix-plan-{}-back-{back}.md", round.n);
        let shown = match write_prompt(&data, &name, &comments) {
            Ok(file) => file.display().to_string(),
            Err(why) => {
                tracing::warn!("{why}");
                return self.show_error(why);
            }
        };
        let names = self.projects.names(&feature);
        let mut values = vars(&feature, &names, &data, Stage::Build);
        values.insert("artifact.path".into(), plan.clone());
        values.insert("comments.path".into(), shown);
        let sent = prompts::render_builtin("send-back", &values)
            .map_err(|e| e.to_string())
            .and_then(|line| self.tell_build_agent(&feature, SendKind::SendBack, line.trim()));
        let text = match sent {
            Ok(()) => {
                format!("Sent the fix plan of \u{201c}{title}\u{201d} back to the Build agent")
            }
            Err(why) => {
                tracing::info!("sending the fix plan of {project}/{slug} back: {why}");
                // The plan and the comments say enough without it.
                let fixes = std::fs::read_to_string(&round.input).unwrap_or_else(|err| {
                    tracing::warn!("reading {}: {err}", round.input.display());
                    String::new()
                });
                let fixes = format!(
                    "{fixes}\n\nThe user read the plan already there at that path and sent it back with these comments:\n\n{comments}"
                );
                let extra = [
                    ("fixes", fixes),
                    ("fixes.path", round.input.display().to_string()),
                    ("fixes.what", round.what.clone()),
                    ("fix_plan.path", plan),
                ];
                if !self.launch_fresh_build(project, slug, &extra) {
                    return;
                }
                format!("Sent the fix plan of \u{201c}{title}\u{201d} back to {FRESH_BUILD_AGENT}")
            }
        };
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if let Some(round) = f.fix_round.as_mut() {
            round.phase = FixPhase::Planning;
            round.sent_back = back;
            round.asked = now;
            round.ready = None;
            round.stalled = None;
        }
        f.log(now, format!("Fix plan sent back ({back})"));
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        self.doc_done(project, slug, DocFile::FixPlan);
        self.show_success(text);
    }

    /// Tell the Build agent of feature `slug`, or a fresh one, to make the
    /// fixes of its plan: the log says `why` and which of them got them.
    /// `fresh`: a fresh one, as the user picked (`ask_fixes_agent`).
    /// Whether it went; if not it said why and changed nothing.
    pub(crate) fn send_fixes(&mut self, project: &str, slug: &str, why: &str, fresh: bool) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let title = &feature.title;
        let data = store::dir(None, project, slug);
        let path = fix_round::path(&data);
        let plan = match std::fs::read_to_string(&path) {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                self.show_error(format!("Couldn't read {}: {err}", fix_round::FILE));
                return false;
            }
        };
        let shown = path.display().to_string();
        // What it must tick goes in the build log first: the round isn't
        // over until it does, whatever the agent makes of the plan.
        let round = (feature.fix_round.as_ref()).or(feature.last_fix_round.as_ref());
        let Some(n) = round.map(|r| r.n) else {
            return false;
        };
        let ids = round.map(FixRound::ids).unwrap_or_default();
        let items = fix_round::items(&plan, &ids);
        if let Err(why) = write_items(&data, n, &items) {
            tracing::warn!("listing the fixes of {project}/{slug}: {why}");
            self.show_error(format!("Couldn't list the fixes in the build log: {why}"));
            return false;
        }
        // One group at a time: the first with fixes not ticked yet.
        let mut grouped = round.cloned().expect("a round, its number read");
        grouped.groups = fix_round::groups(&plan, &items);
        grouped.items = items.clone();
        let log = std::fs::read_to_string(build_log(&data)).unwrap_or_default();
        let left = fix_round::left(&log, n, &items);
        grouped.group = grouped.first_open_group(&left).unwrap_or(0);
        let section = fix_round::heading(n);
        let names = self.projects.names(&feature);
        let mut values = vars(&feature, &names, &data, Stage::Build);
        values.insert("fix_plan.path".into(), shown.clone());
        values.insert("fixes.section".into(), section.clone());
        if round.is_some_and(|r| r.trail.unplanned) {
            values.insert("fixes.unplanned".into(), "yes".into());
        }
        let mut group_values = Vec::new();
        if grouped.group_count() > 1 {
            let g = grouped.group;
            let group = format!("{} of {}", g + 1, grouped.group_count());
            let open: Vec<&str> = (grouped.group_items(g).into_iter())
                .filter(|item| left.iter().any(|l| l == item))
                .collect();
            let open = match open.is_empty() {
                true => grouped.group_items(g).join("; "),
                false => open.join("; "),
            };
            values.insert("fixes.group".into(), group.clone());
            values.insert("fixes.left".into(), open.clone());
            group_values = vec![("fixes.group", group), ("fixes.left", open)];
        }
        let sent = match (fresh, own_agent(&feature)) {
            (true, _) => Err(PICKED_FRESH.into()),
            (false, true) => prompts::render_builtin("fix-go", &values)
                .map_err(|e| e.to_string())
                .and_then(|line| self.tell_build_agent(&feature, SendKind::FixGo, line.trim())),
            (false, false) => Err(NEW_ROUND.into()),
        };
        let mut to = "the Build agent";
        if let Err(why) = sent {
            tracing::info!("telling {project}/{slug}'s Build agent to make the fixes: {why}");
            let mut extra = vec![
                ("fixes", plan),
                ("fixes.path", shown),
                ("fixes.what", "fixes of the approved plan".to_owned()),
                ("fixes.section", section),
            ];
            extra.extend(group_values);
            if !self.launch_fresh_build(project, slug, &extra) {
                return false;
            }
            to = FRESH_BUILD_AGENT;
        }
        let now = feature::now();
        let heads = self.last_heads(project, slug);
        let Some(f) = self.feature_mut(project, slug) else {
            return false;
        };
        f.reopen_fix_round();
        f.fixes_going(now, heads.as_ref());
        claim_build(f);
        let run = f.runs.get(&Stage::Build).map_or(0, |r| r.n);
        let fresh = to == FRESH_BUILD_AGENT;
        if let Some(round) = f.fix_round.as_mut() {
            round.phase = FixPhase::Fixing;
            round.stalled = None;
            round.asking = None;
            round.items = items;
            round.groups = grouped.groups.clone();
            round.group = grouped.group;
            round.done = 0;
            // What the planner's context came to, read before the fixes.
            if !round.trail.unplanned && round.trail.plan_context.is_none() {
                round.trail.plan_context = round.trail.context;
            }
            let from = match fresh {
                true => Some(0),
                false => round.trail.context.map(|c| c.used),
            };
            round.trail.groups.push(GroupTokens {
                group: round.group,
                run,
                fresh,
                from,
                ..GroupTokens::default()
            });
        }
        if let Some(run) = f.runs.get_mut(&Stage::Build).filter(|r| r.stop().is_some()) {
            run.go_on();
        }
        let count = grouped.group_count();
        match count {
            1 => f.log(now, format!("{why}: fixes sent to {to}")),
            _ => f.log(
                now,
                format!(
                    "{why}: fix group {} of {count} sent to {to}",
                    grouped.group + 1
                ),
            ),
        }
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        // Build's page lists them from now on.
        self.probe_feature(project, slug);
        self.show_success(format!("Sent the fixes of \u{201c}{title}\u{201d} to {to}"));
        true
    }

    /// Start a fix round on feature `slug`, of `what` in the file `input`;
    /// its refusal was looked at (`fix_round_refusal`). A failure says so.
    pub(crate) fn start_fix_round(
        &mut self,
        project: &str,
        slug: &str,
        asked: Stage,
        what: &str,
        input: PathBuf,
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        if !self.keep_last_plan(&feature) {
            return false;
        }
        if !self.open_fix_round(&feature, asked, what, input, FixPhase::Planning) {
            return false;
        }
        self.ask_fix_plan(project, slug);
        true
    }

    /// Send the fixes of feature `slug`'s round as `go` says. `fresh`: to a
    /// fresh Build agent (`Some(true)`), as set (`Some(false)`), or as set
    /// once the user is asked when the agent's context is full (`None`,
    /// `ask_fixes_agent`). Whether they went; asking, they didn't yet.
    pub(crate) fn fixes_go(
        &mut self,
        project: &str,
        slug: &str,
        go: Go,
        fresh: Option<bool>,
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let title = &feature.title;
        if go == Go::Next {
            let Some(ask) = feature.fix_round.as_ref().and_then(|r| r.asking) else {
                self.show_warning(format!("\u{201c}{title}\u{201d} has no fix group waiting"));
                return false;
            };
            if self.build_agent_busy(&feature) {
                self.show_warning(format!(
                    "The Build agent of \u{201c}{title}\u{201d} is busy: try again once it rests"
                ));
                return false;
            }
            return self.send_group(&feature, ask.group, fresh == Some(true));
        }
        let last = feature.fix_round.is_none()
            && feature.status == Status::Open
            && feature.last_fix_round.is_some();
        let stopped = (feature.fix_round.as_ref()).is_some_and(FixRound::fixes_stopped);
        let go = match go {
            Go::Approved if stopped => Go::Stopped,
            go => go,
        };
        let waiting = (feature.fix_round.as_ref()).is_some_and(FixRound::can_make_fixes);
        let ok = match go {
            Go::Again | Go::Continue => last,
            Go::Approved | Go::Unplanned | Go::Stopped => waiting,
            Go::Next => false,
        };
        if !ok {
            self.show_warning(format!(
                "\u{201c}{title}\u{201d} has no fix plan waiting for review"
            ));
            return false;
        }
        let round_stage = (feature.last_fix_round.as_ref()).map(|r| r.stage);
        if let Some(stage) = round_stage.filter(|&s| go == Go::Again && stage_works(&feature, s)) {
            let stage = stage.label();
            self.show_warning(format!(
                "{stage} of \u{201c}{title}\u{201d} is still at work: send the round again once it is done"
            ));
            return false;
        }
        if self.build_agent_busy(&feature) {
            self.show_warning(format!(
                "The Build agent of \u{201c}{title}\u{201d} is busy: try again once it rests"
            ));
            return false;
        }
        let data = store::dir(None, project, slug);
        let path = fix_round::path(&data);
        let plan = match std::fs::read_to_string(&path) {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                self.show_error(format!("Couldn't read {}: {err}", fix_round::FILE));
                return false;
            }
        };
        let ids = (feature.fix_round.as_ref())
            .or(feature.last_fix_round.as_ref())
            .map(FixRound::ids)
            .unwrap_or_default();
        let lacks = fix_round::missing(&plan, &ids);
        if !lacks.is_empty() {
            let lacks = lacks.join(", ");
            self.show_warning(format!("The fix plan needs {lacks}"));
            return false;
        }
        let n = (feature.fix_round.as_ref())
            .or(feature.last_fix_round.as_ref())
            .map_or(0, |r| r.n);
        let why = match go {
            Go::Approved => "Fix plan approved".to_owned(),
            Go::Unplanned => "No plan needed".to_owned(),
            Go::Stopped | Go::Continue => "Fixes asked for again".to_owned(),
            Go::Again => format!("Fix round {n} sent again"),
            Go::Next => format!("Fix round {n} goes on"),
        };
        let fresh = match fresh {
            Some(fresh) => fresh,
            None => match self.pick_fixes_agent(&feature, go) {
                Some(fresh) => fresh,
                None => return false,
            },
        };
        let went = self.send_fixes(project, slug, &why, fresh);
        if went {
            self.fixes_went(project, slug, go);
        }
        went
    }

    /// Send the plan of feature `slug`'s round back for the Verify failures
    /// that came after it was asked for, once the agent rests with it: they
    /// go in the round's input too. Whether it did.
    pub(crate) fn send_late_verify_failures(&mut self, project: &str, slug: &str) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let late = self.late_verify_failures(&feature);
        let Some(round) = feature.fix_round.as_ref().filter(|_| !late.is_empty()) else {
            return false;
        };
        let lines: Vec<String> = late.iter().map(|f| format!("- {f}")).collect();
        let lines = lines.join("\n");
        let added = std::fs::OpenOptions::new()
            .append(true)
            .open(&round.input)
            .and_then(|mut file| {
                use std::io::Write;
                let more = "More checks failed once the others ended";
                writeln!(file, "\n{more}:\n\n{lines}")
            });
        if let Err(err) = added {
            tracing::warn!("adding to {}: {err}", round.input.display());
        }
        let evidence = store::dir(None, project, slug).join(feature::verify::EVIDENCE);
        let comments = format!(
            "More of the checks failed once the others ended, after you were asked for this plan. Plan their fixes too, in the same way, their output is in {}:\n\n{lines}",
            evidence.display()
        );
        self.fix_plan_send_back(project, slug, comments);
        true
    }

    /// Read the plan at `path`, new with stamp `at`: up for review if good.
    pub(crate) fn fix_plan_read(
        &mut self,
        feature: &Feature,
        path: &Path,
        at: Option<crate::features::stages::agents::Stamp>,
    ) {
        let (project, slug, title) = (
            feature.project.as_str(),
            feature.slug.as_str(),
            &feature.title,
        );
        let ids = feature
            .fix_round
            .as_ref()
            .map(FixRound::ids)
            .unwrap_or_default();
        let read = std::fs::read_to_string(path);
        let missing = match &read {
            Ok(text) => fix_round::missing(text, &ids),
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                vec![format!("to be readable: {err}")]
            }
        };
        if !missing.is_empty() {
            self.fix_watch(project, slug, Work::PlanFixes).refused = at;
            let lacks = missing.join(", ");
            return self.fix_round_stalled(
                project,
                slug,
                format!("The fix plan of \u{201c}{title}\u{201d} needs {lacks}"),
            );
        }
        // Checks that failed since it was asked go in before the user reads it.
        if self.send_late_verify_failures(project, slug) {
            return;
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if let Some(round) = f.fix_round.as_mut() {
            round.phase = FixPhase::Ready;
            round.ready = Some(now);
            round.stalled = None;
            // Build's page lists them ahead of the build log.
            round.items = read.map_or_else(|_| Vec::new(), |text| fix_round::items(&text, &ids));
        }
        f.log(now, "Fix plan ready for review");
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        self.doc_reread_shown(project, slug, DocFile::FixPlan);
        // Code review's page shows it.
        self.probe_feature(project, slug);
        let text = format!("The fix plan of \u{201c}{title}\u{201d} is ready for review");
        self.notify_feature(project, slug, None, &text);
        // The user's turn: yellow, as the rail and the card say it.
        self.show_warning(text);
    }

    /// The user approved the plan of feature `slug`, or asks for the fixes
    /// of its last round again: the round's own agent makes them, or a fresh
    /// one. Whether it went; a refusal says why and changes nothing.
    pub(crate) fn make_fixes(&mut self, project: &str, slug: &str) -> bool {
        self.fixes_go(project, slug, Go::Approved, None)
    }

    /// The same for a round with no plan to approve, the one gerdr wrote
    /// waiting (`start_unplanned_fix_round`).
    pub(crate) fn make_unplanned_fixes(&mut self, project: &str, slug: &str) -> bool {
        // Its round just started, and asked then (`ask_fix_agent`).
        self.fixes_go(project, slug, Go::Unplanned, Some(false))
    }

    /// Go on with the fixes of feature `slug`'s last round, from Build's
    /// Continue: what the agent wrote in as milestones goes as that round,
    /// its ticks as they are. `asked`: the user said so, and is asked if its
    /// context is full; else it goes as set.
    pub(crate) fn continue_fixes(&mut self, project: &str, slug: &str, asked: bool) -> bool {
        let fresh = (!asked).then_some(false);
        self.fixes_go(project, slug, Go::Continue, fresh)
    }

    /// Who makes the fixes of `feature`'s round as `go` says: whether a fresh
    /// agent, none when the user is asked (`ask_fixes_agent`). The plan of
    /// a round with its own agent goes to a fresh one, unless its planner is
    /// still under `[fixes] same_below`: the plan is on disk, and the
    /// planner's reading of the code would crowd the fixes.
    fn pick_fixes_agent(&mut self, feature: &Feature, go: Go) -> Option<bool> {
        if go != Go::Approved || !feature.fresh_fixes || !own_agent(feature) {
            return (!self.ask_fixes_agent(feature, go)).then_some(false);
        }
        let context = (self.last_probe(&feature.project, &feature.slug))
            .and_then(|p| p.context_of(feature, Stage::Build))
            .copied();
        let limits = self.view.fixes;
        let short = crate::ai_work::context::short;
        let line = match context {
            Some(c) if c.used < limits.same_below => {
                let at = c.said();
                let under = short(limits.same_below);
                format!("The planner is at {at}, under the {under} set for fixes: it makes them")
            }
            Some(c) => format!(
                "The planner is at {}, past the {} set for fixes: a fresh agent makes them",
                c.said(),
                short(limits.same_below)
            ),
            None => "The planner's context isn't known: a fresh agent makes the fixes".to_owned(),
        };
        let fresh = context.is_none_or(|c| c.used >= limits.same_below);
        if let Some(f) = self.feature_mut(&feature.project, &feature.slug) {
            f.log(feature::now(), line);
        }
        Some(fresh)
    }

    /// Before the fixes of a plan go to `feature`'s Build agent that wrote it
    /// (`go`), when its context is past `[fixes] fresh_above`, ask whether a
    /// fresh one makes them: its plan is on disk. Whether it asked.
    fn ask_fixes_agent(&mut self, feature: &Feature, go: Go) -> bool {
        if !own_agent(feature) {
            return false;
        }
        let context = (self.last_probe(&feature.project, &feature.slug))
            .and_then(|p| p.context_of(feature, Stage::Build));
        let limits = self.view.fixes;
        // Kept or not for the rounds, the agent that planned makes the fixes.
        let Some(AgentHint::Full(c)) = fix_round::agent_hint(false, context, limits) else {
            return false;
        };
        let short = crate::ai_work::context::short;
        let then = |fresh| {
            let act = crate::flow::Act::FixesGo {
                go,
                fresh: Some(fresh),
            };
            crate::flow::button::Button::act(&feature.project, &feature.slug, act)
        };
        let n = (feature.fix_round.as_ref())
            .or(feature.last_fix_round.as_ref())
            .map_or(0, |r| r.n);
        let ask = crate::flow::engine::AskUser {
            title: format!(
                "\u{201c}{}\u{201d}, fix round {n}: make the fixes with a fresh agent?",
                feature.title
            ),
            body: format!(
                "The Build agent is at {}, past the {} set for fixes: a fresh one starts clean with the plan",
                c.said(),
                short(limits.fresh_above)
            ),
            other: Some(("Keep this agent".to_owned(), then(false))),
            go: "Fresh agent".to_owned(),
            then: then(true),
        };
        self.out
            .push(crate::flow::engine::Effect::Ask(Box::new(ask)));
        true
    }
}

impl crate::flow::engine::Engine {
    /// Before the round the user started (`again`) goes to an agent: when
    /// the open Build agent's context says the other pick may be better
    /// (`fix_round::agent_hint`), ask which one takes it. Whether it asked.
    pub(crate) fn ask_fix_agent(&mut self, feature: &Feature, again: FixStart) -> bool {
        let key = (feature.project.clone(), feature.slug.clone());
        if self.jobs.build.fix_agent_picked.remove(&key) {
            return false;
        }
        let context = (self.last_probe(&feature.project, &feature.slug))
            .and_then(|p| p.context_of(feature, Stage::Build));
        let limits = self.view.fixes;
        let Some(hint) = fix_round::agent_hint(feature.fresh_fixes, context, limits) else {
            return false;
        };
        let short = crate::ai_work::context::short;
        let (title, body, other, go) = match hint {
            AgentHint::Full(c) => (
                "fix with a fresh agent?",
                format!(
                    "The Build agent is at {}, past the {} set for fixes: a fresh one starts clean",
                    c.said(),
                    short(limits.fresh_above)
                ),
                "Keep this agent",
                "Fresh agent",
            ),
            AgentHint::Small(c) => (
                "fix with the open agent?",
                format!(
                    "The Build agent is only at {}, under the {} set for fixes: it knows the code already",
                    c.said(),
                    short(limits.same_below)
                ),
                "Fresh agent",
                "Open agent",
            ),
        };
        // Go switches the pick; the other button keeps it.
        let then = |fresh| crate::flow::button::Button::FixAgent {
            project: feature.project.clone(),
            slug: feature.slug.clone(),
            fresh,
            again: again.clone(),
        };
        let (keep, switch) = (then(feature.fresh_fixes), then(!feature.fresh_fixes));
        let ask = crate::flow::engine::AskUser {
            title: format!("\u{201c}{}\u{201d}: {title}", feature.title),
            body,
            other: Some((other.to_owned(), keep)),
            go: go.to_owned(),
            then: switch,
        };
        self.out
            .push(crate::flow::engine::Effect::Ask(Box::new(ask)));
        true
    }
}

impl crate::flow::engine::Engine {
    /// Look at the open fix rounds of `project` at `now`: those of features
    /// closed, or left before their fixes, end; the rest are watched.
    pub(crate) fn fix_rounds_tick(&mut self, project: &str, now: Instant) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let open: Vec<Feature> = (all.iter())
            .filter(|f| f.fix_round.is_some())
            .cloned()
            .collect();
        for feature in open {
            self.fix_round_lives(&feature);
        }
        self.watching_tick(project, Watches::Fix, now);
    }

    /// End `feature`'s round if it has nothing more to do.
    fn fix_round_lives(&mut self, feature: &Feature) {
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let Some(round) = feature.fix_round.as_ref() else {
            return;
        };
        if feature.status != Status::Open {
            return self.end_fix_round(project, slug, false);
        }
        if round.before_fixing() && feature.current() != Some(round.stage) {
            let (title, stage) = (&feature.title, round.stage.label());
            self.show_warning(format!(
                "\u{201c}{title}\u{201d} left {stage}, so its fix plan was dropped"
            ));
            self.end_fix_round(project, slug, true);
        }
    }

    /// What the agent told to compact before feature `slug`'s round came to
    /// (`next`); `to_fix`: it makes the fixes next, with no plan.
    pub(crate) fn compact_seen(&mut self, project: &str, slug: &str, next: Compact, to_fix: bool) {
        match next {
            Compact::Wait | Compact::Worked => {}
            Compact::Go if !to_fix => self.ask_fix_plan(project, slug),
            Compact::Go => {
                if !self.send_fixes(project, slug, "Chat compacted", false) {
                    // It said why: they can go again from the plan.
                    self.fix_plan_waits_again(project, slug);
                }
            }
        }
    }

    /// What the agent writing feature `slug`'s fix plan came to (`next`),
    /// the plan written at `at`, refused when it was at `refused`.
    pub(crate) fn fix_plan_seen(
        &mut self,
        project: &str,
        slug: &str,
        next: Plan,
        at: Option<Stamp>,
        refused: Option<Stamp>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(round) = feature.fix_round.as_ref() else {
            return;
        };
        let title = &feature.title;
        match next {
            Plan::Wait => {}
            Plan::Worked => {
                if round.stalled.is_some() {
                    self.fix_round_going(project, slug);
                }
            }
            Plan::Read if at != refused => {
                let path = fix_round::path(&store::dir(None, project, slug));
                self.fix_plan_read(&feature, &path, at);
            }
            Plan::Read => {}
            Plan::Stopped if round.stalled.is_none() => {
                self.fix_round_stalled(
                    project,
                    slug,
                    format!(
                        "The Build agent of \u{201c}{title}\u{201d} stopped without writing its fix plan"
                    ),
                );
            }
            Plan::Gone if round.stalled.is_none() => {
                self.fix_round_stalled(
                    project,
                    slug,
                    format!(
                        "The Build agent of \u{201c}{title}\u{201d} is gone before writing its fix plan"
                    ),
                );
            }
            Plan::Stopped | Plan::Gone => {}
        }
    }

    /// Feature `slug`'s round was looked at, its Build run's tab there when
    /// it was (`live`): gone for good, the run forgets it, so Build's card and
    /// its buttons see it gone too: the stage watch leaves it to the round.
    pub(crate) fn fix_agent_gone(&mut self, project: &str, slug: &str, live: bool, now: Instant) {
        let gone = (self.watching.watch(&build_key(project, slug)))
            .is_some_and(|w| w.agent.work() != Work::Stage && w.agent.gone(now));
        if gone && live {
            self.forget_pane(project, slug, Stage::Build);
        }
    }

    /// Plan fixes for feature `slug`'s failed Verify run.
    pub(crate) fn plan_verify_fixes(&mut self, project: &str, slug: &str) {
        self.verify_fixes_go(project, slug, false);
    }

    /// Make the fixes of feature `slug`'s failed Verify run with no plan:
    /// nothing in them is the user's, so gerdr writes it.
    pub(crate) fn make_verify_fixes(&mut self, project: &str, slug: &str) {
        self.verify_fixes_go(project, slug, true);
    }

    pub(crate) fn verify_fixes_go(&mut self, project: &str, slug: &str, unplanned: bool) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let Some(failures) = feature.verify.as_ref().and_then(feature::verify::to_fix) else {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} has no failed checks to fix"
            ));
        };
        let again = Some(FixStart::Verify { unplanned });
        self.verify_fixes_of(project, slug, failures, unplanned, again);
    }

    /// A check of feature `slug`'s Verify run failed for its code while
    /// others still run: planning its fixes reads code only, so it starts now
    /// on what failed so far, and what fails later joins the plan before the
    /// user can approve it (`late_verify_failures`). The fixes themselves wait
    /// for the checks to end. Nothing starts where a round couldn't, quietly:
    /// the user wasn't asking.
    pub(crate) fn plan_verify_fixes_early(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let Some(run) = (feature.verify.as_ref()).filter(|v| feature::verify::plans_early(v))
        else {
            return;
        };
        let can = feature.status == Status::Open
            && feature.current() == Some(Stage::Verify)
            && feature.is_done(Stage::Build)
            && self.fix_round_refusal(feature).is_none();
        if !can {
            return;
        }
        let failures = feature::verify::code_failures(run);
        // Not the user's press: it goes to the agent picked, unasked.
        self.verify_fixes_of(project, slug, failures, false, None);
    }

    /// Start the round of `failures` of feature `slug`'s Verify run: planned,
    /// or made at once by a plan gerdr writes (`unplanned`).
    fn verify_fixes_of(
        &mut self,
        project: &str,
        slug: &str,
        failures: Vec<String>,
        unplanned: bool,
        again: Option<FixStart>,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let run = feature.verify.clone().unwrap_or_default();
        let data = store::dir(None, project, slug);
        let evidence = data.join(feature::verify::EVIDENCE);
        let text = format!(
            "# Verify failures\n\nThe checks of \u{201c}{title}\u{201d} failed:\n\n{}\n\nThe checks and their output are in {}.\n",
            failures
                .iter()
                .map(|f| format!("- {f}"))
                .collect::<Vec<_>>()
                .join("\n"),
            evidence.display()
        );
        let what = "Verify failures";
        let started = match unplanned {
            true => {
                let plan = feature::verify::fixes_plan(&failures, &title, &evidence);
                (self.fix_input(project, slug, what, &text, again)).is_some_and(|input| {
                    self.start_unplanned_fix_round(project, slug, Stage::Verify, what, input, &plan)
                })
            }
            false => self.send_to_build(project, slug, Stage::Verify, what, text, again),
        };
        if !started {
            return;
        }
        if let Some(f) = self.feature_mut(project, slug) {
            let agent = (f.runs.get(&Stage::Build)).map_or_else(String::new, |r| r.agent.clone());
            let mut fix = VerifyFix::new(f.fix_rounds, &run, agent);
            // Asked while the checks run: what failed so far.
            if fix.failures.is_empty() {
                fix.failures = failures;
            }
            f.verify_fixes.push(fix);
            self.save_feature(project, slug);
        }
        // Not sent: its plan waits on the page, with what was said of why.
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
    }
}

/// What dropping `feature`'s open fix round asks: its question, body and
/// button.
pub(crate) fn drop_fix_plan_words(feature: &Feature) -> (String, String, &'static str) {
    let planned = feature.fix_round.as_ref().is_none_or(FixRound::has_plan);
    let (question, body, action) = match planned {
        true => (
            "Drop this fix plan?",
            format!(
                "What it was to fix comes back where it was, and its agent isn't stopped.\n{} stays in its folder until the next round.",
                fix_round::FILE
            ),
            "Drop plan",
        ),
        false => (
            "Drop this fix round?",
            "What it was to fix comes back where it was, and its agent isn't stopped.".to_owned(),
            "Drop round",
        ),
    };
    (question.to_owned(), body, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_plan_makes_way_for_the_next_round() {
        let base = std::env::temp_dir().join(format!("gerdr-fix-plan-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let plan = fix_round::path(&base);
        std::fs::write(&plan, "## Fixes\n- a\n").unwrap();
        std::fs::write(fix_round::comments_path(&base), "{}").unwrap();
        archive_plan(&base, 3).unwrap();
        assert!(!plan.exists());
        assert!(!fix_round::comments_path(&base).exists());
        let kept = std::fs::read_to_string(fix_round::archive_path(&base, 3)).unwrap();
        assert_eq!(kept, "## Fixes\n- a\n");
        // With none there, nothing to do.
        archive_plan(&base, 4).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_round_goes_to_the_agent_started_for_it_only() {
        use crate::features::fixtures::{feature, in_round, repo};
        let mut f = in_round(
            feature("a", vec![repo("api", true)], 3),
            Stage::Verify,
            FixPhase::Planning,
        );
        let run = |n| feature::agents::StageRun {
            n,
            ..Default::default()
        };
        // The Build agent there built it, or ran an earlier round: a fresh one.
        f.runs.insert(Stage::Build, run(4));
        assert!(!own_agent(&f));
        f.fix_round.as_mut().unwrap().trail.build_run = Some(5);
        assert!(!own_agent(&f));
        // The one started for it: its plan sent back and its fixes go there.
        f.runs.insert(Stage::Build, run(5));
        assert!(own_agent(&f));
        // Over, the round sent again still goes there.
        f.last_fix_round = f.fix_round.take();
        assert!(own_agent(&f));
        f.last_fix_round = None;
        assert!(!own_agent(&f));
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_full_agent_is_asked_before_it_makes_the_fixes_of_its_plan() {
        use crate::{
            ai_work::context::Context,
            features::fixtures::{feature, in_round, repo},
            flow::engine::{Effect, Engine, Fake},
        };
        let mut f = in_round(
            feature("a", vec![repo("api", true)], 3),
            Stage::Verify,
            FixPhase::Ready,
        );
        let open = feature::agents::StageRun {
            n: 4,
            pane: Some("p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, open);
        let asks = |f: &Feature, used| {
            let mut engine = Engine::new(Box::new(Fake::default()));
            let key = (f.project.clone(), f.slug.clone());
            (engine.view.features.all).insert(f.project.clone(), vec![f.clone()]);
            let mut probe = crate::features::tests::probe(None);
            let context = Context {
                used,
                window: Some(200_000),
            };
            probe.contexts.insert(Stage::Build, (4, context));
            engine.view.features.took_probe(&key, probe);
            let asked = engine.ask_fixes_agent(f, Go::Approved);
            let ask = engine.out.iter().find_map(|e| match e {
                Effect::Ask(ask) => Some(ask.title.clone()),
                _ => None,
            });
            assert_eq!(asked, ask.is_some());
            asked
        };
        // The plan grew it within 10% of 150k: asked; under, not.
        assert!(asks(&f, 135_000));
        assert!(!asks(&f, 134_999));
        // Fresh agents each round: the round's own one planned, asked too.
        f.fresh_fixes = true;
        f.fix_round.as_mut().unwrap().trail.build_run = Some(4);
        assert!(asks(&f, 166_000));
        // The fixes go to a fresh one anyway: nothing to ask.
        f.fix_round.as_mut().unwrap().trail.build_run = None;
        assert!(!asks(&f, 166_000));
    }

    /// An engine with feature `f`, its Build agent's context read at `used`.
    #[cfg(feature = "desktop")]
    fn engine_at(f: &Feature, used: Option<u64>) -> crate::flow::engine::Engine {
        use crate::flow::engine::{Engine, Fake};
        let mut engine = Engine::new(Box::new(Fake::default()));
        let key = (f.project.clone(), f.slug.clone());
        (engine.view.features.all).insert(f.project.clone(), vec![f.clone()]);
        let mut probe = crate::features::tests::probe(None);
        if let Some(used) = used {
            let n = f.runs.get(&Stage::Build).map_or(0, |r| r.n);
            let context = crate::ai_work::context::Context {
                used,
                window: Some(256_000),
            };
            probe.contexts.insert(Stage::Build, (n, context));
        }
        engine.view.features.took_probe(&key, probe);
        engine
    }

    /// A feature in a round of 3 fix groups, making the first, its own
    /// Build agent run 4 open.
    #[cfg(feature = "desktop")]
    fn grouped() -> Feature {
        use crate::features::fixtures::{feature, in_round, repo};
        let mut f = in_round(
            feature("a", vec![repo("api", true)], 3),
            Stage::AiReview,
            FixPhase::Fixing,
        );
        let open = feature::agents::StageRun {
            n: 4,
            agent: "grok".into(),
            pane: Some("p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, open);
        f.fresh_fixes = true;
        let round = f.fix_round.as_mut().unwrap();
        round.trail.build_run = Some(4);
        round.items = ["F1 a", "F2 b", "F3 c"].map(str::to_owned).into();
        round.groups = (0..3)
            .map(|i| fix_round::FixGroup {
                name: String::new(),
                items: vec![i],
            })
            .collect();
        f
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn the_planner_s_fixes_go_to_a_fresh_agent_unless_it_is_small() {
        let mut f = grouped();
        f.fix_round.as_mut().unwrap().phase = FixPhase::Ready;
        let pick = |f: &Feature, used| {
            let mut engine = engine_at(f, used);
            let fresh = engine.pick_fixes_agent(f, Go::Approved);
            let asked =
                (engine.out.iter()).any(|e| matches!(e, crate::flow::engine::Effect::Ask(_)));
            assert!(!asked);
            fresh
        };
        assert_eq!(pick(&f, Some(60_000)), Some(true));
        assert_eq!(pick(&f, Some(49_999)), Some(false));
        assert_eq!(pick(&f, None), Some(true));
        // A kept agent is asked only when full, as before.
        f.fresh_fixes = false;
        assert_eq!(pick(&f, Some(60_000)), Some(false));
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_full_agent_leaves_the_next_group_to_the_user() {
        use crate::{
            features::stages::agents::{GateKind, gate_of},
            flow::engine::Effect,
        };
        let f = grouped();
        let round = f.fix_round.clone().unwrap();
        let left: Vec<String> = vec!["F2 b".into(), "F3 c".into()];
        let mut engine = engine_at(&f, Some(140_000));
        // Its probe from the rest not back yet: it waits.
        engine.group_done(&f, &round, &left, true);
        assert!(engine.out.is_empty());
        engine.group_done(&f, &round, &left, false);
        let asked = engine
            .feature("acme", "a")
            .and_then(|f| f.fix_round.as_ref()?.asking);
        let ask = asked.expect("asked who makes group 2");
        assert_eq!((ask.group, ask.context.used), (1, 140_000));
        let notes: Vec<&str> = (engine.out.iter())
            .filter_map(|e| match e {
                Effect::Notify { summary, .. } => Some(summary.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].contains("fix round") && notes[0].contains("group 2 of 3"),
            "{}",
            notes[0]
        );
        assert!(
            notes[0].contains("The Build agent (grok) is at 140k"),
            "{}",
            notes[0]
        );
        assert!(!(engine.out.iter()).any(|e| matches!(e, Effect::Ask(_))));
        // The feature waits for the user: the sidebar, inbox and page say so.
        let waiting = engine.feature("acme", "a").cloned().unwrap();
        assert_eq!(
            gate_of(&waiting, |_| None).map(|g| g.2),
            Some(GateKind::FixAgentFull {
                group: 2,
                groups: 3
            })
        );
        // Seen again while it waits: asked once.
        engine.out.clear();
        let round = waiting.fix_round.clone().unwrap();
        engine.group_done(&waiting, &round, &left, false);
        assert!(engine.out.is_empty());
        // Next with nothing asked is refused.
        let mut idle = engine_at(&f, Some(140_000));
        assert!(!idle.fixes_go("acme", "a", Go::Next, Some(true)));
    }

    #[test]
    fn a_kept_agent_takes_the_fixes_while_open() {
        use crate::features::fixtures::{feature, in_round, repo};
        let mut f = in_round(
            feature("a", vec![repo("api", true)], 3),
            Stage::Verify,
            FixPhase::Planning,
        );
        let open = feature::agents::StageRun {
            n: 4,
            pane: Some("p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, open);
        assert!(own_agent(&f));
        // Fresh agents picked: the open one built it, so a fresh one.
        f.fresh_fixes = true;
        assert!(!own_agent(&f));
        // Its tab gone: a fresh one too.
        f.fresh_fixes = false;
        f.runs.get_mut(&Stage::Build).unwrap().pane = None;
        assert!(!own_agent(&f));
    }
}
