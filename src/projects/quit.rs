//! Closing gerdr with a project open asks what of it to stop: its herdr
//! session (its terminals and agents), its apps kept running (Cursor, see
//! `keep`), both or neither; the rest keeps running in the background.
//! The picks are checked again the next time. "Don't ask again" does them
//! without asking; the quit action (prefix, Shift+Q) asks again regardless.
//!
//! Switching to another project asks the same of the one shown, or to keep
//! it running and open the other in a new gerdr.
//!
//! Quit (Switch) is selected when it stops nothing; when it stops what is
//! checked it is painted in the error colour and Cancel is selected
//! instead, so Enter never stops a session by a slip.
//!
//! Up/Down move between the checkboxes and Space checks one; Left/Right
//! and Tab move between the buttons, Enter presses the selected one, Q
//! presses Quit (N and S, Open in new gerdr and Switch, when switching),
//! Esc cancels. The dialog says these keys by its buttons.

use std::{path::PathBuf, process::Stdio};

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use crate::{
    Gerdr, WorkspaceKind,
    chrome::{self, QuitHit, QuitRow, QuitView},
    panes::herdr,
    panes::keep,
    panes::launch,
    projects::{QuitChoice, Stops},
    ui::toast::Level,
};

/// Cancel, the first.
const CANCEL: usize = 0;
/// Quit, or Switch when switching.
const GO: usize = 1;
/// Open in new gerdr, when switching.
const NEW_GERDR: usize = 2;

/// A checkbox of the quit dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Stop the herdr session.
    Session,
    /// Stop the apps kept running.
    Apps,
    /// Stop the flow daemon.
    Flow,
    DontAsk,
}

/// The quit dialog's state, while it is open.
#[derive(Debug)]
pub struct QuitDialog {
    /// 0 Cancel, 1 Quit (as `QuitView::selected`); when switching,
    /// 0 Cancel, 1 Switch, 2 Open in new gerdr.
    pub selected: usize,
    /// What is checked to stop.
    pub stops: Stops,
    pub dont_ask: bool,
    /// The apps the project keeps running, as named for people: no row
    /// for them when there are none.
    pub apps: Vec<String>,
    /// The flow daemon runs: quitting asks whether to stop it too.
    pub flow: bool,
    /// A project is shown, whose session it asks about.
    pub project: bool,
    /// The row under the keyboard's cursor.
    pub cursor: usize,
    /// What the pointer is over.
    pub hover: Option<QuitHit>,
    /// The switch to another project it asks about, if not quitting.
    pub switch: Option<Switch>,
}

impl QuitDialog {
    /// Asking to quit, with `stops` checked: Quit selected unless it
    /// stops something, Cancel then.
    pub(crate) fn quitting(stops: Stops, apps: Vec<String>, dont_ask: bool, flow: bool) -> Self {
        // A daemon not running isn't stopped: not checked, it asks nothing.
        let stops = Stops {
            flow: stops.flow && flow,
            ..stops
        };
        let mut dialog = Self {
            selected: GO,
            stops,
            dont_ask,
            apps,
            flow,
            project: true,
            cursor: 0,
            hover: None,
            switch: None,
        };
        dialog.select_default();
        dialog
    }

    /// Quit selected unless a shown row stops something, Cancel then: a
    /// pick left from before with no row here (no project shown, no apps)
    /// doesn't count, as it doesn't for the Quit button's colour.
    fn select_default(&mut self) {
        let stops =
            (self.rows().into_iter()).any(|check| check != Check::DontAsk && self.checked(check));
        self.selected = if stops { CANCEL } else { GO };
    }

    /// Asking about `switch`, with `stops` checked: Switch selected,
    /// what was asked for, unless it stops something, Cancel then.
    fn switching(stops: Stops, apps: Vec<String>, switch: Switch) -> Self {
        Self {
            switch: Some(switch),
            // Switching keeps gerdr, and so the flow daemon.
            ..Self::quitting(
                Stops {
                    flow: false,
                    ..stops
                },
                apps,
                false,
                false,
            )
        }
    }

