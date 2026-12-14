//! What the flow daemon's chat holds for a web client while no desktop runs
//! a project (ADR 0018): the agents' live word (`chat::live`) for the
//! herdr sessions no desktop listens for, their asks waiting here for an
//! answer; side questions followed; a reply held for its agent's compact;
//! and what came of what the daemon typed. A desktop listening for its
//! session takes the socket over (`chat::live::bind`), and its asks with it.

use std::{
    collections::{BTreeSet, HashMap},
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use serde_json::{Value, json};

use crate::chat::{
    btw::{self, Follow, Side, SideState},
    compact_send::{self, Held, Step},
    live::{self, Answer, Answers, AskReply, Asks, HeldAsk, LiveEvent, PaneLive, PendingAsk, What},
};
use crate::panes::herdr::{AgentSession, AgentStatus, Herdr};
use crate::sys::ipc::{Listener, Stream};

/// The most one hook's connection may send.
const CONNECTION_MAX: u64 = 4 << 20;

/// A pane of a project's session.
pub(super) type Key = (String, String);

/// What the daemon heard and holds of the agent panes, shared with the
/// threads reading the hooks and following side questions.
#[derive(Default)]
pub(super) struct Heard {
    /// The asks waiting, by project.
    asks: HashMap<String, Asks>,
    running: HashMap<Key, PaneLive>,
    sessions: HashMap<Key, AgentSession>,
    sides: HashMap<Key, Vec<Side>>,
    held: HashMap<Key, Held>,
    /// A reply held that couldn't go: the words, for the web's reply box.
    given_back: HashMap<Key, String>,
    /// What went wrong typing to it, for the web to say.
    told: HashMap<Key, Vec<String>>,
    /// Its menu's free-answer row was picked: the web's reply box takes it.
    write: BTreeSet<Key>,
    next_conn: u64,
}

/// The daemon's side of the agents' live word.
#[derive(Default)]
pub(super) struct Live {
    heard: Arc<Mutex<Heard>>,
    /// The sockets listened on, by project.
    listening: HashMap<String, (PathBuf, Listener)>,
}

fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    pub(super) fn heard(&self) -> MutexGuard<'_, Heard> {
        lock(&self.heard)
    }

    /// Listen for the sessions of `projects` (each its project, its live
    /// socket, and whether a desktop runs its flow) that nothing else
    /// listens for; let go of those a desktop took. Take the connections
    /// waiting, and give back the asks that waited too long.
    pub(super) fn tick(&mut self, projects: &[(String, PathBuf, bool)]) {
        let gone: Vec<String> = (self.listening.keys())
            .filter(|p| !projects.iter().any(|(q, ..)| q == *p))
            .cloned()
            .collect();
        for project in gone {
            self.let_go(&project);
        }
        for (project, path, desktop) in projects {
            match self.listening.get(project) {
                Some(_) => {
                    if !self.still_mine(project) {
                        tracing::info!("flow: a desktop listens for {project}'s agents now");
                        self.let_go(project);
                    }
                }
                // A desktop runs it, or something else answers there.
                None if *desktop || Stream::connect(path).is_ok() => {}
                None => match live::bind(path) {
                    Ok(listener) => {
                        tracing::info!("flow: hearing {project}'s agents at {}", path.display());
                        self.listening
                            .insert(project.clone(), (path.clone(), listener));
                        self.accept(project);
                    }
                    Err(err) => tracing::warn!("flow: hearing {project}'s agents: {err}"),
                },
            }
        }
        let now = Instant::now();
        let mut heard = self.heard();
        let due: Vec<HeldAsk> = (heard.asks.values_mut())
            .flat_map(|asks| asks.due(now, |_| false))
            .collect();
        drop(heard);
        due.into_iter().for_each(live::pass);
    }

    /// Whether project `project`'s socket is still this daemon's: a
    /// connection made to it now waits here. Every connection waiting is
    /// taken, the one made to look included (it says nothing).
    fn still_mine(&mut self, project: &str) -> bool {
        let Some((path, _)) = self.listening.get(project) else {
            return false;
        };
        let look = Stream::connect(path);
        let taken = self.accept(project);
        drop(look);
        taken > 0
    }

    /// Take the connections waiting on project `project`'s socket, each
    /// read on a thread of its own: how many.
    fn accept(&mut self, project: &str) -> usize {
        let Some((_, listener)) = self.listening.get(project) else {
            return 0;
        };
        let mut n = 0;
        while let Ok(stream) = listener.accept() {
            n += 1;
            if let Err(err) = stream.set_nonblocking(false) {
                tracing::debug!("flow: a hook's connection: {err}");
                continue;
            }
            let conn = {
                let mut heard = self.heard();
                heard.next_conn += 1;
                heard.next_conn
            };
            let (heard, project) = (self.heard.clone(), project.to_owned());
            let spawned = std::thread::Builder::new()
                .name("flow live".into())
                .spawn(move || read(&heard, &project, conn, stream));
            if let Err(err) = spawned {
                tracing::warn!("flow: reading a hook: {err}");
            }
        }
        n
    }

    /// Stop listening for project `project`'s agents: its asks go back to
    /// their TUIs.
    fn let_go(&mut self, project: &str) {
        self.listening.remove(project);
        let asks = self.heard().asks.remove(project);
        for held in asks
            .into_iter()
            .flat_map(|mut asks| asks.drain().collect::<Vec<_>>())
        {
            live::pass(held);
        }
    }

    /// Follow side question `question`, just typed to pane `key`'s agent
    /// on the herdr session at `socket`, on a thread of its own, if its
    /// agent answers them in a panel gerdr reads.
    pub(super) fn follow_side(&self, key: Key, socket: PathBuf, question: String) {
        let heard = self.heard.clone();
        let spawned = std::thread::Builder::new()
            .name("flow side question".into())
            .spawn(move || {
                let mut herdr = Herdr::on_socket(socket);
                let agent = (herdr.agent_list().ok())
                    .and_then(|agents| agents.into_iter().find(|a| a.pane_id == key.1));
                let kind = (agent.as_ref())
                    .and_then(crate::chat::source::kind)
                    .filter(|k| crate::agents::integrations::caps(*k).side);
                let Some(kind) = kind else {
                    return;
                };
                let mut side = Side::new(&question, crate::ai_work::now_ms());
                side.session = (lock(&heard).sessions.get(&key).cloned())
                    .or_else(|| agent.and_then(|a| a.agent_session));
                let n = {
                    let mut heard = lock(&heard);
                    let list = heard.sides.entry(key.clone()).or_default();
                    list.push(side.clone());
                    list.len() - 1
                };
                let put = |side: Side| {
                    if let SideState::Failed(why) = &side.state {
                        tracing::warn!("flow: the side question in pane {}: {why}", key.1);
                    }
                    let mut heard = lock(&heard);
                    if let Some(slot) = heard.sides.get_mut(&key).and_then(|l| l.get_mut(n)) {
                        *slot = side;
                    }
                    true
                };
                crate::chat::view::follow_side(
                    &mut herdr,
                    &key.1,
                    kind,
                    Follow::new(side, Instant::now()),
                    put,
                );
            });
        if let Err(err) = spawned {
            tracing::warn!("flow: following a side question: {err}");
        }
    }
}

