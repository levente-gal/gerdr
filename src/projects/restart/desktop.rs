//! What a gerdr with a window adds to `restart`.

use super::*;
use crate::{
    Gerdr,
    chrome::{BarStatus, RestartRow, RestartView},
    home_dir,
    sys::paths,
};

impl Gerdr {
    /// Restart workspace `w`'s commands (see `workspace_restarts`): the
    /// ones chosen before, or ask which once a new one comes (see `plan`).
    pub fn restart_workspace(&mut self, w: usize) {
        let restarts = self.workspace_restarts(w);
        if restarts.is_empty() {
            return self.show_notice("Nothing to restart in this workspace".into());
        }
        let commands: Vec<&str> = restarts.iter().map(|(_, c)| c.command.as_str()).collect();
        match plan(&commands, self.restart_choices(w)) {
            // None picked to run again: asked which, rather than nothing.
            Plan::Run(chosen) if chosen.is_empty() => self.choose_restarts(w),
            Plan::Run(chosen) => {
                let picked = chosen.into_iter().map(|i| restarts[i].clone()).collect();
                self.restart_commands(picked);
            }
            Plan::Ask(checks) => self.open_restart(w, restarts, checks),
        }
    }

    /// Ask which of workspace `w`'s commands restarting it runs again,
    /// as chosen before.
    pub fn choose_restarts(&mut self, w: usize) {
        let restarts = self.workspace_restarts(w);
        if restarts.is_empty() {
            return self.show_notice("Nothing to restart in this workspace".into());
        }
        let commands: Vec<&str> = restarts.iter().map(|(_, c)| c.command.as_str()).collect();
        let checks = match plan(&commands, self.restart_choices(w)) {
            Plan::Ask(checks) => checks,
            Plan::Run(chosen) => (0..restarts.len()).map(|i| chosen.contains(&i)).collect(),
        };
        self.open_restart(w, restarts, checks);
    }

    /// The choices kept for workspace `w`.
    pub(crate) fn restart_choices(&self, w: usize) -> &[RestartChoice] {
        self.workspaces
            .get(w)
            .and_then(|ws| self.record(&ws.record))
            .map_or(&[], |r| r.restart_choices.as_slice())
    }

    fn open_restart(&mut self, w: usize, restarts: Vec<(String, Captured)>, checks: Vec<bool>) {
        let rows = restarts
            .into_iter()
            .zip(checks)
            .map(|((pane_id, captured), checked)| Row {
                what: RowFor::Pane {
                    exited: self.pane_bar_content(&pane_id).status == BarStatus::Exited,
                    pane_id,
                    captured,
                },
                checked,
            })
            .collect();
        self.open_picks(Asks::Workspace(w), rows);
    }

