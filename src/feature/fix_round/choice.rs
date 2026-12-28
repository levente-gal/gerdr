//! Fix agent choice: whether the fixes of a round go to the Build agent
//! there or to a fresh one, or the user is asked, at each moment they go to
//! an agent, and the words saying why (ADR 0040). It only decides: running
//! the agents, asking and its timers are the flow's.

use crate::{
    ai_work::context::{Context, short},
    config::FixesSettings,
    feature::{Feature, Stage},
};

/// When fixes go to an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// A round starts: the agent open built the code or made an earlier one.
    Start,
    /// The round's plan is approved: the agent there wrote it.
    Approved,
    /// The round's fixes go again: stopped, over, or gone on with.
    Again,
    /// A fix group is done, the next one due.
    NextGroup,
}

/// The Build agent there, with its context if it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    /// None, or its tab is gone.
    Gone,
    /// One the open or last round didn't start.
    Other(Option<Context>),
    /// The one the open or last round started.
    Own(Option<Context>),
}

/// Why the agent not picked may be better.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentHint {
    /// The fixes stay with the agent there, which is full (`full`).
    Full(Context),
    /// They go to a fresh one, and the agent there is small: it could take
    /// them, knowing the code.
    Small(Context),
}

/// Why an agent was picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// As the fix switch says (`Feature::fresh_fixes`).
    AsSet,
    /// Per group, the agent there isn't the round's.
    NewRound,
    Gone,
    /// The user answered so.
    Picked,
    /// The planner is under `same_below`.
    SmallPlanner(Context),
    /// The planner is at `same_below` or past it.
    GrownPlanner(Context),
    /// The planner's context couldn't be read.
    UnreadPlanner,
    /// Per group, the round's own agent is full (`full`).
    FullAgent(Context),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    There(Why),
    Fresh(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Go(Pick),
    Ask(AgentHint),
}

/// All the choice goes by.
#[derive(Clone, Copy, Debug)]
pub struct FixAgentChoice {
    pub moment: Moment,
    /// The fix switch: a fresh agent per group, else one agent.
    pub fresh: bool,
    pub there: There,
    pub limits: FixesSettings,
}

impl There {
    /// `feature`'s Build agent, `context` its own as read.
    pub fn of(feature: &Feature, context: Option<Context>) -> Self {
        let Some(run) = (feature.runs.get(&Stage::Build)).filter(|r| r.live()) else {
            return Self::Gone;
        };
        let round = (feature.fix_round.as_ref()).or(feature.last_fix_round.as_ref());
        match round.and_then(|r| r.trail.build_run) == Some(run.n) {
            true => Self::Own(context),
            false => Self::Other(context),
        }
    }

    fn context(self) -> Option<Context> {
        match self {
            Self::Gone => None,
            Self::Other(context) | Self::Own(context) => context,
        }
    }
}

impl FixAgentChoice {
    /// The choice for `feature` at `moment`, `context` its open Build
    /// agent's, none when it couldn't be read.
    pub fn of(
        feature: &Feature,
        moment: Moment,
        context: Option<&Context>,
        limits: FixesSettings,
    ) -> Self {
        Self {
            moment,
            fresh: feature.fresh_fixes,
            there: There::of(feature, context.copied()),
            limits,
        }
    }

    /// Who takes the fixes, or the user is asked first: when the agent not
    /// picked may be better, unless `[fixes] ask_wait` is 0.
    pub fn choose(self) -> Choice {
        match self.hint() {
            Some(hint) if self.limits.ask_wait > 0 => Choice::Ask(hint),
            _ => Choice::Go(self.unasked()),
        }
    }

    /// Whether the agent not picked may be better, and why.
    pub fn hint(self) -> Option<AgentHint> {
        let context = self.there.context()?;
        let small = |under| (context.used < under).then_some(AgentHint::Small(context));
        let is_full = || full(&context, self.limits).then_some(AgentHint::Full(context));
        match (self.moment, self.fresh) {
            (Moment::Start, true) => small(self.limits.same_below),
            (Moment::NextGroup, true) => small(self.limits.keep_below),
            // The round's own agent is judged with no question (`unasked`).
            (Moment::Approved | Moment::Again, true) => None,
            (_, false) => is_full(),
        }
    }

    /// Who takes them with nobody asked, or no answer.
    pub fn unasked(self) -> Pick {
        let planner = |context: Option<Context>| match context {
            Some(c) if c.used < self.limits.same_below => Pick::There(Why::SmallPlanner(c)),
            Some(c) => Pick::Fresh(Why::GrownPlanner(c)),
            None => Pick::Fresh(Why::UnreadPlanner),
        };
        match (self.there, self.moment) {
            (There::Gone, _) => Pick::Fresh(Why::Gone),
            _ if !self.fresh => Pick::There(Why::AsSet),
            (_, Moment::Start | Moment::NextGroup) => Pick::Fresh(Why::AsSet),
            (There::Other(_), _) => Pick::Fresh(Why::NewRound),
            // Its plan is on disk, and what it read to write it would crowd
            // the fixes.
            (There::Own(context), Moment::Approved) => planner(context),
            (There::Own(Some(c)), Moment::Again) if full(&c, self.limits) => {
                Pick::Fresh(Why::FullAgent(c))
            }
            (There::Own(_), Moment::Again) => Pick::There(Why::AsSet),
        }
    }
}

