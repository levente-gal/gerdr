//! Restarting a workspace's commands, from the button on its sidebar
//! header: which of them run again.
//!
//! Every command is the user's to choose once: the first restart that
//! finds a command not chosen for or against yet opens the restart dialog,
//! a row per command, the new ones checked and the others as chosen
//! before. The choices are kept in the workspace's record; while no new
//! command comes, restarting runs the chosen ones without asking. The
//! workspace's menu opens the dialog anyway, to change them.
//!
//! Not the same choice as a pane's command running again after a reboot
//! (prefix Shift+S, kept in the pane's record as `skip`): that one is a
//! pane's, made for when its terminal comes back without the user there,
//! and asks nothing. Taking one for the other would stop a command coming
//! back after a reboot because it was left out of one restart, or the
//! other way round, so they stay apart.
//!
//! Up/Down (PgUp/PgDn, Home/End) move between the rows, scrolling them
//! when more than fit, Space checks the one under the cursor, Left/Right
//! and Tab move between the buttons, Enter presses the selected one
//! (Restart, by default: the dialog is a pick, and what stops starts
//! again), Esc cancels.
//!
//! A feature's sandbox asks the same before it starts, which of the project's
//! commands run in it (see `feature_sandbox`).

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point, Size},
};

use crate::{
    Gerdr,
    chrome::{self, BarStatus, RestartHit, RestartRow, RestartView},
    features::stages::gerdr_sandbox::SandboxLine,
    home_dir,
    projects::{Captured, RestartChoice},
    sys::paths,
};

/// The Restart button, after Cancel.
const RESTART: usize = 1;

/// What restarting a workspace does with its commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Run these again (by index) without asking: every command was
    /// chosen for or against before.
    Run(Vec<usize>),
    /// Ask, each checked or not as given.
    Ask(Vec<bool>),
}

/// What restarting `commands` does, given the user's `choices`: run the
/// chosen ones while all of them were chosen for or against before, else
/// ask, each checked as chosen before and a new one checked.
pub fn plan(commands: &[&str], choices: &[RestartChoice]) -> Plan {
    let chosen: Vec<Option<bool>> = commands
        .iter()
        .map(|command| {
            choices
                .iter()
                .find(|c| c.command == *command)
                .map(|c| c.restart)
        })
        .collect();
    if chosen.iter().all(Option::is_some) {
        Plan::Run(
            chosen
                .iter()
                .enumerate()
                .filter(|(_, c)| **c == Some(true))
                .map(|(i, _)| i)
                .collect(),
        )
    } else {
        Plan::Ask(chosen.iter().map(|c| c.unwrap_or(true)).collect())
    }
}

/// Keep the user's `picks` in `choices`: a command chosen before takes
/// the new choice, a new one is added. The others are kept: a command
/// that doesn't run now may come back.
pub fn choose(choices: &mut Vec<RestartChoice>, picks: &[(&str, bool)]) {
    for (command, restart) in picks {
        match choices.iter_mut().find(|c| c.command == *command) {
            Some(choice) => choice.restart = *restart,
            None => choices.push(RestartChoice {
                command: (*command).to_owned(),
                restart: *restart,
            }),
        }
    }
}

/// What the restart dialog is asking about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asks {
    /// The commands of this workspace, to run again.
    Workspace(usize),
    /// The commands of this feature's sandbox, to start it with.
    Sandbox { project: String, slug: String },
}

impl Asks {
    /// The label of the button going on.
    pub fn action(&self) -> &'static str {
        match self {
            Self::Workspace(_) => "Restart",
            Self::Sandbox { .. } => "Start",
        }
    }
}

/// What a row of the restart dialog stands for.
#[derive(Clone, Debug)]
pub enum RowFor {
    Pane {
        pane_id: String,
        captured: Captured,
        /// It has exited: it runs again rather than restarting.
        exited: bool,
    },
    Sandbox(SandboxLine),
}

/// A command the restart dialog offers.
#[derive(Clone, Debug)]
pub struct Row {
    pub what: RowFor,
    pub checked: bool,
}

/// The restart dialog's state, while it is open.
#[derive(Debug)]
pub struct RestartDialog {
    pub asks: Asks,
    pub rows: Vec<Row>,
    /// The row under the keyboard's cursor.
    pub cursor: usize,
    /// The first row shown, when not all fit.
    pub top: usize,
    /// The selected button: 0 Cancel, 1 Restart.
    pub selected: usize,
    /// What the pointer is over; a row by its index in `rows`.
    pub hover: Option<RestartHit>,
}

/// What the restart dialog asks gerdr to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Keep the choices and restart the checked commands.
    Restart,
    Cancel,
}

