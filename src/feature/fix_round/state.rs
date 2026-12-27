//! Where a fix round stands, and the only ways it moves on (ADR 0042).
//!
//! A round keeps one `State`. Each transition names the states it goes from:
//! asked in any other, it changes nothing, warns and says so (ADR 0004). None
//! of them talks to an agent, writes a log or saves: the flow does, telling
//! the agent first.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::FixPhase;
use super::{FixGroup, FixRound, GiveBack, GroupAsk, GroupTokens};
use crate::feature::agents::StageRun;

/// Where a round stands. Kept in `feature.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum State {
    /// Its agent writes the plan, or won't get on with it: why, as said to
    /// the user once.
    Planning {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stalled: Option<String>,
    },
    /// Its plan waits for the user, since these unix seconds.
    Ready { since: u64 },
    /// Its fixes went to an agent.
    Fixing(Making),
}

/// How the fixes of a round go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Making {
    /// Its agent makes them. A round that is over stays here.
    Working,
    /// The user is asked who makes the next group.
    Asking(GroupAsk),
    /// Its agent stopped with fixes left, at these unix seconds, as `why`
    /// says: the user's turn.
    Stopped { why: String, at: u64 },
}

impl Default for State {
    fn default() -> State {
        State::Planning { stalled: None }
    }
}

/// How the fixes of a round went to its agent (`FixRound::fixes_sent`).
#[derive(Clone, Debug, Default)]
pub struct FixesSent {
    /// What the agent must tick, their groups and the group it makes first.
    pub items: Vec<String>,
    pub groups: Vec<FixGroup>,
    pub group: usize,
    /// Whether a fresh agent started on them.
    pub fresh: bool,
    /// The last round's, every one to be made again: those ticked until now.
    pub anew: Option<Vec<String>>,
}

/// What a round kept in place of `State` before record version 7, read once
/// by `Feature::migrate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub(super) struct Old {
    #[serde(default)]
    phase: OldPhase,
    #[serde(default)]
    ready: Option<u64>,
    #[serde(default)]
    stalled: Option<String>,
    #[serde(default)]
    asking: Option<GroupAsk>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum OldPhase {
    /// Its agent compacted its chat before the plan, and before the fixes.
    #[default]
    Compacting,
    Planning,
    Ready,
    CompactingToFix,
    Fixing,
}

/// Why a round read at one of the compact phases doesn't get on.
const NO_COMPACT: &str = "gerdr was updated before the Build agent got to it";

impl FixRound {
    /// Whether `what` can happen to it now, as `can` says: a wrong one is
    /// warned of, and changes nothing.
    fn may(&self, what: &str, can: bool) -> bool {
        if !can {
            tracing::warn!("fix round {}: {what} at {:?}, ignored", self.n, self.state);
            debug_assert!(false, "fix round: {what} at {:?}", self.state);
        }
        can
    }

    /// Its agent was told to write its plan, at unix seconds `now`.
    pub fn plan_asked(&mut self, now: u64) -> bool {
        if !self.may("plan asked", self.before_fixing()) {
            return false;
        }
        self.state = State::default();
        self.asked = now;
        true
    }

    /// Its plan went back to its agent with the user's comments.
    pub fn plan_sent_back(&mut self, now: u64) -> bool {
        let went = self.plan_asked(now);
        self.sent_back += u32::from(went);
        went
    }

    /// Its agent isn't getting on with the plan: `why`.
    pub fn plan_stalled(&mut self, why: String) -> bool {
        if !self.may("plan stalled", self.before_fixing()) {
            return false;
        }
        self.state = State::Planning { stalled: Some(why) };
        true
    }

    /// Its agent, stalled or stopped, was seen at work again.
    pub fn goes_on(&mut self) -> bool {
        self.state = match self.state {
            State::Planning { stalled: Some(_) } => State::default(),
            State::Fixing(Making::Stopped { .. }) => State::Fixing(Making::Working),
            _ => return self.may("going on", false),
        };
        true
    }