/// Who takes the fixes once the user answered `fresh`: the agent they keep
/// may be gone by then.
pub fn answered(feature: &Feature, fresh: bool) -> Pick {
    match There::of(feature, None) {
        There::Gone => Pick::Fresh(Why::Gone),
        _ if fresh => Pick::Fresh(Why::Picked),
        _ => Pick::There(Why::Picked),
    }
}

/// Whether the agent there plans `feature`'s round: the one open with one
/// agent, else only the round's own. A fresh one per round grows no chat
/// over the rounds.
pub fn plans(feature: &Feature) -> bool {
    match There::of(feature, None) {
        There::Gone => false,
        There::Own(_) => true,
        There::Other(_) => !feature.fresh_fixes,
    }
}

/// Who makes the next fix group of `feature`'s round, the ask unanswered.
pub fn group_unanswered(feature: &Feature) -> Pick {
    // Unasked, a next group doesn't go by its agent's context.
    let limits = FixesSettings::default();
    FixAgentChoice::of(feature, Moment::NextGroup, None, limits).unasked()
}

/// Whether an agent at `context` is full for fixes: within `ask_within`
/// percent of `fresh_above` (135k of 150k with 10).
fn full(context: &Context, limits: FixesSettings) -> bool {
    let within = limits.ask_within.min(100);
    context.used >= limits.fresh_above.saturating_mul(100 - within) / 100
}

/// How `context`, full (`full`), stands to `[fixes] fresh_above`: "past
/// the 150k set", or "within 10% of the 150k set" short of it.
pub fn full_said(context: &Context, limits: FixesSettings) -> String {
    let set = short(limits.fresh_above);
    match context.used >= limits.fresh_above {
        true => format!("past the {set} set"),
        false => format!("within {}% of the {set} set", limits.ask_within.min(100)),
    }
}

impl Pick {
    pub fn is_fresh(self) -> bool {
        matches!(self, Self::Fresh(_))
    }

    /// What the feature's log says of a pick the fix switch alone doesn't
    /// explain.
    pub fn logged(self, limits: FixesSettings) -> Option<String> {
        let (Self::There(why) | Self::Fresh(why)) = self;
        let set = short(limits.same_below);
        Some(match why {
            Why::SmallPlanner(c) => format!(
                "The planner is at {}, under the {set} set for fixes: it makes them",
                c.said()
            ),
            Why::GrownPlanner(c) => format!(
                "The planner is at {}, past the {set} set for fixes: a fresh agent makes them",
                c.said()
            ),
            Why::UnreadPlanner => {
                "The planner's context isn't known: a fresh agent makes the fixes".to_owned()
            }
            Why::FullAgent(c) => format!(
                "The Build agent is at {}, {} for fixes: a fresh agent makes them",
                c.said(),
                full_said(&c, limits)
            ),
            Why::AsSet | Why::NewRound | Why::Gone | Why::Picked => return None,
        })
    }

    /// Who makes the next fixes, unanswered: "a fresh agent".
    pub fn said(self) -> &'static str {
        match self {
            Self::Fresh(_) => "a fresh agent",
            Self::There(_) => "this agent",
        }
    }
}

