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
    commands,
    menu::{self, ChoiceKind},
    mode, model, model_menu,
    offers::{self, Offers, Said},
    pick,
};
use crate::{
    agents::integrations::{self, ModelSwitch, caps},
    ai_work::AgentKind,
    chrome::WaitKey,
    panes::{
        herdr::{AgentInfo, AgentStatus, Herdr, ProcessInfo},
        prepare::{self, Step},
        scrollback::parse_ansi,
    },
};

use super::screen::Screen;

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
/// How many rows of a draft the agent's input box is cleared of before a
/// side question: Claude clears a wrapped line one screen row at a time.
const CLEAR_ROUNDS: usize = 30;
/// How many times Enter is pressed again before the caller is told.
const LINE_TRIES: u32 = 6;
/// The longest model id taken: it goes on the agent's command line.
const ID_MAX: usize = 100;
/// The most letters typed into, or taken back from, a menu's search at once.
const SEARCH_MAX: usize = 100;
/// How many lines at the screen's end are the agent's input box and what
/// is around it.
const LINE_BOX: usize = 14;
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
    /// Type `text` into `pane`, as keys: a menu's search takes no paste
    /// (Antigravity 1.5.17, probed).
    fn typed(&mut self, pane: &str, text: &str) -> Result<(), String>;
    /// Wait `time` before the next look or key.
    fn wait(&mut self, time: Duration);
}

/// herdr, as the chat reads a pane: the end of its scrollback, or for an
/// app on the alternate screen, which has none, its screen.
impl Pane for Herdr {
    fn agent(&mut self, pane: &str) -> Result<Option<AgentInfo>, String> {
        Ok(self.agent_list()?.into_iter().find(|a| a.pane_id == pane))
    }

    fn process(&mut self, pane: &str) -> Result<ProcessInfo, String> {
        self.process_info(pane)
    }

    fn screen(&mut self, pane: &str, rows: usize) -> Result<String, String> {
        let text = self.pane_styled(pane, rows)?;
        match text.trim().is_empty() {
            true => self.pane_screen_styled(pane, rows),
            false => Ok(text),
        }
    }

    fn keys(&mut self, pane: &str, keys: &[&str]) -> Result<(), String> {
        self.send_keys(pane, keys)
    }

    fn paste(&mut self, pane: &str, text: &str) -> Result<(), String> {
        self.send_input(pane, text)
    }

    fn typed(&mut self, pane: &str, text: &str) -> Result<(), String> {
        self.send_text(pane, text)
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Act {
    /// Type a line, then Enter apart from it; on a plan menu, after leaving
    /// it to keep planning.
    Line(String),
    /// Switch its mode to `want`: a press of its mode key at a time till
    /// its screen shows it (`mode::switch`); refused while its screen shows
    /// no mode.
    Mode { want: String },
    /// Switch its model to `id`, one word: its `/model` line typed.
    Model(String),
    /// Set its effort to `level` (one of `effort::LEVELS`): its `/effort`
    /// line typed, or its own effort menu opened and the arrow moved onto
    /// the level of it nearest `level`, then Enter.
    Effort(String),
    /// Compact its context: its own command typed (`commands::compact_now`),
    /// refused while it works.
    Compact,
    /// Have it approve every tool itself, or ask again: its
    /// `/always-approve on|off` typed (Grok's), refused while it works.
    AutoApprove(bool),
    /// Open its own model menu: its line typed.
    Open(Menu),
    /// Pick the row labelled so in its own model menu: the arrow
    /// moved onto it on the screen as it is now, then Enter.
    Pick(String),
    /// Take back `erase` letters of its own menu's search, then type
    /// `typed`.
    Search { erase: u8, typed: String },
    /// Press this key in what it waits on: a choice's digit, after Up while
    /// the arrow is on the free-answer row (a digit there is its text); a
    /// row, the arrow moved onto it then Enter. On the free-answer row
    /// itself: `Done::WriteIt`.
    Answer(WaitKey),
}

/// An agent's own menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Menu {
    Model,
}

/// What an action did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Done {
    Sent,
    /// The free-answer row was picked: nothing was sent, the caller's reply
    /// box takes the answer, sent as a line.
    WriteIt,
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

