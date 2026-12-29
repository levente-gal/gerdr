//! An agent's pane as the web view reads it and acts on it: `pane` reads
//! the page its tab draws (`shell_agent`), `press` does what the tab
//! sends, and `commands` lists what the reply box's `/` menu offers.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, Once, PoisonError},
};

use serde_json::{Value, json};

use super::{Reply, chat, flow_link, project_of, session_agents, workspace_agent_label};
use crate::{
    agents::integrations::{self, ModelSwitch},
    ai_work::panel::chat_and_screen,
    chat::{
        drive::{self, Act},
        live::{Answers, AskReply},
        menu::Menu,
        offers::{self, Offers, Said, Told},
        screen::{self, Screen, ScreenFacts},
    },
    chrome::WaitKey,
    features::stages::models::Offer,
    flow::{ChatOp, acted, ask::Failed},
    panes::herdr::{self, AgentStatus, Herdr},
    projects::Project,
};

/// How many lines of an agent's pane are sent, unless more are asked.
const PANE_LINES: usize = 400;
/// The most lines herdr reads with their colours; past that, all of the
/// pane's scrollback is read, plain.
const PANE_STYLED_MAX: usize = 1000;

/// What a page has an agent do: each of its tab's buttons, and what its
/// composer sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Mode(String),
    Model(String),
    Effort(String),
    Compact,
    AutoApprove(bool),
    /// Open its own model menu.
    Menu,
    /// Pick the row labelled so in that menu.
    Pick(String),
    Key(WaitKey),
    /// Answer its ask `ask`; with `answers`, its questions.
    Answer { ask: String, reply: AskReply, answers: Option<Answers> },
    Send(String),
    /// Compact its context, then send this: held till the compact is done.
    CompactSend(String),
    /// Take back the reply held for its compact.
    TakeBack,
}

impl Press {
    /// What the page says once it is done: nothing where the page shows it.
    pub(super) fn done(&self) -> &'static str {
        match self {
            Self::Compact => "Compacting the agent's context",
            Self::AutoApprove(true) => "Auto-approve on: the agent runs every tool without asking",
            Self::AutoApprove(false) => "Auto-approve off: the agent asks before tools",
            _ => "",
        }
    }

    /// What a refusal is said after.
    fn failed(&self) -> String {
        match self {
            Self::Mode(to) | Self::Model(to) => format!("Couldn't switch the agent to {to}"),
            Self::Effort(_) => "Couldn't set the effort".into(),
            Self::Compact | Self::CompactSend(_) => "Couldn't compact".into(),
            Self::AutoApprove(_) => "Couldn't switch auto-approve".into(),
            Self::Menu => "Couldn't open the agent's menu".into(),
            Self::Pick(row) => format!("Couldn't pick {row}"),
            Self::Key(_) | Self::Send(_) => "Not sent".into(),
            Self::Answer { .. } => "Couldn't answer".into(),
            Self::TakeBack => "Couldn't take it back".into(),
        }
    }

    /// The Chat act that does it.
    fn op(self) -> ChatOp {
        ChatOp::Drive(match self {
            Self::Mode(want) => Act::Mode { want },
            Self::Model(id) => Act::Model(id),
            Self::Effort(level) => Act::Effort(level),
            Self::Compact => Act::Compact,
            Self::AutoApprove(on) => Act::AutoApprove(on),
            Self::Menu => Act::Open(drive::Menu::Model),
            Self::Pick(row) => Act::Pick(row),
            Self::Key(key) => Act::Answer(key),
            // A side question (`/btw …`) is followed for its answer by
            // whoever types it. Line breaks stay: pasted, they don't send
            // it (see `chat_send`).
            Self::Send(line) => Act::Line(line),
            Self::Answer { ask, reply, answers } => return ChatOp::Answer { ask, reply, answers },
            Self::CompactSend(text) => return ChatOp::CompactSend { text },
            Self::TakeBack => return ChatOp::TakeBack,
        })
    }
}

