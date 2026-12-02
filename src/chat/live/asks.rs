//! The ask queue: the asks waiting on agent panes, each held on the
//! connection it came by, and which one a pane's card shows. Its steps
//! hand back the asks to answer; the shell (`serve`) writes the answers.

use std::{collections::HashMap, time::Instant};

use super::{HeldAsk, PendingAsk, Running, What, ask_wait};

/// The asks waiting, by ask id.
#[derive(Default)]
pub struct Asks {
    held: HashMap<String, HeldAsk>,
}

impl Asks {
    /// Hold `held`, for the call of `running` (its pane's) it asks for.
    /// Given back when nobody sees its pane (`in_sight`) and its TUI
    /// doesn't ask beside the wait: its TUI asks, at once. The others wait
    /// out of sight too (`PendingAsk::waits_unseen`), so the card shows
    /// when the chat does again.
    pub fn ask(
        &mut self,
        mut held: HeldAsk,
        running: &[Running],
        in_sight: bool,
    ) -> Option<HeldAsk> {
        if !in_sight && !held.asked.waits_unseen() {
            return Some(held);
        }
        let claimed: Vec<String> = self.held.values().filter_map(|h| h.call.clone()).collect();
        held.call = asked_call(running, &held.asked.tool, &held.asked.gist, &claimed);
        self.held.insert(held.asked.ask.clone(), held);
        None
    }

    /// The asks of pane `pane` that `what`, heard from it, says were
    /// answered in the agent's own prompt; they wait no more.
    pub fn hear(&mut self, pane: &str, what: &What) -> Vec<HeldAsk> {
        self.take_all(|held| held.pane == pane && settled_by(held, what))
    }

    /// Ask `ask`, if it still waits; it waits no more.
    pub fn take(&mut self, ask: &str) -> Option<HeldAsk> {
        self.held.remove(ask)
    }

    pub fn get(&self, ask: &str) -> Option<&HeldAsk> {
        self.held.get(ask)
    }

    /// Connection `conn` closed: its asks are dropped, no answer.
    pub fn closed(&mut self, conn: u64) {
        self.held.retain(|_, held| held.conn != conn);
    }

    /// The asks to give back to their TUIs at `now`: those that waited
    /// `ask_wait`, and those whose pane isn't `in_sight` (its chat flipped
    /// to its screen, closed, in a tab out of sight or under a panel, and
    /// no phone on it) but those whose TUI asks beside them.
    pub fn due(&mut self, now: Instant, in_sight: impl Fn(&str) -> bool) -> Vec<HeldAsk> {
        self.take_all(|held| {
            let asked = &held.asked;
            now.duration_since(asked.since)
                >= ask_wait(asked.plan, &asked.questions, asked.tui_prompts)
                || (!asked.waits_unseen() && !in_sight(&held.pane))
        })
    }

    /// Whether an ask waits on pane `pane`.
    pub fn waits(&self, pane: &str) -> bool {
        self.held.values().any(|held| held.pane == pane)
    }

    /// The ask pane `pane`'s card shows, on the desktop and the phone
    /// alike: its oldest. An agent may ask several at once (Cursor over
    /// ACP runs tools side by side); the next shows once it is answered.
    pub fn shown(&self, pane: &str) -> Option<&PendingAsk> {
        (self.held.values())
            .filter(|held| held.pane == pane)
            .map(|held| &held.asked)
            .min_by(|a, b| a.since.cmp(&b.since).then_with(|| a.ask.cmp(&b.ask)))
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Every ask, taken out.
    pub fn drain(&mut self) -> impl Iterator<Item = HeldAsk> + '_ {
        self.held.drain().map(|(_, held)| held)
    }

    fn take_all(&mut self, f: impl Fn(&HeldAsk) -> bool) -> Vec<HeldAsk> {
        let ids: Vec<String> = (self.held.iter())
            .filter(|(_, held)| f(held))
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().filter_map(|id| self.held.remove(id)).collect()
    }
}