    /// Do `act` on the agent in pane `pane`, if the checks let it and its
    /// chat offers it (`offers`, as the caller shows them; none: as its
    /// screen says now). Blocks while it waits on the pane: 5 s at most for
    /// a menu.
    pub(crate) fn act(
        &mut self,
        pane: &str,
        facts: Facts,
        offers: Option<&Offers>,
        act: Act,
    ) -> Result<Done, Refusal> {
        given(&act)?;
        let agent = self.io.agent(pane).map_err(herdr_failed)?;
        let kind = agent.as_ref().and_then(super::source::kind);
        let can = |does: fn(AgentKind) -> bool, what: &str| {
            let no = || Refusal::new(Why::Unsupported, format!("no agent {what} runs there"));
            kind.filter(|k| does(*k)).ok_or_else(no)
        };
        let no_agent = || Refusal::new(Why::Unsupported, "no agent runs there");
        let agent_of = || kind.ok_or_else(no_agent);
        let own_menu = |k: AgentKind| {
            caps(k).model == ModelSwitch::OwnMenu || caps(k).effort == ModelSwitch::OwnMenu
        };
        // The line it types, checked before the guard.
        let line = match &act {
            Act::Line(line) => Some(line.clone()),
            Act::Mode { want } => {
                can(|k| caps(k).modes, "whose mode gerdr can switch")?;
                if offers.is_some_and(|o| !o.modes.list.contains(want)) {
                    return Err(Refusal::new(Why::Input, "the agent has no such mode"));
                }
                None
            }
            Act::Model(id) => {
                can(|k| caps(k).model.typed(), "whose model gerdr can switch")?;
                Some(model::line(id))
            }
            Act::Effort(level) => {
                let sets = |k| caps(k).effort != ModelSwitch::None;
                let kind = can(sets, "whose effort gerdr can set")?;
                if integrations::effort::named(level) != Some(level.as_str()) {
                    return Err(Refusal::new(Why::Input, "not an effort level"));
                }
                match caps(kind).effort {
                    // Fitted to the levels of the model its chat offers it
                    // is on: a phone or an old picker may ask for one it
                    // lacks (agy refuses it).
                    ModelSwitch::Typed => {
                        let agent = integrations::of(kind);
                        let read;
                        let offers = match offers {
                            Some(offers) => offers,
                            None => {
                                read = self.offers_now(pane, kind);
                                &read
                            }
                        };
                        let to = offers.effort_fit(level);
                        let model = offers.models.on.as_deref();
                        Some(pick::effort_line(&agent.effort_word(model, to)))
                    }
                    _ => effort_line(kind).map(|(line, _)| line.to_owned()),
                }
            }
            Act::Compact => {
                let agent = agent.as_ref().ok_or_else(no_agent)?;
                let line =
                    commands::compact_now(agent).map_err(|why| Refusal::new(Why::Guard, why));
                Some(line?)
            }
            Act::Open(Menu::Model) => {
                can(
                    |k| caps(k).model == ModelSwitch::OwnMenu,
                    "with a model menu",
                )?;
                Some(model_menu::LINE.to_owned())
            }
            Act::Pick(_) | Act::Search { .. } => {
                can(own_menu, "with a menu of its own")?;
                None
            }
            Act::AutoApprove(on) => {
                let agent = agent.as_ref().ok_or_else(no_agent)?;
                if offers.is_some_and(|o| o.auto_approve.is_none()) {
                    let why = "the agent can't approve every tool itself";
                    return Err(Refusal::new(Why::Unsupported, why));
                }
                if agent.agent_status == AgentStatus::Working {
                    let why = "the agent is still working; switch once it is done";
                    return Err(Refusal::new(Why::Guard, why));
                }
                Some(auto_line(*on))
            }
            Act::Answer(_) => None,
        };
        self.guard(pane, facts, agent.as_ref(), &act)?;
        match act {
            Act::Mode { want } => self.mode(pane, agent_of()?, &want),
            Act::Pick(label) => self.pick(pane, agent_of()?, &label),
            Act::Search { erase, typed } => self.search(pane, erase, &typed),
            Act::Answer(key) => self.answer(pane, key),
            Act::Effort(level) if kind.is_some_and(|k| caps(k).effort == ModelSwitch::OwnMenu) => {
                let kind = agent_of()?;
                let opens = line.ok_or_else(|| Refusal::new(Why::Unsupported, "no effort menu"))?;
                self.line(pane, &opens)?;
                if effort_line(kind).is_some_and(|(_, in_model)| in_model) {
                    self.efforts_in_model(pane, kind)?;
                }
                self.effort_in_menu(pane, kind, &level)
            }
            _ => match line {
                Some(line) => {
                    let waits = agent
                        .as_ref()
                        .is_some_and(|a| a.agent_status == AgentStatus::Blocked);
                    if super::btw::question(&line).is_some() && !waits {
                        self.clear_box(pane)?;
                    }
                    self.line(pane, &line)
                }
                None => Err(no_agent()),
            },
        }
    }

    /// What the chat of agent `kind` in pane `pane` offers, as its screen
    /// says now, with its effort levels: for a caller with no chat.
    fn offers_now(&mut self, pane: &str, kind: AgentKind) -> Offers {
        let mut said = Said::default();
        if let Ok(screen) = self.screen(pane) {
            said.shown(&super::screen::facts(Some(kind), &screen), false);
        }
        let agent = integrations::of(kind);
        offers::of(kind, &said).listed(kind, &[], |model| agent.efforts(model))
    }

    /// The screen of pane `pane`, as it is now: a menu is read at its end.
    fn screen(&mut self, pane: &str) -> Result<Screen, Refusal> {
        Screen::read(&mut self.io, pane).map_err(herdr_failed)
    }

