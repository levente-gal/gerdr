//! The page and the press ask `StageRun::next` from one read,
//! `View::next_in` (ADR 0004): a press finds what the page offers now.

use super::*;
use crate::feature::run::{Agent, Next, Phase};
use crate::features::stages::agents::next_words;
use crate::flow::{
    Act,
    engine::{Effect, Engine, Fake},
};

const STAGE: Stage = Stage::Plan;

/// An engine holding feature `a` of project `p` at Plan, its run in `phase`
/// with its agent as `agent` says; `locked`: a pull request's author did
/// Plan.
fn engine_with(phase: &Phase, agent: Agent, locked: bool) -> Engine {
    let mut f = feature("a", vec![repo("api", true)], 1);
    f.project = "p".into();
    if locked {
        f.kind = feature::Kind::PrReview(vec![feature::pr::PullRef {
            repo: "api".into(),
            number: 3,
            ..Default::default()
        }]);
    }
    let mut run = feature::agents::StageRun {
        base: "claude".into(),
        phase: phase.clone(),
        ..agent_run(None, None)
    };
    let mut engine = Engine::new(Box::new(Fake::default()));
    let mut panes = crate::features::Panes::default();
    match agent {
        Agent::Here => {
            run.pane = Some("p1".into());
            panes.here.insert("p1".into());
        }
        // Its tab closed, and not forgotten yet.
        Agent::Gone => run.pane = Some("p1".into()),
        Agent::Unreachable => {
            run.pane = Some("m1/p1".into());
            run.machine = Some("m1".into());
        }
        Agent::Starting => {
            run.machine = Some("m1".into());
            run.start_sent("m1".into(), 0, false);
        }
    }
    engine.view.mirror.panes.insert("p".into(), panes);
    f.runs.insert(STAGE, run);
    assert_eq!(f.current(), Some(STAGE));
    engine.view.features.all.insert("p".into(), vec![f]);
    engine
}

/// The page's row and its agent button, as the engine's view draws them.
fn page(engine: &Engine) -> (Option<PanelOutcome>, Option<PanelOutcome>) {
    let f = engine.feature("p", "a").unwrap();
    let ctx = engine.view.row_ctx(&engine.projects, f, 0, false);
    (
        row_action(f, PanelRow::Stage(STAGE), ctx),
        agent_button(f, STAGE, ctx).map(|(_, o)| o),
    )
}

/// What the row offers, as `Next`; nothing offered goes by `agent`.
fn offer(row: Option<PanelOutcome>, agent: Agent) -> Next {
    match row {
        Some(PanelOutcome::SendPrompt(_)) => Next::SendPrompt,
        Some(PanelOutcome::Continue(_)) => Next::Continue,
        Some(PanelOutcome::OpenDoc(_)) => Next::OpenDoc,
        Some(PanelOutcome::OpenBlocked) => Next::OpenBlocked,
        Some(PanelOutcome::ShowAgent(_)) => Next::Show,
        Some(PanelOutcome::ResumeAgent(_)) => Next::Resume,
        Some(PanelOutcome::StartAgent(..)) => Next::Start,
        None if agent == Agent::Starting => Next::Starting,
        None if agent == Agent::Unreachable => Next::Unreachable,
        other => panic!("{other:?}"),
    }
}

/// What pressing `act` said, and whether it showed the agent's tab.
fn pressed(engine: &mut Engine, act: Act) -> (Option<String>, bool) {
    engine.out.clear();
    engine.act("p", "a", act);
    let said = (engine.out.iter()).find_map(|e| match e {
        Effect::Say { text, .. } => Some(text.clone()),
        _ => None,
    });
    let shown = (engine.out.iter()).any(|e| matches!(e, Effect::Focus(_)));
    (said, shown)
}

/// What a press says when the page offers `next`: its tab shown with it.
fn told(engine: &Engine, next: Next) -> (Option<String>, bool) {
    let words = next_words(STAGE, next, &engine.machine_name("m1")).1;
    (Some(words), next == Next::Show)
}