/// Read connection `conn`'s events, from project `project`'s hooks, till
/// it closes: then its asks wait no more.
fn read(heard: &Mutex<Heard>, project: &str, conn: u64, stream: Stream) {
    let Ok(answer_on) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new((&stream).take(CONNECTION_MAX)).lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<LiveEvent>(&line) {
            Ok(event) => lock(heard).hear(project, event, conn, &answer_on),
            Err(err) if !line.trim().is_empty() => {
                tracing::debug!("flow: a hook's line it can't read: {err}");
            }
            Err(_) => {}
        }
    }
    if let Some(asks) = lock(heard).asks.get_mut(project) {
        asks.closed(conn);
    }
}

impl Heard {
    /// Take in what pane `event.pane`'s agent of project `project` says,
    /// by connection `conn` (`stream`, to answer an ask on).
    pub(super) fn hear(&mut self, project: &str, mut event: LiveEvent, conn: u64, stream: &Stream) {
        let now = live::now_ms();
        if event.at_ms <= 0 || event.at_ms > now {
            event.at_ms = now;
        }
        let key = (project.to_owned(), event.pane.clone());
        match event.what {
            What::Session { kind, value } => {
                let session = AgentSession {
                    source: live::SOURCE.into(),
                    agent: event.agent,
                    kind,
                    value,
                };
                self.sessions.insert(key, session);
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
                let Ok(stream) = stream.try_clone() else {
                    return;
                };
                let held = HeldAsk {
                    pane: event.pane,
                    conn,
                    stream,
                    call: None,
                    asked: PendingAsk {
                        ask,
                        tool,
                        gist,
                        input,
                        questions,
                        choices,
                        plan,
                        tui_prompts,
                        since: Instant::now(),
                    },
                };
                let running = (self.running.get(&key)).map_or(&[][..], |l| &l.running[..]);
                let running = running.to_vec();
                // No screen shows here: it waits for a web client's card.
                let asks = self.asks.entry(key.0).or_default();
                if let Some(held) = asks.ask(held, &running, false) {
                    live::pass(held);
                }
            }
            What::AskGone { ask } => {
                if let Some(asks) = self.asks.get_mut(project) {
                    drop(asks.take(&ask));
                }
            }
            what => {
                if let Some(asks) = self.asks.get_mut(project) {
                    asks.hear(&key.1, &what).into_iter().for_each(live::pass);
                }
                (self.running.entry(key).or_default()).hear(&what, event.at_ms);
            }
        }
    }

