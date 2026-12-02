//! "Compact and send": a reply held while its agent compacts its context,
//! then sent once the agent has worked through the compact and is idle
//! again. Agents refuse a line while they work (`commands::compact_now`),
//! so gerdr holds the reply itself: one per pane, from the desktop chat or
//! the phone. A compact that fails gives the reply back to the side that
//! wrote it, merged ahead of what was written since: it is never lost.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{
    commands,
    drive::Act,
    view::{LineFor, chat_mut},
};
use crate::{Gerdr, ai_work::context::Context, panes::herdr::AgentStatus};

/// How long the agent may take to start compacting: past it, the reply is
/// given back.
pub const START_WITHIN: Duration = Duration::from_secs(30);

/// A reply waiting for its agent's compact.
#[derive(Clone, Debug)]
pub struct Held {
    /// What goes to the agent: the words and the attached files' paths.
    pub line: String,
    /// What is given back: the words as written, and the files attached.
    pub words: String,
    pub attached: Vec<PathBuf>,
    /// Written on the phone: given back there.
    pub phone: bool,
    /// The agent was seen working since: the compact.
    pub worked: bool,
    pub at: Instant,
    /// How full the context was when it was held: one read emptier since
    /// says the compact is done, even when no round saw the agent work.
    pub used: Option<u64>,
}

impl Held {
    pub fn new(line: String, words: String, attached: Vec<PathBuf>, phone: bool) -> Self {
        Self {
            line,
            words,
            attached,
            phone,
            worked: false,
            at: Instant::now(),
            used: None,
        }
    }
}

/// What a round of herdr's does to a reply held.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    Send,
    /// Give it back, for this reason.
    GiveBack(&'static str),
}

/// What becomes of `held` now that its agent is `status` (none: gone) and
/// its context holds `used` tokens, as its chat last read.
pub fn step(held: &mut Held, status: Option<AgentStatus>, used: Option<u64>, now: Instant) -> Step {
    let emptier = (held.used.zip(used)).is_some_and(|(was, now)| now < was);
    match status {
        None => Step::GiveBack("its agent is gone"),
        Some(AgentStatus::Working) => {
            held.worked = true;
            Step::Wait
        }
        Some(AgentStatus::Blocked) => Step::GiveBack("the agent waits on an answer"),
        Some(_) if held.worked || emptier => Step::Send,
        Some(_) if now.duration_since(held.at) > START_WITHIN => {
            Step::GiveBack("the agent didn't start compacting")
        }
        Some(_) => Step::Wait,
    }
}

/// Whether a chat's Send compacts first: its agent `compacts`, its
/// `context` is known and at `limit` or past it, and the reply isn't a
/// command (`draft` starting with `/`).
pub fn compact_first(context: Option<&Context>, limit: u64, compacts: bool, draft: &str) -> bool {
    compacts && !draft.trim_start().starts_with('/') && context.is_some_and(|c| c.over(limit))
}

/// The words given back, `held`'s first, a blank line, then `draft`, the
/// words written since.
pub fn merged(held: &str, draft: &str) -> String {
    match (held.trim().is_empty(), draft.trim().is_empty()) {
        (_, true) => held.to_owned(),
        (true, false) => draft.to_owned(),
        (false, false) => format!("{held}\n\n{draft}"),
    }
}

/// What the chat's Send says it does, and the list behind its ▾ offers.
pub const SEND: &str = "Send";
pub const COMPACT_AND_SEND: &str = "Compact and send";
/// Send's label while a reply is held: takes it back.
pub const TAKE_BACK: &str = "Take back";
/// The context's words while a reply is held.
pub const HELD_SAID: &str = "sends after compacting";

impl Gerdr {
    /// Whether pane `pane_id`'s chat's Send compacts first (`compact_first`).
    pub(crate) fn chat_compact_first(&mut self, pane_id: &str) -> bool {
        let limit = self.settings.chat.compact_above;
        let compacts = (self.chat_agent(pane_id))
            .and_then(super::source::kind)
            .and_then(commands::compact_line)
            .is_some();
        chat_mut(&mut self.workspaces, pane_id).is_some_and(|chat| {
            compact_first(
                chat.context.as_ref(),
                limit,
                compacts,
                &chat.draft.line().text,
            )
        })
    }

