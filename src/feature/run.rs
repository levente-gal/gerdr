//! A stage run's phase: what the run waits for, as one stored value
//! (ADR 0004). Only the transitions here change it: each says which phases
//! it goes from, and one asked of any other is ignored with a warning.

use serde::{Deserialize, Serialize};

use super::agents::{Blocked, StageRun, Stop};

/// What a stage run waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Its agent waits for the user to send the prompt, held in its tab
    /// once they picked its model.
    Prompt,
    /// Its agent works on the stage; `nudged` once it was told to write
    /// its file.
    Work { nudged: bool },
    /// Its file was found valid and its agent done: the gate waits for the
    /// user (Approve or Send back). Unix seconds.
    Gate { at: u64 },
    /// A Build agent stopped after a milestone, waiting for the user to let
    /// it go on.
    Milestone(Stop),
    /// A Build agent stopped because the plan doesn't hold: it wrote a
    /// `Blocked:` line in its build log.
    Blocked(Blocked),
}

impl Default for Phase {
    fn default() -> Self {
        Self::Work { nudged: false }
    }
}

impl Phase {
    /// At its gate since `at`, if there is one; else at work.
    #[cfg(test)]
    pub fn gate_if(at: Option<u64>) -> Self {
        at.map_or_else(Self::default, |at| Self::Gate { at })
    }

    /// Its name in a warning.
    fn name(&self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Work { .. } => "work",
            Self::Gate { .. } => "gate",
            Self::Milestone(_) => "milestone",
            Self::Blocked(_) => "blocked",
        }
    }
}

/// Whether a run's agent is there to reach, as the live pane lists say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    /// Its pane is there.
    Here,
    /// Its pane is closed, or it never had one.
    Gone,
    /// On its way up: sent to start on another machine and not answered yet,
    /// or waiting for the code graph.
    Starting,
    /// Its pane is on a machine that can't be reached now.
    Unreachable,
}

/// What `StageRun::next` is asked with besides the run: its agent's
/// presence and whether the stage's lock keeps its chat from going on. The
/// page and the press both read it in one place, `View::next_in` (ADR 0004).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextIn {
    pub agent: Agent,
    pub locked: bool,
}

impl Default for NextIn {
    fn default() -> Self {
        Self {
            agent: Agent::Gone,
            locked: false,
        }
    }
}

/// How long a start on another machine is waited for before its run is
/// told it didn't answer, and the code graph before an agent starts without
/// it, in seconds.
pub const START_WAIT: u64 = 120;

/// A start of a run's agent under way: sent to another machine and not
/// answered yet, or waiting for the feature's code graph (ADR 0044).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starting {
    /// The machine's name, as it was when the start was sent. Empty while it
    /// waits for the graph.
    pub on: String,
    /// When it was sent, or began to wait, unix seconds.
    pub since: u64,
    /// Its chat taken up again, not a new agent on its prompt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
    /// It waits for the code graph: nothing was sent anywhere yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub graph: bool,
}

impl Starting {
    /// A start waiting for the code graph since `since`.
    pub fn for_graph(since: u64) -> Self {
        Self {
            on: String::new(),
            since,
            resumed: false,
            graph: true,
        }
    }
}

/// What a run whose agent waits for the code graph says of itself.
pub const GRAPH_WAIT: &str = "starting \u{b7} updating the code graph";

/// What a stage's button offers for its run, and what pressing it does:
/// the page and the press both ask (ADR 0004).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Send the prompt its agent waits for.
    SendPrompt,
    /// Let a Build agent go on past its milestone.
    Continue,
    /// Read the file at its gate.
    OpenDoc,
    /// Read why a Build agent is blocked, in its build log.
    OpenBlocked,
    /// Show its agent's tab.
    Show,
    /// Go back to its agent's chat in a new tab.
    Resume,
    /// Start an agent: the held prompt's again, else a new one.
    Start,
    /// Nothing: its agent is on its way up.
    Starting,
    /// Nothing: its agent is on a machine that can't be reached now.
    Unreachable,
}

/// The flags a run was kept with before `Phase` (record version 3), read
/// once by `Feature::migrate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Flags {
    #[serde(default)]
    held: bool,
    #[serde(default)]
    nudged: bool,
    #[serde(default)]
    ready: Option<u64>,
    #[serde(default)]
    stop: Option<Stop>,
    #[serde(default)]
    blocked: Option<Blocked>,
}

impl Flags {
    /// The phase these flags meant. A prompt never sent comes first: its
    /// work hasn't started. A block outranks a milestone stop, as the plan
    /// no longer holds.
    pub fn phase(&self) -> Phase {
        if self.held {
            Phase::Prompt
        } else if let Some(blocked) = &self.blocked {
            Phase::Blocked(blocked.clone())
        } else if let Some(stop) = self.stop {
            Phase::Milestone(stop)
        } else if let Some(at) = self.ready {
            Phase::Gate { at }
        } else {
            Phase::Work {
                nudged: self.nudged,
            }
        }
    }
}

