//! gerdr's side of live word (see `super`): the socket, what each event
//! changes, the asks and their answers, and adding the hooks.

use std::{io::Read, path::Path};

use calloop::{
    Interest, Mode, PostAction,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};

use super::{Answer, Answers, AskReply, HeldAsk, LiveEvent, PendingAsk, SOURCE, What};
use crate::{
    Gerdr,
    agents::integrations::common::install::{Changed, undo},
    ai_work::AgentKind,
    chat::view::chat_mut,
    panes::herdr::AgentInfo,
    panes::herdr::AgentSession,
    sys::ipc::Stream,
    ui::menu::MenuAction,
};

/// How often, while any ask waits, gerdr looks for those due (`Asks::due`).
const ASK_LOOK: std::time::Duration = std::time::Duration::from_secs(1);

impl Gerdr {
    /// Hear the agents of the herdr session at `herdr_socket` (see
    /// `super::socket_for`), till gerdr follows another session: its
    /// source goes with the session's.
    pub(crate) fn listen_live(&mut self, herdr_socket: &Path) {
        self.chats.live.sessions.clear();
        for mut held in self.chats.live.asks.drain() {
            let ask = String::new();
            super::answer(
                &mut held.stream,
                &Answer {
                    ask,
                    reply: AskReply::Pass,
                    answers: None,
                    message: None,
                },
            );
        }
        let Some(path) = super::socket_for(herdr_socket) else {
            return tracing::warn!("agent live: no {}", crate::sys::dirs::RUNTIME_VAR);
        };
        let listener = match super::bind(&path) {
            Ok(listener) => listener,
            Err(err) => return tracing::warn!("agent live, {}: {err}", path.display()),
        };
        let source = Generic::new(listener, Interest::READ, Mode::Level);
        let inserted = self
            .loop_handle
            .insert_source(source, |_, listener, state| {
                while let Ok(stream) = listener.accept() {
                    state.live_connection(stream);
                }
                Ok(PostAction::Continue)
            });
        match inserted {
            Ok(token) => {
                self.session.sources.push(token);
                self.chats.live.socket = Some(path);
            }
            Err(err) => tracing::warn!("agent live: {err}"),
        }
    }

