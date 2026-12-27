//! Fix rounds, gerdr's side (see `feature::fix_round`): a fresh Build agent
//! for each round, its plan asked for and watched, sent back, and the fixes
//! made once the user says so. Whatever sends work to a done Build agent
//! comes in through `Gerdr::send_to_build`.
//!
//! An agent that can't be reached is not a dead end: a fresh Build agent
//! takes the round on, as the plan and what it fixes are in files.

#[cfg(feature = "desktop")]
mod desktop;

use std::path::{Path, PathBuf};

use crate::{
    feature::{
        self, Feature, Stage,
        fix_round::{self, FixRound, GroupAsk},
    },
    features::stages::{agents::WatchKey, doc_review::DocFile},
};

/// A fix round the user started, as their press started it: it starts so
/// again once they picked its agent (`Engine::ask_fix_agent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixStart {
    /// AI review's findings (`findings_go`).
    Findings { unplanned: bool },
    /// Verify's failures (`verify_fixes_go`).
    Verify { unplanned: bool },
    /// Manual test's failures (`send_manual_fixes`).
    ManualTest { unplanned: bool },
    /// Code review's comments (`code_review_fixes`).
    CodeReview { unplanned: bool },
    /// Ship's failed CI (`fix_ship_ci`).
    ShipCi { planning: bool },
    /// What stopped shipping (`fix_ship_problem`).
    ShipProblem { planning: bool },
}

impl FixStart {
    /// The command that starts it, alike on every client: with the agent
    /// picked (`fresh`), it isn't asked for.
    pub(crate) fn act(self, fresh: Option<bool>) -> crate::flow::Act {
        use crate::{features::shipping::run::ShipRun, flow::Act};
        let ship = |run| Act::ShipRun { run: Box::new(run) };
        match self {
            Self::Findings { unplanned } => Act::FindingsGo { unplanned, fresh },
            Self::Verify { unplanned } => Act::VerifyFixesGo { unplanned, fresh },
            Self::ManualTest { unplanned } => Act::ManualFixesGo { unplanned, fresh },
            Self::CodeReview { unplanned } => Act::CodeReviewFixes { unplanned, fresh },
            Self::ShipCi { planning } => ship(ShipRun::FixCi { planning, fresh }),
            Self::ShipProblem { planning } => ship(ShipRun::FixProblem { planning, fresh }),
        }
    }
}

/// Where feature data dir `data` has its build log.
pub(crate) fn build_log(data: &Path) -> PathBuf {
    data.join(feature::artifacts::name(Stage::Build).unwrap_or("build.md"))
}

/// Put round `n`'s `items` in the build log under `data`, without the
/// `Blocked:` lines of work before.
pub(crate) fn write_items(data: &Path, n: u32, items: &[String]) -> Result<(), String> {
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
pub(crate) const NEW_ROUND: &str = "each fix round gets a fresh Build agent";
/// The same, when the user picked a fresh one for the fixes of a plan.
pub(crate) const PICKED_FRESH: &str = "the user picked a fresh agent for the fixes";

/// Whether fixes go to `feature`'s Build agent as it is: one open while the
/// user keeps the agent (`fresh_fixes` off), else only the one its open or
/// last round started. A fresh one per round grows no chat over the rounds.
pub(crate) fn own_agent(feature: &Feature) -> bool {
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
pub(crate) fn claim_build(feature: &mut Feature) {
    let n = feature.runs.get(&Stage::Build).map(|r| r.n);
    if let Some(round) = feature.fix_round.as_mut() {
        round.trail.build_run = n.or(round.trail.build_run);
    }
}

/// The key of feature `slug`'s Build agent's watch: a fix round's is its.
pub(crate) fn build_key(project: &str, slug: &str) -> WatchKey {
    (project.to_owned(), slug.to_owned(), Stage::Build)
}

/// Move the plan of round `n` out of the way of the next one, its comments
/// with it: nothing to do when it has none.
pub(crate) fn archive_plan(data: &Path, n: u32) -> Result<(), String> {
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
    let why = match ask.keep {
        true => format!(
            "{agent} is only at {}, under the {} set to keep it.",
            short(ask.context.used),
            short(limits.keep_below),
        ),
        false => format!(
            "{agent} is at {}, within {}% of the {} limit.",
            short(ask.context.used),
            limits.ask_within,
            short(limits.fresh_above),
        ),
    };
    let body = format!("{why} Next: {}, {groups}.", round.group_said(ask.group));
    (title, body)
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
    use crate::feature::fix_round::FixPhase;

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