/// The running call an ask for `tool` running `gist` is for: the oldest of
/// those that match, but those other asks wait for (`claimed`). Claude
/// asks for calls made side by side one after the other, in order.
fn asked_call(running: &[Running], tool: &str, gist: &str, claimed: &[String]) -> Option<String> {
    (running.iter())
        .find(|r| r.name == tool && r.gist == gist && !claimed.contains(&r.call))
        .map(|r| r.call.clone())
}

/// Whether `what`, heard from the pane of ask `held`, says the ask was
/// answered in the agent's own prompt: Claude shows its prompt beside the
/// hook's wait, and doesn't end the hook when the user answers there.
fn settled_by(held: &HeldAsk, what: &What) -> bool {
    match what {
        What::ToolEnd { call, .. } => held.call.as_ref() == Some(call),
        What::TurnEnd => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::live::{QUESTION_WAIT, Question};
    use std::{os::unix::net::UnixStream, time::Duration};

    fn held(ask: &str, pane: &str, conn: u64, since: Instant) -> HeldAsk {
        HeldAsk {
            pane: pane.into(),
            conn,
            stream: UnixStream::pair().unwrap().0,
            call: None,
            asked: PendingAsk {
                ask: ask.into(),
                tool: "Bash".into(),
                gist: "rm x".into(),
                input: String::new(),
                questions: Vec::new(),
                plan: false,
                tui_prompts: false,
                since,
            },
        }
    }

    fn question(ask: &str, pane: &str, since: Instant) -> HeldAsk {
        let mut held = held(ask, pane, 0, since);
        held.asked.questions = vec![Question {
            question: "Which?".into(),
            header: String::new(),
            options: Vec::new(),
            multi: false,
        }];
        held
    }

    fn run(call: &str, gist: &str) -> Running {
        Running {
            call: call.into(),
            name: "Bash".into(),
            gist: gist.into(),
            since_ms: 0,
        }
    }

    fn ids(asks: Vec<HeldAsk>) -> Vec<String> {
        let mut ids: Vec<String> = asks.into_iter().map(|h| h.asked.ask).collect();
        ids.sort();
        ids
    }

    const P: &str = "w1:p2";

    #[test]
    fn the_oldest_ask_shows_and_the_next_once_it_is_answered() {
        let t = Instant::now();
        let mut asks = Asks::default();
        assert!(
            asks.ask(held("b", P, 0, t + Duration::from_millis(5)), &[], true)
                .is_none()
        );
        assert!(asks.ask(held("a", P, 0, t), &[], true).is_none());
        assert_eq!(asks.shown(P).map(|a| a.ask.as_str()), Some("a"));
        assert!(asks.take("a").is_some());
        assert_eq!(asks.shown(P).map(|a| a.ask.as_str()), Some("b"));
        assert!(asks.waits(P));
        assert!(!asks.waits("w1:p3"));
        assert!(asks.shown("w1:p3").is_none());
    }

    #[test]
    fn an_ask_is_for_the_oldest_matching_call_not_asked_for_yet() {
        let t = Instant::now();
        let running = [run("a", "ls"), run("b", "rm x"), run("c", "rm x")];
        let mut asks = Asks::default();
        asks.ask(held("q1", P, 0, t), &running, true);
        asks.ask(held("q2", P, 0, t), &running, true);
        asks.ask(held("q3", P, 0, t), &running, true);
        assert_eq!(asks.get("q1").unwrap().call.as_deref(), Some("b"));
        assert_eq!(asks.get("q2").unwrap().call.as_deref(), Some("c"));
        assert_eq!(asks.get("q3").unwrap().call, None);
    }

    #[test]
    fn an_ask_is_settled_by_its_calls_end_or_the_turns() {
        let t = Instant::now();
        let running = [run("c1", "rm x")];
        let mut asks = Asks::default();
        asks.ask(held("q", P, 0, t), &running, true);
        asks.ask(held("other", "w1:p3", 0, t), &[], true);
        let end = |call: &str| What::ToolEnd {
            call: call.into(),
            failed: false,
        };
        let start = What::ToolStart {
            call: "c3".into(),
            name: "Read".into(),
            gist: "x".into(),
        };
        // Another call, run beside it, ends, or one starts: still waiting.
        assert!(asks.hear(P, &end("c2")).is_empty());
        assert!(asks.hear(P, &start).is_empty());
        // Its call ends, but heard from another pane.
        assert!(asks.hear("w1:p4", &end("c1")).is_empty());
        assert_eq!(ids(asks.hear(P, &end("c1"))), ["q"]);
        assert!(!asks.waits(P));

        asks.ask(held("r", P, 0, t), &[], true);
        assert_eq!(ids(asks.hear(P, &What::TurnEnd)), ["r"]);
        assert!(asks.waits("w1:p3"), "another pane's turn");
    }

    #[test]
    fn an_ask_goes_back_once_it_waited_its_time() {
        let t = Instant::now();
        let mut asks = Asks::default();
        asks.ask(held("a", P, 0, t), &[], true);
        asks.ask(question("q", P, t), &[], true);
        let seen = |_: &str| true;
        assert!(asks.due(t + Duration::from_secs(59), seen).is_empty());
        assert_eq!(ids(asks.due(t + Duration::from_secs(60), seen)), ["a"]);
        assert!(asks.due(t + Duration::from_secs(61), seen).is_empty());
        assert_eq!(ids(asks.due(t + QUESTION_WAIT, seen)), ["q"]);
        assert!(asks.is_empty());
    }

    #[test]
    fn asks_go_back_once_their_chat_is_out_of_sight_but_questions() {
        let t = Instant::now();
        let mut asks = Asks::default();
        asks.ask(held("a", "w1:p1", 0, t), &[], true);
        asks.ask(held("b", P, 0, t), &[], true);
        asks.ask(question("q", P, t), &[], true);
        assert_eq!(ids(asks.due(t, |pane| pane == "w1:p1")), ["b"]);
        assert_eq!(ids(asks.due(t, |_| false)), ["a"]);
        assert_eq!(asks.shown(P).map(|a| a.ask.as_str()), Some("q"));
    }

    #[test]
    fn an_ask_nobody_sees_goes_back_at_once_but_a_question() {
        let t = Instant::now();
        let mut asks = Asks::default();
        let back = asks.ask(held("a", P, 0, t), &[], false);
        assert_eq!(back.map(|h| h.asked.ask).as_deref(), Some("a"));
        assert!(asks.ask(question("q", P, t), &[], false).is_none());
        assert!(asks.waits(P));
    }

    fn prompted(ask: &str, pane: &str, since: Instant) -> HeldAsk {
        let mut held = held(ask, pane, 0, since);
        held.asked.tui_prompts = true;
        held
    }

    #[test]
    fn an_ask_its_tui_prompts_too_waits_out_of_sight_its_long_wait() {
        let t = Instant::now();
        let mut asks = Asks::default();
        assert!(asks.ask(prompted("a", P, t), &[], false).is_none());
        asks.ask(held("b", P, 0, t), &[], true);
        assert_eq!(ids(asks.due(t, |_| false)), ["b"]);
        assert!(asks.due(t + Duration::from_secs(61), |_| false).is_empty());
        assert_eq!(ids(asks.due(t + QUESTION_WAIT, |_| true)), ["a"]);
    }

    #[test]
    fn a_closed_connection_takes_its_asks() {
        let t = Instant::now();
        let mut asks = Asks::default();
        asks.ask(held("a", P, 1, t), &[], true);
        asks.ask(held("b", P, 2, t + Duration::from_millis(1)), &[], true);
        asks.closed(1);
        assert!(asks.get("a").is_none());
        assert_eq!(asks.shown(P).map(|a| a.ask.as_str()), Some("b"));
        assert_eq!(asks.drain().count(), 1);
        assert!(asks.is_empty());
    }
}