impl RestartDialog {
    fn press(&self, button: usize) -> Outcome {
        if button == RESTART {
            Outcome::Restart
        } else {
            Outcome::Cancel
        }
    }

    fn toggle(&mut self, row: usize) {
        if let Some(row) = self.rows.get_mut(row) {
            row.checked = !row.checked;
        }
    }

    /// Handle a key, `fit` rows shown at once: `sym` is the key's own
    /// symbol.
    fn key(&mut self, mods: &ModifiersState, sym: Keysym, fit: usize) -> Option<Outcome> {
        let plain = !(mods.ctrl || mods.alt || mods.logo);
        let last = self.rows.len().saturating_sub(1);
        let page = fit.saturating_sub(1).max(1);
        match sym {
            Keysym::Escape => return Some(Outcome::Cancel),
            Keysym::Return | Keysym::KP_Enter => return Some(self.press(self.selected)),
            Keysym::Up | Keysym::KP_Up => self.cursor = self.cursor.saturating_sub(1),
            Keysym::Down | Keysym::KP_Down => self.cursor = (self.cursor + 1).min(last),
            Keysym::Page_Up | Keysym::KP_Page_Up => self.cursor = self.cursor.saturating_sub(page),
            Keysym::Page_Down | Keysym::KP_Page_Down => {
                self.cursor = (self.cursor + page).min(last)
            }
            Keysym::Home | Keysym::KP_Home => self.cursor = 0,
            Keysym::End | Keysym::KP_End => self.cursor = last,
            Keysym::space if plain => self.toggle(self.cursor),
            Keysym::Left
            | Keysym::KP_Left
            | Keysym::ISO_Left_Tab
            | Keysym::Right
            | Keysym::KP_Right
            | Keysym::Tab => self.selected = 1 - self.selected,
            _ => {}
        }
        self.reveal(fit);
        None
    }

    /// Scroll so the cursor's row is among the `fit` shown.
    fn reveal(&mut self, fit: usize) {
        let fit = fit.max(1);
        if self.cursor < self.top {
            self.top = self.cursor;
        } else if self.cursor >= self.top + fit {
            self.top = self.cursor + 1 - fit;
        }
        self.top = self.top.min(self.rows.len().saturating_sub(fit));
    }

    /// Scroll `by` rows (down when positive), `fit` shown at once, the
    /// cursor kept among them.
    fn scroll(&mut self, by: isize, fit: usize) {
        let most = self.rows.len().saturating_sub(fit.max(1));
        self.top = self.top.saturating_add_signed(by).min(most);
        self.cursor = self.cursor.clamp(self.top, self.top + fit.max(1) - 1);
    }

    /// The dialog laid out on an output of `size`: for how many rows fit,
    /// which keys and the wheel decide before a frame.
    fn layout(&self, size: Size<i32, Logical>) -> chrome::RestartLayout {
        chrome::restart_layout(size, self.rows.len(), self.asks.action())
    }

    /// How many rows the dialog shows at once on an output of `size`
    /// (laid out: it decides the next frame's rows).
    fn fit(&self, size: Size<i32, Logical>) -> usize {
        self.layout(size).rows.len()
    }

    /// A left click at `pos` on the dialog drawn as `layout`: off the
    /// dialog it cancels, on a button presses it, on a row checks or
    /// unchecks it.
    fn click(
        &mut self,
        layout: &chrome::RestartLayout,
        pos: Point<f64, Logical>,
    ) -> Option<Outcome> {
        match restart_hit(layout, self.top, pos) {
            Some(RestartHit::Button(button)) => Some(self.press(button)),
            Some(RestartHit::Row(row)) => {
                self.cursor = row;
                self.toggle(row);
                None
            }
            None if layout.panel.to_f64().contains(pos) => None,
            None => Some(Outcome::Cancel),
        }
    }

    /// The pointer moved to `pos`, on the dialog drawn as `layout`.
    fn hover_at(&mut self, layout: &chrome::RestartLayout, pos: Point<f64, Logical>) {
        self.hover = restart_hit(layout, self.top, pos);
    }
}