    /// Ask which of `lines` feature `slug`'s sandbox runs, each checked as
    /// it says.
    pub(crate) fn open_sandbox_picks(
        &mut self,
        project: &str,
        slug: &str,
        lines: Vec<SandboxLine>,
    ) {
        let rows = lines
            .into_iter()
            .map(|line| Row {
                checked: line.on,
                what: RowFor::Sandbox(line),
            })
            .collect();
        let asks = Asks::Sandbox {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.open_picks(asks, rows);
    }

    fn open_picks(&mut self, asks: Asks, rows: Vec<Row>) {
        self.ui.overlays.context_menu = None;
        self.ui.overlays.restart = Some(RestartDialog {
            asks,
            rows,
            cursor: 0,
            top: 0,
            selected: RESTART,
            hover: None,
        });
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// A key while the restart dialog has the keyboard.
    pub fn restart_key(&mut self, mods: &ModifiersState, sym: Keysym) -> Option<Outcome> {
        let fit = self.restart_fit();
        self.ui.overlays.restart.as_mut()?.key(mods, sym, fit)
    }

    /// Scroll the restart dialog's rows `by` rows (down when positive),
    /// as the wheel over it does.
    pub fn restart_scroll(&mut self, by: isize) {
        let fit = self.restart_fit();
        if let Some(dialog) = self.ui.overlays.restart.as_mut() {
            dialog.scroll(by, fit);
        }
    }

    /// How many rows the restart dialog shows at once.
    fn restart_fit(&self) -> usize {
        let Some(dialog) = &self.ui.overlays.restart else {
            return 0;
        };
        dialog.fit(self.output_size())
    }

    /// Do what the restart dialog asked: keep the choices and go on with
    /// the checked commands.
    pub fn apply_restart(&mut self, outcome: Outcome) {
        let Some(dialog) = self.ui.overlays.restart.take() else {
            return;
        };
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
        if outcome == Outcome::Cancel {
            return;
        }
        match dialog.asks {
            Asks::Workspace(w) => self.restart_picked(w, dialog.rows),
            Asks::Sandbox { project, slug } => {
                let picks: Vec<(SandboxLine, bool)> = (dialog.rows.into_iter())
                    .filter_map(|row| match row.what {
                        RowFor::Sandbox(line) => Some((line, row.checked)),
                        RowFor::Pane { .. } => None,
                    })
                    .collect();
                self.sandbox_picked(&project, &slug, &picks);
            }
        }
    }

    /// Keep what `rows` checked in workspace `w`'s record, and restart those.
    fn restart_picked(&mut self, w: usize, rows: Vec<Row>) {
        let rows: Vec<(String, Captured, bool)> = (rows.into_iter())
            .filter_map(|row| match row.what {
                RowFor::Pane {
                    pane_id, captured, ..
                } => Some((pane_id, captured, row.checked)),
                RowFor::Sandbox(_) => None,
            })
            .collect();
        let picks: Vec<(&str, bool)> = rows
            .iter()
            .map(|(_, captured, checked)| (captured.command.as_str(), *checked))
            .collect();
        let record = self.workspaces.get(w).map(|ws| ws.record.clone());
        if let (Some(project), Some(record)) = (self.project.clone(), record)
            && let Some(record) = self.projects.record_mut(&project, &record)
        {
            choose(&mut record.restart_choices, &picks);
            self.projects.save();
        }
        let picked: Vec<_> = rows
            .into_iter()
            .filter(|(.., checked)| *checked)
            .map(|(pane_id, captured, _)| (pane_id, captured))
            .collect();
        if picked.is_empty() {
            self.show_notice("Nothing restarted \u{b7} a new command is asked about".into());
        } else {
            self.restart_commands(picked);
        }
    }

    /// A left click while the restart dialog is open; `false` if it isn't.
    pub fn restart_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let layout = self.restart_drawn().cloned();
        let Some(dialog) = self.ui.overlays.restart.as_mut() else {
            return false;
        };
        // Not drawn yet: nothing to press.
        let Some(layout) = layout else {
            return true;
        };
        if let Some(outcome) = dialog.click(&layout, pos) {
            self.apply_restart(outcome);
        }
        true
    }

    /// The pointer moved while the restart dialog is open.
    pub fn restart_hover(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.restart_drawn().cloned() else {
            return;
        };
        if let Some(dialog) = self.ui.overlays.restart.as_mut() {
            dialog.hover_at(&layout, pos);
        }
    }

    /// The restart dialog as the last frame drew it, while it is open.
    fn restart_drawn(&self) -> Option<&chrome::RestartLayout> {
        let drawn = self.chrome.drawn().restart.as_ref();
        drawn.filter(|_| self.ui.overlays.restart.is_some())
    }

    pub fn restart_view(&self) -> Option<RestartView> {
        let dialog = self.ui.overlays.restart.as_ref()?;
        let (title, body) = match &dialog.asks {
            Asks::Workspace(w) => {
                let name = self.workspaces.get(*w).map_or("", |ws| ws.name.as_str());
                (
                    format!("Restart which commands in \u{201c}{name}\u{201d}?"),
                    "The checked ones stop and run again; a new command is asked about",
                )
            }
            Asks::Sandbox { .. } => (
                "Run which commands in this sandbox?".to_owned(),
                "The checked ones run inside it; this feature keeps the choice",
            ),
        };
        let home = home_dir();
        let rows = dialog
            .rows
            .iter()
            .map(|row| match &row.what {
                RowFor::Pane {
                    captured: c,
                    exited,
                    ..
                } => RestartRow {
                    label: chrome::command_line(&c.command).unwrap_or_else(|| c.command.clone()),
                    place: c.cwd.as_deref().map_or(String::new(), |dir| {
                        paths::display(dir, home.as_deref(), 40)
                    }),
                    exited: *exited,
                    checked: row.checked,
                },
                RowFor::Sandbox(line) => RestartRow {
                    label: chrome::command_line(&line.words).unwrap_or_else(|| line.words.clone()),
                    place: line.place(),
                    exited: false,
                    checked: row.checked,
                },
            })
            .collect();
        Some(RestartView {
            title,
            body,
            action: dialog.asks.action(),
            rows,
            cursor: dialog.cursor,
            top: dialog.top,
            selected: dialog.selected,
            hover: dialog.hover,
        })
    }
}

impl crate::overlay::Popup for RestartPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the restart dialog", false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.restart.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.restart_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.restart_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        let Some(layout) = g.restart_drawn() else {
            return false;
        };
        (layout.rows.iter().chain(&layout.buttons)).any(|r| r.to_f64().contains(pos))
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.restart_hover(pos);
        None
    }

    /// Its commands move by whole rows.
    fn scroll(&self, g: &mut Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g.motion_rows(motion, chrome::restart_row_pitch());
        if rows != 0 {
            g.restart_scroll(rows);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.restart_key(mods, sym)?;
        Some(crate::overlay::later(move |g| g.apply_restart(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_restart(Outcome::Cancel);
    }

    /// A dialog without a field never repeated a held key.
    fn repeats(&self, _sym: Keysym, _took: bool) -> bool {
        false
    }
}

impl RestartDialog {
    /// The dialog laid out on an output of `size`: for how many rows fit,
    /// which keys and the wheel decide before a frame.
    fn layout(&self, size: Size<i32, Logical>) -> chrome::RestartLayout {
        chrome::restart_layout(size, self.rows.len(), self.asks.action())
    }
}

impl RestartDialog {
    /// How many rows the dialog shows at once on an output of `size`
    /// (laid out: it decides the next frame's rows).
    fn fit(&self, size: Size<i32, Logical>) -> usize {
        self.layout(size).rows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::dialog;
    use super::*;

    #[test]
    fn clicks_off_the_dialog_cancel_and_on_a_row_toggle_it() {
        let size = Size::from((1600, 1000));
        let mut d = dialog(3);
        assert_eq!(d.fit(size), 3);
        let layout = d.layout(size);
        assert_eq!(d.click(&layout, (1.0, 1.0).into()), Some(Outcome::Cancel));
        assert_eq!((layout.rows.len(), layout.buttons.len()), (3, 2));
        let row = layout.rows[1].to_f64();
        let pos = row.loc + row.size.downscale(2.0).to_point();
        assert_eq!(d.click(&layout, pos), None);
        assert!(!d.rows[1].checked);
        assert_eq!(d.cursor, 1);
        d.hover_at(&layout, pos);
        assert_eq!(d.hover, Some(RestartHit::Row(1)));
    }
}
