//! Research agents: the questions Discover's agent asks in `research.md`
//! that it can't settle from the code (how an outside API behaves, what a
//! library supports). gerdr starts one agent per new question, a few at a
//! time, each in a tab of the feature's workspace with the agent picked for
//! Discover. Each writes its answer to `research-R<n>.md`; once it is there
//! and the agent at rest, gerdr closes its tab, logs it and tells
//! Discover's agent. The brief cites an answer as `(R1)`.

use std::time::Duration;


use crate::{
    feature::{
        Feature,
        agents::ResearchRun,
        artifacts::Ask,
    },
    panes::herdr::AgentStatus,
};

/// How many research agents of a feature run at once: the rest wait.
pub const AT_ONCE: usize = 3;

/// How long a research agent must stay done before gerdr takes it so:
/// herdr may only be catching up. Gone is `watch::STABLE`, as for any agent.
pub(crate) const SETTLE: Duration = Duration::from_secs(5);

/// The name a research agent's tab goes by: "Claude Code · Research R1".
pub(crate) fn tab_label(agent: &str, id: u32) -> String {
    format!("{agent} \u{b7} Research R{id}")
}

/// The research runs `asks` adds to `feature`: those of new numbers, in
/// order, waiting for their turn.
pub(crate) fn new_runs(feature: &Feature, asks: &[Ask]) -> Vec<ResearchRun> {
    (asks.iter())
        .filter(|ask| !feature.research.iter().any(|r| r.id == ask.id))
        .map(|ask| ResearchRun {
            id: ask.id,
            question: ask.question.clone(),
            why: ask.why.clone(),
            ..ResearchRun::default()
        })
        .collect()
}

/// The ids of `feature`'s research that may start now: waiting ones, as
/// many as `AT_ONCE` leaves room for, oldest first.
pub(crate) fn may_start(feature: &Feature) -> Vec<u32> {
    let running = feature.research.iter().filter(|r| r.running()).count();
    (feature.research.iter())
        .filter(|r| r.waits())
        .take(AT_ONCE.saturating_sub(running))
        .map(|r| r.id)
        .collect()
}

/// What a running research agent comes to, as last seen: `answered` its
/// answer written since it started, `alive` its tab there, `status` what
/// herdr says it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Still at it, or about to be.
    Going,
    /// Its answer is there and it does nothing more.
    Answered,
    /// Its tab is gone without an answer.
    Gone,
}

/// What `answered`, `alive` and `status` say of a running research agent.
pub(crate) fn seen(answered: bool, alive: bool, status: Option<AgentStatus>) -> Seen {
    match (answered, alive) {
        (true, false) => Seen::Answered,
        // Blocked on a permission, it is still at it.
        (true, true) if !crate::feature::watch::working(status) => Seen::Answered,
        (false, false) => Seen::Gone,
        _ => Seen::Going,
    }
}

/// Why the brief can't be approved yet: research still to come in.
pub(crate) fn unanswered(feature: &Feature) -> Option<String> {
    let run = feature.research.iter().find(|r| r.running() || r.waits())?;
    Some(match run.running() {
        true => format!(
            "Research R{} is still running: wait for it, or close its tab",
            run.id
        ),
        false => format!("Research R{} waits to start: wait for it", run.id),
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::artifacts;

    fn run(id: u32, started: Option<u64>, done: Option<u64>) -> ResearchRun {
        ResearchRun {
            id,
            question: format!("Q{id}?"),
            started,
            done,
            ..ResearchRun::default()
        }
    }

    #[test]
    fn new_questions_wait_and_start_as_room_allows() {
        let mut f = Feature {
            research: vec![run(1, Some(5), None), run(2, Some(5), Some(9))],
            ..Feature::default()
        };
        let asks = artifacts::research_asks(
            "## R1: Q1?\n## R2: Q2?\n## R3: Q3?\n## R4: Q4?\n## R5: Q5?\n",
        );
        let new = new_runs(&f, &asks);
        assert_eq!(new.iter().map(|r| r.id).collect::<Vec<_>>(), [3, 4, 5]);
        assert!(new.iter().all(ResearchRun::waits));
        f.research.extend(new);
        // R1 runs: two more may.
        assert_eq!(may_start(&f), [3, 4]);
        f.research[0].stopped = Some("its tab closed".into());
        assert_eq!(may_start(&f), [3, 4, 5]);
    }

    #[test]
    fn an_answer_counts_once_its_agent_is_at_rest_or_gone() {
        use AgentStatus::*;
        assert_eq!(seen(true, true, Some(Working)), Seen::Going);
        // Asking for a permission, it isn't through.
        assert_eq!(seen(true, true, Some(Blocked)), Seen::Going);
        assert_eq!(seen(true, true, Some(Idle)), Seen::Answered);
        assert_eq!(seen(true, true, None), Seen::Answered);
        assert_eq!(seen(true, false, None), Seen::Answered);
        assert_eq!(seen(false, true, Some(Idle)), Seen::Going);
        assert_eq!(seen(false, false, None), Seen::Gone);
    }

    #[test]
    fn the_brief_waits_for_research_running_or_waiting() {
        let mut f = Feature::default();
        assert_eq!(unanswered(&f), None);
        f.research = vec![run(1, Some(5), Some(9)), run(2, None, None)];
        assert_eq!(
            unanswered(&f),
            Some("Research R2 waits to start: wait for it".into())
        );
        f.research[1].stopped = Some("its tab closed".into());
        assert_eq!(unanswered(&f), None);
        f.research.push(run(3, Some(7), None));
        assert!(unanswered(&f).is_some_and(|w| w.starts_with("Research R3 is still running")));
    }
}