impl std::fmt::Display for Why {
    /// For gerdr's own log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::AsSet => "the fix switch says so",
            Self::NewRound => "each fix round gets a fresh Build agent",
            Self::Gone => "the Build agent is gone",
            Self::Picked => "the user picked it",
            Self::SmallPlanner(_) => "its planner is small",
            Self::GrownPlanner(_) => "its planner read much",
            Self::UnreadPlanner => "its planner's context isn't known",
            Self::FullAgent(_) => "the round's agent is full",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "ask full", "there" or "fresh": who takes the fixes.
    fn says(choice: Choice) -> &'static str {
        match choice {
            Choice::Ask(AgentHint::Full(_)) => "ask full",
            Choice::Ask(AgentHint::Small(_)) => "ask small",
            Choice::Go(Pick::There(_)) => "there",
            Choice::Go(Pick::Fresh(_)) => "fresh",
        }
    }

    #[test]
    fn each_moment_picks_by_the_switch_the_agent_and_its_context() {
        use Moment::*;
        // The agent there: under same_below, keep_below, 135k, from 135k on,
        // unread.
        let at = [49_999, 79_999, 134_999, 135_000].map(Some);
        let unread = [None];
        type Row = (Moment, bool, bool, [&'static str; 5]);
        // Moment, a fresh agent per group, the agent there the round's own.
        #[rustfmt::skip]
        let rows: [Row; 16] = [
            (Start, true, false, ["ask small", "fresh", "fresh", "fresh", "fresh"]),
            (Start, true, true, ["ask small", "fresh", "fresh", "fresh", "fresh"]),
            (Start, false, false, ["there", "there", "there", "ask full", "there"]),
            (Start, false, true, ["there", "there", "there", "ask full", "there"]),
            (Approved, true, false, ["fresh", "fresh", "fresh", "fresh", "fresh"]),
            (Approved, true, true, ["there", "fresh", "fresh", "fresh", "fresh"]),
            (Approved, false, false, ["there", "there", "there", "ask full", "there"]),
            (Approved, false, true, ["there", "there", "there", "ask full", "there"]),
            (Again, true, false, ["fresh", "fresh", "fresh", "fresh", "fresh"]),
            (Again, true, true, ["there", "there", "there", "fresh", "there"]),
            (Again, false, false, ["there", "there", "there", "ask full", "there"]),
            (Again, false, true, ["there", "there", "there", "ask full", "there"]),
            (NextGroup, true, false, ["ask small", "ask small", "fresh", "fresh", "fresh"]),
            (NextGroup, true, true, ["ask small", "ask small", "fresh", "fresh", "fresh"]),
            (NextGroup, false, false, ["there", "there", "there", "ask full", "there"]),
            (NextGroup, false, true, ["there", "there", "there", "ask full", "there"]),
        ];
        let limits = FixesSettings::default();
        for (moment, fresh, own, want) in rows {
            let choice = |there, limits| FixAgentChoice {
                moment,
                fresh,
                there,
                limits,
            };
            for (used, want) in at.iter().chain(&unread).zip(want) {
                let context = used.map(|used| Context { used, window: None });
                let there = match own {
                    true => There::Own(context),
                    false => There::Other(context),
                };
                let row = format!("{moment:?}, fresh {fresh}, own {own}, at {used:?}");
                assert_eq!(says(choice(there, limits).choose()), want, "{row}");
                // Never asked, it goes as the switch says.
                let never = FixesSettings {
                    ask_wait: 0,
                    ..limits
                };
                let set = match (want, fresh) {
                    ("ask small", true) => "fresh",
                    ("ask full", false) => "there",
                    (want, _) => want,
                };
                assert_eq!(says(choice(there, never).choose()), set, "{row}, never");
                // The page's note stays.
                let hint = choice(there, limits).hint();
                assert_eq!(choice(there, never).hint(), hint, "{row}");
            }
            let gone = choice(There::Gone, limits);
            assert_eq!(gone.choose(), Choice::Go(Pick::Fresh(Why::Gone)));
        }
    }

    #[test]
    fn an_agent_is_full_within_ask_within_of_fresh_above() {
        let at = |used| Context { used, window: None };
        let limits = FixesSettings::default();
        assert!(!full(&at(134_999), limits) && full(&at(135_000), limits));
        let none = FixesSettings {
            ask_within: 0,
            ..limits
        };
        assert!(!full(&at(149_999), none) && full(&at(150_000), none));
        assert_eq!(
            full_said(&at(145_000), limits),
            "within 10% of the 150k set"
        );
        assert_eq!(full_said(&at(150_000), limits), "past the 150k set");
    }

    #[test]
    fn the_agent_there_is_the_round_s_only_once_it_started_it() {
        use crate::feature::{agents::StageRun, fix_round::FixPhase};
        use crate::features::fixtures::{feature, in_round, repo};
        let mut f = in_round(
            feature("a", vec![repo("api", true)], 3),
            Stage::Verify,
            FixPhase::Planning,
        );
        f.fresh_fixes = true;
        assert_eq!(There::of(&f, None), There::Gone);
        let open = StageRun {
            n: 5,
            pane: Some("p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, open);
        // It built the code, or ran an earlier round.
        assert_eq!(There::of(&f, None), There::Other(None));
        assert!(!plans(&f));
        f.fresh_fixes = false;
        assert!(plans(&f) && !group_unanswered(&f).is_fresh());
        f.fresh_fixes = true;
        f.fix_round.as_mut().unwrap().trail.build_run = Some(5);
        assert_eq!(There::of(&f, None), There::Own(None));
        assert!(plans(&f) && group_unanswered(&f).is_fresh());
        // Over, the round sent again still goes there.
        f.last_fix_round = f.fix_round.take();
        assert_eq!(There::of(&f, None), There::Own(None));
        assert_eq!(answered(&f, false), Pick::There(Why::Picked));
        // Its tab gone: a fresh one, whatever the switch and the answer.
        f.runs.get_mut(&Stage::Build).unwrap().pane = None;
        f.fresh_fixes = false;
        assert!(!plans(&f) && group_unanswered(&f).is_fresh());
        assert_eq!(answered(&f, false), Pick::Fresh(Why::Gone));
    }
}
