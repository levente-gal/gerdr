//! What a gerdr with a window adds to `welcome`.

use super::*;
use crate::{Action, Gerdr, overlay::Overlay, panes::herdr, ui::tooltip::Tooltip};

impl Gerdr {
    /// Show the welcome screen, and find out which projects' sessions run.
    pub fn open_welcome(&mut self, in_app: bool) {
        self.ui.overlays.project_menu = None;
        self.ui.overlays.welcome = Some(Welcome {
            herdr_missing: !herdr::is_installed(),
            ..Welcome::new(self.project_rows(), in_app)
        });
        self.check_running();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// A key while the welcome screen has the keyboard; what to do once the
    /// keyboard is free again, if anything.
    pub fn welcome_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let page = self.welcome_page();
        self.ui
            .overlays
            .welcome
            .as_mut()?
            .key(mods, sym, typed, page)
    }

    /// Do what the welcome screen asked.
    pub fn apply_welcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Pick(id) => {
                self.ui.overlays.welcome = None;
                // The project behind is already shown.
                if self.project.as_deref() != Some(id.as_str()) {
                    self.switch_project(&id);
                }
            }
            Outcome::Create(name) => {
                self.ui.overlays.welcome = None;
                self.create_project(&name);
            }
            // Asked first while it runs; the rows follow once it is gone.
            Outcome::Forget(id) => self.forget_project(&id, None),
            Outcome::Closed => self.ui.overlays.welcome = None,
        }
        // Gone, the client under the pointer gets it back.
        self.refresh_pointer_focus();
    }

    /// A left click while the welcome screen is shown; `false` if it isn't.
    pub fn welcome_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let page = self.welcome_page();
        let layout = self.welcome_drawn().cloned();
        // A key hint: its key, pressed.
        match self.welcome_hint(pos) {
            Some((WelcomeHit::Hint(i), view)) => {
                let keys = &chrome::welcome_hints(&view)[i].0;
                self.press_hint(Overlay::Welcome, keys, pos);
                return true;
            }
            Some((WelcomeHit::Quit, _)) => {
                self.run_action(Action::Quit);
                return true;
            }
            _ => {}
        }
        // On the scrollbar: the thumb comes under the pointer.
        if let Some(thumb) = self.welcome_thumb().filter(|t| t.takes(pos)) {
            if thumb.on_thumb(pos.y).is_none() {
                self.welcome_scroll_to(thumb.pos_at(pos.y - thumb.h / 2.0));
            }
            return true;
        }
        let Some(welcome) = self.ui.overlays.welcome.as_mut() else {
            return false;
        };
        welcome.confirm_forget = None;
        let outcome = match layout.and_then(|layout| welcome_hit(&layout, pos)) {
            Some(WelcomeHit::Row(row)) => {
                welcome.select_row(row, page);
                welcome
                    .row_id(row, page)
                    .map(|id| Outcome::Pick(id.to_owned()))
            }
            Some(WelcomeHit::Button) => match &welcome.naming {
                // The name's field: a click in it moves its caret.
                Some(_) => None,
                None => {
                    welcome.start_naming();
                    None
                }
            },
            Some(WelcomeHit::Hint(_) | WelcomeHit::Quit) | None => None,
        };
        if let Some(outcome) = outcome {
            self.apply_welcome(outcome);
        }
        true
    }

    /// The key hint of the welcome screen under `pos`, if any, with the
    /// view it is in.
    fn welcome_hint(&self, pos: Point<f64, Logical>) -> Option<(WelcomeHit, WelcomeView)> {
        let view = self.welcome_view()?;
        let hit = chrome::welcome_hint(&view, self.welcome_drawn()?, pos)?;
        Some((hit, view))
    }

    /// The pointer moved while the welcome screen is shown.
    pub fn welcome_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let layout = self.welcome_drawn()?.clone();
        let hint = self.welcome_hint(pos).map(|(hit, _)| hit);
        let welcome = self.ui.overlays.welcome.as_mut()?;
        let hit = hint.or_else(|| welcome_hit(&layout, pos));
        welcome.set_hover(hit, Instant::now());
        // A project's mark says whether it runs.
        let Some(WelcomeHit::Row(i)) = hit else {
            return None;
        };
        let view = self.welcome_view()?;
        if view.confirm_forget == Some(i) {
            return None;
        }
        let mark = chrome::welcome_mark(*layout.rows.get(i)?);
        let running = view.rows.get(i)?.running;
        mark.to_f64()
            .contains(pos)
            .then(|| Tooltip::new(chrome::running_label(running), mark))
    }

    pub fn welcome_view(&self) -> Option<WelcomeView> {
        let welcome = self.ui.overlays.welcome.as_ref()?;
        let hello = projects::greeting(projects::local_hour());
        let greeting = match std::env::var("USER").ok().filter(|u| !u.is_empty()) {
            Some(user) => format!("{hello}, {user}"),
            None => hello.into(),
        };
        // Without herdr, projects live only as long as gerdr; projects that
        // couldn't be read are said, else "Start your first project" would
        // be all there is.
        let note = welcome
            .herdr_missing
            .then(|| "herdr isn't installed: put it on PATH to keep projects running".into())
            .or_else(|| welcome.refused.clone())
            .or_else(|| {
                let store = crate::problems::list()
                    .into_iter()
                    .find(|p| p.source == "store");
                store.map(|p| p.text)
            });
        // The prefix and the key after it that quit, for the bar at the bottom.
        let quit_keys = self.ui.keys.action_keys(crate::Action::Quit);
        Some(welcome.view(
            self.welcome_page(),
            greeting,
            note,
            &self.life.running,
            quit_keys,
            Instant::now(),
        ))
    }

    /// Scroll the welcome screen's projects `by` rows (down when
    /// positive), as the wheel over them does.
    pub fn welcome_scroll(&mut self, by: isize) {
        let page = self.welcome_page();
        if let Some(welcome) = self.ui.overlays.welcome.as_mut() {
            welcome.scroll_by(by, page);
        }
    }

    /// The welcome screen's scrollbar, while not all its projects show.
    pub(crate) fn welcome_thumb(&self) -> Option<chrome::Thumb> {
        let view = self.welcome_view()?;
        chrome::welcome_thumb(&view, self.welcome_drawn()?)
    }

    /// Scroll the welcome screen's projects so the first shown is `at`
    /// (a row, to the fraction), as its scrollbar's thumb dragged says.
    pub(crate) fn welcome_scroll_to(&mut self, at: f64) {
        let page = self.welcome_page();
        if let Some(welcome) = self.ui.overlays.welcome.as_mut() {
            let first = welcome.first_shown(page) as isize;
            welcome.scroll_by(at.round() as isize - first, page);
        }
    }

    /// The welcome screen as the last frame drew it, while it shows.
    fn welcome_drawn(&self) -> Option<&chrome::WelcomeLayout> {
        let drawn = self.chrome.drawn().welcome.as_ref();
        drawn.filter(|_| self.ui.overlays.welcome.is_some())
    }

    fn welcome_page(&self) -> usize {
        chrome::welcome_page(self.output_size())
    }
}

impl crate::overlay::Popup for WelcomePopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the welcome screen",
            class: crate::overlay::Class::Screen,
            grabs: true,
            keys: crate::overlay::Keys::WithPrefix,
            over: crate::overlay::Over::GerdrOnly,
            toggled_by: None,
            outside: crate::overlay::Outside::Stay,
            field: true,
            all_buttons: false,
        }
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.welcome.is_some())
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.welcome_click(pos);
    }

    /// Its rows, its button and its key hints.
    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.welcome_hint(pos).is_some()
            || g.welcome_drawn()
                .and_then(|l| welcome_hit(l, pos))
                .is_some()
    }

    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.welcome_hover(pos)
    }

    /// Its projects move by whole rows.
    fn scroll(&self, g: &mut Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g.motion_rows(motion, chrome::welcome_row_pitch());
        if rows != 0 {
            g.welcome_scroll(rows);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.welcome_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_welcome(outcome)))
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::welcome_field(&g.welcome_view()?, g.welcome_drawn()?, g.scale())
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.ui.overlays.welcome.as_mut()?.field_mut()
    }
}