    /// Its plan, listing fixes `items`, waits for the user.
    pub fn plan_ready(&mut self, items: Vec<String>, now: u64) -> bool {
        let planning = matches!(self.state, State::Planning { .. });
        if !self.may("plan ready", planning) {
            return false;
        }
        self.state = State::Ready { since: now };
        self.items = items;
        true
    }

    /// Its fixes went to its agent, Build run `run`, the code then at `heads`
    /// (by `Repo::key`) if known: its trail keeps when the first went and
    /// where the code stood then, and the agent they went to.
    pub fn fixes_sent(
        &mut self,
        now: u64,
        run: Option<&StageRun>,
        heads: Option<&BTreeMap<String, String>>,
        sent: FixesSent,
    ) -> bool {
        if !self.may("fixes sent", self.can_make_fixes()) {
            return false;
        }
        self.fixes_go(now, run, heads, sent);
        true
    }

    /// The same for a round that is over: open again, its diff goes on.
    /// Sent anew it gives nothing back if dropped, as it took nothing, and
    /// its groups count from the start.
    pub fn fixes_sent_again(
        &mut self,
        now: u64,
        run: Option<&StageRun>,
        heads: Option<&BTreeMap<String, String>>,
        mut sent: FixesSent,
    ) {
        self.ended = None;
        self.trail.to.clear();
        if let Some(ticked) = sent.anew.take() {
            self.give_back = GiveBack::Nothing;
            self.trail.ticked = ticked;
            self.trail.groups.clear();
        }
        self.fixes_go(now, run, heads, sent);
    }

    fn fixes_go(
        &mut self,
        now: u64,
        run: Option<&StageRun>,
        heads: Option<&BTreeMap<String, String>>,
        sent: FixesSent,
    ) {
        self.trail.written = self.written();
        self.state = State::Fixing(Making::Working);
        self.items = sent.items;
        self.groups = sent.groups;
        self.done = 0;
        let trail = &mut self.trail;
        trail.went.get_or_insert(now);
        if let Some(run) = run.filter(|r| !r.agent.is_empty()) {
            trail.agent = run.agent.clone();
            trail.model = run.model.clone().unwrap_or_default();
        }
        if trail.from.is_empty()
            && let Some(heads) = heads
        {
            trail.from = heads.clone();
        }
        // What the planner's context came to, read before the fixes.
        if !trail.unplanned && trail.plan_context.is_none() {
            trail.plan_context = trail.context;
        }
        self.group_goes(sent.group, run, sent.fresh, false);
    }

    /// Fix group `g` went to its agent, Build run `run`: a `fresh` one, or
    /// the one there. `unanswered`: the ask of who makes it was.
    pub fn group_sent(
        &mut self,
        g: usize,
        run: Option<&StageRun>,
        fresh: bool,
        unanswered: bool,
    ) -> bool {
        let at_work = matches!(
            self.state,
            State::Fixing(Making::Working | Making::Asking(_))
        );
        if !self.may("group sent", at_work) {
            return false;
        }
        self.state = State::Fixing(Making::Working);
        self.group_goes(g, run, fresh, unanswered);
        true
    }

    fn group_goes(&mut self, g: usize, run: Option<&StageRun>, fresh: bool, unanswered: bool) {
        self.group = g;
        let from = match fresh {
            true => Some(0),
            false => self.trail.context.map(|c| c.used),
        };
        self.trail.groups.push(GroupTokens {
            group: g,
            run: run.map_or(0, |r| r.n),
            fresh,
            from,
            unanswered,
            ..GroupTokens::default()
        });
    }

    /// `done` of its fixes are ticked by now.
    pub fn ticked(&mut self, done: u32) -> bool {
        let can = self.may("fixes ticked", !self.before_fixing());
        if can {
            self.done = done;
        }
        can
    }

    /// The user is asked who makes its next group.
    pub fn group_asked(&mut self, ask: GroupAsk) -> bool {
        let working = self.state == State::Fixing(Making::Working);
        if !self.may("group asked", working) {
            return false;
        }
        self.state = State::Fixing(Making::Asking(ask));
        true
    }