    /// The checkboxes, in order.
    fn rows(&self) -> Vec<Check> {
        let mut rows = Vec::new();
        if self.project {
            rows.push(Check::Session);
        }
        if !self.apps.is_empty() {
            rows.push(Check::Apps);
        }
        if self.flow {
            rows.push(Check::Flow);
        }
        if self.switch.is_none() {
            rows.push(Check::DontAsk);
        }
        rows
    }

    fn checked(&self, check: Check) -> bool {
        match check {
            Check::Session => self.stops.session,
            Check::Apps => self.stops.apps,
            Check::Flow => self.stops.flow,
            Check::DontAsk => self.dont_ask,
        }
    }

    /// Check row `i`, or uncheck it.
    fn toggle(&mut self, i: usize) {
        match self.rows().get(i) {
            Some(Check::Session) => self.stops.session = !self.stops.session,
            Some(Check::Apps) => self.stops.apps = !self.stops.apps,
            Some(Check::Flow) => self.stops.flow = !self.stops.flow,
            Some(Check::DontAsk) => self.dont_ask = !self.dont_ask,
            None => {}
        }
    }

    /// What pressing button `button` asks for.
    fn press(&self, button: usize) -> Outcome {
        match button {
            GO => Outcome::Go {
                stops: self.stops,
                remember: self.dont_ask,
            },
            NEW_GERDR if self.switch.is_some() => Outcome::NewGerdr,
            _ => Outcome::Cancel,
        }
    }

    /// Handle a key: `sym` is the key's own symbol (`typed`, with Shift and
    /// the layout applied, isn't needed).
    pub(crate) fn key(&mut self, mods: &ModifiersState, sym: Keysym) -> Option<Outcome> {
        let plain = !(mods.ctrl || mods.alt || mods.logo);
        let switching = self.switch.is_some();
        let last = self.rows().len() - 1;
        match sym {
            Keysym::Escape => return Some(Outcome::Cancel),
            Keysym::Return | Keysym::KP_Enter => return Some(self.press(self.selected)),
            Keysym::Up | Keysym::KP_Up => self.cursor = self.cursor.saturating_sub(1),
            Keysym::Down | Keysym::KP_Down => self.cursor = (self.cursor + 1).min(last),
            Keysym::space if plain => self.toggle(self.cursor),
            Keysym::Left | Keysym::KP_Left | Keysym::ISO_Left_Tab => self.step(-1),
            Keysym::Tab if mods.shift => self.step(-1),
            Keysym::Right | Keysym::KP_Right | Keysym::Tab => self.step(1),
            Keysym::q | Keysym::Q if plain && !switching => return Some(self.press(GO)),
            Keysym::n | Keysym::N if plain && switching => return Some(self.press(NEW_GERDR)),
            Keysym::s | Keysym::S if plain && switching => return Some(self.press(GO)),
            _ => {}
        }
        None
    }

    /// Move the selection `by` buttons, wrapping around.
    fn step(&mut self, by: isize) {
        let buttons = if self.switch.is_some() { 3 } else { 2 };
        self.selected = (self.selected as isize + by).rem_euclid(buttons) as usize;
    }
}

/// A switch to another project, asked about (see `Gerdr::ask_switch`).
#[derive(Debug)]
pub struct Switch {
    /// The project to show.
    pub id: String,
    pub then: Then,
    /// The project was made for the switch: it goes if the switch is
    /// cancelled.
    pub created: bool,
}

/// What showing the project switched to comes with.
#[derive(Debug)]
pub enum Then {
    /// As `Gerdr::enter_project`: `folders` opened in it, or with none
    /// and `pick`, a folder asked for when it has no workspaces.
    Enter { pick: bool, folders: Vec<PathBuf> },
    /// `folder` opened in it as a workspace of `kind` (see
    /// `Gerdr::create_project_with`).
    Open {
        folder: Option<PathBuf>,
        kind: WorkspaceKind,
    },
}

/// What the quit dialog asks gerdr to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Quit, or switch, stopping `stops` of the project shown; `remember`
    /// if "Don't ask again" was checked.
    Go {
        stops: Stops,
        remember: bool,
    },
    /// Switching: keep the project shown and open the other in a new gerdr.
    NewGerdr,
    Cancel,
}

