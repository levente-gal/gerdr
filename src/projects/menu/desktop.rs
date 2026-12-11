//! What a gerdr with a window adds to `menu`.

use super::*;
use crate::{
    Gerdr,
    geometry::{Logical, Point},
    home_dir,
    overlay::Overlay,
    ui::{toast::ToastHit, tooltip::Tooltip},
};

impl Gerdr {
    /// Open the project menu, and find out which projects' sessions run.
    pub fn open_project_menu(&mut self) {
        // One popup at a time: it doesn't open over another.
        self.ui.overlays.switcher = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.repos.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.project_menu = Some(ProjectMenu::new(home_dir()));
        self.refresh_project_menu();
        self.check_running();
        self.launcher.query_zoxide();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Open the project menu, or close it if it is open.
    pub fn toggle_project_menu(&mut self) {
        if self.ui.overlays.project_menu.is_some() {
            self.apply_project_menu(Outcome::Closed);
        } else {
            self.open_project_menu();
        }
    }

    /// A key while the project menu has the keyboard; what to do once the
    /// keyboard is free again, if anything.
    pub fn project_menu_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let room = self.project_menu_room();
        let menu = self.ui.overlays.project_menu.as_mut()?;
        menu.set_room(room);
        menu.key(mods, sym, typed)
    }

