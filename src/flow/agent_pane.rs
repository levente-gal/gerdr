//! A stage agent's pane: in this machine's herdr, or on another machine.
//! A run keeps it as one string, the machine's id before a pane there
//! (`StageRun::pane`); what is asked of it goes by where it is, here. The
//! links to other machines are the flow daemon's alone (ADR 0016): a client
//! only reads how a pane stands, from the mirror.

use crate::ai_work::{SendKind, Via};
use crate::chat::LineFor;
use crate::feature::Stage;
use crate::feature::agents::StageRun;
use crate::feature::run::Agent;
use crate::features::stages::build::AGENT_QUIT;
use crate::features::stages::tell::Told;
use crate::flow::engine::Engine;
use crate::flow::view::View;
use crate::machines::work::{StartKind, qualified, split_pane};
use crate::panes::herdr::AgentStatus;
use std::collections::BTreeMap;

/// Where a stage agent's pane is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AgentPane {
    /// In this machine's herdr, by its id there.
    Here(String),
    /// On machine `machine`, by its id there.
    There { machine: String, pane: String },
}

impl AgentPane {
    /// The pane a run keeps as `kept`.
    pub(crate) fn of(kept: &str) -> Self {
        match split_pane(kept) {
            Some((machine, pane)) => Self::There {
                machine: machine.to_owned(),
                pane: pane.to_owned(),
            },
            None => Self::Here(kept.to_owned()),
        }
    }

    /// As a run keeps it.
    pub(crate) fn kept(&self) -> String {
        match self {
            Self::Here(pane) => pane.clone(),
            Self::There { machine, pane } => qualified(machine, pane),
        }
    }

    /// How a line reaches it.
    pub(crate) fn via(&self) -> Via {
        match self {
            Self::Here(_) => Via::Pane,
            Self::There { .. } => Via::Machine,
        }
    }

    /// The id of the machine it is on, unless here.
    pub(crate) fn machine(&self) -> Option<&str> {
        match self {
            Self::Here(_) => None,
            Self::There { machine, .. } => Some(machine),
        }
    }
}

impl StageRun {
    /// Where its agent's pane is, if it has one.
    pub(crate) fn agent_pane(&self) -> Option<AgentPane> {
        self.pane.as_deref().map(AgentPane::of)
    }
}

impl Engine {
    /// `stage`'s agent of feature `slug` runs in `pane` now, started as
    /// `kind`, here or on the machine that answered its start: its run
    /// takes it, `log` goes in the feature's log, and its watch starts
    /// over. Whether the run was there to take it.
    pub(crate) fn pane_opened(
        &mut self,
        (project, slug, stage): (&str, &str, Stage),
        pane: AgentPane,
        kind: StartKind,
        log: String,
    ) -> bool {
        let now = crate::feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return false;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return false;
        };
        if pane.machine().is_some() {
            r.start_answered();
            r.nudge_owed();
        }
        r.pane = Some(pane.kept());
        if kind == StartKind::Sent {
            r.took_prompt();
            // Its work starts now: what it writes is new from here.
            r.started = now;
        }
        f.log(now, log);
        self.save_feature(project, slug);
        (self.watching).start_over(&(project.to_owned(), slug.to_owned(), stage));
        true
    }

    /// Type `told` to the agent in `pane`. Here, only if something still
    /// runs there, a nudge aside (it reaches a fresh agent): a pane back at
    /// its shell's prompt would run the line as a command. There, in the
    /// machine's turn: a failure comes later, as a warning.
    pub(in crate::flow) fn tell_agent_pane(
        &mut self,
        pane: &AgentPane,
        told: &Told,
    ) -> Result<(), String> {
        let here = match pane {
            AgentPane::There { .. } => return self.tell_machine_pane(&pane.kept(), told),
            AgentPane::Here(here) => here,
        };
        if told.kind != SendKind::Nudge && !self.pane_runs(here)? {
            return Err(AGENT_QUIT.into());
        }
        self.type_to_agent(here, &told.text, LineFor::Told(Box::new(told.clone())))
    }
}