impl Gerdr {
    /// The window is closing: quit right away without a project, do what
    /// was remembered, or ask.
    pub fn request_quit(&mut self) {
        // The flow daemon outlives gerdr: whether it should is asked.
        let flow = self.flow_running();
        let Some(id) = self.project.as_deref() else {
            match self.projects.quit_choice {
                _ if !flow => self.quit_app(Stops::default()),
                Some(choice) => self.quit_app(Stops {
                    session: false,
                    apps: false,
                    ..choice.stops()
                }),
                None => self.open_quit(),
            }
            return;
        };
        // Not connected to its session: ask only if it or its apps run all
        // the same, or the flow daemon.
        if !flow
            && self.session.herdr.is_none()
            && !self
                .projects
                .project(id)
                .is_some_and(|p| herdr::is_running(&p.session))
            && keep::app_names(id).is_empty()
        {
            self.quit_app(Stops::default());
            return;
        }
        match self.projects.quit_choice {
            Some(choice) => self.quit_app(choice.stops()),
            None => self.open_quit(),
        }
    }

    /// Ask, even if a choice was remembered.
    pub fn open_quit(&mut self) {
        self.ui.overlays.project_menu = None;
        self.ui.overlays.quit = Some(QuitDialog::quitting(
            self.stop_picks(),
            self.shown_apps(),
            self.projects.quit_choice.is_some(),
            self.flow_running(),
        ));
        if let Some(dialog) = self.ui.overlays.quit.as_mut() {
            dialog.project = self.project.is_some();
            dialog.select_default();
        }
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// What to check to stop: as picked last.
    fn stop_picks(&self) -> Stops {
        self.projects
            .stop_picks
            .or(self.projects.quit_choice.map(QuitChoice::stops))
            .unwrap_or_default()
    }

    /// The apps the shown project keeps running (see `keep::app_names`).
    fn shown_apps(&self) -> Vec<String> {
        self.project
            .as_deref()
            .map(keep::app_names)
            .unwrap_or_default()
    }

    /// Do what the quit dialog asked.
    pub fn apply_quit(&mut self, outcome: Outcome) {
        if let Outcome::Go { stops, .. } = outcome {
            self.projects.stop_picks = Some(stops);
        }
        if let Some(switch) = self.ui.overlays.quit.as_mut().and_then(|d| d.switch.take()) {
            self.ui.overlays.quit = None;
            self.refresh_pointer_focus();
            if !matches!(outcome, Outcome::Go { .. }) {
                self.life.home_draft = None;
            }
            return match outcome {
                Outcome::Go { stops, .. } => {
                    self.projects.save();
                    self.switch_now(switch, stops)
                }
                Outcome::NewGerdr => self.open_in_new_gerdr(switch),
                Outcome::Cancel if switch.created => self.forget_project_now(&switch.id),
                Outcome::Cancel => {}
            };
        }
        let Outcome::Go { stops, remember } = outcome else {
            self.ui.overlays.quit = None;
            // Gone, what is under the pointer gets it back.
            self.refresh_pointer_focus();
            return;
        };
        self.projects.quit_choice = remember.then_some(QuitChoice::Stops(stops));
        self.projects.save();
        self.ui.overlays.quit = None;
        self.quit_app(stops);
    }

    /// Show project `switch.id` as `switch.then` says: right away when no
    /// other project is shown, else once asked whether to stop the one
    /// shown or keep it and open the other in a new gerdr.
    pub fn ask_switch(&mut self, switch: Switch) {
        let shown = self.project.as_deref();
        if shown.is_none_or(|id| id == switch.id) {
            return self.switch_now(switch, Stops::default());
        }
        // Not a question: it can't be shown here anyway.
        if self.open_elsewhere(&switch.id) {
            return self.refuse_open(&switch.id);
        }
        self.ui.overlays.project_menu = None;
        self.ui.overlays.quit = Some(QuitDialog::switching(
            self.stop_picks(),
            self.shown_apps(),
            switch,
        ));
        self.refresh_pointer_focus();
    }

    /// Show the project `switch` is about, stopping what `stops` says of
    /// the one left (see `show_project`).
    fn switch_now(&mut self, switch: Switch, stops: Stops) {
        self.life.stop_left = self
            .project
            .clone()
            .filter(|_| stops.any())
            .map(|id| (id, stops));
        match switch.then {
            Then::Enter { pick, folders } => self.enter_project(&switch.id, pick, folders),
            Then::Open { folder, kind } => self.enter_project_with(&switch.id, folder, kind),
        }
    }

    /// Show the project `switch` is about in a new gerdr, which keeps the
    /// one shown running here.
    fn open_in_new_gerdr(&mut self, switch: Switch) {
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => return self.toast(format!("Couldn't start gerdr: {err}"), Level::Error),
        };
        let folders = match switch.then {
            // One just set up: at least its home opens there.
            Then::Enter { mut folders, .. } => {
                let set_up = self.life.open_shared.take_if(|(of, _)| *of == switch.id);
                folders.extend(set_up.map(|(_, home)| home));
                folders
            }
            Then::Open {
                folder: Some(folder),
                kind: WorkspaceKind::Project,
            } => vec![folder],
            Then::Open { .. } => Vec::new(),
        };
        let mut cmd = std::process::Command::new(exe);
        // gerdr's own environment: the new one opens on the same host.
        cmd.arg("--project")
            .arg(&switch.id)
            .arg("--")
            .args(folders)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        crate::sys::process::new_group(&mut cmd);
        if let Some(log) = launch::log_file("gerdr") {
            cmd.stderr(Stdio::from(log));
        }
        match cmd.spawn() {
            Ok(child) => {
                self.procs.children.push(child);
                let name = self
                    .projects
                    .project(&switch.id)
                    .map_or(switch.id.clone(), |p| p.name.clone());
                self.show_notice(format!("Opening {name} in a new gerdr"));
            }
            Err(err) => self.toast(format!("Couldn't start gerdr: {err}"), Level::Error),
        }
    }