impl StageRun {
    /// What it waits for.
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Whether its prompt waits for the user to send it, held in its tab.
    /// Its work starts once it goes.
    pub fn unsent(&self) -> bool {
        self.phase == Phase::Prompt
    }

    /// When its gate opened, while it is there.
    pub fn ready(&self) -> Option<u64> {
        match self.phase {
            Phase::Gate { at } => Some(at),
            _ => None,
        }
    }

    /// The milestone it stopped after, while it waits there.
    pub fn stop(&self) -> Option<Stop> {
        match self.phase {
            Phase::Milestone(stop) => Some(stop),
            _ => None,
        }
    }

    /// Why it stopped short, while it is blocked.
    pub fn blocked(&self) -> Option<&Blocked> {
        match &self.phase {
            Phase::Blocked(blocked) => Some(blocked),
            _ => None,
        }
    }

    /// Whether it was told to write its file while at work.
    pub fn nudged(&self) -> bool {
        self.phase == (Phase::Work { nudged: true })
    }

    /// What `next` offers, given its agent's presence, whether the stage's
    /// lock stops its chat (`locked`), and whether its gate has a file to
    /// read (`doc`). A held prompt goes first, then what the user is waited
    /// on for, then the way to its agent.
    pub fn next(&self, agent: Agent, locked: bool, doc: bool) -> Next {
        match (&self.phase, agent) {
            (Phase::Prompt, Agent::Here) => Next::SendPrompt,
            (Phase::Milestone(_), _) => Next::Continue,
            (Phase::Blocked(_), _) => Next::OpenBlocked,
            (Phase::Gate { .. }, _) if doc => Next::OpenDoc,
            _ => self.to_agent(agent, locked).unwrap_or(Next::Start),
        }
    }

    /// The way to its agent: its tab, its held prompt's tab opened again,
    /// or its chat resumed. None when only a new agent would do.
    pub fn to_agent(&self, agent: Agent, locked: bool) -> Option<Next> {
        match agent {
            Agent::Here => Some(Next::Show),
            Agent::Starting => Some(Next::Starting),
            Agent::Unreachable => Some(Next::Unreachable),
            Agent::Gone if self.unsent() => Some(Next::Start),
            Agent::Gone if self.resumes() && !locked => Some(Next::Resume),
            Agent::Gone => None,
        }
    }

    /// Its agent was sent to start on machine `on` at `since`.
    pub fn start_sent(&mut self, on: String, since: u64, resumed: bool) {
        self.starting = Some(Starting {
            on,
            since,
            resumed,
            graph: false,
        });
    }

    /// Since when its start waits for the code graph, if it does.
    pub fn awaits_graph(&self) -> Option<u64> {
        (self.starting.as_ref())
            .filter(|s| s.graph)
            .map(|s| s.since)
    }

    /// The machine answered its start; whether it was waited for.
    pub fn start_answered(&mut self) -> bool {
        self.starting.take().is_some()
    }

    /// Its start on another machine won't come (its link went, or it
    /// didn't answer in `START_WAIT`): a new agent's prompt waits to be sent
    /// again, by Start agent. A chat taken up again stays where it was.
    pub fn start_lost(&mut self) {
        let Some(start) = self.starting.take() else {
            return;
        };
        if !start.resumed && matches!(self.phase, Phase::Prompt | Phase::Work { .. }) {
            self.phase = Phase::Prompt;
            self.pane = None;
        }
    }

    /// Whether its start on another machine went unanswered past
    /// `START_WAIT` at `now`.
    pub fn start_overdue(&self, now: u64) -> bool {
        (self.starting.as_ref())
            .is_some_and(|s| !s.graph && now.saturating_sub(s.since) >= START_WAIT)
    }

    /// Bring a run read from a version 3 record to its phase.
    pub(super) fn migrate(&mut self) {
        self.phase = std::mem::take(&mut self.old_flags).phase();
    }

    /// The phase goes to `to` when it is one `from` allows; whether it went.
    fn go(&mut self, why: &str, from: impl Fn(&Phase) -> bool, to: Phase) -> bool {
        if from(&self.phase) {
            self.phase = to;
            return true;
        }
        tracing::warn!(
            "stage run {}: {why} asked at {}, ignored",
            self.n,
            self.phase.name()
        );
        debug_assert!(false, "stage run: {why} asked at {}", self.phase.name());
        false
    }

    /// Its prompt went, by the user or by gerdr: it is at work.
    pub fn sent(&mut self) -> bool {
        self.go("send", |p| *p == Phase::Prompt, Phase::default())
    }