/// Have the agent in `pane` do `press`, as its chat would: the flow daemon
/// does it, or the desktop running the project's flow (`Act::Chat`). A
/// take-back answers the words taken back, when the daemon held them (a
/// desktop puts them back in its own chat). What the rest come to later
/// shows on the pane's next read (`told`).
pub(super) fn press(project: &str, pane: &str, press: Press) -> Result<Option<String>, Reply> {
    let failed = press.failed();
    let op = press.op();
    if let ChatOp::Drive(act) = &op
        && let Err(refusal) = drive::given(act)
    {
        return Err(Reply::error(refusal.status(), &format!("{failed}: {refusal}")));
    }
    let (project, _) = agent_of(project, pane)?;
    let pane = pane.to_owned();
    let done = match op {
        ChatOp::TakeBack => flow_link::act(&project.id, "", acted::ChatTakeBack { pane }),
        op => (flow_link::command(&project.id, "", crate::flow::Act::Chat { pane, op }).done())
            .map(|_| None),
    };
    done.map_err(|err| match err {
        Failed::Refused { why, .. } => Reply::error(409, &format!("{failed}: {why}")),
        err => Reply::error(502, &format!("{failed}: {}", err.why())),
    })
}

/// The agent in `pane` of `project` the phone may read and type to, and
/// what to call it: any agent herdr runs in the project's session. Never a
/// plain shell.
fn agent_of(project: &str, pane: &str) -> Result<(Project, String), Reply> {
    let project = project_of(project)?;
    let (agents, workspaces) = session_agents(&project.session)
        .map_err(|err| Reply::error(502, &format!("Couldn't ask herdr: {err}")))?;
    let agent = (agents.iter().find(|a| a.pane_id == pane))
        .ok_or_else(|| Reply::error(404, "No such agent"))?;
    let ws = workspaces
        .iter()
        .find(|w| w.workspace_id == agent.workspace_id);
    let label = workspace_agent_label(agent, ws.map(|w| w.label.as_str()));
    Ok((project, label))
}

/// How long agent pane `pane` of `project`'s turn has run, in seconds,
/// while it works (`status`) and asks nothing (`unasked`), as its chat says
/// it: its user's last words in `items` date the turn, else when this
/// server first saw it working (`chat::Turn`).
fn turn_took(
    project: &str,
    pane: &str,
    status: Option<AgentStatus>,
    unasked: bool,
    items: Option<&[crate::chat::Item]>,
) -> Option<u64> {
    static TURNS: LazyLock<Mutex<HashMap<(String, String), crate::chat::Turn>>> =
        LazyLock::new(Mutex::default);
    let now = crate::ai_work::now_ms();
    let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    let key = (project.to_owned(), pane.to_owned());
    let Some(status) = status else {
        turns.remove(&key);
        return None;
    };
    let turn = turns.entry(key).or_default();
    turn.note(status, now);
    if status != AgentStatus::Working || !unasked {
        return None;
    }
    let since = turn.since(items.unwrap_or_default())?;
    Some(now.saturating_sub(since) / 1000)
}

/// The models the CLI that lists its own lists (`chat::model::read_from`),
/// read once on a thread of their own: none till then, or when it failed.
fn listed_models() -> Vec<Offer> {
    static LISTED: LazyLock<Mutex<Option<Vec<Offer>>>> = LazyLock::new(Mutex::default);
    static READ: Once = Once::new();
    READ.call_once(|| {
        let Some(base) = crate::chat::model::read_from() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("web models".into())
            .spawn(move || {
                let agent = integrations::by_command(base);
                match agent.list_models(base) {
                    Ok(offers) => {
                        *LISTED.lock().unwrap_or_else(PoisonError::into_inner) = Some(offers);
                    }
                    Err(why) => tracing::warn!("web: reading {base}'s models: {why}"),
                }
            });
        if let Err(err) = spawned {
            tracing::warn!("web: reading the models: {err}");
        }
    });
    let listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    listed.clone().unwrap_or_default()
}