    /// A left click while the quit dialog is open; `false` if it isn't.
    pub fn quit_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let layout = self.quit_drawn().cloned();
        let Some(dialog) = self.ui.overlays.quit.as_mut() else {
            return false;
        };
        // Not drawn yet: nothing to press.
        let Some(layout) = layout else {
            return true;
        };
        let outcome = match quit_hit(&layout, pos) {
            Some(QuitHit::Button(button)) => Some(dialog.press(button)),
            Some(QuitHit::Row(row)) => {
                dialog.cursor = row;
                dialog.toggle(row);
                None
            }
            None if layout.panel.to_f64().contains(pos) => None,
            // A project made for the switch isn't lost to a stray click:
            // only Cancel or Esc lets it go.
            None if dialog.switch.as_ref().is_some_and(|s| s.created) => None,
            None => Some(Outcome::Cancel),
        };
        if let Some(outcome) = outcome {
            self.apply_quit(outcome);
        }
        true
    }

    /// The quit dialog as the last frame drew it, while it is open.
    fn quit_drawn(&self) -> Option<&chrome::QuitLayout> {
        let drawn = self.chrome.drawn().quit.as_ref();
        drawn.filter(|_| self.ui.overlays.quit.is_some())
    }

    /// The pointer moved while the quit dialog is open.
    pub fn quit_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.quit_drawn().and_then(|layout| quit_hit(layout, pos));
        if let Some(dialog) = self.ui.overlays.quit.as_mut() {
            dialog.hover = hit;
        }
    }

    pub fn quit_view(&self) -> Option<QuitView> {
        let dialog = self.ui.overlays.quit.as_ref()?;
        let name = |id: &str| {
            self.projects
                .project(id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone())
        };
        // Where asking comes back, once it isn't asked on closing the window.
        let ask_again = self
            .ui
            .keys
            .action_keys(crate::Action::Quit)
            .map_or_else(String::new, |keys| format!("{keys} asks again"));
        let rows = dialog
            .rows()
            .into_iter()
            .map(|check| {
                let (label, detail) = match check {
                    Check::Session => (
                        "Terminals and agents".into(),
                        "the project's session".into(),
                    ),
                    Check::Apps => (dialog.apps.join(", "), "kept running".into()),
                    Check::Flow => (
                        "Flow daemon".into(),
                        "moves features on with gerdr closed, for every gerdr".into(),
                    ),
                    Check::DontAsk => ("Don't ask again".into(), ask_again.clone()),
                };
                QuitRow {
                    label,
                    detail,
                    checked: dialog.checked(check),
                }
            })
            .collect();
        Some(QuitView {
            project: self.project.as_deref().map(name).unwrap_or_default(),
            rows,
            cursor: dialog.cursor,
            selected: dialog.selected,
            hover: dialog.hover,
            switch_to: dialog.switch.as_ref().map(|s| name(&s.id)),
        })
    }
}

