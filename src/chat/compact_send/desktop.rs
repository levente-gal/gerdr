//! What a gerdr with a window adds to `compact_send`.

use super::super::{
    commands,
    drive::Act,
    view::{LineFor, chat_mut},
};
use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Whether pane `pane_id`'s chat's Send compacts first (`compact_first`).
    pub(crate) fn chat_compact_first(&mut self, pane_id: &str) -> bool {
        let limit = self.settings.chat.compact_above;
        let Some(offers) = self.chat_offers(pane_id, false) else {
            return false;
        };
        chat_mut(&mut self.workspaces, pane_id).is_some_and(|chat| {
            compact_first(
                offers.context.as_ref(),
                limit,
                offers.compact.is_some(),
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
        held.used = (self.chat_offers(pane_id, false))
            .and_then(|o| o.context)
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
        let line = super::super::files::reply(&chat.draft, &chat.attached);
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
            let used = (self.chat_offers(&pane, false))
                .and_then(|o| o.context)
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
                url: format!("/go?pane={}", crate::phone::encode(pane)),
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
                chat.focus = super::super::ChatFocus::Composer;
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