/// The models a pane's chat offers (`offers`), for an agent switched by a
/// typed line, the one it is on, and that one's id among them: `(models,
/// model, model_id)`. Empty for an agent gerdr can't switch so.
fn pane_models(offers: Option<&Offers>) -> (Vec<Offer>, Option<String>, Option<String>) {
    let Some(offers) = offers.filter(|o| o.models.how.typed()) else {
        return (Vec::new(), None, None);
    };
    (offers.models.list.clone(), offers.models.on.clone(), offers.model_id())
}

/// The slash commands the agent in `pane` takes (as `agent_of` finds it), for the
/// reply box's `/` menu: `[{name, about, hint}]`, none when herdr finds no
/// agent there.
pub(super) fn commands(project: &str, pane: &str) -> Reply {
    let (project, _) = match agent_of(project, pane) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
    let agents = match herdr.agent_list() {
        Ok(agents) => agents,
        Err(err) => return Reply::error(502, &format!("Couldn't ask herdr: {err}")),
    };
    let listed = (agents.iter().find(|a| a.pane_id == pane))
        .and_then(|a| {
            let kind = crate::chat::source::kind(a)?;
            Some(crate::chat::commands::here(kind, a.cwd.as_deref()?))
        })
        .unwrap_or_default();
    let listed: Vec<Value> = (listed.iter())
        .map(|c| json!({ "name": c.name, "line": c.line(), "about": c.about, "hint": c.hint }))
        .collect();
    Reply::json(&Value::Array(listed))
}

/// An agent pane as the web's agent tab draws it (`pane`): its screen or
/// its chat, its ask and side questions, and the row under its reply box.
#[derive(Debug, Default)]
pub(super) struct AgentPage {
    pub(super) label: String,
    pub(super) title: Option<String>,
    /// Its screen's lines, with their colours.
    pub(super) text: String,
    /// Its scrollback holds more than `text`.
    pub(super) more: bool,
    pub(super) ask: Option<crate::chat::live::WebAsk>,
    /// How long its turn has run, in seconds, while it works.
    pub(super) working: Option<u64>,
    pub(super) sides: Vec<crate::chat::btw::WebSide>,
    pub(super) suggestion: Option<String>,
    pub(super) modes: Vec<String>,
    pub(super) mode: Option<String>,
    pub(super) models: Vec<Offer>,
    pub(super) model: Option<String>,
    pub(super) model_id: Option<String>,
    /// How full its context is, as gerdr's chat head says it.
    pub(super) context: Option<String>,
    pub(super) context_over: bool,
    pub(super) chat: Option<Vec<chat::ChatRow>>,
    /// Its own model menu while it shows.
    pub(super) picker: Option<Menu>,
    /// It picks its model in a menu of its own.
    pub(super) menu: bool,
    pub(super) efforts: Vec<&'static str>,
    pub(super) effort: Option<String>,
    pub(super) compact: bool,
    /// Send compacts first (`compact_send::compact_first`).
    pub(super) compact_first: bool,
    /// A reply waits for the compact.
    pub(super) held: bool,
    pub(super) given_back: Option<String>,
    /// Why what was typed to it failed.
    pub(super) told: Vec<String>,
    pub(super) auto_approve: Option<String>,
}