impl View {
    /// The panes machine `id` listed last, if it is reached and listed any.
    fn listed(&self, id: &str) -> Option<&BTreeMap<String, Option<AgentStatus>>> {
        self.mirror.machine_panes.get(id)?.as_ref()
    }

    /// Whether pane `pane`, on another machine, is still there: as its
    /// writer says, or as its machine last listed them (there while
    /// unknown). None: it is here, and only here is it known.
    pub(crate) fn machine_pane_there(&self, pane: &str) -> Option<bool> {
        if let Some((_, alive)) = self.seen_pane_state(pane) {
            return Some(alive);
        }
        let AgentPane::There { machine, pane } = AgentPane::of(pane) else {
            return None;
        };
        Some(self.listed(&machine).is_none_or(|p| p.contains_key(&pane)))
    }

    /// Whether pane `pane` is still there: here, or on its machine as it
    /// last listed them (there while unknown).
    pub(crate) fn pane_there(&self, project: &str, pane: &str) -> bool {
        (self.machine_pane_there(pane)).unwrap_or_else(|| self.herdr_pane_there(project, pane))
    }

    /// What's known of pane `pane` on another machine, unless it is here.
    pub(crate) fn machine_pane_state(&self, pane: &str) -> Option<(Option<AgentStatus>, bool)> {
        if let Some(state) = self.seen_pane_state(pane) {
            return Some(state);
        }
        let AgentPane::There { machine, pane } = AgentPane::of(pane) else {
            return None;
        };
        let Some(panes) = self.listed(&machine) else {
            return Some((Some(AgentStatus::Unknown), true));
        };
        Some(match panes.get(&pane) {
            Some(status) => (*status, true),
            None => (None, false),
        })
    }

    /// Whether pane `pane` is on a machine whose panes aren't known now.
    pub(crate) fn pane_out_of_reach(&self, pane: &str) -> bool {
        if let Some(out) = self.seen_out_of_reach(pane) {
            return out;
        }
        (AgentPane::of(pane).machine()).is_some_and(|id| self.listed(id).is_none())
    }

