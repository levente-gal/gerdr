//! The agent driver (ADR 0010): the one module that acts on an agent's
//! pane. Every action runs the same checks first: what it was given, then
//! the agent, then one guard (the agent in front, not its shell; not
//! paused; no side question answering; not waiting on an answer, but for
//! an action that answers it). The desktop chat and the phone each hold a
//! driver on their own pane I/O (`Pane`).

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use super::{
    menu::{self, ChoiceKind},
    mode, model, pick,
};
use crate::{
    agents::integrations::{self, caps},
    ai_work::AgentKind,
    panes::{
        herdr::{self, AgentInfo, AgentStatus, Herdr, ProcessInfo},
        prepare::{self, Step},
        scrollback::parse_ansi,
    },
};

/// How often the driver looks at a pane it waits on.
const POLL: Duration = Duration::from_millis(150);
/// How many looks before it gives up: 5 s.
const POLLS: u32 = 34;
/// How long after typing a line to an agent to press Enter. Any gap did on
/// Cursor when probed; this one leaves room for a busy machine.
const ENTER_AFTER: Duration = Duration::from_millis(50);
/// How long after a line typed to an agent to look whether it took it. Each
/// Enter pressed again doubles this: an agent can stay busy a good while.
const LINE_CHECK: Duration = Duration::from_secs(2);
/// How many times Enter is pressed again before the caller is told.
const LINE_TRIES: u32 = 6;
/// The longest model id taken: it goes on the agent's command line.
const ID_MAX: usize = 100;
/// How many rows at the screen's end are read for the agent's input box
/// and the menu it may show.
const SCREEN_ROWS: usize = 60;

/// Pane I/O: what the driver asks of and sends to a pane. `Herdr` is one
/// adapter; the tests' fake, which steps through screens, is the other.
pub(crate) trait Pane {
    /// The agent herdr sees in `pane`, if any.
    fn agent(&mut self, pane: &str) -> Result<Option<AgentInfo>, String>;
    /// What runs in `pane`.
    fn process(&mut self, pane: &str) -> Result<ProcessInfo, String>;
    /// The last `rows` rows of `pane`'s screen, with their colours.
    fn screen(&mut self, pane: &str, rows: usize) -> Result<String, String>;
    /// Press `keys` in `pane`, as herdr names them.
    fn keys(&mut self, pane: &str, keys: &[&str]) -> Result<(), String>;
    /// Paste `text` into `pane`: its line breaks don't send it.
    fn paste(&mut self, pane: &str, text: &str) -> Result<(), String>;
    /// Wait `time` before the next look or key.
    fn wait(&mut self, time: Duration);
}

impl Pane for Herdr {
    fn agent(&mut self, pane: &str) -> Result<Option<AgentInfo>, String> {
        Ok(self.agent_list()?.into_iter().find(|a| a.pane_id == pane))
    }

    fn process(&mut self, pane: &str) -> Result<ProcessInfo, String> {
        self.process_info(pane)
    }

    fn screen(&mut self, pane: &str, rows: usize) -> Result<String, String> {
        self.pane_screen_styled(pane, rows)
    }

    fn keys(&mut self, pane: &str, keys: &[&str]) -> Result<(), String> {
        self.send_keys(pane, keys)
    }

    fn paste(&mut self, pane: &str, text: &str) -> Result<(), String> {
        self.send_input(pane, text)
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// What only the caller knows of the agent: `None` when it can't tell (the
/// phone, gerdr's state being in gerdr).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Its pane tree is stopped (`agents::pause`).
    pub paused: Option<bool>,
    /// It is answering a side question (`chat::btw`): its panel would take
    /// the keys.
    pub aside: Option<bool>,
}

/// An action on an agent's pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Type a line, then Enter apart from it; on a plan menu, after leaving
    /// it to keep planning.
    Line(String),
    /// Switch its mode to `want`: a press of its mode key at a time till
    /// its screen shows it (`mode::switch`); `was` is the mode last seen,
    /// for a screen that doesn't say.
    Mode { want: String, was: Option<String> },
    /// Switch its model to `id`, one word: its `/model` line typed.
    Model(String),
    /// Set its effort to `level`, one it offers: its `/effort` line typed.
    Effort(String),
}

/// What an action did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Done {
    Sent,
}