    /// Read connection `stream`'s lines as they come, till it closes.
    fn live_connection(&mut self, stream: Stream) {
        if let Err(err) = stream.set_nonblocking(true) {
            return tracing::debug!("agent live: {err}");
        }
        let conn = self.chats.live.next_conn;
        self.chats.live.next_conn += 1;
        let mut buf = Vec::new();
        let source = Generic::new(stream, Interest::READ, Mode::Level);
        let inserted = self
            .loop_handle
            .insert_source(source, move |_, stream, state| {
                let mut stream: &Stream = stream;
                let mut chunk = [0u8; 16 << 10];
                let closed = loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break true,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break false,
                        Err(_) => break true,
                    }
                };
                let (events, too_long) = super::take_lines(&mut buf);
                for event in events {
                    state.live_event(event, conn, stream.try_clone().ok());
                }
                if closed || too_long {
                    state.live_closed(conn);
                    return Ok(PostAction::Remove);
                }
                Ok(PostAction::Continue)
            });
        if let Err(err) = inserted {
            tracing::warn!("agent live: {err}");
        }
    }

    /// Take in what pane `event.pane`'s agent says, by connection `conn`
    /// (`stream`, to answer an ask on).
    pub(crate) fn live_event(&mut self, mut event: LiveEvent, conn: u64, stream: Option<Stream>) {
        let now = super::now_ms();
        if event.at_ms <= 0 || event.at_ms > now {
            event.at_ms = now;
        }
        let pane = event.pane.clone();
        match event.what {
            What::Session { kind, value } => {
                let session = AgentSession {
                    source: SOURCE.into(),
                    agent: event.agent,
                    kind,
                    value,
                };
                if self.chats.hear_session(&pane, session) {
                    self.chats_sync();
                }
            }
            What::Ask {
                ask,
                tool,
                gist,
                input,
                questions,
                choices,
                plan,
                tui_prompts,
            } => {
                let Some(stream) = stream else {
                    return;
                };
                let held = HeldAsk {
                    pane: pane.clone(),
                    conn,
                    stream,
                    call: None,
                    asked: PendingAsk {
                        ask: ask.clone(),
                        tool,
                        gist,
                        input,
                        questions,
                        choices,
                        plan,
                        tui_prompts,
                        since: std::time::Instant::now(),
                    },
                };
                let screen = self.screen_in_sight(&pane);
                let running = (chat_mut(&mut self.workspaces, &pane))
                    .map(|chat| chat.live.running.clone())
                    .unwrap_or_default();
                // Its screen shows, where its TUI doesn't ask beside the
                // wait: the TUI asks, at once.
                if let Some(held) = self.chats.live.asks.ask(held, &running, screen) {
                    return super::pass(held);
                }
                self.live_look();
                // The sidebar and the tab say it waits too (X1).
                self.mark_agent_statuses();
                self.notify_agents();
            }
            // Answered in the TUI or withdrawn: its card goes, no answer.
            What::AskGone { ask } => drop(self.chats.live.asks.take(&ask)),
            what => {
                for held in self.chats.live.asks.hear(&pane, &what) {
                    super::pass(held);
                }
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane)
                    && chat.live.hear(&what, event.at_ms)
                {
                    chat.items = chat.live.timed(chat.items.clone());
                }
            }
        }
        // The transcript has news: read it now, not on the next poll.
        if self.chat_jobs.followed.contains_key(&pane)
            && let Some(tail) = self.chat_jobs.tail.as_ref()
        {
            tail.read(&pane);
        }
    }

    /// Answer ask `ask` with `reply`, if it still waits: its card goes.
    pub(crate) fn live_answer(&mut self, ask: &str, reply: AskReply) {
        self.live_reply(ask, reply, None, None);
    }

    /// Deny ask `ask` telling its agent `message` why, if it still waits:
    /// its card goes.
    pub(crate) fn live_deny(&mut self, ask: &str, message: String) {
        self.live_reply(ask, AskReply::Deny, None, Some(message));
    }

    /// Answer the questions of ask `ask` with `answers`, if it still waits:
    /// its card goes.
    pub(crate) fn live_answers(&mut self, ask: &str, answers: Answers) {
        self.live_reply(ask, AskReply::Allow, Some(answers), None);
    }

    fn live_reply(
        &mut self,
        ask: &str,
        reply: AskReply,
        answers: Option<Answers>,
        message: Option<String>,
    ) {
        // One that waits no more (its hook gone, its time up) has no card.
        let Some(mut held) = self.chats.live.asks.take(ask) else {
            return;
        };
        let ask = ask.to_owned();
        super::answer(
            &mut held.stream,
            &Answer {
                ask,
                reply,
                answers,
                message,
            },
        );
    }

    /// Connection `conn` closed: its asks wait no more.
    fn live_closed(&mut self, conn: u64) {
        self.chats.live.asks.closed(conn);
    }

    /// The asks due go back to their TUIs: those that waited `ASK_WAIT`,
    /// and those whose screen shows but their TUI doesn't ask beside them. Called every
    /// `ASK_LOOK` while any waits (`live_look`), and as `chats_sync` ends.
    pub(crate) fn live_due(&mut self) {
        let mut asks = std::mem::take(&mut self.chats.live.asks);
        let due = asks.due(std::time::Instant::now(), |pane| self.screen_in_sight(pane));
        self.chats.live.asks = asks;
        due.into_iter().for_each(super::pass);
    }

    /// Look for the asks due every `ASK_LOOK`, till none waits.
    fn live_look(&mut self) {
        if std::mem::replace(&mut self.chats.live.looking, true) {
            return;
        }
        let timer = Timer::from_duration(ASK_LOOK);
        let inserted = self.loop_handle.insert_source(timer, |_, _, state| {
            state.live_due();
            if state.chats.live.asks.is_empty() {
                state.chats.live.looking = false;
                return TimeoutAction::Drop;
            }
            TimeoutAction::ToDuration(ASK_LOOK)
        });
        if let Err(err) = inserted {
            self.chats.live.looking = false;
            tracing::warn!("agent live: {err}");
        }
    }

    /// The phone answered ask `ask` of agent pane `pane` with `reply`, and
    /// its questions with `answers`: whether it still waited.
    pub(crate) fn phone_answer(
        &mut self,
        pane: &str,
        ask: &str,
        reply: AskReply,
        answers: Option<Answers>,
    ) -> bool {
        let waits = (self.chats.live.asks.get(ask)).is_some_and(|held| held.pane == pane);
        if waits {
            self.live_reply(ask, reply, answers, None);
        }
        waits
    }

    /// `agent` with the session heard live, over herdr's.
    pub(crate) fn with_live_session(&self, agent: &AgentInfo) -> AgentInfo {
        self.chats.with_live_session(agent)
    }

    /// Add gerdr's hooks to the agents installed here, once a run, unless
    /// the user undid them: a toast says what changed, with Undo (D1). Also
    /// once a run: whether they are the versions gerdr reads.
    pub(crate) fn install_live_hooks(&mut self) {
        if std::mem::replace(&mut self.chats.live.installed, true) {
            return;
        }
        crate::agents::integrations::check_screens();
        if !self.settings.agent_hooks {
            return;
        }
        let Some(home) = crate::home_dir() else {
            return;
        };
        let mut changed: Vec<Changed> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        let mut take = |result: Result<Option<Changed>, String>| match result {
            Ok(Some(c)) => changed.push(c),
            Ok(None) => {}
            Err(err) => failed.push(err),
        };
        for agent in crate::agents::integrations::ALL {
            agent.install_live(&home).into_iter().for_each(&mut take);
        }
        for err in &failed {
            tracing::warn!("agent live: adding gerdr's hooks: {err}");
        }
        if let Some(err) = failed.first() {
            self.show_warning(format!(
                "Agent chats won't hear their agents at once: {err}"
            ));
        }
        if changed.is_empty() {
            return;
        }
        let names = |took_out: bool| -> String {
            (changed.iter().filter(|c| c.took_out == took_out))
                .map(|c| crate::sys::paths::tilde(&c.path, Some(&home)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (added, took_out) = (names(false), names(true));
        let text = match (added.is_empty(), took_out.is_empty()) {
            (false, true) => {
                format!(
                    "Agent chats now hear their agents at once: gerdr added its hooks to {added}"
                )
            }
            (true, false) => format!("gerdr took its old hooks out of {took_out}"),
            _ => format!(
                "Agent chats now hear their agents at once: gerdr added its hooks to {added} \
                 and took its old ones out of {took_out}"
            ),
        };
        self.toast_with(
            text,
            crate::ui::toast::Level::Info,
            Some(("Undo".into(), MenuAction::UndoLiveHooks(changed))),
        );
    }

    /// Put back the files `install_live_hooks` changed, and don't add the
    /// hooks again: `[ui] agent_hooks = false` in the settings file (S3).
    pub(crate) fn undo_live_hooks(&mut self, changed: &[Changed]) {
        let failed: Vec<String> = changed.iter().filter_map(|c| undo(c).err()).collect();
        self.settings.agent_hooks = false;
        if let Err(err) = crate::config::write_bool("ui", "agent_hooks", false) {
            tracing::warn!("agent live: [ui] agent_hooks: {err}");
            return self.show_error(format!("Couldn't save that gerdr adds no hooks: {err}"));
        }
        match failed.first() {
            Some(err) => self.show_error(format!("Couldn't put back what gerdr changed: {err}")),
            None => self.show_success(
                "gerdr put back what it changed; [ui] agent_hooks = true adds its hooks again"
                    .into(),
            ),
        }
    }
}

/// The session heard live for `agent`'s pane, `heard`, if it is that
/// agent's: it beats herdr's, which may be left from an earlier agent in the
/// pane, or (Antigravity's hook) a subagent's.
impl crate::Chats {
    /// Take session `session` that pane `pane`'s agent's hook names; whether
    /// it is a new one.
    fn hear_session(&mut self, pane: &str, session: AgentSession) -> bool {
        if self.live.sessions.get(pane) == Some(&session) {
            return false;
        }
        // A side question's own conversation, known as one at once and not
        // at herdr's next round (`chats_refresh`).
        if let Some(sides) = self.sides.get_mut(pane) {
            crate::chat::btw::note_own(sides, Some(&session));
        }
        self.live.sessions.insert(pane.to_owned(), session);
        true
    }

    /// `agent` with the session heard live, over herdr's.
    fn with_live_session(&self, agent: &AgentInfo) -> AgentInfo {
        let mut agent = agent.clone();
        if let Some(heard) = live_session(&agent, self.live.sessions.get(&agent.pane_id)) {
            agent.agent_session = Some(heard.clone());
        }
        // Not a side question's own conversation, but the one it was asked in.
        if let Some(sides) = self.sides.get(&agent.pane_id) {
            crate::chat::btw::main_of(sides, &mut agent.agent_session);
        }
        agent
    }
}

fn live_session<'a>(
    agent: &AgentInfo,
    heard: Option<&'a AgentSession>,
) -> Option<&'a AgentSession> {
    let kind = |name: &str| AgentKind::of(name);
    let running = kind(agent.agent.as_deref()?);
    heard.filter(|s| kind(&s.agent) == running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_heard_beats_herdrs_when_it_is_the_running_agents() {
        let heard = |agent: &str| AgentSession {
            source: SOURCE.into(),
            agent: agent.into(),
            kind: "path".into(),
            value: "/t.jsonl".into(),
        };
        // herdr kept a Codex chat for the pane Claude runs in now.
        let stale = crate::chat::source::tests::agent("codex", "id", "x");
        let mut claude = stale.clone();
        claude.agent = Some("claude".into());
        assert_eq!(
            live_session(&claude, Some(&heard("claude"))),
            Some(&heard("claude"))
        );
        // herdr names one of Claude's: the heard one still wins (herdr's
        // Antigravity hook names subagents' too).
        let named = crate::chat::source::tests::agent("claude", "path", "/h.jsonl");
        assert_eq!(
            live_session(&named, Some(&heard("claude"))),
            Some(&heard("claude"))
        );
        // A session heard from another agent than the one running: not it.
        assert_eq!(live_session(&claude, Some(&heard("cursor"))), None);
        let mut none = claude.clone();
        none.agent_session = None;
        assert_eq!(
            live_session(&none, Some(&heard("claude"))),
            Some(&heard("claude"))
        );
    }

    #[test]
    fn a_hook_naming_a_side_questions_own_conversation_leaves_the_chat_on_its_main_one() {
        use crate::chat::btw::{Side, SideState};
        let session = |source: &str, v: &str| AgentSession {
            source: source.into(),
            agent: "agy".into(),
            kind: "id".into(),
            value: v.into(),
        };
        let mut chats = crate::Chats::default();
        let asked = Side {
            session: Some(session("herdr:agy", "main")),
            state: SideState::Asked,
            ..Side::new("q", 1)
        };
        chats.sides.insert("p1".into(), vec![asked]);
        // The side question's own conversation starts: the hook names it
        // before herdr's next round does.
        assert!(chats.hear_session("p1", session(SOURCE, "btw")));
        assert!(!chats.hear_session("p1", session(SOURCE, "btw")));
        let agent = crate::chat::source::tests::agent("agy", "id", "main");
        let took = chats.with_live_session(&agent).agent_session;
        assert_eq!(took.map(|s| s.value), Some("main".into()));
        // Not while no side question goes: a new conversation is the chat's.
        chats.sides.clear();
        assert!(chats.hear_session("p1", session(SOURCE, "next")));
        let took = chats.with_live_session(&agent).agent_session;
        assert_eq!(took.map(|s| s.value), Some("next".into()));
    }
}
