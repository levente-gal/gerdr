//! What a gerdr with a window adds to `plan_review`.

use super::*;
use crate::{Gerdr, panes::herdr::AgentStatus};

impl Gerdr {
    /// The chat of pane `pane_id`, among the panes and those whose window
    /// is still to come.
    fn plan_chat(&self, pane_id: &str) -> Option<&PaneChat> {
        super::super::view::chat_of(&self.workspaces, pane_id)
    }

    /// The text of plan item `item_id` in pane `pane_id`'s chat, if it
    /// still has it.
    pub(crate) fn chat_plan_text(&self, pane_id: &str, item_id: &str) -> Option<String> {
        plan_text(self.plan_chat(pane_id)?, item_id).map(str::to_owned)
    }

    /// Whether pane `pane_id`'s agent waits on the user's answer to the
    /// plan of item `item_id`.
    pub(crate) fn plan_ask_waits(&self, pane_id: &str, item_id: &str) -> bool {
        let ask = self.chats.live.asks.shown(pane_id);
        self.plan_chat(pane_id)
            .is_some_and(|chat| waits_on(chat, ask, item_id))
    }

    /// Allow the plan pane `pane_id`'s agent waits on, as its card's Allow.
    pub(crate) fn allow_plan(&mut self, pane_id: &str) {
        let ask = self.chats.live.asks.shown(pane_id).cloned();
        if let Some(ask) = ask.filter(|ask| ask.plan) {
            self.live_answer(&ask.ask, crate::chat::live::AskReply::Allow);
        }
    }

    /// Send `comments` (Markdown) on plan item `item_id` back to pane
    /// `pane_id`'s agent: as why its plan ask is denied while it waits on
    /// that plan, else in a file a line to it names. Why it couldn't go.
    pub(crate) fn send_plan_back(
        &mut self,
        pane_id: &str,
        item_id: &str,
        comments: &str,
    ) -> Result<(), String> {
        if self.plan_ask_waits(pane_id, item_id) {
            // Shown, its hook still holds on: the deny goes to it.
            if let Some(ask) = self.chats.live.asks.shown(pane_id) {
                let ask = ask.ask.clone();
                self.live_deny(&ask, comments.to_owned());
                return Ok(());
            }
        }
        // Its own menu would take the line's Enter as a choice: Claude's
        // "Ready to code?" given back to its screen would go ahead. Cursor's
        // and Codex's plan menus, shown idle (gerdr counts them as waiting:
        // `PaneChat::screen_wait`), the line leaves itself.
        let blocked = self
            .chat_agent(pane_id)
            .is_some_and(|a| a.agent_status == AgentStatus::Blocked);
        let screen_wait = self.plan_chat(pane_id).is_some_and(|c| c.screen_wait);
        if blocked && !screen_wait {
            return Err("its agent waits on its own menu: answer it there first".into());
        }
        let file = write_back(key(item_id), comments)
            .map_err(|err| format!("couldn't write the comments: {err}"))?;
        let line = back_line(&file)?;
        self.send_line(pane_id, &line)
    }
}
