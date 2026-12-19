//! What research changes in a feature's record, made by the flow daemon
//! (`flow::Act::Research`): the desktop opens and watches the research
//! agents' tabs and says what came of them; the daemon keeps it.


use crate::feature::artifacts::Ask;

/// One change research makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResearchChange {
    /// `research.md` asks `asks`: answers whether any was new.
    Asked { asks: Vec<Ask> },
    /// Research `id`'s agent `agent` started in tab `pane`: answers
    /// whether it still waited to (if not, that tab is one too many).
    Started {
        id: u32,
        agent: String,
        pane: String,
    },
    /// Research `id` is answered: answers whether it was running still.
    Answered { id: u32 },
    /// Research `id` stopped without an answer: `why`.
    Stopped { id: u32, why: String },
    /// Run research `id` again: answers why not, if not.
    Rerun { id: u32 },
}