    /// Whether `run`'s agent is there, as the live pane lists say. Its
    /// project's not listed yet (as just after a start), a tab here stays
    /// as recorded, as one on another machine does: a press then never
    /// starts a second agent beside it.
    pub(crate) fn agent_state(&self, project: &str, run: &StageRun) -> Agent {
        let Some(pane) = run.pane.as_deref() else {
            return match run.starting.is_some() {
                true => Agent::Starting,
                false => Agent::Gone,
            };
        };
        if self.pane_out_of_reach(pane) {
            return Agent::Unreachable;
        }
        let unlisted = !self.mirror.panes.contains_key(project)
            && matches!(AgentPane::of(pane), AgentPane::Here(_));
        match self.pane_there(project, pane) || unlisted {
            true => Agent::Here,
            false if run.starting.is_some() => Agent::Starting,
            false => Agent::Gone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_is_kept_as_it_was_read() {
        for kept in ["w1:p2", "m1/w1:p2"] {
            assert_eq!(AgentPane::of(kept).kept(), kept);
        }
        assert_eq!(AgentPane::of("w1:p2").machine(), None);
        assert_eq!(AgentPane::of("m1/w1:p2").machine(), Some("m1"));
    }

    /// A view whose mirror has machine `m` list `w1:p1` (idle), `n` reached
    /// with nothing listed, and project `p`'s session `w1:p2` here.
    fn view() -> View {
        let mut view = View::default();
        let m = &mut view.mirror;
        m.machine_panes.insert(
            "m".into(),
            Some(BTreeMap::from([(
                "w1:p1".to_owned(),
                Some(AgentStatus::Idle),
            )])),
        );
        m.machine_panes.insert("n".into(), None);
        m.panes.insert(
            "p".into(),
            crate::features::Panes {
                here: ["w1:p2".to_owned()].into(),
                ..Default::default()
            },
        );
        view
    }

    #[test]
    fn a_stage_agent_is_here_gone_starting_or_out_of_reach() {
        let view = view();
        let run = |pane: Option<&str>, starting: bool| StageRun {
            pane: pane.map(str::to_owned),
            starting: starting.then(|| crate::feature::run::Starting {
                on: "m".into(),
                since: 0,
                resumed: false,
                graph: false,
            }),
            ..Default::default()
        };
        let cases = [
            ("here, listed", run(Some("w1:p2"), false), "p", Agent::Here),
            ("here, gone", run(Some("w1:p9"), false), "p", Agent::Gone),
            // Its project not listed yet: as recorded.
            (
                "here, unlisted",
                run(Some("w1:p9"), false),
                "q",
                Agent::Here,
            ),
            (
                "there, listed",
                run(Some("m/w1:p1"), false),
                "p",
                Agent::Here,
            ),
            ("there, gone", run(Some("m/w1:p9"), false), "p", Agent::Gone),
            (
                "there, not listed",
                run(Some("n/w1:p1"), false),
                "p",
                Agent::Unreachable,
            ),
            (
                "there, no link",
                run(Some("x/w1:p1"), false),
                "p",
                Agent::Unreachable,
            ),
            ("starting", run(None, true), "p", Agent::Starting),
            ("none", run(None, false), "p", Agent::Gone),
        ];
        for (what, run, project, want) in cases {
            assert_eq!(view.agent_state(project, &run), want, "{what}");
        }
    }

    // A machine for the flow: the fake's link is up, its jobs come out of a
    // receiver, and what came of them goes in as its threads would say it.

    use crate::feature::{Feature, run::Phase};
    use crate::machines::work::{Job, WorkEvent, fake};
    use std::sync::mpsc::Receiver;

    /// An engine whose feature `p/a` has `run` at Build, with machine `m`
    /// (`box`) up and listing `w1:p1`.
    fn on_box(run: StageRun) -> (Engine, Receiver<Job>) {
        let mut engine = Engine::new(Box::new(crate::flow::engine::Fake::default()));
        let jobs = fake::machine(&mut engine.machines, "m", "box", &["w1:p1"]);
        let mut f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, run);
        engine.view.features.all.insert("p".into(), vec![f]);
        (engine, jobs)
    }

    /// Build's run n 1 of `claude`, on `m`, sent there `ago` seconds ago.
    fn starting(ago: u64) -> StageRun {
        let mut run = StageRun {
            n: 1,
            agent: "claude".into(),
            machine: Some("m".into()),
            phase: Phase::Prompt,
            ..Default::default()
        };
        run.start_sent("box".into(), crate::feature::now() - ago, false);
        run
    }

    fn run(engine: &Engine) -> &StageRun {
        &engine.feature("p", "a").unwrap().runs[&Stage::Build]
    }

    /// What the engine said to the user since last asked.
    fn said(engine: &mut Engine) -> Vec<String> {
        let out = std::mem::take(&mut engine.out);
        out.iter()
            .filter_map(|e| e.words())
            .map(|w| w.text)
            .collect()
    }

    fn started(n: u32, result: Result<(String, String), String>) -> WorkEvent {
        WorkEvent::Started {
            project: "p".into(),
            slug: "a".into(),
            stage: Stage::Build,
            n,
            kind: StartKind::Sent,
            result,
        }
    }

    fn opened() -> Result<(String, String), String> {
        Ok(("w1:p1".into(), "t1".into()))
    }

    #[test]
    fn a_start_a_machine_answers_gives_the_run_its_pane() {
        let (mut engine, jobs) = on_box(starting(0));
        engine.machine_work_event("m", started(1, opened()));
        let r = run(&engine);
        assert_eq!(r.pane.as_deref(), Some("m/w1:p1"));
        assert!(r.starting.is_none());
        assert_eq!(r.phase, Phase::default());
        let f = engine.feature("p", "a").unwrap();
        let last = f
            .history
            .last()
            .map(|e| e.what.as_str())
            .unwrap_or_default();
        assert!(last.starts_with("Build agent runs on box"), "{last}");
        assert_eq!(said(&mut engine), ["claude is on Build on box"]);
        assert!(fake::asked(&jobs).is_empty());
    }

    #[test]
    fn a_pane_started_for_a_run_that_is_over_is_closed_there() {
        let (mut engine, jobs) = on_box(starting(0));
        engine.machine_work_event("m", started(2, opened()));
        assert_eq!(fake::asked(&jobs), ["close w1:p1"]);
        assert_eq!(run(&engine).pane, None);
    }

    #[test]
    fn a_start_that_failed_there_waits_for_start_agent() {
        let (mut engine, _jobs) = on_box(starting(0));
        engine.machine_work_event("m", started(1, Err("no herdr there".into())));
        assert!(run(&engine).starting.is_none());
        assert_eq!(run(&engine).pane, None);
        assert_eq!(
            said(&mut engine),
            ["Couldn't start claude on box: no herdr there; Start agent tries again"]
        );
    }

    #[test]
    fn a_start_not_answered_in_two_minutes_is_given_up_and_taken_if_it_comes() {
        let wait = crate::feature::run::START_WAIT;
        let (mut engine, _jobs) = on_box(starting(wait - 5));
        engine.starts_overdue_tick();
        assert!(run(&engine).starting.is_some());
        let (mut engine, _jobs) = on_box(starting(wait + 1));
        engine.starts_overdue_tick();
        assert!(run(&engine).starting.is_none());
        assert_eq!(
            said(&mut engine),
            ["Start on box didn't answer: Start agent tries again"]
        );
        // One answering later is still taken.
        engine.machine_work_event("m", started(1, opened()));
        assert_eq!(run(&engine).pane.as_deref(), Some("m/w1:p1"));
    }

    #[test]
    fn a_start_on_a_machine_gone_is_lost() {
        let (mut engine, _jobs) = on_box(starting(0));
        engine.machines.links.clear();
        engine.starts_lost();
        assert!(run(&engine).starting.is_none());
        assert_eq!(
            said(&mut engine),
            ["Build's agent didn't start: box went away. Start agent tries again"]
        );
    }

    fn told(text: &str) -> Told {
        Told {
            project: "p".into(),
            slug: "a".into(),
            stage: Stage::Build,
            n: 1,
            kind: SendKind::SendBack,
            text: text.into(),
        }
    }

    #[test]
    fn a_line_to_an_agent_there_is_its_machines_job() {
        let running = StageRun {
            n: 1,
            pane: Some("m/w1:p1".into()),
            machine: Some("m".into()),
            ..Default::default()
        };
        let (mut engine, jobs) = on_box(running);
        let pane = AgentPane::of("m/w1:p1");
        assert_eq!(pane.via(), Via::Machine);
        assert_eq!(engine.tell_agent_pane(&pane, &told("go on")), Ok(()));
        assert_eq!(fake::asked(&jobs), ["tell w1:p1: go on"]);
        // A machine not up takes nothing.
        let away = AgentPane::of("x/w1:p1");
        let refused = engine.tell_agent_pane(&away, &told("go on"));
        assert_eq!(refused, Err("another machine can't be reached".into()));
    }

    #[test]
    fn a_line_its_agent_there_never_got_says_why() {
        let (mut engine, _jobs) = on_box(starting(0));
        for (quit, then) in [(true, ""), (false, ": try again once it is back")] {
            let event = WorkEvent::NotTold {
                pane: "w1:p1".into(),
                why: "its agent has quit".into(),
                quit,
                told: Box::new(told("go on")),
            };
            engine.machine_work_event("m", event);
            let want = format!("The agent on box wasn't told: its agent has quit{then}");
            assert_eq!(said(&mut engine), [want]);
        }
    }
}