    /// It was told to write its file.
    pub fn nudge(&mut self) -> bool {
        let at_work = |p: &Phase| matches!(p, Phase::Work { .. });
        self.go("nudge", at_work, Phase::Work { nudged: true })
    }

    /// A fresh agent took the run on with its prompt (a tab opened again,
    /// a start on another machine): at work, owed a nudge again. A run past
    /// its work keeps its phase.
    pub fn took_prompt(&mut self) {
        if matches!(self.phase, Phase::Prompt | Phase::Work { .. }) {
            self.phase = Phase::default();
        }
    }

    /// A new agent or a new file for it to write: at work, it may be
    /// nudged again. Any other phase stays.
    pub fn nudge_owed(&mut self) {
        if matches!(self.phase, Phase::Work { .. }) {
            self.phase = Phase::default();
        }
    }

    /// Its file was found valid and its agent done at `at`: the gate waits.
    /// Build's last milestone ends a stop or a block too.
    pub fn at_gate(&mut self, at: u64) -> bool {
        let from = |p: &Phase| {
            matches!(
                p,
                Phase::Work { .. } | Phase::Gate { .. } | Phase::Milestone(_) | Phase::Blocked(_)
            )
        };
        self.go("gate", from, Phase::Gate { at })
    }

    /// A Build agent stopped after a milestone: after a block too, as it
    /// was let go on in its tab.
    pub fn milestone(&mut self, stop: Stop) -> bool {
        let from = |p: &Phase| {
            matches!(
                p,
                Phase::Work { .. } | Phase::Milestone(_) | Phase::Blocked(_)
            )
        };
        self.go("milestone", from, Phase::Milestone(stop))
    }

    /// A Build agent stopped because the plan doesn't hold.
    pub fn block(&mut self, blocked: Blocked) -> bool {
        let from = |p: &Phase| {
            matches!(
                p,
                Phase::Work { .. } | Phase::Milestone(_) | Phase::Blocked(_)
            )
        };
        self.go("block", from, Phase::Blocked(blocked))
    }

    /// The user let it go on, from a milestone, a block or its gate (sent
    /// back, or Build again): it is at work again.
    pub fn go_on(&mut self) -> bool {
        let from = |p: &Phase| {
            matches!(
                p,
                Phase::Milestone(_) | Phase::Blocked(_) | Phase::Gate { .. }
            )
        };
        self.go("go on", from, Phase::default())
    }

    /// A Build agent was told to go on past a milestone: from its stop, or
    /// at work still when gerdr lets it go on before a stop is recorded. It
    /// may be nudged again.
    pub fn went_on(&mut self) {
        if matches!(self.phase, Phase::Work { .. } | Phase::Milestone(_)) {
            self.phase = Phase::default();
        } else {
            self.go_on();
        }
    }

    /// Seen as through at `at` without its gate opening: a run whose stage
    /// is done by other means (a fix round's agent, a plan being decided).
    /// Any phase may end so.
    pub fn settle(&mut self, at: u64) {
        self.phase = Phase::Gate { at };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(phase: Phase) -> StageRun {
        StageRun {
            n: 1,
            phase,
            ..StageRun::default()
        }
    }

    #[test]
    fn old_flags_map_to_one_phase() {
        let held = Flags {
            held: true,
            ready: Some(5),
            ..Flags::default()
        };
        assert_eq!(held.phase(), Phase::Prompt);
        let stop = Stop {
            done: 1,
            total: 3,
            at: 4,
        };
        let blocked = Blocked {
            why: "no".into(),
            at: 6,
        };
        let both = Flags {
            stop: Some(stop),
            blocked: Some(blocked.clone()),
            ..Flags::default()
        };
        assert_eq!(both.phase(), Phase::Blocked(blocked));
        let stopped = Flags {
            stop: Some(stop),
            ready: Some(5),
            ..Flags::default()
        };
        assert_eq!(stopped.phase(), Phase::Milestone(stop));
        assert_eq!(
            Flags {
                ready: Some(5),
                ..Flags::default()
            }
            .phase(),
            Phase::Gate { at: 5 }
        );
        let nudged = Flags {
            nudged: true,
            ..Flags::default()
        };
        assert_eq!(nudged.phase(), Phase::Work { nudged: true });
    }

    #[test]
    fn a_version_3_run_reads_its_flags() {
        let json = r#"{"n":2,"agent":"a","command":"c","prompt":"p","template":"t",
            "started":1,"ready":9,"nudged":true}"#;
        let mut read: StageRun = serde_json::from_str(json).unwrap();
        read.migrate();
        assert_eq!(read.phase, Phase::Gate { at: 9 });
        let saved = serde_json::to_string(&read).unwrap();
        assert!(saved.contains(r#""phase":{"gate":{"at":9}}"#), "{saved}");
        assert!(!saved.contains("ready"), "{saved}");
    }

    #[test]
    fn transitions_go_from_their_phases_only() {
        let mut r = run(Phase::Prompt);
        assert!(r.sent());
        assert!(r.nudge());
        assert!(r.nudged());
        assert!(r.at_gate(3));
        assert_eq!(r.ready(), Some(3));
        assert!(r.go_on());
        assert_eq!(r.phase, Phase::default());
        // Let go on by gerdr before a stop was recorded: no warning.
        r.phase = Phase::Work { nudged: true };
        r.went_on();
        assert_eq!(r.phase, Phase::default());
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "send asked at gate"))]
    fn an_illegal_transition_is_ignored() {
        let mut r = run(Phase::Gate { at: 1 });
        assert!(!r.sent());
        assert_eq!(r.phase, Phase::Gate { at: 1 });
    }