    /// Answer ask `ask` of pane `key` with `reply`, and its questions with
    /// `answers`: whether it still waited.
    pub(super) fn answer(
        &mut self,
        key: &Key,
        ask: &str,
        reply: AskReply,
        answers: Option<Answers>,
    ) -> bool {
        let Some(asks) = self.asks.get_mut(&key.0) else {
            return false;
        };
        if !asks.get(ask).is_some_and(|held| held.pane == key.1) {
            return false;
        }
        let Some(mut held) = asks.take(ask) else {
            return false;
        };
        let answer = Answer {
            ask: ask.to_owned(),
            reply,
            answers,
            message: None,
        };
        live::answer(&mut held.stream, &answer);
        true
    }

    /// Whether pane `key`'s agent answers a side question now: its panel
    /// would take the keys.
    pub(super) fn aside(&self, key: &Key) -> bool {
        (self.sides.get(key).into_iter().flatten()).any(|s| s.state == SideState::Answering)
    }

    /// Hold `held` for pane `key`'s compact: refused while one waits.
    pub(super) fn hold(&mut self, key: Key, held: Held) -> Result<(), String> {
        if self.held.contains_key(&key) {
            return Err("a reply waits for the compact already".into());
        }
        self.held.insert(key, held);
        Ok(())
    }

    /// Take back the reply held for pane `key`'s compact: its words.
    pub(super) fn take_back(&mut self, key: &Key) -> Option<String> {
        self.held.remove(key).map(|held| held.words)
    }

    /// The replies held to send now, as each agent stands (`status`, none:
    /// gone); those that can't go are given back to the web's reply box.
    pub(super) fn held_step(
        &mut self,
        status: impl Fn(&Key) -> Option<AgentStatus>,
        now: Instant,
    ) -> Vec<(Key, String)> {
        let mut send = Vec::new();
        let keys: Vec<Key> = self.held.keys().cloned().collect();
        for key in keys {
            let Some(held) = self.held.get_mut(&key) else {
                continue;
            };
            match compact_send::step(held, status(&key), None, now) {
                Step::Wait => continue,
                Step::Send => {
                    if let Some(held) = self.held.remove(&key) {
                        send.push((key, held.line));
                    }
                }
                Step::GiveBack(why) => {
                    tracing::warn!("flow: the reply held for pane {}: {why}", key.1);
                    if let Some(held) = self.held.remove(&key) {
                        let before = self.given_back.remove(&key).unwrap_or_default();
                        let words = compact_send::merged(&before, &held.words);
                        self.given_back.insert(key, words);
                    }
                }
            }
        }
        send
    }