/// Every phase, presence and lock: a press the page no longer offers says
/// what it offers now, and no agent starts beside one there, on its way up
/// or out of reach.
#[test]
fn a_press_finds_what_the_page_offers_now() {
    let phases = [
        Phase::Prompt,
        Phase::Work { nudged: false },
        Phase::Gate { at: 1 },
        Phase::Milestone(feature::agents::Stop {
            done: 1,
            total: 2,
            ..Default::default()
        }),
        Phase::Blocked(feature::agents::Blocked {
            why: "no such table".into(),
            at: 1,
        }),
    ];
    let agents = [
        Agent::Here,
        Agent::Gone,
        Agent::Unreachable,
        Agent::Starting,
    ];
    for phase in &phases {
        for agent in agents {
            for locked in [false, true] {
                let case = format!("{phase:?}, {agent:?}, locked {locked}");
                let mut engine = engine_with(phase, agent, locked);
                let (row, button) = page(&engine);
                let now = offer(row, agent);
                let stage = STAGE;
                if now != Next::SendPrompt {
                    let said = pressed(&mut engine, Act::Send { stage });
                    assert_eq!(said, told(&engine, now), "Send: {case}");
                }
                if now != Next::Continue {
                    let said = pressed(&mut engine, Act::Continue { stage });
                    assert_eq!(said, told(&engine, now), "Continue: {case}");
                }
                // Start and Resume go the way to its agent its button offers.
                let way = match agent {
                    Agent::Here => Next::Show,
                    Agent::Starting => Next::Starting,
                    Agent::Unreachable => Next::Unreachable,
                    Agent::Gone => continue,
                };
                let shown = (way == Next::Show).then_some(PanelOutcome::ShowAgent(STAGE));
                assert_eq!(button, shown, "button: {case}");
                if way != Next::Show {
                    let fresh = Act::Start { stage, fresh: true };
                    assert_eq!(
                        pressed(&mut engine, fresh),
                        told(&engine, way),
                        "fresh: {case}"
                    );
                }
                let start = Act::Start {
                    stage,
                    fresh: false,
                };
                for act in [start, Act::Resume { stage }] {
                    let said = pressed(&mut engine, act.clone());
                    // A held prompt's tab there is shown as it is.
                    if *phase == Phase::Prompt
                        && way == Next::Show
                        && matches!(act, Act::Start { .. })
                    {
                        assert_eq!(said, (None, true), "{act:?}: {case}");
                        continue;
                    }
                    assert_eq!(said, told(&engine, way), "{act:?}: {case}");
                }
            }
        }
    }
}

/// Its tab closed and not forgotten yet, the page offers to resume its chat
/// and Resume goes to it: neither takes the tab for there.
#[test]
fn a_closed_tab_not_forgotten_is_resumed_not_shown() {
    let mut engine = engine_with(&Phase::Work { nudged: false }, Agent::Gone, false);
    assert_eq!(page(&engine).0, Some(PanelOutcome::ResumeAgent(STAGE)));
    let (said, shown) = pressed(&mut engine, Act::Resume { stage: STAGE });
    // No chat id kept in this test: the resume is tried, and says so.
    assert!(
        said.as_deref()
            .is_some_and(|s| s.starts_with("Couldn't find Claude Code's chat")),
        "{said:?}"
    );
    assert!(!shown);
}

/// Before its project's panes are listed, as just after a start, its tab
/// counts as there: the page shows it, and no press resumes its chat
/// beside it.
#[test]
fn a_tab_counts_as_there_until_its_panes_are_listed() {
    let mut engine = engine_with(&Phase::Work { nudged: false }, Agent::Gone, false);
    engine.view.mirror.panes.clear();
    assert_eq!(page(&engine).0, Some(PanelOutcome::ShowAgent(STAGE)));
    let (said, shown) = pressed(&mut engine, Act::Resume { stage: STAGE });
    assert_eq!((said, shown), told(&engine, Next::Show));
}