    #[test]
    fn next_from_every_phase_and_presence() {
        let stop = Stop {
            done: 1,
            total: 2,
            at: 3,
        };
        let blocked = Blocked {
            why: "no".into(),
            at: 4,
        };
        let phases = [
            Phase::Prompt,
            Phase::default(),
            Phase::Gate { at: 5 },
            Phase::Milestone(stop),
            Phase::Blocked(blocked),
        ];
        use Next::{Continue, OpenBlocked, OpenDoc, Resume, SendPrompt, Show, Start};
        // Per phase: Here, Gone, Gone with a chat, Gone with a chat locked.
        let want = [
            [SendPrompt, Start, Start, Start],
            [Show, Start, Resume, Start],
            [OpenDoc, OpenDoc, OpenDoc, OpenDoc],
            [Continue, Continue, Continue, Continue],
            [OpenBlocked, OpenBlocked, OpenBlocked, OpenBlocked],
        ];
        for (phase, want) in phases.clone().into_iter().zip(want) {
            let mut r = run(phase.clone());
            let got = [
                r.next(Agent::Here, false, true),
                r.next(Agent::Gone, false, true),
                {
                    r.base = "claude".into();
                    r.next(Agent::Gone, false, true)
                },
                r.next(Agent::Gone, true, true),
            ];
            assert_eq!(got, want, "{phase:?}");
        }
        // On its way up elsewhere, only what waits on the user is offered.
        let starting = phases
            .clone()
            .map(|p| run(p).next(Agent::Starting, false, true));
        let starts = Next::Starting;
        assert_eq!(starting, [starts, starts, OpenDoc, Continue, OpenBlocked]);
        let mut lost = run(Phase::default());
        lost.start_sent("m".into(), 10, false);
        assert!(!lost.start_overdue(10 + START_WAIT - 1));
        assert!(lost.start_overdue(10 + START_WAIT));
        // One waiting for the code graph was sent nowhere.
        let waits = StageRun {
            starting: Some(Starting::for_graph(10)),
            ..StageRun::default()
        };
        assert!(!waits.start_overdue(10 + START_WAIT));
        assert_eq!(
            (waits.awaits_graph(), lost.awaits_graph()),
            (Some(10), None)
        );
        lost.start_lost();
        assert_eq!(
            (lost.phase.clone(), lost.starting.clone()),
            (Phase::Prompt, None)
        );
        let mut resumed = run(Phase::Gate { at: 1 });
        resumed.start_sent("m".into(), 10, true);
        resumed.start_lost();
        assert_eq!(resumed.phase, Phase::Gate { at: 1 });
        // Out of reach, only what needs no agent is offered.
        let away = phases
            .clone()
            .map(|p| run(p).next(Agent::Unreachable, false, true));
        let none = Next::Unreachable;
        assert_eq!(away, [none, none, OpenDoc, Continue, OpenBlocked]);
        // Build's gate has no file: the way to its agent instead.
        let r = run(Phase::Gate { at: 5 });
        assert_eq!(r.next(Agent::Here, false, false), Show);
        assert_eq!(r.to_agent(Agent::Gone, false), None);
    }

    #[test]
    fn every_phase_change_goes_through_a_transition() {
        use std::path::Path;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        let mut dirs = vec![root.join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let rel = crate::sys::fs::slashed(path.strip_prefix(root).unwrap());
                // Each a phase of something else.
                const OTHERS: [&str; 1] = ["src/panes/control.rs"];
                if path.extension().is_none_or(|e| e != "rs")
                    || rel == "src/feature/run.rs"
                    || OTHERS.contains(&rel.as_str())
                    || rel.starts_with("src/features/tests")
                {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                for (n, line) in code.lines().enumerate() {
                    let set = line.contains(".phase =");
                    if set || line.contains(".old_flags") {
                        found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "a run's phase set outside feature::run:\n{}",
            found.join("\n")
        );
    }
}