    /// Have pane `pane_id`'s agent compact its context, `held` sent once it
    /// did. Refused (nothing held) while a reply waits already, or as
    /// `chat_compact` is.
    pub(crate) fn compact_and_send(&mut self, pane_id: &str, mut held: Held) -> Result<(), String> {
        if self.chats.after_compact.contains_key(pane_id) {
            return Err("a reply waits for the compact already".into());
        }
        let agent = self.chat_agent(pane_id).ok_or("its agent is gone")?;
        commands::compact_now(agent)?;
        let facts = self.chat_facts(pane_id);
        self.drive(pane_id, facts, Act::Compact, LineFor::Chat)?;
        held.used = chat_mut(&mut self.workspaces, pane_id)
            .and_then(|chat| chat.context)
            .map(|c| c.used);
        self.chats.after_compact.insert(pane_id.to_owned(), held);
        self.chat_held_sync(pane_id);
        Ok(())
    }

    /// The desktop chat's "Compact and send": its reply held, the reply box
    /// emptied; a refusal keeps it.
    pub(crate) fn chat_compact_send(&mut self, pane_id: &str) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let line = super::files::reply(&chat.draft, &chat.attached);
        if line.is_empty() {
            return;
        }
        let held = Held::new(line, chat.draft.line().text, chat.attached.clone(), false);
        match self.compact_and_send(pane_id, held) {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    chat.draft.clear();
                    chat.attached.clear();
                    chat.stick = true;
                }
                self.show_success("Compacting, then sending your reply".into());
            }
            Err(why) => {
                tracing::warn!("compact and send to the agent in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't compact: {why}"));
            }
        }
    }

    /// Send or give back the replies held, as each agent now stands: on
    /// every round of herdr's.
    pub(crate) fn chats_held_step(&mut self) {
        let now = Instant::now();
        let panes: Vec<String> = self.chats.after_compact.keys().cloned().collect();
        for pane in panes {
            let status = self.chat_agent(&pane).map(|a| a.agent_status);
            let used = (chat_mut(&mut self.workspaces, &pane))
                .and_then(|chat| chat.context)
                .map(|c| c.used);
            let Some(held) = self.chats.after_compact.get_mut(&pane) else {
                continue;
            };
            let step = step(held, status, used, now);
            if step == Step::Wait {
                continue;
            }
            let Some(held) = self.chats.after_compact.remove(&pane) else {
                continue;
            };
            self.chat_held_sync(&pane);
            let failed = match step {
                Step::Send => match self.send_line(&pane, &held.line) {
                    Ok(()) => {
                        if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                            chat.stick = true;
                        }
                        continue;
                    }
                    Err(why) => format!("Couldn't send the reply after the compact: {why}"),
                },
                Step::GiveBack(why) => format!("Couldn't send the reply after the compact: {why}"),
                Step::Wait => continue,
            };
            let went = self.held_give_back(&pane, held);
            tracing::warn!("pane {pane}: {failed}");
            self.show_error(format!("{failed}; {went}"));
        }
    }

    /// The reply held for pane `pane`'s compact, given back by the compact
    /// failing: what is said of it, or nothing when none was held.
    pub(crate) fn held_compact_failed(&mut self, pane: &str) -> Option<String> {
        let held = self.chats.after_compact.remove(pane)?;
        self.chat_held_sync(pane);
        Some(self.held_give_back(pane, held))
    }

    /// Take back the reply held for pane `pane_id`'s compact, from the chat
    /// or (`by_phone`) the phone: it goes back to the side that wrote it.
    /// The words the phone's answer gives it back, empty when they went to
    /// the chat; none when no reply was held.
    pub(crate) fn held_take_back(&mut self, pane_id: &str, by_phone: bool) -> Option<String> {
        let held = self.chats.after_compact.remove(pane_id)?;
        self.chat_held_sync(pane_id);
        if by_phone && held.phone {
            return Some(held.words);
        }
        self.held_give_back(pane_id, held);
        Some(String::new())
    }

    /// Give `held` back to the side that wrote it, merged ahead of what was
    /// written since: the chat's reply box, or the phone's (its next read
    /// of the pane). Where it went, in words; with nowhere to go, the words.
    fn held_give_back(&mut self, pane: &str, held: Held) -> String {
        if held.phone && self.chat_agent(pane).is_some() {
            let before = self.chats.given_back.remove(pane).unwrap_or_default();
            (self.chats.given_back).insert(pane.to_owned(), merged(&before, &held.words));
            // The phone may be elsewhere: a note opens the pane, whose read
            // puts the words back in its box.
            let note = crate::phone::web_push::Note {
                title: "Your reply wasn't sent".into(),
                body: held.words.chars().take(120).collect(),
                tag: format!("given-back:{pane}"),
                url: format!("/#/go/{pane}"),
            };
            self.push_phone(note, false);
            return "your reply is back on the phone".into();
        }
        match chat_mut(&mut self.workspaces, pane) {
            Some(chat) => {
                let draft = merged(&held.words, &chat.draft.line().text);
                chat.draft.set(&draft);
                let mut attached = held.attached;
                for path in chat.attached.drain(..) {
                    if !attached.contains(&path) {
                        attached.push(path);
                    }
                }
                chat.attached = attached;
                chat.focus = super::ChatFocus::Composer;
                "your reply is back in its box".into()
            }
            None => format!("your reply was: {}", held.line),
        }
    }

    /// Pane `pane_id`'s chat told whether a reply waits for its compact.
    fn chat_held_sync(&mut self, pane_id: &str) {
        let held = self.chats.after_compact.contains_key(pane_id);
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            chat.held = held;
        }
    }

    /// Every chat told whether a reply waits for its compact: one shown
    /// after it was held learns it.
    pub(crate) fn chats_held_sync(&mut self) {
        let panes: Vec<String> = self.chats.after_compact.keys().cloned().collect();
        for pane in &panes {
            self.chat_held_sync(pane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> Held {
        Held::new("hi".into(), "hi".into(), Vec::new(), false)
    }

    #[test]
    fn a_reply_held_goes_once_its_agent_worked_and_is_idle_again() {
        let mut h = held();
        let now = h.at;
        assert_eq!(step(&mut h, Some(AgentStatus::Idle), None, now), Step::Wait);
        assert_eq!(
            step(&mut h, Some(AgentStatus::Working), None, now),
            Step::Wait
        );
        assert_eq!(step(&mut h, Some(AgentStatus::Done), None, now), Step::Send);
        // A context read emptier says it compacted, worked seen or not.
        let mut h = held();
        h.used = Some(180_000);
        assert_eq!(
            step(&mut h, Some(AgentStatus::Idle), Some(180_000), now),
            Step::Wait
        );
        assert_eq!(
            step(&mut h, Some(AgentStatus::Idle), Some(9_000), now),
            Step::Send
        );
    }

    #[test]
    fn a_reply_held_is_given_back_when_the_compact_cant_go() {
        let mut h = held();
        let now = h.at;
        assert!(matches!(step(&mut h, None, None, now), Step::GiveBack(_)));
        let mut h = held();
        h.worked = true;
        let blocked = step(&mut h, Some(AgentStatus::Blocked), None, now);
        assert!(matches!(blocked, Step::GiveBack(_)));
        let mut h = held();
        let late = now + START_WITHIN + Duration::from_secs(1);
        let idle = step(&mut h, Some(AgentStatus::Idle), None, late);
        assert!(matches!(idle, Step::GiveBack(_)));
    }

    #[test]
    fn send_compacts_first_only_past_a_known_limit_and_not_for_a_command() {
        let big = Context {
            used: 180_000,
            window: Some(1_000_000),
        };
        assert!(compact_first(Some(&big), 150_000, true, "hi"));
        assert!(!compact_first(Some(&big), 150_000, false, "hi"));
        assert!(!compact_first(Some(&big), 200_000, true, "hi"));
        assert!(!compact_first(Some(&big), 0, true, "hi"));
        assert!(!compact_first(None, 150_000, true, "hi"));
        assert!(!compact_first(Some(&big), 150_000, true, "/clear"));
    }

    #[test]
    fn words_given_back_go_ahead_of_those_written_since() {
        assert_eq!(merged("held", ""), "held");
        assert_eq!(merged("held", "new"), "held\n\nnew");
        assert_eq!(merged("", "new"), "new");
    }
}
