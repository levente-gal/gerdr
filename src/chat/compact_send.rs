//! "Compact and send": a reply held while its agent compacts its context,
//! then sent once the agent has worked through the compact and is idle
//! again. Agents refuse a line while they work (`commands::compact_now`),
//! so gerdr holds the reply itself: one per pane, from the desktop chat or
//! the phone. A compact that fails gives the reply back to the side that
//! wrote it, merged ahead of what was written since: it is never lost.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{ai_work::context::Context, panes::herdr::AgentStatus};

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
