//! What a gerdr with a window adds to `list`.

use crate::{Gerdr, panes::herdr};
use calloop::channel;

impl Gerdr {
    /// Find out off the event loop which projects' sessions run; the answer
    /// lands in `running`, through `running_status`, set up the first time.
    pub fn check_running(&mut self) {
        if self.life.running_status.is_none() {
            let (tx, rx) = channel::channel::<Vec<(String, bool)>>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg(status) = event {
                    state.life.running = status.into_iter().collect();
                    state.refresh_project_menu();
                }
            });
            match inserted {
                Ok(_) => self.life.running_status = Some(tx),
                Err(err) => {
                    tracing::warn!("checking which projects run: {err}");
                    return;
                }
            }
        }
        let Some(tx) = self.life.running_status.clone() else {
            return;
        };
        let sessions: Vec<(String, String)> = self
            .projects
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.session.clone()))
            .collect();
        std::thread::spawn(move || {
            // Each check may wait for a server that doesn't answer: all at once.
            let status = std::thread::scope(|scope| {
                let checks: Vec<_> = sessions
                    .iter()
                    .map(|(id, session)| {
                        scope.spawn(move || (id.clone(), herdr::is_running(session)))
                    })
                    .collect();
                checks
                    .into_iter()
                    .filter_map(|check| check.join().ok())
                    .collect()
            });
            let _ = tx.send(status);
        });
    }
}
