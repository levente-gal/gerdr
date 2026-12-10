//! The desktop's side of home setup: it asks the flow daemon, shows where
//! it stands, and opens the project once done.

use std::path::PathBuf;
use std::time::Duration;

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use super::form::{self, Kind, Outcome, Page};
use super::{Ask, Standing};
use crate::{
    Gerdr, chrome,
    flow::{Reply, Request},
    ui::menu::MenuAction,
    ui::scroll::Motion,
    ui::text_field::TextField,
    ui::toast::Level,
    ui::tooltip::Tooltip,
};

/// How long the flow has to take an ask: it answers at once.
const ASK_TIME: Duration = Duration::from_secs(5);

impl Gerdr {
    /// Open the Set up home repository form for `project`, or (`None`) for
    /// a new one called `name` as a start.
    // The menu and the new project form open it in the next wave.
    pub(crate) fn open_home_setup(&mut self, project: Option<String>, name: &str) {
        let kind = match project {
            Some(_) => Kind::Setup,
            None => Kind::New,
        };
        self.open_setup_form(kind, project.as_deref().unwrap_or_default(), name);
    }

    /// Open the Add repository form for the shown project.
    #[expect(dead_code, reason = "opened from the menus in the next wave")]
    pub(crate) fn open_add_repository(&mut self) {
        let shown = (self.project.clone())
            .and_then(|id| Some((self.projects.project(&id)?.name.clone(), id)));
        let Some((name, id)) = shown else {
            return self.show_warning("Open a project first".into());
        };
        let Some((home, true)) = self.shown_home() else {
            return self.show_warning(format!("{name} has no home repository yet"));
        };
        self.open_setup_form(Kind::Add { home }, &id, &name);
    }

    /// Show project `id`'s home setup, at work or ended.
    pub(crate) fn show_home_setup(&mut self, id: &str) {
        match self.projects.project(id).map(|p| p.name.clone()) {
            Some(name) => self.open_home_setup(Some(id.to_owned()), &name),
            None => self.show_warning("That project is gone".into()),
        }
    }

    /// Have an agent draft project `project`'s `AGENTS.md` in its home.
    // TODO(home setup, wave 2): start the agent, and a Draft with agent
    // button on the progress page once done.
    #[expect(dead_code, reason = "the next wave fills it and its button")]
    pub(crate) fn home_setup_draft(&mut self, _project: &str) {}

    fn open_setup_form(&mut self, kind: Kind, project: &str, name: &str) {
        self.ui.overlays.context_menu = None;
        self.stop_key_repeat();
        let new = kind == Kind::New;
        self.ui.overlays.home_setup.open(kind, project, name);
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
        if !new {
            self.ask_home_setup(Ask::Standing);
        }
    }

    /// Ask the flow for `ask`, for the form's project; not taken, the form
    /// says why.
    fn ask_home_setup(&mut self, ask: Ask) {
        let Some(form) = &self.ui.overlays.home_setup.form else {
            return;
        };
        let starts = matches!(
            ask,
            Ask::Start { .. } | Ask::Continue { .. } | Ask::Add { .. }
        );
        let project = form.project.clone();
        let request = Request::HomeSetup {
            project: project.clone(),
            ask,
        };
        let why = match self.flow.call(&request, ASK_TIME) {
            Ok(Reply::Done { .. }) => {
                if starts {
                    self.ui.overlays.home_setup.working.insert(project);
                }
                return;
            }
            Ok(Reply::Refused { why, .. } | Reply::Error { why }) => Some(why),
            Ok(other) => {
                tracing::warn!("flow: home setup of {project}: {other:?}");
                Some("The flow daemon answered something unexpected.".into())
            }
            Err(err) => {
                tracing::warn!("flow: home setup of {project}: {err}");
                self.flow_down();
                Some(format!("{}.", crate::flow::client::NOT_RUNNING))
            }
        };
        if let Some(form) = &mut self.ui.overlays.home_setup.form {
            form.refused(why);
        }
    }

    /// Project `project`'s home setup stands so now, the daemon says.
    pub(crate) fn home_setup_came(&mut self, project: &str, standing: Standing) {
        let setup = &mut self.ui.overlays.home_setup;
        let worked = match standing {
            Standing::Working(_) => {
                setup.working.insert(project.to_owned());
                false
            }
            _ => setup.working.remove(project),
        };
        if let Some(form) = setup.form.as_mut().filter(|f| f.project == project) {
            if let Some(outcome) = form.came(standing) {
                self.apply_home_setup(outcome);
            }
            return;
        }
        if !worked {
            return;
        }
        let name = (self.projects.project(project)).map_or(project, |p| p.name.as_str());
        if let Some((text, well)) = form::ended(&standing, name) {
            let level = if well { Level::Success } else { Level::Error };
            let show = MenuAction::HomeSetup(project.to_owned());
            self.toast_with(text, level, Some(("Show".into(), show)));
        }
    }