    /// The user put that ask off: it waits for them.
    pub fn ask_held(&mut self) -> bool {
        match &mut self.state {
            State::Fixing(Making::Asking(ask)) if !ask.held => ask.held = true,
            _ => return self.may("ask held", false),
        }
        true
    }

    /// Its agent stopped with fixes left, as `why` says: an ask of who makes
    /// the next group goes with it.
    pub fn stop(&mut self, why: String, now: u64) -> bool {
        let at_work = matches!(
            self.state,
            State::Fixing(Making::Working | Making::Asking(_))
        );
        if !self.may("stopped", at_work) {
            return false;
        }
        self.state = State::Fixing(Making::Stopped { why, at: now });
        true
    }

    /// It is over at unix seconds `now`: its fixes made, or nothing left of
    /// what it was for (its feature closed, Verify passed), wherever it stood.
    pub fn over(&mut self, now: u64) {
        self.ended = Some(now);
        if !self.before_fixing() {
            self.state = State::Fixing(Making::Working);
        }
    }

    /// The user dropped it, wherever it stood: it stays as it was.
    pub fn dropped(&mut self, now: u64) {
        self.trail.dropped = Some(now);
    }

    /// Bring a round read from a record before version 7 to its state.
    pub(in crate::feature) fn migrate(&mut self) {
        let old = std::mem::take(&mut self.old);
        let stalled = old.stalled;
        // Not kept then: its fixes went, or its plan was asked, before it.
        let stopped = |why| Making::Stopped {
            why,
            at: self.trail.went.unwrap_or(self.asked),
        };
        self.state = match old.phase {
            OldPhase::Compacting => State::Planning {
                stalled: stalled.or(Some(NO_COMPACT.to_owned())),
            },
            OldPhase::Planning => State::Planning { stalled },
            OldPhase::Ready => State::Ready {
                since: old.ready.unwrap_or(self.asked),
            },
            OldPhase::CompactingToFix | OldPhase::Fixing if self.ended.is_some() => {
                State::Fixing(Making::Working)
            }
            OldPhase::CompactingToFix => {
                State::Fixing(stopped(stalled.unwrap_or(NO_COMPACT.to_owned())))
            }
            // Asked and stopped at once: its agent was gone, and the ask hung.
            OldPhase::Fixing => State::Fixing(match (old.asking, stalled) {
                (Some(ask), _) => Making::Asking(ask),
                (None, Some(why)) => stopped(why),
                (None, None) => Making::Working,
            }),
        };
        if !self.before_fixing() {
            self.trail.written = old.ready;
        }
    }

    /// It standing at `phase`, for a test to start from: a plan waits since
    /// 1100.
    #[cfg(test)]
    pub fn at(mut self, phase: FixPhase) -> FixRound {
        self.state = match phase {
            FixPhase::Planning => State::default(),
            FixPhase::Ready => State::Ready { since: 1_100 },
            FixPhase::Fixing => State::Fixing(Making::Working),
        };
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ai_work::context::Context, feature::Stage};

    const ASK: GroupAsk = GroupAsk {
        group: 1,
        context: Context {
            used: 140_000,
            window: None,
        },
        at: 5,
        keep: false,
        held: false,
    };

    fn planning() -> FixRound {
        FixRound::new(1, "1 finding", "/d/a.md".into(), Stage::AiReview, 10)
    }

