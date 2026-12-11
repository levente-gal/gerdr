//! What a gerdr with a window adds to `rename`.

use super::*;
use crate::{
    Gerdr,
    panes::keep,
    ui::{confirm::Then, menu::MenuAction, toast::Level},
};

impl Gerdr {
    /// Change project `id`'s id to `new`, asking first while it runs: it is
    /// stopped first. Says why when it can't.
    pub fn change_project_id(&mut self, id: &str, new: &str) {
        let Some(name) = self.projects.project(id).map(|p| p.name.clone()) else {
            return tracing::warn!("no project {id} to change the id of");
        };
        if id == new {
            return;
        }
        if let Err(why) = self.can_change_id(id, new) {
            return self.show_warning(why);
        }
        if !self.life.session_runs(&self.projects, id) && keep::app_names(id).is_empty() {
            return self.change_project_id_now(id, new);
        }
        self.ask(
            format!("Change the id of \u{201c}{name}\u{201d}?"),
            "It still runs: changing its id stops its terminals, agents and apps".to_owned(),
            "Stop and change id",
            Then::ChangeProjectId(id.to_owned(), new.to_owned()),
        );
    }

    /// Why project `id` can't have its id changed to `new` now, if it can't.
    fn can_change_id(&mut self, id: &str, new: &str) -> Result<(), String> {
        let name = (self.projects.project(id)).map_or_else(|| id.to_owned(), |p| p.name.clone());
        if !crate::projects::valid_id(new) {
            return Err(format!(
                "{new:?} can't be an id: only lowercase letters, digits and dashes, not first a dash"
            ));
        }
        if self.projects.project(new).is_some() {
            return Err(format!("Another project has the id {new}"));
        }
        if self.project.as_deref() == Some(id) {
            return Err(format!(
                "Switch to another project to change {name}\u{2019}s id"
            ));
        }
        if self.life.stopping.contains(id) {
            return Err(format!("{name} is still stopping"));
        }
        if crate::projects::lock::dir()
            .is_some_and(|dir| crate::projects::lock::is_open_elsewhere(&dir, id))
        {
            return Err(format!("{name} is open in another gerdr"));
        }
        if self.projects.file_changed(id) {
            return Err(format!(
                "{name}\u{2019}s project file changed outside gerdr: reload it first"
            ));
        }
        let features = self.view.features.all.get(id).into_iter().flatten();
        if let Some(why) = features.filter_map(feature_holds).next() {
            return Err(why);
        }
        if let Some(there) = taken_on_disk(&crate::projects::data_dir(), new) {
            return Err(format!(
                "{} is already there",
                crate::sys::paths::tilde(&there, None)
            ));
        }
        if self.home_setup_works(id) {
            return Err(format!(
                "{name}\u{2019}s home setup is at work: let it end first"
            ));
        }
        Ok(())
    }

    /// Change project `id`'s id to `new` without asking (see the module's
    /// doc): not while it runs.
    pub fn change_project_id_now(&mut self, id: &str, new: &str) {
        let Some(name) = self.projects.project(id).map(|p| p.name.clone()) else {
            return tracing::warn!("no project {id} to change the id of");
        };
        if let Err(why) = self.can_change_id(id, new) {
            return self.show_warning(why);
        }
        if self.life.session_runs(&self.projects, id) || !keep::app_names(id).is_empty() {
            return self.show_warning(format!("Stop {name} first: it still runs"));
        }
        let data = crate::projects::data_dir();
        let users = users(&data, id);
        if !users.is_empty() {
            return self.show_warning(format!(
                "Close what still uses {name}\u{2019}s folders first: {}",
                users.join(", ")
            ));
        }
        let elsewhere = (self.view.features.all.get(id).into_iter().flatten()).any(ran_elsewhere);
        let rewrite = Rewrite::new(id, new, &data);
        let moved = match move_data(&data, &rewrite) {
            Ok(moved) => moved,
            Err(why) => {
                tracing::error!("changing project {id}'s id to {new}: {why}");
                return self.show_error(format!("Couldn't change {name}\u{2019}s id: {why}"));
            }
        };
        if let Err(why) = self.projects.change_id(&rewrite) {
            let failed = moved.undo();
            tracing::error!("changing project {id}'s id to {new}: {why}; {failed:?}");
            return self.show_error(format!("Couldn't change {name}\u{2019}s id: {why}"));
        }
        if !self.projects.save_projects(&[new.to_owned()]) {
            let back = self.projects.change_id(&rewrite.back());
            let failed = moved.undo();
            self.projects.save();
            tracing::error!("saving project {new} after its id changed: {back:?}; {failed:?}");
            return self.show_error(format!(
                "Couldn't change {name}\u{2019}s id: its project file couldn't be saved"
            ));
        }
        self.renamed_in_memory(&rewrite);
        self.load_features();
        self.refresh_project_menu();
        let rows = self.project_rows();
        if let Some(welcome) = self.ui.overlays.welcome.as_mut() {
            welcome.set_projects(rows);
        }
        let undo = MenuAction::ChangeProjectId(new.to_owned(), id.to_owned());
        self.toast_with(
            format!("Changed {name}\u{2019}s id to {new}"),
            Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
        if elsewhere {
            self.show_warning(format!(
                "Other machines keep {name}\u{2019}s work under {id}: change its id there too"
            ));
        }
    }

    /// What gerdr holds of project `rewrite.old`, made `rewrite.new`'s.
    fn renamed_in_memory(&mut self, rewrite: &Rewrite) {
        let (old, new) = (rewrite.old.as_str(), rewrite.new.as_str());
        if let Some(running) = self.life.running.remove(old) {
            self.life.running.insert(new.to_owned(), running);
        }
        if let Some(held) = self.held.remove(old) {
            self.held.insert(new.to_owned(), held);
        }
        for set in [&mut self.order_pending, &mut self.life.starting] {
            if set.remove(old) {
                set.insert(new.to_owned());
            }
        }
        self.ui.overlays.home_setup.renamed(old, new);
        if self.life.previous_project.as_deref() == Some(old) {
            self.life.previous_project = Some(new.to_owned());
        }
        if self.life.just_created.as_deref() == Some(old) {
            self.life.just_created = Some(new.to_owned());
        }
        for nav in std::iter::once(&mut self.nav.history).chain(self.nav.kept.as_mut()) {
            if let Err(why) = rewrite.typed(nav) {
                tracing::warn!("changing project {old}'s id in the tab history: {why}");
            }
        }
        // Cached under the old id, they would be saved back there.
        if self.inbox.store.as_ref().is_some_and(|(id, _)| id == old) {
            self.inbox.store = None;
        }
        if (self.repos.kept.as_ref()).is_some_and(|(id, _)| id.as_deref() == Some(old)) {
            self.repos.kept = None;
        }
        if self
            .launcher
            .frecency
            .rename(&format!("project:{old}"), &format!("project:{new}"))
        {
            self.launcher.frecency.save();
        }
    }
}
