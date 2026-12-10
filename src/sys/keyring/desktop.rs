//! What a gerdr with a window adds to `keyring`: the apps held for it.

use std::time::Instant;

use calloop::channel;

use super::{
    State, ask,
    imp::{publish, watch},
    state,
};
use crate::{Gerdr, panes::layout, ui::menu::MenuAction, ui::toast::Level};

impl Gerdr {
    /// Read the keyring off the event loop (see `watch`), and start the
    /// apps held for it once it is open.
    pub fn watch_keyring(&mut self) {
        let (tx, rx) = channel::channel::<State>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(keyring) = event {
                state.keyring_changed(keyring);
            }
        });
        match inserted {
            Ok(_) => watch(tx),
            Err(err) => {
                tracing::warn!("keyring: {err}");
                publish(State::Absent, None);
            }
        }
    }

    /// Start the apps held for the keyring once it is open; ask for it
    /// while they wait, and say so when the user said no.
    fn keyring_changed(&mut self, keyring: State) {
        if keyring.ready() {
            return self.start_held();
        }
        let held = self.held_labels();
        if held.is_empty() {
            return;
        }
        match keyring {
            State::Locked => ask(),
            State::Dismissed => self.toast_with(
                format!(
                    "The keyring stayed locked: {} {} for it, so its logins aren't lost",
                    held.join(", "),
                    if held.len() == 1 { "waits" } else { "wait" }
                ),
                Level::Warning,
                Some(("Unlock".into(), MenuAction::UnlockKeyring)),
            ),
            _ => {}
        }
    }

    /// An app was held for the keyring: ask for it, unless it is being
    /// read yet (asked then, see `keyring_changed`) or was refused.
    pub(crate) fn wait_for_keyring(&mut self) {
        match state() {
            State::Locked => ask(),
            State::Dismissed => self.keyring_changed(State::Dismissed),
            _ => {}
        }
    }

    /// What the apps held for the keyring are, once each ("chromium-browser").
    fn held_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(|tab| &tab.expected)
            .filter(|e| e.held)
            .map(|e| e.label())
            .collect();
        labels.sort();
        labels.dedup();
        labels
    }

    /// Start the apps held for the keyring (see `Gerdr::launch_into`); the
    /// queued ones in their turn (see `launch_next_apps`). One that doesn't
    /// start leaves its leaf.
    fn start_held(&mut self) {
        let mut held = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for e in tab
                    .expected
                    .iter()
                    .filter(|e| e.held && e.app_id.is_empty())
                {
                    if let Some(command) = &e.app_command {
                        held.push((w, t, e.pane, command.clone()));
                    }
                }
            }
        }
        let mut dropped = false;
        for (w, t, pane, command) in held {
            let pid = self.start_app(w, t, &command, None);
            let kept = self.keep.is_kept(pid);
            let tab = &mut self.workspaces[w].tabs[t];
            let Some(i) = tab.expected.iter().position(|e| e.pane == pane) else {
                continue;
            };
            match pid {
                Some(pid) => {
                    let e = &mut tab.expected[i];
                    e.pid = Some(pid);
                    e.held = false;
                    e.kept = kept;
                    e.started = Instant::now();
                }
                None => {
                    let gone = tab.expected.remove(i);
                    layout::remove(&mut tab.layout, gone.pane);
                    dropped = true;
                }
            }
        }
        dropped |= self.launch_next_apps();
        if dropped {
            self.prune();
        }
        self.arrange();
    }
}
