//! What a gerdr with a window adds to `web_control`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Listen for the extension's hosts, on a socket of this gerdr's in
    /// the runtime folder.
    pub fn watch_web_control(&mut self) {
        let socket = crate::sys::dirs::runtime_or_temp()
            .join(format!("gerdr-web-{}.sock", std::process::id()));
        let inserted = listen(&socket).map_err(|e| e.to_string()).and_then(|rx| {
            self.loop_handle
                .insert_source(rx, |event, _, state| {
                    if let channel::Event::Msg(event) = event {
                        state.take_web_event(event);
                    }
                })
                .map_err(|e| e.to_string())
        });
        match inserted {
            Ok(_) => self.web.control.socket = Some(socket),
            Err(err) => tracing::warn!("web pages' socket {}: {err}", socket.display()),
        }
    }

    fn take_web_event(&mut self, event: Event) {
        let control = &mut self.web.control;
        // From here on a message names its pane by its token.
        let event = match event {
            Event::Message(id, mut message) => {
                let said = message.pane_mut();
                let Some(pane) = control.pane_for(id, said) else {
                    return;
                };
                *said = pane_token(pane);
                Event::Message(id, message)
            }
            event => event,
        };
        match event {
            Event::Connected(id, stream) => {
                control.connections.insert(id, stream);
            }
            Event::Gone(id) => {
                control.connections.remove(&id);
                control.panes.retain(|_, connection| *connection != id);
                let panes = &control.panes;
                control.history.retain(|pane, _| panes.contains_key(pane));
            }
            Event::Message(_, FromBrowser::Closed { pane }) => {
                if let Some(pane) = token_pane(&pane) {
                    control.panes.remove(&pane);
                    control.history.remove(&pane);
                    self.page_closed(pane);
                }
            }
            Event::Message(_, FromBrowser::Shot { pane, data, error }) => {
                if let Some(pane) = token_pane(&pane) {
                    let shot = match (data, error) {
                        (Some(data), _) => png_of(&data),
                        (None, error) => Err(error.unwrap_or_else(|| "no picture came".into())),
                    };
                    self.web_pane_shot(pane, shot);
                }
            }
            Event::Message(
                _,
                FromBrowser::Selected {
                    pane,
                    url,
                    rect,
                    elements,
                    data,
                    error,
                },
            ) => {
                if let Some(pane) = token_pane(&pane) {
                    let shot = match (data, error) {
                        (Some(data), _) => png_of(&data),
                        (None, error) => Err(error.unwrap_or_else(|| "no picture came".into())),
                    };
                    self.page_selected(pane, url, rect, elements, shot);
                }
            }
            Event::Message(_, FromBrowser::Unselected { pane, reason }) => {
                if let Some(pane) = token_pane(&pane) {
                    self.page_unselected(pane, &reason);
                }
            }
            Event::Message(
                id,
                FromBrowser::Page {
                    pane,
                    url,
                    back,
                    forward,
                },
            ) => {
                let Some(pane) = token_pane(&pane) else {
                    return;
                };
                // Another connection's pane stays its own until it is gone.
                if control.panes.get(&pane).is_some_and(|held| *held != id) {
                    tracing::warn!("web extension: pane {pane} is another connection's");
                    return;
                }
                control.panes.insert(pane, id);
                control.history.insert(pane, WebHistory { back, forward });
                if crate::is_web_link(&url) {
                    self.set_web_page(pane, url);
                }
                self.place_booting();
            }
        }
    }

    /// Take `url` as where `pane` is now: for the tab layouts to save (see
    /// `record_tabs`) and a restart to open, while its window is on its
    /// way too.
    pub(crate) fn set_web_page(&mut self, pane: u32, url: String) {
        for tab in self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs) {
            let command = tab
                .panes
                .iter_mut()
                .find(|p| p.id == pane)
                .map(|p| &mut p.app_command)
                .or_else(|| {
                    tab.expected
                        .iter_mut()
                        .find(|e| e.pane == pane && e.pid.is_some())
                        .map(|e| &mut e.app_command)
                });
            if let Some(command) = command {
                if command.as_deref() != Some(url.as_str()) {
                    tracing::debug!("web pane {pane} now at {url}");
                    *command = Some(url);
                }
                return;
            }
        }
    }

    /// Send `pane`'s tab to `url`, if the extension follows it; whether it
    /// was asked to.
    pub fn navigate_web_pane(&mut self, pane: u32, url: &str) -> bool {
        self.navigate(pane, url, false)
    }

    /// Send `pane`'s tab to `url` of the single-page app it shows, by the
    /// app's own router, without loading the page again: a load where the
    /// tab is at another site, the app can't be steered, or the extension
    /// is older. Whether the extension follows the tab.
    pub fn go_in_web_app(&mut self, pane: u32, url: &str) -> bool {
        self.navigate(pane, url, true)
    }

    fn navigate(&mut self, pane: u32, url: &str, soft: bool) -> bool {
        let message = ToBrowser::Navigate {
            pane: pane_token(pane),
            url,
            soft,
        };
        let sent = self.send_to_browser(pane, &message);
        if sent {
            self.set_web_page(pane, url.to_owned());
        }
        sent
    }

    /// Take `pane`'s tab a `step`, if the extension follows it; whether it
    /// was asked to. Where it lands comes back as any other page does.
    pub fn web_pane_step(&mut self, pane: u32, step: WebStep) -> bool {
        let pane_id = pane_token(pane);
        let message = match step {
            WebStep::Back => ToBrowser::Back { pane: pane_id },
            WebStep::Forward => ToBrowser::Forward { pane: pane_id },
            WebStep::Reload => ToBrowser::Reload {
                pane: pane_id,
                bypass_cache: false,
            },
            WebStep::HardReload => ToBrowser::Reload {
                pane: pane_id,
                bypass_cache: true,
            },
        };
        self.send_to_browser(pane, &message)
    }

    /// Ask for what `pane`'s tab shows, if the extension follows it; whether
    /// it was asked. It comes back to `Gerdr::web_pane_shot`.
    pub(crate) fn capture_web_pane(&mut self, pane: u32) -> bool {
        let message = ToBrowser::Capture {
            pane: pane_token(pane),
        };
        self.send_to_browser(pane, &message)
    }

    /// Let the user select an area of `pane`'s page, if the extension
    /// follows its tab; whether it was asked. It comes back to
    /// `Gerdr::page_selected`, or `Gerdr::page_unselected`.
    pub(crate) fn select_web_pane(&mut self, pane: u32) -> bool {
        let message = ToBrowser::Select {
            pane: pane_token(pane),
        };
        self.send_to_browser(pane, &message)
    }

    /// Stop selecting on `pane`'s page, if the extension follows its tab;
    /// whether it was asked.
    pub(crate) fn unselect_web_pane(&mut self, pane: u32) -> bool {
        let message = ToBrowser::Unselect {
            pane: pane_token(pane),
        };
        self.send_to_browser(pane, &message)
    }

    /// Send `message` to the browser holding `pane`'s tab; whether it went.
    fn send_to_browser(&mut self, pane: u32, message: &ToBrowser) -> bool {
        let Ok(message) = serde_json::to_vec(message) else {
            return false;
        };
        self.web.send_bytes(pane, &message)
    }
}

impl crate::state::Web {
    /// Stop listening for the extension's hosts: the socket goes.
    pub fn close_web_control(&mut self) {
        if let Some(socket) = self.control.socket.take() {
            let _ = std::fs::remove_file(socket);
        }
    }
    /// Send `message`, JSON, to the browser holding `pane`'s tab; whether
    /// it went.
    fn send_bytes(&mut self, pane: u32, message: &[u8]) -> bool {
        let control = &mut self.control;
        let Some(id) = control.panes.get(&pane).copied() else {
            return false;
        };
        control
            .connections
            .get_mut(&id)
            .is_some_and(|stream| stream.write_all(&framed(message)).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_sends_framed_to_the_pane_s_browser_only() {
        let mut web = crate::state::Web::default();
        assert!(!web.send_bytes(3, b"{}"));
        let (ours, mut theirs) = Stream::pair().unwrap();
        web.control.connections.insert(1, ours);
        web.control.panes.insert(3, 1);
        assert!(web.send_bytes(3, b"{}"));
        assert!(!web.send_bytes(4, b"{}"));
        let mut got = vec![0; framed(b"{}").len()];
        theirs.read_exact(&mut got).unwrap();
        assert_eq!(got, framed(b"{}"));
    }
}
