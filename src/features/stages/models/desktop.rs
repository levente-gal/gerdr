//! What a gerdr with a window adds to `models`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Get ready for reads of the models a CLI lists.
    pub fn watch_listed_models(&mut self) {
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg((agent, read)) = event {
                state.listed_models_read(agent, read);
            }
        });
        match inserted {
            Ok(_) => self.desktop.listed_models.tx = Some(tx),
            Err(err) => tracing::warn!("reading the models agents list: {err}"),
        }
    }

    /// Read the models the CLI `base` runs lists, off the event loop,
    /// unless a read is under way.
    pub(crate) fn read_listed_models(&mut self, base: &str) {
        self.desktop.listed_models.read(base);
    }

    fn listed_models_read(&mut self, agent: &'static str, read: Result<Vec<Offer>, String>) {
        let waiting = self.model_picker_open();
        let models = self.desktop.listed_models.by_agent.entry(agent).or_default();
        match read {
            Ok(offers) => {
                models.offers = offers;
                models.reading = Reading::Idle;
            }
            Err(why) => {
                tracing::warn!("reading {agent}'s models: {why}");
                models.reading = Reading::Failed;
                // A list read before still serves, and with the picker gone
                // no one waits for this: the log has it either way, and the
                // next opening reads again.
                if waiting && models.offers.is_empty() {
                    self.show_error(format!("Couldn't read {agent}'s models: {why}"));
                }
            }
        }
        self.refresh_model_picker();
        self.refresh_chat_lists();
    }
}