    fn apply_home_setup(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Close { done } => {
                if done {
                    self.ask_home_setup(Ask::Dismiss);
                }
                self.ui.overlays.home_setup.park();
                self.refresh_pointer_focus();
            }
            Outcome::Open(home) => {
                let Some(form) = &self.ui.overlays.home_setup.form else {
                    return;
                };
                let project = form.project.clone();
                self.ask_home_setup(Ask::Dismiss);
                self.ui.overlays.home_setup.park();
                self.refresh_pointer_focus();
                self.open_set_up_project(project, home);
            }
            Outcome::Ask(ask) => {
                if self.new_project_of(&ask) {
                    self.ask_home_setup(ask);
                }
            }
        }
    }

    /// Before `ask` is sent for a project not in the list yet: the id it is
    /// to have, or, once its setup starts, its place in the list. False
    /// when its name is taken.
    fn new_project_of(&mut self, ask: &Ask) -> bool {
        let Some(form) =
            (self.ui.overlays.home_setup.form.as_ref()).filter(|f| f.kind == Kind::New)
        else {
            return true;
        };
        // As reviewed: the first page's can't have changed since.
        let name = form.name.trim().to_owned();
        let taken =
            (self.projects.projects.iter()).any(|p| p.name.trim().eq_ignore_ascii_case(&name));
        let id = match ask {
            _ if taken => None,
            Ask::Look { .. } => Some(self.new_project_id(&name)),
            Ask::Start { .. } => {
                let id = self.add_project(&name);
                self.flow_subscribe();
                Some(id)
            }
            _ => return true,
        };
        let Some(form) = &mut self.ui.overlays.home_setup.form else {
            return false;
        };
        match (id, ask) {
            (None, _) => {
                form.page = Page::Folder;
                form.name_taken();
                false
            }
            (Some(id), Ask::Start { .. }) => {
                form.added(id);
                true
            }
            (Some(id), _) => {
                form.project = id;
                true
            }
        }
    }

    /// Open the workspaces the shared file in `home` lists in `project`,
    /// showing it: the flow has its settings already (see `take_shared`).
    fn open_set_up_project(&mut self, project: String, home: PathBuf) {
        self.forget_sides_home();
        self.life.open_shared = Some((project.clone(), home));
        if self.project.as_deref() == Some(project.as_str()) {
            return self.open_pending_shared(&project);
        }
        self.ask_switch(crate::projects::quit::Switch {
            id: project,
            then: crate::projects::quit::Then::Enter {
                // Its shared file says what opens in it.
                pick: false,
                folders: Vec::new(),
            },
            created: false,
        });
    }

    /// The form as the last frame drew it, while it is open.
    fn home_setup_drawn(&self) -> Option<&chrome::HomeSetupLayout> {
        let drawn = self.chrome.drawn().home_setup.as_ref();
        drawn.filter(|_| self.ui.overlays.home_setup.form.is_some())
    }

    pub(crate) fn home_setup_view(&self) -> Option<chrome::HomeSetupView> {
        let form = self.ui.overlays.home_setup.form.as_ref()?;
        Some(form.view(self.output_size()))
    }

    /// A key while the form has the keyboard.
    fn home_setup_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let focus = self.home_setup_view()?.focus;
        let drawn = self.home_setup_drawn().map_or((0, 0, true), |l| {
            let seen = focus.is_none_or(|f| l.rows.iter().any(|(i, _)| *i == f));
            (l.first, l.rows.len(), seen)
        });
        let form = self.ui.overlays.home_setup.form.as_mut()?;
        form.key(mods, sym, typed, drawn)
    }

    /// A left click while the form is open.
    fn home_setup_click(&mut self, pos: Point<f64, Logical>) {
        let size = self.output_size();
        let Some((hit, first)) =
            (self.home_setup_drawn()).and_then(|l| Some((l.hit(pos)?, l.first)))
        else {
            return;
        };
        let Some(form) = &mut self.ui.overlays.home_setup.form else {
            return;
        };
        form.first = first;
        if let Some(outcome) = form.click(hit, size) {
            self.apply_home_setup(outcome);
        }
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct HomeSetupPopup;

impl crate::overlay::Popup for HomeSetupPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the home setup form", true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.home_setup.form.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.home_setup_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.home_setup_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.home_setup_drawn())
            .is_some_and(|l| l.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let hit = g.home_setup_drawn().and_then(|l| l.hit(pos));
        g.ui.overlays.home_setup.form.as_mut()?.hover = hit;
        None
    }

    fn unhover(&self, g: &mut Gerdr) {
        if let Some(form) = &mut g.ui.overlays.home_setup.form {
            form.hover = None;
        }
    }

    /// Its rows move by whole rows.
    fn scroll(&self, g: &mut Gerdr, motion: Option<Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g.motion_rows(motion, chrome::home_setup_row_pitch());
        let first = g.home_setup_drawn().map(|l| l.first);
        if let (Some(first), Some(form)) = (first, &mut g.ui.overlays.home_setup.form)
            && rows != 0
        {
            form.first = first;
            form.scroll(rows);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.home_setup_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_home_setup(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_home_setup(Outcome::Close { done: false });
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::home_setup_field(&g.home_setup_view()?, g.home_setup_drawn()?, g.scale())
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.ui.overlays.home_setup.form.as_mut()?.field_mut()
    }

    fn field_wraps(&self, g: &Gerdr) -> bool {
        (g.ui.overlays.home_setup.form.as_ref()).is_some_and(|f| f.on_file())
    }
}