/// Agent pane `pane` as the agent tab draws it, its screen's last `lines`
/// lines with their colours (`PANE_LINES` when not a number), or `all` its
/// scrollback, plain. Only a pane an agent runs in (see `agent_of`): not
/// the user's own shells. A Claude Code pane on the alternate screen keeps
/// no scrollback: read deeper, it gives the end of its chat's transcript,
/// then its screen.
pub(super) fn pane(project: &str, pane: &str, lines: &str) -> Result<AgentPage, String> {
    let (project, label) = agent_of(project, pane).map_err(|reply| reply.why())?;
    let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
    // Its title, for the page's head, and what it suggests saying next.
    let agent =
        (herdr.agent_list().ok()).and_then(|agents| agents.into_iter().find(|a| a.pane_id == pane));
    let title = agent.as_ref().and_then(|a| a.shown_title());
    let agent_kind = agent.as_ref().and_then(crate::chat::source::kind);
    // What its agent's screen says, read as the desktop's chat reads it.
    let facts = match agent_kind.map(|_| Screen::read(&mut herdr, pane)) {
        Some(Ok(screen)) => screen::facts(agent_kind, &screen),
        Some(Err(why)) => {
            tracing::debug!("phone: the screen of pane {pane}: {why}");
            ScreenFacts::default()
        }
        None => ScreenFacts::default(),
    };
    let suggestion = (agent.as_ref())
        .filter(|a| crate::chat::suggests(a))
        .and(facts.suggestion.clone());
    // Its models are read from its CLI: this server reads them once.
    let read = agent_kind.is_some_and(crate::chat::model::read);
    let listed = match read {
        true => listed_models(),
        false => Vec::new(),
    };
    // Its ask, side questions, a reply held, its tools running: as the
    // flow daemon holds them, or the desktop running the project's flow.
    let answer = flow_link::chat_of(&project.id, pane).unwrap_or_else(|why| {
        tracing::debug!("web: the chat of pane {pane}: {why}");
        flow_link::PaneChat::default()
    });
    // Its chat: the one gerdr's chat found (its hook may have named it),
    // else the one of the session gerdr takes for it, else the one herdr
    // names, else one guessed by folder and time.
    let source = agent.as_ref().map(|agent| match answer.source.clone() {
        Some(found) if Some(found.agent) == agent_kind => Ok(found),
        _ => {
            let mut agent = agent.clone();
            if answer.session.is_some() {
                agent.agent_session = answer.session.clone();
            }
            let homes = crate::ai_work::locate::Homes::here().ok_or("no home folder")?;
            crate::chat::tail::find_or_guess(&mut herdr, &agent, &homes)
        }
    });
    let items = source
        .clone()
        .and_then(|source| chat::pane_chat(pane, source));
    let status = agent.as_ref().map(|a| a.agent_status);
    let working = turn_took(&project.id, pane, status, answer.ask.is_none(), items.as_deref());
    // Its chat drawn as gerdr's chat view has it: the page shows that in
    // place of the screen, which stays a button away. The tools its hooks
    // say run come with gerdr's `answer`.
    let cwd = agent.as_ref().and_then(|a| a.cwd.clone());
    let chat_rows = items.as_deref().map(|items| {
        let home = crate::home_dir();
        chat::chat_rows(items, &answer.running, cwd.as_deref(), home.as_deref())
    });
    let all = lines == "all";
    let want = lines
        .parse()
        .unwrap_or(PANE_LINES)
        .clamp(1, PANE_STYLED_MAX);
    let rows = herdr.pane_scrollback_rows(pane).ok();
    // Its transcript, for its model, and for its words with no scrollback.
    let transcript =
        agent_kind.and_then(|kind| integrations::of(kind).pane_transcript(&mut herdr, pane));
    let chat = transcript.clone().filter(|_| rows == Some(0));
    // What its chat offers, by its transcript and screen, as the desktop's
    // chat has it; its lists once gerdr says its models. The transcript is
    // the one herdr names, else its chat as found: a chat its hook named
    // has no id in herdr.
    let found = source.as_ref().and_then(|s| s.as_ref().ok());
    let context = found
        .and_then(|source| crate::ai_work::context::read(source.agent, &source.path, &source.id));
    let told_in = transcript.as_deref().or(found.map(|s| s.path.as_path()));
    let offered = agent_kind.map(|kind| {
        let agent = integrations::of(kind);
        let mut said = Said::default();
        let told = Told {
            model: agent.model_now(told_in),
            effort: agent.effort_now(told_in),
            context,
        };
        said.told(told, false);
        said.shown(&facts, false);
        (kind, offers::of(kind, &said))
    });
    let offers = offered.clone().map(|(kind, offers)| {
        let agent = integrations::of(kind);
        offers.listed(kind, &listed, |model| agent.efforts(model))
    });
    let offers = offers.as_ref();
    // The modes it offers and the one its screen shows.
    let base = offered.as_ref().map(|(_, offers)| offers);
    let mode = base
        .filter(|o| !o.modes.list.is_empty())
        .and_then(|o| o.modes.on.clone());
    // An agent picking its model in a menu of its own: the menu while it
    // shows, the model it is on, a button that opens the menu.
    let menu = agent_kind.is_some_and(|k| integrations::caps(k).model == ModelSwitch::OwnMenu);
    let compact = base.is_some_and(|o| o.compact.is_some());
    let (models, mut model, model_id) = pane_models(offers);
    if menu {
        model = offers.and_then(|o| o.models.on.clone());
    }
    // Its effort: the levels its model has, for one gerdr can switch (typed
    // or in its own menu), and the one it is on.
    let effort = (offers.and_then(|o| o.efforts.on.clone()))
        .map(|e| integrations::effort::named(&e).map_or(e, str::to_owned));
    // What Send does, as gerdr's chat decides it from its context and the
    // settings' limit.
    let limit = crate::config::load().chat.compact_above;
    let read = match &chat {
        Some(path) if all || want > PANE_LINES => herdr
            .pane_read(pane, "visible", PANE_LINES)
            .map(|screen| (chat_and_screen(path, &screen), false)),
        _ => {
            let text = match all {
                true => herdr.pane_scrollback(pane).map(|(text, _)| text),
                false => herdr.pane_styled(pane, want),
            };
            // An app on the alternate screen has no scrollback: its screen.
            let text = text.and_then(|text| match text.trim().is_empty() {
                true => herdr.pane_read(pane, "visible", PANE_LINES),
                false => Ok(text),
            });
            // The rows above its screen, wrapped: at worst one more read, of all.
            text.map(|text| {
                let more = chat.is_some()
                    || (!all && rows.is_some_and(|rows| rows > text.lines().count() as u64));
                (text, more)
            })
        }
    };
    let (text, more) = read.map_err(|err| format!("Couldn't read the pane: {err}"))?;
    Ok(AgentPage {
        label,
        title,
        text,
        more,
        ask: answer.ask,
        working,
        sides: answer.sides,
        suggestion,
        modes: base.map_or_else(Vec::new, |o| o.modes.list.clone()),
        mode,
        models,
        model,
        model_id,
        context: context.map(|c| c.said_over(limit)),
        context_over: context.is_some_and(|c| c.over(limit)),
        chat: chat_rows,
        picker: facts.own_menu.clone().filter(|_| menu),
        menu,
        efforts: offers.map_or_else(Vec::new, |o| o.efforts.list.clone()),
        effort,
        compact,
        compact_first: crate::chat::compact_send::compact_first(context.as_ref(), limit, compact, ""),
        held: answer.held,
        given_back: answer.given_back,
        told: answer.told,
        auto_approve: offers.and_then(|o| o.auto_approve.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_checked_before_its_agent_is_looked_for() {
        let status = |p: Press| press("no-such", "w1:p1", p).expect_err("no agent").status;
        assert_eq!(status(Press::Model("opus; rm".into())), 400);
        assert_eq!(status(Press::Send(" ".into())), 400);
        // Fine ones, for an agent that isn't there.
        assert_eq!(status(Press::Pick("GPT-6".into())), 404);
        assert_eq!(status(Press::TakeBack), 404);
        assert_eq!(commands("no-such", "p1").status, 404);
        assert_eq!(pane_models(None), (Vec::new(), None, None));
    }

    #[test]
    fn cursors_model_reads_off_the_bottom_of_a_long_scrollback() {
        // Its chat ran long: an earlier folder row far up, with a row under
        // it that reads as a model in screen order.
        let mut text = String::from("  ~/old · main\n  Sonnet 9 · 1% · 1 file edited\n");
        text.push_str(&"● a step of its work\n".repeat(300));
        text.push_str(include_str!("../chat/fixtures/screen/cursor-idle.ansi"));
        // The page's model is this, when Cursor's own chats name none: not
        // asked of its chats here, which are read on this machine.
        let said = screen::facts(Some(crate::ai_work::AgentKind::Cursor), &Screen::parse(&text)).model;
        assert_eq!(said.as_deref(), Some("Composer 2.5 Fast"));
    }
}
