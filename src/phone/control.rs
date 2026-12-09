//! What the desktop pushes to the phones (`push_phone`), held until the
//! user is away, and the runtime folder gerdr's sockets are in (`dir`).
//! A web client reaches the flow daemon only (ADR 0018): nothing here
//! listens for it.

use std::{path::PathBuf, time::Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{
    Gerdr,
    phone::web_push::{Note, Pusher},
    sys::host_idle,
};

/// A reminder goes to the phones only if nothing with its tag went for
/// this long.
const REMIND_PHONE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// How often held notes look whether the user has gone (see `push_phone`).
const HOLD_LOOK: std::time::Duration = std::time::Duration::from_secs(5);

/// The folder of the sockets: `$XDG_RUNTIME_DIR/gerdr`.
pub fn dir() -> Option<PathBuf> {
    Some(crate::panes::herdr::runtime_dir()?.join("gerdr"))
}

impl Gerdr {
    /// Whether the user is away from the machine: the host saw no input for
    /// `host_idle::AWAY`; on a host that can't tell, gerdr saw none.
    pub(crate) fn away(&mut self) -> bool {
        match self.notices.idle.as_mut() {
            Some(idle) => idle.away(),
            None => self
                .notices
                .last_input
                .is_none_or(|at| at.elapsed() >= host_idle::AWAY),
        }
    }

    /// Send `note` to the phones that asked, while the user is away. A
    /// `reminder` goes only if nothing with its tag went for
    /// `REMIND_PHONE`. Before the user counts as away, a note is held: if
    /// they went before it came (no input since), it goes once they count.
    pub(crate) fn push_phone(&mut self, note: Note, reminder: bool) {
        if self.away() {
            return self.send_phone(note, reminder);
        }
        if reminder {
            return;
        }
        let watching = !self.notices.held.is_empty();
        let held = &mut self.notices.held;
        held.retain(|(n, _)| n.tag != note.tag);
        held.push((note, Instant::now()));
        if watching {
            return;
        }
        let look = |_, _: &mut (), state: &mut Gerdr| {
            let away = state.away();
            for note in take_due(&mut state.notices.held, Instant::now(), away) {
                state.send_phone(note, false);
            }
            if state.notices.held.is_empty() {
                TimeoutAction::Drop
            } else {
                TimeoutAction::ToDuration(HOLD_LOOK)
            }
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(HOLD_LOOK), look)
        {
            tracing::warn!("holding a phone note: {err}");
            self.notices.held.clear();
        }
    }

    fn send_phone(&mut self, note: Note, reminder: bool) {
        let now = Instant::now();
        let pushed = &mut self.notices.pushed;
        pushed.retain(|_, at| now.duration_since(*at) < REMIND_PHONE);
        if reminder && pushed.contains_key(&note.tag) {
            return;
        }
        pushed.insert(note.tag.clone(), now);
        self.notices
            .pusher
            .get_or_insert_with(Pusher::start)
            .send(note);
    }
}

/// The held notes to send now, taken out of `held`: all of them once the
/// user is `away`. Older ones go first, away or not: the user touched the
/// machine after them. Away starts `AWAY` after the last input and is seen
/// up to `HOLD_LOOK` late, so a note older than both came before it.
fn take_due(held: &mut Vec<(Note, Instant)>, now: Instant, away: bool) -> Vec<Note> {
    held.retain(|(_, at)| now.duration_since(*at) <= host_idle::AWAY + HOLD_LOOK);
    if !away {
        return Vec::new();
    }
    held.drain(..).map(|(note, _)| note).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_notes_go_once_away_unless_older_than_the_last_input() {
        let note = |tag: &str| Note {
            title: String::new(),
            body: String::new(),
            tag: tag.into(),
            url: "/".into(),
        };
        let now = Instant::now() + host_idle::AWAY * 2;
        let mut held = vec![
            (note("stale"), now - host_idle::AWAY - HOLD_LOOK * 2),
            (note("fresh"), now - host_idle::AWAY + HOLD_LOOK),
        ];
        assert!(take_due(&mut held, now, false).is_empty());
        assert_eq!(held.len(), 1, "the stale note is dropped");
        let sent = take_due(&mut held, now, true);
        assert_eq!(
            sent.iter().map(|n| n.tag.as_str()).collect::<Vec<_>>(),
            ["fresh"]
        );
        assert!(held.is_empty());
    }
}