    /// Do what the project menu asked.
    pub fn apply_project_menu(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Switch(id) => {
                self.ui.overlays.project_menu = None;
                // The project shown is already shown.
                if self.project.as_deref() != Some(id.as_str()) {
                    self.switch_project(&id);
                }
            }
            Outcome::Create { name, folder, kind } => {
                self.ui.overlays.project_menu = None;
                self.create_project_with(&name, folder, kind);
            }
            Outcome::Clone { name, url, folder } => {
                self.ui.overlays.project_menu = None;
                self.clone_project(&name, &url, folder);
            }
            // Each lists the projects again once done: a rename at once,
            // a stop or forget once it is (after its question, if asked).
            Outcome::Rename(id, name) => self.rename_project(&id, &name),
            Outcome::ChangeId(id, new) => self.change_project_id(&id, &new),
            Outcome::Stop(id) => self.stop_project(&id, crate::projects::Stops::ALL),
            Outcome::Settings(id) => {
                self.ui.overlays.project_menu = None;
                self.toggle_project_settings(Some(id));
            }
            Outcome::ProjectFile(id) => {
                self.ui.overlays.project_menu = None;
                self.open_project_file(&id);
            }
            Outcome::Share(id) => {
                self.ui.overlays.project_menu = None;
                self.share_project(&id);
            }
            Outcome::SetUpHome(id) => {
                self.ui.overlays.project_menu = None;
                self.set_up_home_of(&id);
            }
            Outcome::AddRepository(id) => {
                self.ui.overlays.project_menu = None;
                self.add_repository_to(&id);
            }
            Outcome::NewHome { name, folder } => {
                self.ui.overlays.project_menu = None;
                self.open_home_setup(None, &name);
                if let Some(form) = &mut self.ui.overlays.home_setup.form {
                    form.starts_on(&folder);
                }
            }
            Outcome::ReviewShared(id) => {
                self.ui.overlays.project_menu = None;
                if self.project.as_deref() == Some(id.as_str()) {
                    self.open_shared_review();
                } else {
                    let name = self.projects.project(&id).map(|p| p.name.clone());
                    let name = name.unwrap_or(id);
                    self.show_warning(format!(
                        "Switch to {name} first: its review is of the project shown"
                    ));
                }
            }
            Outcome::Forget(id) => self.forget_project(&id),
            Outcome::Refresh => {
                self.refresh_project_menu();
                self.check_running();
                self.launcher.query_zoxide();
            }
            Outcome::Browse(start) => self.pick_folder_for_menu(start),
            // A refusal: the field stays open to try another.
            Outcome::Notice(text) => self.show_warning(text),
            Outcome::Closed => self.ui.overlays.project_menu = None,
        }
        // Gone, the client under the pointer gets it back.
        if self.ui.overlays.project_menu.is_none() {
            self.refresh_pointer_focus();
        }
    }

    /// A left click while the project menu is open: outside it closes it,
    /// but on a toast presses that.
    pub fn project_menu_click(&mut self, pos: Point<f64, Logical>) {
        let Some(view) = self.project_menu_view() else {
            return;
        };
        let Some(layout) = self.project_menu_drawn() else {
            return;
        };
        let outcome = match chrome::project_menu_hit(&view, layout, pos) {
            // A key hint: its key, pressed.
            Some(MenuHit::Hint(i)) => {
                return self.press_hint(Overlay::ProjectMenu, &view.hints[i].0, pos);
            }
            Some(hit) => match self.ui.overlays.project_menu.as_mut() {
                Some(menu) => menu.click(hit),
                None => None,
            },
            None => match self.toast_press(pos) {
                Some(hit) => {
                    if let ToastHit::Action(action) = hit {
                        self.menu_action(action);
                    }
                    None
                }
                None => Some(Outcome::Closed),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_project_menu(outcome);
        }
    }

    /// The pointer moved while the project menu is open: what it is over
    /// lights up. The Browse button's tooltip, when the pointer is on it.
    pub fn project_menu_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let view = self.project_menu_view()?;
        let layout = self.project_menu_drawn()?.clone();
        let now = Instant::now();
        let menu = self.ui.overlays.project_menu.as_mut()?;
        // Entries passing under the pointer don't light up.
        let moving = menu.scroll.moving(now);
        let hit = chrome::project_menu_hit(&view, &layout, pos)
            .filter(|hit| !moving || !matches!(hit, MenuHit::Entry(_) | MenuHit::Button(..)));
        menu.set_hover(hit, now);
        match hit? {
            MenuHit::Field(FormField::Browse) => {
                Some(Tooltip::new("Pick a folder", layout.form?.browse).key("Ctrl+O"))
            }
            MenuHit::Button(i, button) => {
                let (_, rect) = layout
                    .entries
                    .get(i)?
                    .1
                    .iter()
                    .find(|(b, _)| *b == button)?;
                let (text, key) = button.tip();
                Some(Tooltip::new(text, *rect).key(key))
            }
            // A project's mark says whether it runs.
            MenuHit::Entry(i) => {
                let MenuEntry::Project {
                    row,
                    confirm_forget: false,
                    ..
                } = view.entries.get(i)?
                else {
                    return None;
                };
                row.running?;
                let mark = chrome::menu_mark(layout.entries.get(i)?.0);
                mark.to_f64()
                    .contains(pos)
                    .then(|| Tooltip::new(chrome::running_label(row.running), mark))
            }
            _ => None,
        }
    }

    /// The wheel or the touchpad moved the project menu's list.
    pub fn project_menu_scroll(&mut self, motion: Motion) {
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.scroll(motion, Instant::now());
        }
    }

    /// Stand the project menu's list `px` pixels down, as its scrollbar's
    /// thumb held there puts it.
    pub fn project_menu_scroll_to(&mut self, px: f64) {
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.stand_at(px);
        }
    }

    /// Move the project menu's list on to `now` if it moves on its own; whether it
    /// still moves (see `Scroll::moving`). Run before every frame, it also
    /// fits the list to the output as it is now, resized or not.
    pub fn project_menu_scroll_tick(&mut self, now: Instant) -> bool {
        if self.ui.overlays.project_menu.is_none() {
            return false;
        }
        let room = self.project_menu_room();
        let Some(menu) = self.ui.overlays.project_menu.as_mut() else {
            return false;
        };
        menu.set_room(room);
        menu.tick(now)
    }

    /// The project menu as the last frame drew it, while it is open.
    pub(crate) fn project_menu_drawn(&self) -> Option<&chrome::ProjectMenuLayout> {
        let drawn = self.chrome.drawn().project_menu.as_ref();
        drawn.filter(|_| self.ui.overlays.project_menu.is_some())
    }

    /// What the project menu shows, while it is open.
    pub fn project_menu_view(&self) -> Option<ProjectMenuView> {
        let menu = self.ui.overlays.project_menu.as_ref()?;
        Some(menu.view(&self.life.running, Instant::now()))
    }

    /// The projects, or which of them run, changed: show them again.
    pub fn refresh_project_menu(&mut self) {
        if self.ui.overlays.project_menu.is_none() {
            return;
        }
        let rows = self
            .project_rows()
            .into_iter()
            .map(|(id, row)| {
                let running = self.life.running.get(&id).copied().or(row.running);
                (id, ProjectRow { running, ..row })
            })
            .collect();
        let taken = self
            .projects
            .projects
            .iter()
            .flat_map(|p| p.workspaces.iter().map(|w| w.dir.clone()))
            .collect();
        let recent = self.launcher.recent_dirs.clone();
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.set_lists(rows, recent, taken);
        }
    }

    /// How high the project menu's list may be.
    fn project_menu_room(&self) -> i32 {
        chrome::project_menu_room(self.output_size())
    }
}

impl crate::overlay::Popup for ProjectMenuPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the project menu", crate::Action::Projects, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.project_menu.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.project_menu_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.project_menu_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        let (Some(view), Some(layout)) = (g.project_menu_view(), g.project_menu_drawn()) else {
            return false;
        };
        chrome::project_menu_control(&view, layout, pos)
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.project_menu_hover(pos)
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<Motion>) {
        if let Some(motion) = motion {
            g.project_menu_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.project_menu_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_project_menu(outcome)
        }))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_project_menu(Outcome::Closed);
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        chrome::project_menu_field(&g.project_menu_view()?, g.project_menu_drawn()?, g.scale())
    }

    fn field_mut<'g>(
        &self,
        g: &'g mut crate::Gerdr,
    ) -> Option<&'g mut crate::ui::text_field::TextField> {
        g.ui.overlays.project_menu.as_mut()?.field_mut()
    }
}
