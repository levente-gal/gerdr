//! The desktop's side of home setup: it asks the flow daemon, shows where
//! it stands, and opens the project once done.

use std::path::{Path, PathBuf};

use crate::geometry::{Logical, Point};
use crate::keys::ModifiersState;
use xkeysym::Keysym;

use super::form::{self, Kind, Outcome, Page};
use super::{Ask, Standing};
use crate::{
    Gerdr, WorkspaceKind, agents::AgentKey, chrome, ui::menu::MenuAction, ui::scroll::Motion,
    ui::text_field::TextField, ui::toast::Level, ui::tooltip::Tooltip,
};

impl Gerdr {
    /// Ask the flow daemon `ask` of project `project`'s home setup: whether
    /// it took it; the user is told why not. Where it stands comes later
    /// (`home_setup_came`).
    fn home_ask(&mut self, project: &str, ask: Ask) -> bool {
        let project = project.to_owned();
        self.flow_ask_told(crate::flow::ask::HomeSetup { project, ask }).is_some()
    }

    /// Open the Set up home repository form for `project`, or (`None`) for
    /// a new one called `name` as a start.
    pub(crate) fn open_home_setup(&mut self, project: Option<String>, name: &str) {
        let kind = match project {
            Some(_) => Kind::Setup,
            None => Kind::New,
        };
        self.open_setup_form(kind, project.as_deref().unwrap_or_default(), name);
    }

    /// Open the Add repository form for the shown project.
    pub(crate) fn open_add_repository(&mut self) {
        let Some(project) = (self.project.as_deref()).and_then(|id| self.projects.project(id))
        else {
            return self.show_warning("Open a project first".into());
        };
        let (id, name) = (project.id.clone(), project.name.clone());
        let Some(home) = super::home_of(project) else {
            return self.show_warning(format!("{name} has no home repository yet"));
        };
        self.open_setup_form(Kind::Add { home }, &id, &name);
    }

    /// Set up project `id`'s home repository, from the project menu; one
    /// there already is added to.
    pub(crate) fn set_up_home_of(&mut self, id: &str) {
        let Some(project) = self.projects.project(id) else {
            return self.show_warning("That project is gone".into());
        };
        let name = project.name.clone();
        match super::home_of(project) {
            Some(_) => self.add_repository_to(id),
            None => self.open_home_setup(Some(id.to_owned()), &name),
        }
    }

    /// Add a repository to project `id`'s home, from the project menu.
    pub(crate) fn add_repository_to(&mut self, id: &str) {
        if self.project.as_deref() == Some(id) {
            return self.open_add_repository();
        }
        let name = (self.projects.project(id)).map_or(id, |p| p.name.as_str());
        self.show_warning(format!(
            "Switch to {name} first: a repository is added to the project shown"
        ));
    }

    /// Show project `id`'s home setup, at work or ended.
    pub(crate) fn show_home_setup(&mut self, id: &str) {
        match self.projects.project(id).map(|p| p.name.clone()) {
            Some(name) => self.open_home_setup(Some(id.to_owned()), &name),
            None => self.show_warning("That project is gone".into()),
        }
    }

    /// Have the agent CLI `command` draft the files of project `project`'s
    /// home in `home`: once the project shows, so that its pane does too.
    pub(crate) fn start_home_draft(&mut self, project: String, home: PathBuf, command: String) {
        self.life.home_draft = Some((project.clone(), command));
        self.open_set_up_project(project, home);
        // Refused: open in another gerdr, say.
        let coming = self.ui.overlays.quit.is_some() || self.life.pending_enter.is_some();
        if !coming {
            self.life.home_draft = None;
        }
    }

    /// Start the agent that is to draft the home of project `id`, shown
    /// now, if one is, and go to its pane.
    pub(crate) fn home_draft_now(&mut self, id: &str) {
        let Some((_, agent)) = self.life.home_draft.take_if(|(of, _)| of == id) else {
            return;
        };
        let draft = crate::flow::ask::HomeDraft {
            project: id.to_owned(),
            agent,
        };
        let Some(pane) = self.flow_ask_told(draft) else {
            return;
        };
        self.home_ask(id, Ask::Dismiss);
        self.focus_agent(&AgentKey::Herdr(pane));
    }

    /// Project `id` is forgotten: so is where its home setup stands.
    pub(crate) fn drop_home_setup(&mut self, id: &str) {
        if super::daemon::path(&crate::projects::data_dir(), id).exists() {
            self.home_ask(id, Ask::Dismiss);
        }
    }

    /// Whether project `id`'s home setup is at work. One left so by a daemon
    /// that ended isn't, once the flow was asked.
    pub(crate) fn home_setup_works(&mut self, id: &str) -> bool {
        let path = super::daemon::path(&crate::projects::data_dir(), id);
        super::daemon::says_at_work(&path) && {
            self.home_ask(id, Ask::Standing);
            super::daemon::says_at_work(&path)
        }
    }

    /// Have the flow look for files to copy into the fresh clones in
    /// `home` of project `project`, shown: the form shows if it finds any.
    pub(crate) fn offer_copies(&mut self, project: &str, home: &Path) {
        // Looked for only in a home repository.
        if !home.join(".git").exists() {
            return;
        }
        let home = home.to_owned();
        if self.home_ask(project, Ask::CopyOffer { home }) {
            (self.ui.overlays.home_setup.working).insert(project.to_owned());
        }
    }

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

    /// Ask the flow for `ask`, for the form's project.
    fn ask_home_setup(&mut self, ask: Ask) {
        let Some(form) = &self.ui.overlays.home_setup.form else {
            return;
        };
        let works = !matches!(ask, Ask::Standing | Ask::Look { .. } | Ask::Dismiss);
        let project = form.project.clone();
        let took = self.home_ask(&project, ask);
        let setup = &mut self.ui.overlays.home_setup;
        if took && works {
            setup.working.insert(project);
        } else if !took && let Some(form) = &mut setup.form {
            form.refused();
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
            Standing::Looking => false,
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
        // Files to copy are only told of: a form opening by itself would
        // take the Enter typed at something else for Copy.
        if let Some((text, well)) = form::ended(&standing, name) {
            let level = if well { Level::Success } else { Level::Error };
            let show = MenuAction::HomeSetup(project.to_owned());
            self.toast_with(text, level, Some(("Show".into(), show)));
        }
    }

    /// The flow daemon runs again: what it was at for the form and the
    /// setups at work here isn't known until it says.
    pub(crate) fn home_setups_again(&mut self) {
        let setup = &mut self.ui.overlays.home_setup;
        let projects = setup.working.clone();
        if let Some(form) = &mut setup.form {
            form.refused();
        }
        for project in projects {
            self.home_ask(&project, Ask::Standing);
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
            Outcome::Draft(home) => {
                let Some(form) = &self.ui.overlays.home_setup.form else {
                    return;
                };
                let project = form.project.clone();
                self.ui.overlays.home_setup.park();
                self.refresh_pointer_focus();
                self.open_draft_picker(&project, &home);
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
        if self.project.as_deref() == Some(project.as_str()) {
            self.open_shared_home(&project, &home, false);
            return self.home_draft_now(&project);
        }
        self.keep_unopened(&project, &home, WorkspaceKind::Project);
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
