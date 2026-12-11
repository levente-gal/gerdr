//! What a gerdr with a window adds to `quit`.

use super::*;
use crate::{
    Gerdr,
    chrome::{QuitRow, QuitView},
    panes::{herdr, keep, launch},
    projects::QuitChoice,
    ui::toast::Level,
};
use std::process::Stdio;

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