    /// What typing to pane `key` came to: `why` it failed, said to the web.
    pub(super) fn tell(&mut self, key: Key, why: String) {
        self.told.entry(key).or_default().push(why);
    }

    /// The free-answer row of pane `key`'s menu was picked.
    pub(super) fn write_it(&mut self, key: Key) {
        self.write.insert(key);
    }

    /// What pane `key` says for a web client's chat: what the daemon heard
    /// and holds of it, and what came of what it typed (taken by this read).
    pub(super) fn chat_of(&mut self, key: &Key) -> Value {
        let ask = (self.asks.get(&key.0)).and_then(|asks| asks.shown(&key.1));
        let sides = self.sides.get(key).map(Vec::as_slice).unwrap_or_default();
        let running = (self.running.get(key)).map_or(&[][..], |l| &l.running[..]);
        json!({
            "ask": ask.map(live::ask_json),
            "sides": btw::sides_json(sides),
            "held": self.held.contains_key(key),
            "given_back": self.given_back.remove(key),
            "running": running,
            "session": self.sessions.get(key),
            "told": self.told.remove(key).unwrap_or_default(),
            "write": self.write.remove(key),
        })
    }
}

/// Project `project`'s live socket: the one its herdr session's agents
/// tell, as a desktop following that session listens on it.
pub(super) fn socket_of(session: &str) -> Option<PathBuf> {
    live::socket_for(&crate::panes::herdr::socket_path(session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::live::tests::TempDir;
    use std::io::Write;

    fn event(pane: &str, what: What) -> LiveEvent {
        LiveEvent {
            pane: pane.into(),
            agent: "claude".into(),
            at_ms: 1,
            what,
        }
    }

    fn ask(id: &str) -> What {
        What::Ask {
            ask: id.into(),
            tool: "Bash".into(),
            gist: "rm x".into(),
            input: "rm x".into(),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: false,
            tui_prompts: false,
        }
    }

    #[test]
    fn an_ask_heard_waits_for_the_web_and_its_answer_goes_on_its_connection() {
        let (hook, here) = Stream::pair().unwrap();
        let mut heard = Heard::default();
        heard.hear("p", event("w1:p2", ask("a1")), 1, &here);
        let key = ("p".to_owned(), "w1:p2".to_owned());
        let chat = heard.chat_of(&key);
        assert_eq!(chat["ask"]["ask"], "a1");
        assert_eq!(chat["ask"]["gist"], "rm x");
        let other = ("q".to_owned(), "w1:p2".to_owned());
        assert!(
            heard.chat_of(&other)["ask"].is_null(),
            "another project's pane"
        );
        assert!(!heard.answer(&other, "a1", AskReply::Allow, None));
        assert!(heard.answer(&key, "a1", AskReply::Deny, None));
        assert!(
            !heard.answer(&key, "a1", AskReply::Deny, None),
            "answered already"
        );
        let mut line = String::new();
        BufReader::new(hook).read_line(&mut line).unwrap();
        let answer: Answer = serde_json::from_str(&line).unwrap();
        assert_eq!((answer.ask.as_str(), answer.reply), ("a1", AskReply::Deny));
        assert!(heard.chat_of(&key)["ask"].is_null());
    }

    #[test]
    fn a_hook_read_on_its_thread_is_heard_and_its_close_drops_its_asks() {
        let heard = Mutex::new(Heard::default());
        let (mut hook, here) = Stream::pair().unwrap();
        let line = serde_json::to_string(&event("w1:p2", ask("a1"))).unwrap();
        writeln!(hook, "{line}").unwrap();
        let tool = What::ToolStart {
            call: "c1".into(),
            name: "Bash".into(),
            gist: "ls".into(),
        };
        let line = serde_json::to_string(&event("w1:p3", tool)).unwrap();
        writeln!(hook, "{line}").unwrap();
        hook.shutdown(std::net::Shutdown::Both).unwrap();
        read(&heard, "p", 7, here);
        let mut heard = lock(&heard);
        let key = |pane: &str| ("p".to_owned(), pane.to_owned());
        assert!(
            heard.chat_of(&key("w1:p2"))["ask"].is_null(),
            "closed: dropped"
        );
        assert_eq!(heard.chat_of(&key("w1:p3"))["running"][0]["gist"], "ls");
    }

    #[test]
    fn a_reply_held_goes_after_the_compact_or_comes_back_to_the_web() {
        let mut heard = Heard::default();
        let key = ("p".to_owned(), "w1:p2".to_owned());
        let held = || Held::new("hi".into(), "hi".into(), Vec::new(), true);
        heard.hold(key.clone(), held()).unwrap();
        assert!(heard.hold(key.clone(), held()).is_err(), "one at a time");
        assert_eq!(heard.chat_of(&key)["held"], true);
        let now = Instant::now();
        let working = |_: &Key| Some(AgentStatus::Working);
        assert!(heard.held_step(working, now).is_empty());
        let idle = |_: &Key| Some(AgentStatus::Idle);
        assert_eq!(heard.held_step(idle, now), vec![(key.clone(), "hi".into())]);
        heard.hold(key.clone(), held()).unwrap();
        assert!(heard.held_step(|_: &Key| None, now).is_empty());
        let chat = heard.chat_of(&key);
        assert_eq!(
            (chat["held"].clone(), chat["given_back"].clone()),
            (json!(false), json!("hi"))
        );
        assert!(
            heard.chat_of(&key)["given_back"].is_null(),
            "taken by the read"
        );
        heard.hold(key.clone(), held()).unwrap();
        assert_eq!(heard.take_back(&key).as_deref(), Some("hi"));
        assert_eq!(heard.take_back(&key), None);
    }

    #[test]
    fn what_typing_came_to_is_said_once() {
        let mut heard = Heard::default();
        let key = ("p".to_owned(), "w1:p2".to_owned());
        heard.tell(key.clone(), "no agent runs there".into());
        heard.write_it(key.clone());
        let chat = heard.chat_of(&key);
        assert_eq!(chat["told"], json!(["no agent runs there"]));
        assert_eq!(chat["write"], true);
        let chat = heard.chat_of(&key);
        assert_eq!(
            (chat["told"].clone(), chat["write"].clone()),
            (json!([]), json!(false))
        );
    }

    // The desktop and its apps are Linux only.
    #[cfg(unix)]
    #[test]
    fn a_session_nothing_listens_for_is_heard_and_let_go_when_taken() {
        let dir = TempDir::new();
        let path = dir.path().join("live.sock");
        let mut live = Live::default();
        let projects = vec![("p".to_owned(), path.clone(), false)];
        live.tick(&projects);
        assert!(live.listening.contains_key("p"));
        // A hook's ask, then a desktop taking the socket over.
        let mut hook = Stream::connect(&path).unwrap();
        let line = serde_json::to_string(&event("w1:p2", ask("a1"))).unwrap();
        writeln!(hook, "{line}").unwrap();
        live.tick(&projects);
        let key = ("p".to_owned(), "w1:p2".to_owned());
        let waited = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            !live.heard().chat_of(&key)["ask"].is_null()
        });
        assert!(waited, "the ask is heard");
        let _desktop = live::bind(&path).unwrap();
        live.tick(&projects);
        assert!(!live.listening.contains_key("p"), "let go");
        let mut line = String::new();
        BufReader::new(hook).read_line(&mut line).unwrap();
        let answer: Answer = serde_json::from_str(&line).unwrap();
        assert_eq!(answer.reply, AskReply::Pass, "back to its TUI");
        // A desktop listening there: not taken.
        live.tick(&projects);
        assert!(!live.listening.contains_key("p"));
        // One running the project's flow: not taken either.
        drop(_desktop);
        live.tick(&[("p".to_owned(), path, true)]);
        assert!(!live.listening.contains_key("p"));
    }
}