    /// A round at each state, by name.
    fn states() -> [(&'static str, FixRound); 7] {
        let on = |from: &FixRound, go: fn(&mut FixRound) -> bool| {
            let mut round = from.clone();
            assert!(go(&mut round));
            round
        };
        let stalled = on(&planning(), |r| r.plan_stalled("no file".into()));
        let ready = on(&planning(), |r| r.plan_ready(vec!["F1".into()], 20));
        let working = on(&ready, |r| r.fixes_sent(30, None, None, sent()));
        let asking = on(&working, |r| r.group_asked(ASK));
        let held = on(&asking, |r| r.ask_held());
        let stopped = on(&working, |r| r.stop("blocked".into(), 40));
        [
            ("planning", planning()),
            ("stalled", stalled),
            ("ready", ready),
            ("working", working),
            ("asking", asking),
            ("held", held),
            ("stopped", stopped),
        ]
    }

    fn sent() -> FixesSent {
        FixesSent {
            items: vec!["F1".into(), "F2".into()],
            ..Default::default()
        }
    }

    type Go = fn(&mut FixRound) -> bool;

    #[test]
    fn each_transition_goes_only_from_its_own_states() {
        let table: [(&str, Go, &[&str]); 10] = [
            (
                "plan_asked",
                |r| r.plan_asked(50),
                &["planning", "stalled", "ready"],
            ),
            (
                "plan_sent_back",
                |r| r.plan_sent_back(50),
                &["planning", "stalled", "ready"],
            ),
            (
                "plan_stalled",
                |r| r.plan_stalled("why".into()),
                &["planning", "stalled", "ready"],
            ),
            ("goes_on", FixRound::goes_on, &["stalled", "stopped"]),
            (
                "plan_ready",
                |r| r.plan_ready(Vec::new(), 50),
                &["planning", "stalled"],
            ),
            (
                "fixes_sent",
                |r| r.fixes_sent(50, None, None, sent()),
                &["ready", "stopped"],
            ),
            (
                "group_sent",
                |r| r.group_sent(1, None, true, false),
                &["working", "asking", "held"],
            ),
            ("group_asked", |r| r.group_asked(ASK), &["working"]),
            ("ask_held", FixRound::ask_held, &["asking"]),
            (
                "stop",
                |r| r.stop("why".into(), 50),
                &["working", "asking", "held"],
            ),
        ];
        for (name, go, from) in table {
            for (state, round) in states() {
                let mut round_ = round.clone();
                // A wrong one is a bug caught here, and ignored in use.
                let went =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| go(&mut round_)));
                assert_eq!(
                    went.unwrap_or(false),
                    from.contains(&state),
                    "{name} from {state}"
                );
                if !from.contains(&state) {
                    assert_eq!(round_, round, "{name} from {state} changed it");
                }
            }
        }
    }

    #[test]
    fn a_round_says_how_it_stands_in_one_way() {
        let lines: Vec<String> = states().iter().map(|(_, r)| r.line()).collect();
        assert_eq!(
            lines,
            [
                "planning fixes",
                "fix plan stalled",
                "fix plan ready",
                "making fixes \u{b7} 0 of 2 made",
                "agent full \u{b7} 0 of 2 made",
                "agent full \u{b7} 0 of 2 made",
                "fixes stopped \u{b7} 0 of 2 made",
            ]
        );
        for (state, round) in states() {
            // Kept in `feature.json`: a restart goes on from it.
            let kept = serde_json::to_string(&round).unwrap();
            assert_eq!(
                serde_json::from_str::<FixRound>(&kept).unwrap(),
                round,
                "{state}"
            );
            assert_eq!(
                round.written(),
                (!matches!(state, "planning" | "stalled")).then_some(20)
            );
            assert_eq!(round.stopped_at(), (state == "stopped").then_some(40));
        }
    }

    #[test]
    fn a_round_is_over_or_dropped_from_any_state() {
        for (state, round) in states() {
            let mut over = round.clone();
            over.over(60);
            assert_eq!(over.ended, Some(60));
            assert!(over.asking().is_none() && !over.fixes_stopped(), "{state}");
            assert_eq!(over.phase(), round.phase(), "{state}");
            let mut dropped = round.clone();
            dropped.dropped(60);
            assert_eq!(dropped.trail.dropped, Some(60));
            assert_eq!(dropped.state, round.state, "{state}");
        }
    }

    #[test]
    fn fixes_sent_keep_when_the_first_went_and_what_each_group_cost() {
        let run = StageRun {
            n: 4,
            agent: "grok".into(),
            ..Default::default()
        };
        let mut round = planning();
        round.plan_ready(Vec::new(), 20);
        round.trail.context = Some(ASK.context);
        assert!(round.fixes_sent(30, Some(&run), None, sent()));
        assert_eq!(round.trail.plan_context, Some(ASK.context));
        assert!(round.group_asked(ASK) && round.group_sent(1, Some(&run), true, true));
        let groups: Vec<_> = (round.trail.groups.iter())
            .map(|g| (g.group, g.run, g.from, g.unanswered))
            .collect();
        assert_eq!(
            groups,
            [(0, 4, Some(140_000), false), (1, 4, Some(0), true)]
        );
        assert!(round.stop("why".into(), 40) && round.fixes_sent(50, None, None, sent()));
        assert_eq!(
            (round.trail.went, round.trail.agent.as_str()),
            (Some(30), "grok")
        );
        // Over, it is open again once sent again.
        round.over(60);
        round.fixes_sent_again(70, None, None, sent());
        assert_eq!((round.ended, round.trail.went), (None, Some(30)));
        assert_eq!(round.trail.groups.len(), 4, "it went on where it was");
        round.over(80);
        let anew = FixesSent {
            anew: Some(vec!["F1".into()]),
            ..sent()
        };
        round.fixes_sent_again(90, None, None, anew);
        assert_eq!(
            (round.trail.groups.len(), &round.trail.ticked[..]),
            (1, &["F1".to_owned()][..])
        );
        assert_eq!(round.phase(), FixPhase::Fixing);
    }

    /// A round as a record before version 7 kept it, brought to its state.
    fn old(more: serde_json::Value) -> FixRound {
        let mut json = serde_json::json!({
            "n": 1, "what": "1 finding", "input": "/d/a.md", "stage": "ai-review", "asked": 10
        });
        (json.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        let mut round: FixRound = serde_json::from_value(json).unwrap();
        round.migrate();
        assert_eq!(round.old, Old::default());
        round
    }

    #[test]
    fn an_old_round_comes_to_the_state_its_fields_meant() {
        use serde_json::json;
        let ask = serde_json::to_value(ASK).unwrap();
        let stopped = |at| {
            State::Fixing(Making::Stopped {
                why: "why".into(),
                at,
            })
        };
        let working = State::Fixing(Making::Working);
        for (more, state) in [
            (json!({"phase": "planning"}), State::default()),
            (
                json!({"phase": "planning", "stalled": "why"}),
                State::Planning {
                    stalled: Some("why".into()),
                },
            ),
            (
                json!({"phase": "ready", "ready": 20}),
                State::Ready { since: 20 },
            ),
            (json!({"phase": "ready"}), State::Ready { since: 10 }),
            (json!({"phase": "fixing", "ready": 20}), working.clone()),
            (
                json!({"phase": "fixing", "stalled": "why", "trail": {"went": 30}}),
                stopped(30),
            ),
            (json!({"phase": "fixing", "stalled": "why"}), stopped(10)),
            (
                json!({"phase": "fixing", "asking": ask}),
                State::Fixing(Making::Asking(ASK)),
            ),
            // Its ask hung once its agent was gone: it goes on.
            (
                json!({"phase": "fixing", "asking": ask, "stalled": "gone"}),
                State::Fixing(Making::Asking(ASK)),
            ),
            (
                json!({"phase": "fixing", "stalled": "why", "ended": 50}),
                working.clone(),
            ),
            (json!({"phase": "compacting-to-fix", "ended": 50}), working),
        ] {
            assert_eq!(old(more.clone()).state, state, "{more}");
        }
        // No agent compacts any more: the user asks for them again.
        let plan = old(json!({}));
        assert_eq!(plan.line(), "fix plan stalled");
        assert_eq!(old(json!({"phase": "compacting"})), plan);
        let fixes = old(json!({"phase": "compacting-to-fix", "ready": 20}));
        assert!(fixes.can_make_fixes() && fixes.stalled() == plan.stalled());
        // When its plan was written is still known.
        assert_eq!(fixes.written(), Some(20));
        assert_eq!(
            old(json!({"phase": "fixing", "ready": 20})).written(),
            Some(20)
        );
    }
}