/// Why an action was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The guard: the agent can't take it now.
    Guard,
    /// What it was given is wrong.
    Input,
    /// The agent there can't do it, or no agent runs there.
    Unsupported,
    /// herdr failed or didn't answer.
    Herdr,
    /// A menu the action needs didn't show, or didn't close.
    NoMenu,
}

/// An action refused, with its words whole, as the user reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub why: Why,
    pub said: String,
}

impl Refusal {
    fn new(why: Why, said: impl Into<String>) -> Self {
        Self {
            why,
            said: said.into(),
        }
    }

    /// Its HTTP status, for the phone.
    pub(crate) fn status(&self) -> u16 {
        match self.why {
            Why::Guard => 409,
            Why::Input => 400,
            Why::Unsupported => 404,
            Why::Herdr => 502,
            Why::NoMenu => 504,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

fn herdr_failed(err: String) -> Refusal {
    Refusal::new(Why::Herdr, err)
}

/// A line typed to an agent, not seen taken yet.
#[derive(Clone, Debug)]
struct SentLine {
    text: String,
    /// When to look next.
    next: Instant,
    /// How many times Enter was pressed again.
    tries: u32,
}

/// The agent driver over pane I/O `P`. It holds the lines it typed until
/// each is seen taken: whoever holds it calls `tick` often.
pub(crate) struct Driver<P> {
    io: P,
    lines: HashMap<String, SentLine>,
}

impl<P: Pane> Driver<P> {
    pub(crate) fn new(io: P) -> Self {
        Self {
            io,
            lines: HashMap::new(),
        }
    }

    /// Do `act` on the agent in pane `pane`, if the checks let it. Blocks
    /// while it waits on the pane: 5 s at most for a menu.
    pub(crate) fn act(&mut self, pane: &str, facts: Facts, act: Act) -> Result<Done, Refusal> {
        given(&act)?;
        let agent = self.io.agent(pane).map_err(herdr_failed)?;
        let kind = agent.as_ref().and_then(super::source::kind);
        let can = |does: fn(AgentKind) -> bool, what: &str| {
            let no = || {
                Refusal::new(
                    Why::Unsupported,
                    format!("no agent whose {what} runs there"),
                )
            };
            kind.filter(|k| does(*k)).ok_or_else(no)
        };
        let line = match &act {
            Act::Line(line) => Some(line.clone()),
            Act::Mode { .. } => {
                can(|k| caps(k).modes, "mode gerdr can switch")?;
                None
            }
            Act::Model(id) => {
                can(|k| caps(k).model.typed(), "model gerdr can switch")?;
                Some(model::line(id))
            }
            Act::Effort(level) => {
                let kind = can(|k| caps(k).effort.typed(), "effort gerdr can set")?;
                if !integrations::of(kind).efforts().contains(&level.as_str()) {
                    return Err(Refusal::new(Why::Input, "not an effort the agent offers"));
                }
                Some(pick::effort_line(level))
            }
        };
        self.guard(pane, facts, agent.as_ref(), &act)?;
        match (act, line, kind) {
            (_, Some(line), _) => self.line(pane, &line),
            (Act::Mode { want, was }, None, Some(kind)) => self.mode(pane, kind, &want, was),
            _ => Err(Refusal::new(Why::Unsupported, "no agent runs there")),
        }
    }

    /// Switch the agent of `kind` in pane `pane` to mode `want`.
    fn mode(
        &mut self,
        pane: &str,
        kind: AgentKind,
        want: &str,
        was: Option<String>,
    ) -> Result<Done, Refusal> {
        let mut agent = Moded {
            io: &mut self.io,
            pane,
            kind,
        };
        let n = mode::modes(kind).len();
        mode::switch(&mut agent, n, was.as_deref(), want, POLL)
            .map(|()| Done::Sent)
            .map_err(|why| Refusal::new(Why::NoMenu, why))
    }

    /// The one guard before every action.
    fn guard(
        &mut self,
        pane: &str,
        facts: Facts,
        agent: Option<&AgentInfo>,
        act: &Act,
    ) -> Result<(), Refusal> {
        let info = self.io.process(pane);
        match prepare::step(&info) {
            Step::Busy => {}
            Step::Drop => {
                return Err(match info {
                    Err(err) => {
                        herdr_failed(format!("herdr didn't say what runs in the pane: {err}"))
                    }
                    Ok(_) => Refusal::new(Why::Guard, "its pane is gone"),
                });
            }
            Step::Wait | Step::Send => {
                return Err(Refusal::new(
                    Why::Guard,
                    "its pane's shell is in front, not the agent",
                ));
            }
        }
        if facts.paused == Some(true) {
            return Err(Refusal::new(
                Why::Guard,
                "the agent is paused; resume it first",
            ));
        }
        if facts.aside == Some(true) {
            return Err(Refusal::new(
                Why::Guard,
                "its agent is still answering a side question",
            ));
        }
        if agent.is_some_and(|a| a.agent_status == AgentStatus::Blocked) && !self.answers(pane, act)
        {
            return Err(Refusal::new(
                Why::Guard,
                "the agent waits on an answer: answer it first",
            ));
        }
        Ok(())
    }

    /// Whether `act` answers what the agent in pane `pane` waits on: a line
    /// to a plan menu, which it leaves, or to a menu's free-answer row.
    fn answers(&mut self, pane: &str, act: &Act) -> bool {
        if !matches!(act, Act::Line(_)) {
            return false;
        }
        let Ok(screen) = self.io.screen(pane, SCREEN_ROWS) else {
            return false;
        };
        let rows = parse_ansi(&screen);
        let free =
            menu::menu(&rows).is_some_and(|m| m.choices.iter().any(|c| c.kind == ChoiceKind::Free));
        free || herdr::plan_menu_key(&plain(&rows)).is_some()
    }

    /// Type `line`, then Enter apart from it: Cursor (2026.11.05, probed)
    /// keeps text and Enter that come together in its input box and runs
    /// nothing. Line breaks in `line` don't send it: herdr pastes it to an
    /// agent that turned paste mode on, as all do.
    fn line(&mut self, pane: &str, line: &str) -> Result<Done, Refusal> {
        self.leave_plan_menu(pane)?;
        self.io.paste(pane, line).map_err(herdr_failed)?;
        self.io.wait(ENTER_AFTER);
        self.io.keys(pane, &["Enter"]).map_err(herdr_failed)?;
        let next = Instant::now() + LINE_CHECK;
        let text = line.to_owned();
        self.lines.insert(
            pane.to_owned(),
            SentLine {
                text,
                next,
                tries: 0,
            },
        );
        Ok(Done::Sent)
    }

    /// Leave the plan menu pane `pane` shows, if any, by its choice to keep
    /// planning: a line typed then goes to the agent as how to change the
    /// plan, where on the menu its Enter would build the plan as is. Gives
    /// up before anything is typed into a menu that stays.
    fn leave_plan_menu(&mut self, pane: &str) -> Result<(), Refusal> {
        // Unread, the line goes as before: sending it says what is wrong.
        let Some(key) = self.plan_menu_key(pane).ok().flatten() else {
            return Ok(());
        };
        // As a key: Cursor's menu doesn't take a `p` typed as text (probed).
        self.io.keys(pane, &[key]).map_err(herdr_failed)?;
        for _ in 0..POLLS {
            self.io.wait(POLL);
            if self.plan_menu_key(pane).map_err(herdr_failed)?.is_none() {
                return Ok(());
            }
        }
        Err(Refusal::new(
            Why::NoMenu,
            "the agent's plan menu didn't close",
        ))
    }

    fn plan_menu_key(&mut self, pane: &str) -> Result<Option<&'static str>, String> {
        let rows = parse_ansi(&self.io.screen(pane, SCREEN_ROWS)?);
        Ok(herdr::plan_menu_key(&plain(&rows)))
    }

    /// The panes with a line not seen taken yet.
    pub(crate) fn watched(&self) -> Vec<String> {
        self.lines.keys().cloned().collect()
    }

    /// Look at the lines typed that are due at `now`, pressing Enter again
    /// on one still in its input box. An agent at work or asking took its
    /// line, and an Enter could answer it; a `paused` one takes it once it
    /// goes on. The panes whose agent ignored every Enter.
    pub(crate) fn tick(&mut self, now: Instant, paused: impl Fn(&str) -> bool) -> Vec<String> {
        let mut gave_up = Vec::new();
        for pane in self.watched() {
            let at_work = paused(&pane)
                || matches!(
                    self.io.agent(&pane),
                    Ok(Some(AgentInfo {
                        agent_status: AgentStatus::Working | AgentStatus::Blocked,
                        ..
                    }))
                );
            let due = self.lines.get(&pane).is_some_and(|l| l.next <= now);
            if !at_work && !due {
                continue;
            }
            match self.check_line(&pane, at_work, now) {
                Check::Taken => {
                    self.lines.remove(&pane);
                }
                Check::Pressed => {}
                Check::GaveUp => {
                    self.lines.remove(&pane);
                    gave_up.push(pane);
                }
            }
        }
        gave_up
    }

    fn check_line(&mut self, pane: &str, at_work: bool, now: Instant) -> Check {
        let Some(line) = self.lines.get(pane).cloned() else {
            return Check::Taken;
        };
        if at_work {
            return Check::Taken;
        }
        // A pane gone or unread has no box to press Enter in.
        let screen = match self.io.screen(pane, SCREEN_ROWS) {
            Ok(screen) => plain(&parse_ansi(&screen)),
            Err(err) => {
                tracing::debug!("reading pane {pane} for its line: {err}");
                return Check::Taken;
            }
        };
        if !herdr::line_left_in_box(&screen, &line.text) {
            return Check::Taken;
        }
        if line.tries >= LINE_TRIES {
            return Check::GaveUp;
        }
        if let Err(err) = self.io.keys(pane, &["Enter"]) {
            tracing::warn!("pressing Enter again in pane {pane}: {err}");
            return Check::Taken;
        }
        tracing::info!(
            "pane {pane} still held its line: Enter again ({})",
            line.tries + 1
        );
        if let Some(line) = self.lines.get_mut(pane) {
            line.tries += 1;
            line.next = now + LINE_CHECK * 2u32.pow(line.tries);
        }
        Check::Pressed
    }
}

/// Whether what `act` was given can go at all, before the agent is asked:
/// `act` asks it first too.
pub(crate) fn given(act: &Act) -> Result<(), Refusal> {
    let wrong = |said: &str| Err(Refusal::new(Why::Input, said));
    match act {
        Act::Line(line) if line.trim().is_empty() => wrong("there is nothing to send"),
        // One word: it goes on the agent's command line as typed.
        Act::Model(id) if id.len() > ID_MAX || id.split_whitespace().count() != 1 => {
            wrong("not a model's id")
        }
        _ => Ok(()),
    }
}

/// The agent of `kind` in pane `pane`, its mode switched through pane I/O.
struct Moded<'a, P> {
    io: &'a mut P,
    pane: &'a str,
    kind: AgentKind,
}

impl<P: Pane> mode::Switched for Moded<'_, P> {
    fn shown(&mut self) -> Result<Option<String>, String> {
        Ok(mode::shown_in(
            self.kind,
            &self.io.screen(self.pane, SCREEN_ROWS)?,
        ))
    }