/// What `pos` (output coordinates) is over in the quit dialog.
fn quit_hit(layout: &chrome::QuitLayout, pos: Point<f64, Logical>) -> Option<QuitHit> {
    if let Some(button) = layout.buttons.iter().position(|b| b.to_f64().contains(pos)) {
        return Some(QuitHit::Button(button));
    }
    layout
        .rows
        .iter()
        .position(|r| r.to_f64().contains(pos))
        .map(QuitHit::Row)
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct QuitPopup;

impl crate::overlay::Popup for QuitPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the quit dialog", false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.quit.is_some())
    }

    /// None while a project made for the switch waits: a stray press off
    /// the dialog doesn't lose it (only Cancel or Esc lets it go).
    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        let dialog = g.ui.overlays.quit.as_ref()?;
        if dialog.switch.as_ref().is_some_and(|s| s.created) {
            return None;
        }
        Some(g.quit_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.quit_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        let Some(quit) = g.quit_drawn() else {
            return false;
        };
        (quit.buttons.iter().chain(&quit.rows)).any(|r| r.to_f64().contains(pos))
    }

    fn hover(
        &self,
        g: &mut crate::Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.quit_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.ui.overlays.quit.as_mut()?.key(mods, sym)?;
        Some(crate::overlay::later(move |g| g.apply_quit(outcome)))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_quit(Outcome::Cancel);
    }

    /// A dialog without a field never repeated a held key.
    fn repeats(&self, _sym: Keysym, _took: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(dialog: &mut QuitDialog, sym: Keysym) -> Option<Outcome> {
        dialog.key(&ModifiersState::default(), sym)
    }

    fn cursor() -> Vec<String> {
        vec!["Cursor".into()]
    }

    fn switch() -> Switch {
        Switch {
            id: "aft".into(),
            then: Then::Enter {
                pick: true,
                folders: Vec::new(),
            },
            created: false,
        }
    }

    #[test]
    fn quit_stops_what_was_picked() {
        let stops = Stops {
            session: true,
            apps: false,
            flow: false,
        };
        let mut dialog = QuitDialog::quitting(stops, cursor(), false, false);
        // It stops the session: Enter cancels, Q quits.
        assert_eq!(dialog.selected, CANCEL);
        assert_eq!(press(&mut dialog, Keysym::Return), Some(Outcome::Cancel));
        assert_eq!(
            press(&mut dialog, Keysym::q),
            Some(Outcome::Go {
                stops,
                remember: false
            })
        );
        // Stopping nothing, Enter quits.
        let mut dialog = QuitDialog::quitting(Stops::default(), cursor(), false, false);
        assert_eq!(dialog.selected, GO);
        assert_eq!(
            press(&mut dialog, Keysym::Return),
            Some(Outcome::Go {
                stops: Stops::default(),
                remember: false
            })
        );
    }

    #[test]
    fn quitting_asks_about_the_flow_daemon_only_while_it_runs() {
        let picked = Stops {
            flow: true,
            ..Stops::default()
        };
        // Not running: no row, and a pick left from before stops nothing.
        let dialog = QuitDialog::quitting(picked, Vec::new(), false, false);
        assert_eq!(dialog.rows(), [Check::Session, Check::DontAsk]);
        assert!(!dialog.stops.any());
        assert_eq!(dialog.selected, GO);
        // Running: its row, checked as picked, and Enter cancels.
        let mut dialog = QuitDialog::quitting(picked, Vec::new(), false, true);
        assert_eq!(dialog.rows(), [Check::Session, Check::Flow, Check::DontAsk]);
        assert_eq!(dialog.selected, CANCEL);
        press(&mut dialog, Keysym::Down);
        press(&mut dialog, Keysym::space);
        assert!(!dialog.stops.flow);
        // No project shown: only the daemon is asked about.
        dialog.project = false;
        assert_eq!(dialog.rows(), [Check::Flow, Check::DontAsk]);
        // A session pick left from before has no row then: Enter quits.
        dialog.stops.session = true;
        dialog.select_default();
        assert_eq!(dialog.selected, GO);
        // Switching keeps gerdr, and the daemon.
        let dialog = QuitDialog::switching(picked, Vec::new(), switch());
        assert!(!dialog.rows().contains(&Check::Flow));
        assert!(!dialog.stops.flow);
    }

    #[test]
    fn rows_check_with_space() {
        let mut dialog = QuitDialog::quitting(Stops::default(), cursor(), false, false);
        assert_eq!(dialog.rows(), [Check::Session, Check::Apps, Check::DontAsk]);
        press(&mut dialog, Keysym::Down);
        assert_eq!(press(&mut dialog, Keysym::space), None);
        assert_eq!(
            dialog.stops,
            Stops {
                session: false,
                apps: true,
                flow: false,
            }
        );
        press(&mut dialog, Keysym::Down);
        press(&mut dialog, Keysym::Down);
        assert_eq!(dialog.cursor, 2);
        press(&mut dialog, Keysym::space);
        press(&mut dialog, Keysym::Up);
        press(&mut dialog, Keysym::Up);
        press(&mut dialog, Keysym::Up);
        press(&mut dialog, Keysym::space);
        assert_eq!(
            press(&mut dialog, Keysym::q),
            Some(Outcome::Go {
                stops: Stops::ALL,
                remember: true
            })
        );
    }

    #[test]
    fn no_apps_row_without_apps() {
        let dialog = QuitDialog::quitting(Stops::ALL, Vec::new(), true, false);
        assert_eq!(dialog.rows(), [Check::Session, Check::DontAsk]);
        let dialog = QuitDialog::switching(Stops::ALL, cursor(), switch());
        assert_eq!(dialog.rows(), [Check::Session, Check::Apps]);
    }

    #[test]
    fn selection_cycles_and_wraps() {
        let mut dialog = QuitDialog::quitting(Stops::default(), Vec::new(), false, false);
        assert_eq!(press(&mut dialog, Keysym::Right), None);
        assert_eq!(dialog.selected, 0);
        press(&mut dialog, Keysym::Left);
        assert_eq!(dialog.selected, GO);
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        dialog.key(&shift, Keysym::Tab);
        assert_eq!(dialog.selected, 0);
        assert_eq!(press(&mut dialog, Keysym::Return), Some(Outcome::Cancel));
    }

    #[test]
    fn switching_keys() {
        let stops = Stops {
            session: false,
            apps: true,
            flow: false,
        };
        let mut dialog = QuitDialog::switching(stops, cursor(), switch());
        assert_eq!(press(&mut dialog, Keysym::Return), Some(Outcome::Cancel));
        let mut calm = QuitDialog::switching(Stops::default(), cursor(), switch());
        assert_eq!(
            press(&mut calm, Keysym::Return),
            Some(Outcome::Go {
                stops: Stops::default(),
                remember: false
            })
        );
        assert_eq!(press(&mut dialog, Keysym::q), None);
        assert_eq!(press(&mut dialog, Keysym::n), Some(Outcome::NewGerdr));
        assert_eq!(
            press(&mut dialog, Keysym::s),
            Some(Outcome::Go {
                stops,
                remember: false
            })
        );
        press(&mut dialog, Keysym::Tab);
        assert_eq!(dialog.selected, GO);
    }

    #[test]
    fn escape_and_other_keys() {
        let mut dialog = QuitDialog::quitting(Stops::default(), Vec::new(), true, false);
        assert_eq!(press(&mut dialog, Keysym::Escape), Some(Outcome::Cancel));
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(dialog.key(&ctrl, Keysym::q), None);
        assert_eq!(press(&mut dialog, Keysym::s), None);
        assert_eq!(press(&mut dialog, Keysym::x), None);
    }
}