    /// Press `keys` in pane `pane` one at a time, `POLL` apart: Cursor
    /// takes only the first of keys sent together (probed, 2026.11.22).
    fn press(&mut self, pane: &str, keys: &[&str]) -> Result<Done, Refusal> {
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                self.io.wait(POLL);
            }
            self.io.keys(pane, &[key]).map_err(herdr_failed)?;
        }
        Ok(Done::Sent)
    }

    /// Pick the row labelled `label` in the own menu of the agent of `kind`
    /// in pane `pane`, as its screen is now.
    fn pick(&mut self, pane: &str, kind: AgentKind, label: &str) -> Result<Done, Refusal> {
        let screen = self.screen(pane)?;
        let menu_closed = || Refusal::new(Why::NoMenu, "the agent's menu closed");
        let now = model_menu::read(kind, &screen).ok_or_else(menu_closed)?;
        let keys = model_menu::keys_to(&now, label)
            .ok_or_else(|| Refusal::new(Why::NoMenu, "the agent's menu doesn't show it"))?;
        self.press(pane, &keys)
    }

    /// Take back `erase` letters of the search of the menu pane `pane`
    /// shows, then type `typed`.
    fn search(&mut self, pane: &str, erase: u8, typed: &str) -> Result<Done, Refusal> {
        if erase > 0 {
            let erased = vec!["backspace"; usize::from(erase)];
            self.io.keys(pane, &erased).map_err(herdr_failed)?;
        }
        if !typed.is_empty() {
            self.io.typed(pane, typed).map_err(herdr_failed)?;
        }
        Ok(Done::Sent)
    }

    /// Press `key` in what the agent in pane `pane` waits on.
    fn answer(&mut self, pane: &str, key: WaitKey) -> Result<Done, Refusal> {
        let keys = match key {
            WaitKey::Digit(n) => {
                let screen = self.screen(pane)?;
                match choice_keys(menu::menu(screen.rows()).as_ref(), n) {
                    Some(keys) => keys,
                    None => return Ok(Done::WriteIt),
                }
            }
            WaitKey::Row(n) => {
                let screen = self.screen(pane)?;
                let menu_closed = || Refusal::new(Why::NoMenu, "the agent's menu closed");
                let m = menu::menu(screen.rows()).ok_or_else(menu_closed)?;
                let free = |c: &menu::Choice| c.n == n && c.kind == ChoiceKind::Free;
                if m.choices.iter().any(free) {
                    return Ok(Done::WriteIt);
                }
                let keys = menu::keys_to(&m, n)
                    .ok_or_else(|| Refusal::new(Why::NoMenu, "the agent's menu doesn't show it"))?;
                return self.press(pane, &keys);
            }
            key => vec![key],
        };
        // A digit goes as a key press: as text, Claude types it into its
        // menu's own-answer row (probed with 2.1.332).
        let names: Vec<String> = keys.into_iter().map(wait_key_name).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.press(pane, &names)
    }

    /// Once the model menu of the agent of `kind` in pane `pane` shows, Enter
    /// on the model it is on: its efforts show.
    fn efforts_in_model(&mut self, pane: &str, kind: AgentKind) -> Result<Done, Refusal> {
        for _ in 0..POLLS {
            self.io.wait(POLL);
            let Some(m) = model_menu::read(kind, &self.screen(pane)?) else {
                continue;
            };
            let current = (m.choices.iter()).find(|c| c.label.ends_with("(current)"));
            let keys = current.and_then(|c| model_menu::keys_to(&m, &c.label));
            let no_current = || Refusal::new(Why::NoMenu, "its menu shows no current model");
            return self.press(pane, &keys.ok_or_else(no_current)?);
        }
        Err(Refusal::new(Why::NoMenu, "its menu didn't show"))
    }

    /// Once the effort menu of the agent of `kind` in pane `pane` shows,
    /// pick the level of it nearest `level` (`effort::fit`): one the agent
    /// lacks is never asked of it. A level above all its rows is looked for
    /// behind its "More …" row (Codex's "More reasoning…": max, ultra).
    fn effort_in_menu(
        &mut self,
        pane: &str,
        kind: AgentKind,
        level: &str,
    ) -> Result<Done, Refusal> {
        use integrations::effort;
        let mut went_on = false;
        for _ in 0..POLLS {
            self.io.wait(POLL);
            let Some(m) = model_menu::read(kind, &self.screen(pane)?) else {
                continue;
            };
            let more = (m.choices.iter()).find(|c| c.label.starts_with("More "));
            if went_on && more.is_some() {
                continue; // the step it left still shows
            }
            // Codex's model menu shows first: its rows name no level.
            let have = effort::levels(m.choices.iter().map(|c| c.label.as_str()));
            let Some(to) = effort::fit(level, &have) else {
                continue;
            };
            if let Some(more) = more
                && effort::rank(level) > effort::rank(to)
            {
                let keys = model_menu::keys_to(&m, &more.label);
                let no_arrow = || Refusal::new(Why::NoMenu, "its effort menu shows no arrow");
                self.press(pane, &keys.ok_or_else(no_arrow)?)?;
                went_on = true;
                continue;
            }
            let row = (m.choices.iter()).find(|c| effort::named(&c.label) == Some(to));
            let keys = row.and_then(|c| model_menu::keys_to(&m, &c.label));
            let no_arrow = || Refusal::new(Why::NoMenu, "its effort menu shows no arrow");
            return self.press(pane, &keys.ok_or_else(no_arrow)?);
        }
        Err(Refusal::new(Why::NoMenu, "its effort menu didn't show"))
    }

    /// Switch the agent of `kind` in pane `pane` to mode `want`.
    fn mode(&mut self, pane: &str, kind: AgentKind, want: &str) -> Result<Done, Refusal> {
        let mut agent = Moded {
            io: &mut self.io,
            pane,
            kind,
        };
        let n = mode::modes(kind).len();
        mode::switch(&mut agent, n, want, POLL)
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
        let answers = matches!(act, Act::Answer(_) | Act::Pick(_) | Act::Search { .. });
        if agent.is_some_and(|a| a.agent_status == AgentStatus::Blocked)
            && !answers
            && !self.answers(pane, act)
        {
            return Err(Refusal::new(
                Why::Guard,
                "the agent waits on an answer first",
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
        let Ok(screen) = self.screen(pane) else {
            return false;
        };
        let free = (menu::menu(screen.rows()))
            .is_some_and(|m| m.choices.iter().any(|c| c.kind == ChoiceKind::Free));
        free || plan_menu_key(&plain(screen.rows())).is_some()
    }

    /// Empty the input box of the agent in pane `pane`, before a side
    /// question: a draft left there would go with it as one message, its
    /// answer in the main chat. Each round takes one line: Down, so lines
    /// under the cursor go first, then Ctrl+E, Ctrl+U, Backspace (Claude
    /// 2.1.337, OpenCode 2.3.0, agy 1.5.25, Grok 2.0.13, probed); an empty
    /// box ignores them, Down on it brings back no earlier message.
    fn clear_box(&mut self, pane: &str) -> Result<(), Refusal> {
        // shortcut: a draft of more than CLEAR_ROUNDS rows keeps its first
        // ones; read the box to clear it all if that bites.
        // Ctrl+E for End: herdr (0.9.5) has no End key.
        let keys = [["Down", "ctrl+e", "ctrl+u", "backspace"]; CLEAR_ROUNDS].concat();
        self.io.keys(pane, &keys).map_err(herdr_failed)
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
        Ok(plan_menu_key(&plain(&rows)))
    }

    /// The panes with a line not seen taken yet.
    pub(crate) fn watched(&self) -> Vec<String> {
        self.lines.keys().cloned().collect()
    }

    /// Look at the lines typed that are due at `now`, pressing Enter again
    /// on one still in its input box. An agent at work or asking took its
    /// line, and an Enter could answer it. `taken` says what the caller
    /// knows took it: a paused agent takes it once it goes on, one the
    /// caller saw at work took it. The panes whose agent ignored every Enter.
    pub(crate) fn tick(&mut self, now: Instant, taken: impl Fn(&str) -> bool) -> Vec<String> {
        let mut gave_up = Vec::new();
        for pane in self.watched() {
            let at_work = taken(&pane)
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
        let screen = match Screen::read(&mut self.io, pane) {
            Ok(screen) => screen,
            Err(err) => {
                tracing::debug!("reading pane {pane} for its line: {err}");
                return Check::Taken;
            }
        };
        if !line_left_in_box(&screen, &line.text) {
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
/// What gerdr types to have an agent approve every tool itself, or not.
pub(crate) fn auto_line(on: bool) -> String {
    let on = if on { "on" } else { "off" };
    format!("/always-approve {on}")
}

pub(crate) fn given(act: &Act) -> Result<(), Refusal> {
    let wrong = |said: &str| Err(Refusal::new(Why::Input, said));
    match act {
        Act::Line(line) if line.trim().is_empty() => wrong("there is nothing to send"),
        // One word: it goes on the agent's command line as typed.
        Act::Model(id) if id.len() > ID_MAX || id.split_whitespace().count() != 1 => {
            wrong("not a model's id")
        }
        // Letters only: they go to the agent's terminal as typed.
        Act::Search { erase, typed }
            if typed.chars().count() > SEARCH_MAX
                || typed.chars().any(char::is_control)
                || usize::from(*erase) > SEARCH_MAX =>
        {
            wrong("not a search")
        }
        _ => Ok(()),
    }
}

/// The line that opens agent `kind`'s own effort menu, and whether that is
/// its model menu (`Integration::effort_line`).
fn effort_line(kind: AgentKind) -> Option<(&'static str, bool)> {
    integrations::of(kind).effort_line()
}

/// What a press on choice `n` of the menu `m` read off the screen sends:
/// its digit, after Up while the menu's arrow is on the user's own answer
/// (a digit typed there is its text); none for that row itself, whose words
/// go in the reply box.
fn choice_keys(m: Option<&menu::Menu>, n: u8) -> Option<Vec<WaitKey>> {
    let choices = m.map_or(&[][..], |m| &m.choices);
    let free = |c: &&menu::Choice| c.kind == ChoiceKind::Free;
    if choices.iter().filter(free).any(|c| c.n == n) {
        return None;
    }
    let up = choices.iter().filter(free).any(|c| c.picked);
    Some(
        up.then_some(WaitKey::Up)
            .into_iter()
            .chain([WaitKey::Digit(n)])
            .collect(),
    )
}

/// The key herdr names `name`, or a menu's digit, as the chat and the
/// phone press it.
pub(crate) fn key_named(name: &str) -> Option<WaitKey> {
    Some(match name {
        "esc" => WaitKey::Esc,
        "Up" => WaitKey::Up,
        "Down" => WaitKey::Down,
        "Left" => WaitKey::Left,
        "Right" => WaitKey::Right,
        "Enter" => WaitKey::Enter,
        "backspace" => WaitKey::Backspace,
        "shift+left" => WaitKey::ShiftLeft,
        _ => WaitKey::Digit(name.parse().ok().filter(|d| *d <= 9)?),
    })
}

/// herdr's name of `key`, for `pane.send_keys`.
pub(crate) fn wait_key_name(key: WaitKey) -> String {
    match key {
        WaitKey::Esc => "esc".into(),
        WaitKey::Up => "Up".into(),
        WaitKey::Down => "Down".into(),
        WaitKey::Left => "Left".into(),
        WaitKey::Right => "Right".into(),
        WaitKey::Enter => "Enter".into(),
        WaitKey::Backspace => "backspace".into(),
        WaitKey::ShiftLeft => "shift+left".into(),
        WaitKey::Digit(d) | WaitKey::Row(d) => d.to_string(),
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
        let screen = Screen::read(&mut *self.io, self.pane)?;
        Ok(super::screen::facts(Some(self.kind), &screen).mode)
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

/// Whether `line` still sits in the input box at the end of `screen`, as
/// Cursor leaves one whose Enter it read along with it while busy: long ones
/// as `[Pasted text #1 +1 lines]` behind its `→`. One the agent just answered
/// may match too, which costs an Enter on an empty box. A side question's
/// panel (`/btw`) shows the line too, taken: Enter would close it. So does
/// the history above an agent's model menu (`/model`): Enter would pick the
/// model under its arrow.
fn line_left_in_box(screen: &Screen, line: &str) -> bool {
    let rows = screen.texts();
    if crate::chat::btw::panel(&rows).is_some() || crate::chat::model_menu::shows(screen) {
        return false;
    }
    let mut tail: Vec<&str> = rows.into_iter().filter(|l| !l.trim().is_empty()).collect();
    // gerdr's ACP host echoes each prompt above its status row: only its
    // input row, under it, holds a line not taken.
    let status = crate::agents::integrations::common::acp::STATUS;
    if let Some(at) = tail
        .iter()
        .rposition(|l| l.trim_start().starts_with(status))
    {
        tail.drain(..=at);
    }
    let tail = &tail[tail.len().saturating_sub(LINE_BOX)..];
    if tail
        .iter()
        .any(|l| l.trim_start().starts_with("\u{2192} [Pasted text"))
    {
        return true;
    }
    let bare = |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let head: String = bare(line).chars().take(30).collect();
    !head.is_empty() && bare(&tail.join("")).contains(&head)
}

/// The key that leaves the plan menu `screen` ends on (`plan_menu`), if it
/// waits on one: Enter there builds the plan as is, and Cursor's letters
/// pick too (`b` builds). Cursor draws the same menu under the plans of past
/// turns, but with the agent's later work below, not just its input box.
fn plan_menu_key(screen: &str) -> Option<&'static str> {
    let rows: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = &rows[rows.len().saturating_sub(LINE_BOX)..];
    let mut menus = (crate::agents::integrations::ALL.iter()).filter_map(|agent| agent.plan_menu());
    menus.find_map(|(asks, stay, key)| {
        let at = tail.iter().rposition(|l| l.contains(stay))?;
        let mut above = tail[..at].iter().rev().take(4);
        above.any(|l| l.contains(asks)).then_some(key)
    })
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
        agent: &'static str,
        status: Option<&'static str>,
        front: &'static str,
        screens: Vec<String>,
        at: usize,
        sent: Vec<String>,
    }

    impl Fake {
        fn new(status: &'static str, screens: &[&str]) -> Self {
            Self {
                agent: "claude",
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
                "tab_id": "b", "agent": self.agent, "display_agent": "A", "name": null,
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

        fn typed(&mut self, _: &str, text: &str) -> Result<(), String> {
            self.sent.push(format!("typed {text}"));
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

    /// A question Claude asks, the arrow on choice `at`.
    fn question(at: u8) -> String {
        let rows = ["Switcher", "Keys", "Type something."];
        let mut screen = "Which one?\n".to_owned();
        for (n, label) in (1u8..).zip(rows) {
            let arrow = if n == at { '\u{276f}' } else { ' ' };
            screen.push_str(&format!("{arrow} {n}. {label}\n"));
        }
        screen + "\u{2500}\u{2500}\u{2500}\u{2500}\n  4. Chat about this\n\n\n"
    }

    fn pane_of(agent: &'static str, status: &'static str, screens: &[&str]) -> Driver<Fake> {
        let mut fake = Fake::new(status, screens);
        fake.agent = agent;
        Driver::new(fake)
    }

    #[test]
    fn a_side_question_clears_the_draft_in_the_input_box_first() {
        let clear = format!(
            "keys {}",
            ["Down ctrl+e ctrl+u backspace"; CLEAR_ROUNDS].join(" ")
        );
        let mut driver = Driver::new(Fake::new("working", &["> e"]));
        let asked = driver.act("p", Facts::default(), None, line("/btw why"));
        assert_eq!(asked, Ok(Done::Sent));
        assert_eq!(
            driver.io.sent,
            [clear.as_str(), "paste /btw why", "keys Enter"]
        );
        // A plain line leaves it: only a side question is answered apart.
        let mut driver = Driver::new(Fake::new("idle", &["> e"]));
        let said = driver.act("p", Facts::default(), None, line("fix it"));
        assert_eq!(said, Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["paste fix it", "keys Enter"]);
    }

    #[test]
    fn a_digit_steps_off_the_free_answer_row_first_and_never_types_into_it() {
        let on_free = question(3);
        let mut driver = Driver::new(Fake::new("blocked", &[&on_free]));
        let two = Act::Answer(WaitKey::Digit(2));
        assert_eq!(driver.act("p", Facts::default(), None, two), Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["keys Up", "keys 2"]);
        let three = Act::Answer(WaitKey::Digit(3));
        assert_eq!(
            driver.act("p", Facts::default(), None, three),
            Ok(Done::WriteIt)
        );
        assert_eq!(driver.io.sent.len(), 2, "nothing more sent");
    }

    #[test]
    fn a_row_is_picked_with_the_arrow_a_key_at_a_time() {
        let on_one = question(1);
        let mut driver = Driver::new(Fake::new("blocked", &[&on_one]));
        let two = Act::Answer(WaitKey::Row(2));
        assert_eq!(driver.act("p", Facts::default(), None, two), Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["keys Down", "keys Enter"]);
        let free = Act::Answer(WaitKey::Row(3));
        assert_eq!(
            driver.act("p", Facts::default(), None, free),
            Ok(Done::WriteIt)
        );
    }

    #[test]
    fn an_own_menus_row_is_picked_by_its_label() {
        let menu = include_str!("fixtures/model_menu/pi-thinking.ansi");
        let mut driver = pane_of("pi", "blocked", &[menu]);
        let max = Act::Pick("max".into());
        assert_eq!(driver.act("p", Facts::default(), None, max), Ok(Done::Sent));
        assert_eq!(
            driver.io.sent,
            ["keys Down", "keys Down", "keys Down", "keys Enter"]
        );
        let gone = Act::Pick("huge".into());
        assert_eq!(
            driver
                .act("p", Facts::default(), None, gone)
                .unwrap_err()
                .status(),
            504
        );
    }

    #[test]
    fn a_search_is_letters_only() {
        let menu = include_str!("fixtures/model_menu/pi-thinking.ansi");
        let mut driver = pane_of("pi", "idle", &[menu]);
        let act = Act::Search {
            erase: 2,
            typed: "op".into(),
        };
        assert_eq!(driver.act("p", Facts::default(), None, act), Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["keys backspace backspace", "typed op"]);
        let act = Act::Search {
            erase: 0,
            typed: "\x1b[A".into(),
        };
        assert_eq!(
            driver
                .act("p", Facts::default(), None, act)
                .unwrap_err()
                .status(),
            400
        );
        let claude = Act::Search {
            erase: 0,
            typed: "op".into(),
        };
        let mut driver = Driver::new(Fake::new("idle", &[""]));
        assert_eq!(
            driver
                .act("p", Facts::default(), None, claude)
                .unwrap_err()
                .status(),
            404
        );
    }

    #[test]
    fn an_effort_in_its_own_menu_goes_to_the_nearest_level_it_shows() {
        let idle = include_str!("fixtures/model_menu/pi-idle.ansi");
        let menu = include_str!("fixtures/model_menu/pi-thinking.ansi");
        // Its levels: low, medium (current), high, xhigh, max.
        let mut driver = pane_of("pi", "idle", &[idle, idle, menu]);
        let ultra = Act::Effort("ultra".into());
        assert_eq!(
            driver.act("p", Facts::default(), None, ultra),
            Ok(Done::Sent)
        );
        assert_eq!(
            driver.io.sent,
            [
                "paste /thinking",
                "keys Enter",
                "keys Down",
                "keys Down",
                "keys Down",
                "keys Enter"
            ]
        );
        let mut driver = pane_of("pi", "idle", &[idle]);
        let huge = Act::Effort("huge".into());
        let refused = driver.act("p", Facts::default(), None, huge).unwrap_err();
        assert_eq!(refused.status(), 400);
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn codexs_efforts_open_on_the_model_it_is_on() {
        let idle = include_str!("fixtures/model_menu/codex-idle.ansi");
        let menu = include_str!("fixtures/model_menu/codex.ansi");
        let mut driver = pane_of("codex", "idle", &[idle, idle, idle, menu]);
        let high = Act::Effort("high".into());
        // Its effort step never shows here: it is the model menu's.
        assert!(driver.act("p", Facts::default(), None, high).is_err());
        assert_eq!(driver.io.sent[..2], ["paste /model", "keys Enter"]);
        assert!(driver.io.sent.len() > 2, "Enter on its current model too");
    }

    #[test]
    fn a_level_above_codexs_effort_step_is_picked_behind_more_reasoning() {
        let step = include_str!("../agents/integrations/codex/fixtures/codex-effort.ansi");
        let more = include_str!("../agents/integrations/codex/fixtures/codex-advanced.ansi");
        let keys_to = |screen: &str, label: &str| {
            let rows = model_menu::tests::screen(screen);
            let m = model_menu::read(AgentKind::Codex, &rows).expect("a menu");
            let keys = model_menu::keys_to(&m, label).expect("its row");
            keys.iter().map(|k| format!("keys {k}")).collect::<Vec<_>>()
        };
        let mut driver = pane_of("codex", "idle", &[step, step, more]);
        let done = driver.effort_in_menu("p", AgentKind::Codex, "ultra");
        assert_eq!(done, Ok(Done::Sent));
        let mut want = keys_to(step, "More reasoning… (current)");
        want.extend(keys_to(more, "Ultra"));
        assert_eq!(driver.io.sent, want);

        // One it lists is picked there.
        let mut driver = pane_of("codex", "idle", &[step]);
        let done = driver.effort_in_menu("p", AgentKind::Codex, "minimal");
        assert_eq!(done, Ok(Done::Sent));
        assert_eq!(driver.io.sent, keys_to(step, "Low (default)"));
    }

    #[test]
    fn compact_waits_till_the_agent_is_done() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        assert_eq!(
            driver.act("p", Facts::default(), None, Act::Compact),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent[0], "paste /compact");
        let mut driver = Driver::new(Fake::new("working", &["> \n"]));
        let refused = driver
            .act("p", Facts::default(), None, Act::Compact)
            .unwrap_err();
        assert_eq!(refused.status(), 409);
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn a_model_or_effort_is_its_line_typed() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        let model = Act::Model("opus".into());
        assert_eq!(
            driver.act("p", Facts::default(), None, model),
            Ok(Done::Sent)
        );
        let effort = Act::Effort("high".into());
        assert_eq!(
            driver.act("p", Facts::default(), None, effort),
            Ok(Done::Sent)
        );
        // One it lacks is fitted to its nearest.
        let effort = Act::Effort("ultra".into());
        assert_eq!(
            driver.act("p", Facts::default(), None, effort),
            Ok(Done::Sent)
        );
        let typed = [
            "paste /model opus",
            "keys Enter",
            "paste /effort high",
            "keys Enter",
            "paste /effort max",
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
            let refused = driver.act("p", Facts::default(), None, act).unwrap_err();
            assert_eq!(refused.status(), 400);
        }
        let mut fake = Fake::new("idle", &["> \n"]);
        fake.status = None;
        let mut driver = Driver::new(fake);
        let refused = driver.act("p", Facts::default(), None, Act::Effort("high".into()));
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
        };
        assert_eq!(driver.act("p", Facts::default(), None, act), Ok(Done::Sent));
        assert_eq!(driver.io.sent, ["keys shift+tab", "keys shift+tab"]);
    }

    #[test]
    fn a_mode_key_never_answers_a_menu() {
        let mut driver = Driver::new(Fake::new("blocked", &["\u{276f} 1. Yes\n  2. No\n"]));
        let act = Act::Mode {
            want: "Plan".into(),
        };
        assert_eq!(
            driver
                .act("p", Facts::default(), None, act)
                .unwrap_err()
                .status(),
            409
        );
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn a_press_on_the_screens_menu_steps_off_the_users_own_answer_first() {
        let choice = |n: u8, picked, kind| menu::Choice {
            n,
            label: String::new(),
            detail: String::new(),
            picked,
            checked: Some(false),
            kind,
        };
        let m = |free_picked: bool| menu::Menu {
            choices: vec![
                choice(1, !free_picked, ChoiceKind::Pick),
                choice(2, false, ChoiceKind::Pick),
                choice(3, free_picked, ChoiceKind::Free),
                choice(4, false, ChoiceKind::Chat),
            ],
            multi: true,
            ..menu::Menu::default()
        };
        assert_eq!(
            choice_keys(Some(&m(false)), 2),
            Some(vec![WaitKey::Digit(2)])
        );
        // The arrow on the user's own answer: a digit would be its text.
        assert_eq!(
            choice_keys(Some(&m(true)), 2),
            Some(vec![WaitKey::Up, WaitKey::Digit(2)])
        );
        // That row itself: its words go in the reply box.
        assert_eq!(choice_keys(Some(&m(false)), 3), None);
        assert_eq!(choice_keys(None, 1), Some(vec![WaitKey::Digit(1)]));
        assert_eq!(wait_key_name(WaitKey::Esc), "esc");
        assert_eq!(wait_key_name(WaitKey::Digit(2)), "2");
    }

    #[test]
    fn a_key_is_pressed_by_the_name_it_came_with() {
        let names = ["esc", "Up", "Down", "Left", "Right", "Enter", "backspace", "shift+left", "3"];
        for name in names {
            let key = key_named(name).expect(name);
            assert_eq!(wait_key_name(key), name);
            let mut driver = Driver::new(Fake::new("blocked", &[""]));
            let pressed = driver.act("p", Facts::default(), None, Act::Answer(key));
            assert_eq!(pressed, Ok(Done::Sent), "{name}");
            assert_eq!(driver.io.sent, [format!("keys {name}")]);
        }
        assert_eq!(key_named("rm"), None);
    }

    #[test]
    fn a_line_left_in_the_input_box_is_told_from_one_taken() {
        let line_left_in_box =
            |screen: &str, line: &str| line_left_in_box(&Screen::parse(screen), line);
        let stuck = "  Cursor Agent\n\n \u{2584}\u{2584}\n  \u{2192} [Pasted text #1 +1 lines]\n \u{2580}\u{2580}\n  Grok 4.7\n";
        assert!(line_left_in_box(stuck, "Read it and make the fixes"));
        let wrapped = " \u{2192} The user approved the fix\n   plan: please read it\n";
        assert!(line_left_in_box(
            wrapped,
            "The user approved the fix plan: please read it"
        ));
        let empty = "  1042\n \u{2192} Add a follow-up\n  Grok 4.7\n";
        assert!(!line_left_in_box(empty, "The user approved the fix plan"));
        // Scrolled far up it isn't the box any more.
        let far = format!("/summarize\n{}", "row\n".repeat(LINE_BOX));
        assert!(!line_left_in_box(&far, "/summarize"));
        assert!(!line_left_in_box("anything", ""));
        // Antigravity's side panel says the question: it took it.
        let side =
            " ┃ /btw list the numbers\n ┃\n ┃ ⣾  Working... (Enter/Esc to cancel)\n────\n>\n";
        assert!(!line_left_in_box(side, "/btw list the numbers"));
        // gerdr's ACP host echoes a prompt it sent above its status row;
        // under it, its input row.
        let acp = "› /always-approve on\n── ACP · Agent · grok-4.7 · idle · auto-approve on\n› \n";
        assert!(!line_left_in_box(acp, "/always-approve on"));
        let typed = "── ACP · Agent · grok-4.7 · idle\n› /always-approve on\n";
        assert!(line_left_in_box(typed, "/always-approve on"));
        // Over a model menu the line opened, as Antigravity keeps it in its
        // history: an Enter would pick a model.
        let menu = "> /model\n  \u{23bf}  Exited /model command\n> /model\nSwitch Model\n  Search: son\n> Claude Sonnet 4.6 (Thinking)\nKeyboard: \u{2191}/\u{2193} Navigate  enter Select  esc Clear search\n";
        assert!(!line_left_in_box(menu, "/model"));
        assert!(line_left_in_box("> /model\n", "/model"));
    }

    #[test]
    fn a_plan_menu_is_read_only_at_the_end() {
        let menu = "│ Plan body │\n│ Ready to build? │\n│\n│ → 1. Yes, build locally (b) │\n\
            │   2. No, propose changes (p or Esc) │\n└──────┘\n ▄▄▄▄\n → Plan, search, build anything\n \
            ▀▀▀▀\n  Plan (shift+tab to cycle)\n  Auto\n  /tmp/x · main\n";
        assert_eq!(plan_menu_key(menu), Some("p"));
        let later: String = (0..20).map(|n| format!("working {n}\n")).collect();
        assert_eq!(plan_menu_key(&format!("{menu}{later}")), None);
        assert_eq!(plan_menu_key(" → Plan, search, build anything\n"), None);
        // Codex 0.171, as it drew it.
        let codex = "  Implement this plan?\n\n\n› 1. Yes, implement this plan          Switch to Default and start coding\n\
            \x20 2. Yes, clear context and implement  Start a fresh thread\n\
            \x20 3. No, stay in Plan mode             Continue planning with the model\n\n  enter select · esc back\n";
        assert_eq!(plan_menu_key(codex), Some("esc"));
    }

    #[test]
    fn a_line_is_typed_then_its_enter_apart() {
        let mut driver = Driver::new(Fake::new("idle", &["> \n"]));
        assert_eq!(
            driver.act("p", Facts::default(), None, line("hi")),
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
        let refused = driver.act("p", Facts::default(), None, line("rm -rf x"));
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
            let refused = driver.act("p", facts, None, line("hi")).unwrap_err();
            assert_eq!((refused.why, refused.status()), (Why::Guard, 409));
        }
        assert!(driver.io.sent.is_empty());
    }

    #[test]
    fn an_empty_line_is_no_input() {
        let mut driver = Driver::new(Fake::new("idle", &[""]));
        let refused = driver
            .act("p", Facts::default(), None, line("  \n"))
            .unwrap_err();
        assert_eq!(refused.status(), 400);
    }

    #[test]
    fn a_line_to_an_agent_waiting_on_an_approval_is_refused() {
        let approval = "Do you want to make this edit?\n\
                        \u{276f} 1. Yes\n  2. No\n";
        let mut driver = Driver::new(Fake::new("blocked", &[approval]));
        let refused = driver
            .act("p", Facts::default(), None, line("go on"))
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
            driver.act("p", Facts::default(), None, line("both")),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent, ["paste both", "keys Enter"]);
    }

    #[test]
    fn a_plan_menu_is_left_before_the_line() {
        let plan = CODEX_PLAN;
        let mut driver = Driver::new(Fake::new("blocked", &[plan, plan, "> \n"]));
        assert_eq!(
            driver.act("p", Facts::default(), None, line("smaller")),
            Ok(Done::Sent)
        );
        assert_eq!(driver.io.sent, ["keys esc", "paste smaller", "keys Enter"]);
    }

    #[test]
    fn a_plan_menu_that_stays_gets_no_line() {
        let plan = CODEX_PLAN;
        let mut driver = Driver::new(Fake::new("idle", &[plan]));
        let refused = driver
            .act("p", Facts::default(), None, line("smaller"))
            .unwrap_err();
        assert_eq!(refused.status(), 504);
        assert_eq!(driver.io.sent.len(), 1, "only the key that leaves it");
    }

    #[test]
    fn a_line_left_in_its_box_gets_enter_again_then_is_given_up() {
        let mut driver = Driver::new(Fake::new("idle", &["> make the fixes\n"]));
        driver
            .act("p", Facts::default(), None, line("make the fixes"))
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
        driver.act("p", Facts::default(), None, line("hi")).unwrap();
        assert!(driver.tick(Instant::now(), |_| false).is_empty());
        assert!(driver.lines.contains_key("p"), "not due yet");
        assert!(
            driver
                .tick(Instant::now() + LINE_CHECK, |_| false)
                .is_empty()
        );
        assert!(!driver.lines.contains_key("p"), "out of its box");
        driver.act("p", Facts::default(), None, line("hi")).unwrap();
        assert!(driver.tick(Instant::now(), |_| true).is_empty());
        assert!(!driver.lines.contains_key("p"));
    }
}
