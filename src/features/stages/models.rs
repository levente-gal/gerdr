//! The models a feature stage's agent can start on, as the picker opened
//! from its card offers them (see `Gerdr::open_model_picker`). Each agent
//! says what it offers (`Integration::offers`). One whose CLI lists its
//! own (`Integration::models_read`) takes a couple of seconds to, so the
//! list is read off the event loop each time the picker opens, while the
//! list last read shows. A model none offers can be typed.

#[cfg(feature = "desktop")]
mod desktop;

use std::collections::HashMap;

use calloop::channel;

use crate::agents::integrations;

/// A model to offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// What `--model` takes.
    pub id: String,
    /// What it is called.
    pub name: String,
}

/// Where a read of the models a CLI lists stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    #[default]
    Idle,
    Busy,
    /// The last read failed.
    Failed,
}

/// What a read gave, and whose models it read.
type Read = (&'static str, Result<Vec<Offer>, String>);

/// The models one agent's CLI listed, as last read.
#[derive(Default)]
pub struct Listed {
    pub offers: Vec<Offer>,
    pub reading: Reading,
}

/// The models the agents' CLIs listed, by the agent's label.
#[derive(Default)]
pub struct ListedModels {
    by_agent: HashMap<&'static str, Listed>,
    /// Where a read sends what it gave, and whose models it read; `None`
    /// until set up.
    tx: Option<channel::Sender<Read>>,
}

impl ListedModels {
    /// What the agent labelled `agent` listed; none before its first read.
    pub fn of(&self, agent: &str) -> Option<&Listed> {
        self.by_agent.get(agent)
    }

    /// Read the models the CLI `base` runs lists, off the event loop, unless
    /// one of its models is under way.
    pub(crate) fn read(&mut self, base: &str) {
        let Some(tx) = self.tx.clone() else {
            return;
        };
        let agent = integrations::by_command(base);
        let listed = self.by_agent.entry(agent.label()).or_default();
        if listed.reading == Reading::Busy {
            return;
        }
        listed.reading = Reading::Busy;
        let base = base.to_owned();
        std::thread::spawn(move || {
            let read = agent.list_models(&base);
            // The loop is gone only as gerdr quits.
            let _ = tx.send((agent.label(), read));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_models_read_once_set_up_and_one_at_a_time() {
        let mut models = ListedModels::default();
        models.read("cursor-agent");
        assert!(models.of("Cursor").is_none(), "not set up: no read");
        let (tx, rx) = channel::channel();
        models.tx = Some(tx);
        let busy = Listed {
            reading: Reading::Busy,
            ..Listed::default()
        };
        models.by_agent.insert("Cursor", busy);
        models.read("cursor-agent");
        drop(models);
        assert!(rx.recv().is_err(), "a read under way: no second one");
    }
}