    fn press(&mut self) -> Result<(), String> {
        self.io.keys(self.pane, &[mode::NEXT_KEY])
    }

    fn wait(&mut self, time: Duration) {
        self.io.wait(time);
    }
}

/// What became of a line typed to an agent, looked at once it was due.
enum Check {
    /// It is out of the input box: nothing more to do.
    Taken,
    /// It still sits there, and Enter was pressed again.
    Pressed,
    /// It still sits there after every try: the user has to look.
    GaveUp,
}

/// The text of screen `rows`, a line each.
fn plain<S>(rows: &[(String, S)]) -> String {
    let lines: Vec<&str> = rows.iter().map(|(text, _)| text.as_str()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::panes::herdr::Process;

    /// A pane that shows `screens` in turn, the next on each wait, and
    /// keeps what was sent to it.
    struct Fake {
        status: Option<&'static str>,
        front: &'static str,
        screens: Vec<String>,
        at: usize,
        sent: Vec<String>,
    }

    impl Fake {
        fn new(status: &'static str, screens: &[&str]) -> Self {
            Self {
                status: Some(status),
                front: "claude",
                screens: screens.iter().map(|s| (*s).to_owned()).collect(),
                at: 0,
                sent: Vec::new(),
            }
        }
    }

    impl Pane for Fake {
        fn agent(&mut self, pane: &str) -> Result<Option<AgentInfo>, String> {
            let Some(status) = self.status else {
                return Ok(None);
            };
            let info = json!({"pane_id": pane, "terminal_id": "t", "workspace_id": "w",
                "tab_id": "b", "agent": "claude", "display_agent": "Claude", "name": null,
                "agent_status": status, "agent_session": null, "cwd": null,
                "foreground_cwd": null, "title": null, "terminal_title": null,
                "terminal_title_stripped": null});
            serde_json::from_value(info)
                .map(Some)
                .map_err(|e| e.to_string())
        }

        fn process(&mut self, _: &str) -> Result<ProcessInfo, String> {
            let process = |pid, name: &str| Process {
                pid,
                name: name.to_owned(),
                argv: vec![name.to_owned()],
                cmdline: name.to_owned(),
                cwd: None,
            };
            let front = match self.front {
                "zsh" => 1,
                _ => 2,
            };
            Ok(ProcessInfo {
                shell_pid: Some(1),
                foreground_process_group_id: Some(front),
                foreground_processes: vec![process(front, self.front)],
            })
        }

        fn screen(&mut self, _: &str, _: usize) -> Result<String, String> {
            Ok(self.screens.get(self.at).cloned().unwrap_or_default())
        }

        fn keys(&mut self, _: &str, keys: &[&str]) -> Result<(), String> {
            self.sent.push(format!("keys {}", keys.join(" ")));
            Ok(())
        }

        fn paste(&mut self, _: &str, text: &str) -> Result<(), String> {
            self.sent.push(format!("paste {text}"));
            Ok(())
        }

        fn wait(&mut self, _: Duration) {
            self.at = (self.at + 1).min(self.screens.len().saturating_sub(1));
        }
    }

    /// Codex 0.171's plan menu, as it drew it.
    const CODEX_PLAN: &str = "  Implement this plan?\n\n\n\u{203a} 1. Yes, implement this plan\n\
        \x20 2. Yes, clear context and implement\n\
        \x20 3. No, stay in Plan mode\n\n  enter select \u{b7} esc back\n";

    fn line(text: &str) -> Act {
        Act::Line(text.to_owned())
    }

    #[test]
    fn a_model_or_effort_is_its_line_typed() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        let model = Act::Model("opus".into());
        assert_eq!(driver.act("p", Facts::default(), model), Ok(Done::Sent));
        let effort = Act::Effort("high".into());
        assert_eq!(driver.act("p", Facts::default(), effort), Ok(Done::Sent));
        let typed = [
            "paste /model opus",
            "keys Enter",
            "paste /effort high",
            "keys Enter",
        ];
        assert_eq!(driver.io.sent, typed);
    }

    #[test]
    fn a_wrong_model_or_effort_never_reaches_the_agent() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        for act in [
            Act::Model("opus; rm".into()),
            Act::Model("x".repeat(ID_MAX + 1)),
            Act::Effort("huge".into()),
        ] {
            let refused = driver.act("p", Facts::default(), act).unwrap_err();
            assert_eq!(refused.status(), 400);
        }
        let mut fake = Fake::new("idle", &["> \n"]);
        fake.status = None;
        let mut driver = Driver::new(fake);
        let refused = driver.act("p", Facts::default(), Act::Effort("high".into()));
        assert_eq!(refused.unwrap_err().status(), 404);
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn a_mode_is_stepped_to_till_the_screen_shows_it() {
        let manual = "> \n  \u{23f5} manual mode on\n";
        let edits = "> \n  \u{23f5}\u{23f5} accept edits on\n";
        let plan = "> \n  \u{23f8} plan mode on\n";
        let screens = [manual, manual, edits, edits, plan];
        let mut driver = Driver::new(Fake::new("idle", &screens));
        let act = Act::Mode {
            want: "Plan".into(),
            was: None,
        };
        assert_eq!(driver.act("p", Facts::default(), act), Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["keys shift+tab", "keys shift+tab"]);
    }

    #[test]
    fn a_mode_key_never_answers_a_menu() {
        let mut driver = Driver::new(Fake::new("blocked", &["\u{276f} 1. Yes\n  2. No\n"]));
        let act = Act::Mode {
            want: "Plan".into(),
            was: None,
        };
        assert_eq!(
            driver.act("p", Facts::default(), act).unwrap_err().status(),
            409
        );
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn a_line_is_typed_then_its_enter_apart() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        assert_eq!(
            driver.act("p", Facts::default(), line("hi")),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent, ["paste hi", "keys Enter"]);
        assert!(driver.lines.contains_key("p"));
    }

    #[test]
    fn a_line_never_goes_to_the_shell_in_front() {
        let mut fake = Fake::new("idle", &["$ \n"]);
        fake.front = "zsh";
        let mut driver = Driver::new(fake);
        let refused = driver.act("p", Facts::default(), line("rm -rf x"));
        assert_eq!(refused.map_err(|r| r.why), Err(Why::Guard));
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn the_guard_heeds_what_the_caller_knows() {
        let mut driver = Driver::new(Fake::new("idle", &[""]));
        let paused = Facts {
            paused: Some(true),
            aside: None,
        };
        let aside = Facts {
            paused: Some(false),
            aside: Some(true),
        };
        for facts in [paused, aside] {
            let refused = driver.act("p", facts, line("hi")).unwrap_err();
            assert_eq!((refused.why, refused.status()), (Why::Guard, 409));
        }
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn an_empty_line_is_no_input() {
        let mut driver = Driver::new(Fake::new("idle", &[""]));
        let refused = driver.act("p", Facts::default(), line("  \n")).unwrap_err();
        assert_eq!(refused.status(), 400);
    }

    #[test]
    fn a_line_to_an_agent_waiting_on_an_approval_is_refused() {
        let approval = "Do you want to make this edit?\n\
                        \u{276f} 1. Yes\n  2. No\n";
        let mut driver = Driver::new(Fake::new("blocked", &[approval]));
        let refused = driver
            .act("p", Facts::default(), line("go on"))
            .unwrap_err();
        assert_eq!(refused.why, Why::Guard);
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn a_line_answers_a_menu_with_a_free_answer_row() {
        let question = "Which one?\n\
                        \u{276f} 1. Switcher\n  2. Keys\n  3. Type something.\n\
                        \u{2500}\u{2500}\u{2500}\u{2500}\n  4. Chat about this\n";
        let mut driver = Driver::new(Fake::new("blocked", &[question]));
        assert_eq!(
            driver.act("p", Facts::default(), line("both")),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent, ["paste both", "keys Enter"]);
    }

    #[test]
    fn a_plan_menu_is_left_before_the_line() {
        let plan = CODEX_PLAN;
        let mut driver = Driver::new(Fake::new("blocked", &[plan, plan, "> \n"]));
        assert_eq!(
            driver.act("p", Facts::default(), line("smaller")),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent, ["keys esc", "paste smaller", "keys Enter"]);
    }

    #[test]
    fn a_plan_menu_that_stays_gets_no_line() {
        let plan = CODEX_PLAN;
        let mut driver = Driver::new(Fake::new("idle", &[plan]));
        let refused = driver
            .act("p", Facts::default(), line("smaller"))
            .unwrap_err();
        assert_eq!(refused.status(), 504);
        assert_eq!(driver.io.sent.len(), 1, "only the key that leaves it");
    }

    #[test]
    fn a_line_left_in_its_box_gets_enter_again_then_is_given_up() {
        let mut driver = Driver::new(Fake::new("idle", &["> make the fixes\n"]));
        driver
            .act("p", Facts::default(), line("make the fixes"))
            .unwrap();
        let mut at = Instant::now();
        for _ in 0..LINE_TRIES {
            at += LINE_CHECK * 64;
            assert!(driver.tick(at, |_| false).is_empty());
        }
        at += LINE_CHECK * 128;
        assert_eq!(driver.tick(at, |_| false), ["p"]);
        let enters = driver.io.sent.iter().filter(|s| *s == "keys Enter").count();
        assert_eq!(enters, 1 + LINE_TRIES as usize);
        assert!(!driver.lines.contains_key("p"));
    }

    #[test]
    fn a_line_taken_or_paused_is_let_go() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        driver.act("p", Facts::default(), line("hi")).unwrap();
        assert!(driver.tick(Instant::now(), |_| false).is_empty());
        assert!(driver.lines.contains_key("p"), "not due yet");
        assert!(
            driver
                .tick(Instant::now() + LINE_CHECK, |_| false)
                .is_empty()
        );
        assert!(!driver.lines.contains_key("p"), "out of its box");
        driver.act("p", Facts::default(), line("hi")).unwrap();
        assert!(driver.tick(Instant::now(), |_| true).is_empty());
        assert!(!driver.lines.contains_key("p"));
    }
}