/// What the restart dialog says of the rows it doesn't show: `top` above
/// the `shown` ones, the rest of `total` below.
pub fn more_rows(top: usize, shown: usize, total: usize) -> Option<String> {
    let below = total.saturating_sub(top + shown);
    match (top, below) {
        (0, 0) => None,
        (0, below) => Some(format!("{below} more below")),
        (above, 0) => Some(format!("{above} more above")),
        (above, below) => Some(format!("{above} more above \u{b7} {below} below")),
    }
}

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
            && let Some(record) = self.engine.projects.record_mut(&project, &record)
        {
            choose(&mut record.restart_choices, &picks);
            self.engine.projects.save();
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

/// What `pos` (output coordinates) is over in the restart dialog, its
/// rows shown from `top`.
fn restart_hit(
    layout: &chrome::RestartLayout,
    top: usize,
    pos: Point<f64, Logical>,
) -> Option<RestartHit> {
    if let Some(button) = layout.buttons.iter().position(|b| b.to_f64().contains(pos)) {
        return Some(RestartHit::Button(button));
    }
    layout
        .rows
        .iter()
        .position(|r| r.to_f64().contains(pos))
        .map(|slot| RestartHit::Row(top + slot))
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct RestartPopup;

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

#[cfg(test)]
mod tests {
    use super::*;

    fn chose(command: &str, restart: bool) -> RestartChoice {
        RestartChoice {
            command: command.into(),
            restart,
        }
    }

    #[test]
    fn a_new_command_asks_with_it_checked_and_the_rest_as_chosen() {
        let choices = [chose("celery worker", true), chose("pytest", false)];
        assert_eq!(
            plan(&["celery worker", "pytest", "npm run dev"], &choices),
            Plan::Ask(vec![true, false, true])
        );
        assert_eq!(plan(&["npm run dev"], &[]), Plan::Ask(vec![true]));
    }

    #[test]
    fn known_commands_run_as_chosen_without_asking() {
        let choices = [
            chose("celery worker", true),
            chose("pytest", false),
            chose("gone", true),
        ];
        assert_eq!(
            plan(&["pytest", "celery worker"], &choices),
            Plan::Run(vec![1])
        );
        assert_eq!(plan(&["pytest"], &choices), Plan::Run(vec![]));
    }

    #[test]
    fn choosing_updates_and_adds_and_keeps_the_rest() {
        let mut choices = vec![chose("celery worker", true), chose("gone", false)];
        choose(&mut choices, &[("celery worker", false), ("pytest", true)]);
        assert_eq!(
            choices,
            [
                chose("celery worker", false),
                chose("gone", false),
                chose("pytest", true)
            ]
        );
    }

    fn dialog(n: usize) -> RestartDialog {
        let row = |i: usize| Row {
            what: RowFor::Pane {
                pane_id: format!("w1:p{i}"),
                captured: Captured {
                    command: format!("cmd {i}"),
                    cwd: None,
                    env: Vec::new(),
                },
                exited: false,
            },
            checked: true,
        };
        RestartDialog {
            asks: Asks::Workspace(0),
            rows: (0..n).map(row).collect(),
            cursor: 0,
            top: 0,
            selected: RESTART,
            hover: None,
        }
    }

    fn press(dialog: &mut RestartDialog, sym: Keysym) -> Option<Outcome> {
        dialog.key(&ModifiersState::default(), sym, 8)
    }

    #[test]
    fn more_rows_than_fit_scroll_with_the_cursor_and_say_so() {
        let mut d = dialog(12);
        assert_eq!(more_rows(d.top, 8, 12).as_deref(), Some("4 more below"));
        for _ in 0..9 {
            press(&mut d, Keysym::Down);
        }
        assert_eq!((d.cursor, d.top), (9, 2));
        assert_eq!(
            more_rows(d.top, 8, 12).as_deref(),
            Some("2 more above \u{b7} 2 below")
        );
        press(&mut d, Keysym::End);
        assert_eq!((d.cursor, d.top), (11, 4));
        assert_eq!(more_rows(d.top, 8, 12).as_deref(), Some("4 more above"));
        press(&mut d, Keysym::Home);
        assert_eq!((d.cursor, d.top), (0, 0));
        press(&mut d, Keysym::Page_Down);
        assert_eq!(d.cursor, 7);
        // The wheel scrolls, keeping the cursor in sight.
        d.scroll(10, 8);
        assert_eq!((d.top, d.cursor), (4, 7));
        d.scroll(-10, 8);
        assert_eq!((d.top, d.cursor), (0, 7));
        assert_eq!(more_rows(0, 3, 3), None);
    }

    #[test]
    fn keys_move_check_and_press() {
        let mut d = dialog(3);
        press(&mut d, Keysym::Down);
        press(&mut d, Keysym::Down);
        press(&mut d, Keysym::Down);
        assert_eq!(d.cursor, 2);
        assert_eq!(press(&mut d, Keysym::space), None);
        assert!(!d.rows[2].checked);
        press(&mut d, Keysym::Up);
        assert_eq!(d.cursor, 1);
        assert_eq!(press(&mut d, Keysym::Return), Some(Outcome::Restart));
        press(&mut d, Keysym::Tab);
        assert_eq!(press(&mut d, Keysym::Return), Some(Outcome::Cancel));
        assert_eq!(press(&mut d, Keysym::Escape), Some(Outcome::Cancel));
    }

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
