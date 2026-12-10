//! What a gerdr with a window adds to `edit`.

use super::*;
use crate::{Gerdr, feature::view, machines::LinkInfo, ui::menu::MenuAction};

impl Gerdr {
    /// Say what is wrong in the form, the keyboard on the field at fault.
    fn edit_error(&mut self, why: String, field: MachinesFocus) {
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.edit_error(why, field);
        }
    }

    /// Save the form: a new name at once, new addresses once tried, or
    /// untried with `untried` ("Save anyway"). Addresses only put in
    /// another order, or added while the link is up on one still there,
    /// are kept at once, the link left as it is.
    pub(crate) fn save_edit(&mut self, untried: bool) {
        if self.machines.edit_try().is_some() {
            return;
        }
        let Some(form) = self
            .ui
            .overlays
            .machines_panel
            .as_ref()
            .and_then(|p| p.edit.as_ref())
        else {
            return;
        };
        let machine = form.machine.clone();
        let Some(old_target) = self.machines.saved.get(&machine).cloned() else {
            self.edit_closed(None);
            return self.show_warning(format!("{machine} isn't in the settings any more"));
        };
        let typed = form.typed();
        let typed: Vec<&str> = typed.iter().map(String::as_str).collect();
        let checked = check_edit(&self.machines.saved, &machine, &form.name, &typed);
        let (name, target) = match checked {
            Ok(checked) => checked,
            Err((why, field)) => return self.edit_error(why, field),
        };
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.edit_ok(&machine);
        }
        if target == old_target {
            if name != machine {
                if let Err(why) = self.rename_machine(&machine, &name) {
                    return self.edit_error(why, MachinesFocus::EditName);
                }
                let undo = MenuAction::RenameMachine {
                    from: name.clone(),
                    to: machine.clone(),
                };
                self.toast_with(
                    format!("Renamed {machine} to {name}"),
                    crate::ui::toast::Level::Success,
                    Some(("Undo".to_owned(), undo)),
                );
            }
            return self.edit_closed(Some(&name));
        }
        let link = self.machines.links.get(&machine);
        let was_live = matches!(
            link.map(|l| &l.state),
            Some(LinkState::Up(_) | LinkState::Connecting(_) | LinkState::Retrying(_))
        );
        let up_at = link
            .filter(|l| matches!(l.state, LinkState::Up(_)))
            .map(|l| l.target());
        if !untried && keeps_without_try(&old_target, &target, up_at, was_live) {
            return self.save_listed(&machine, &name, &target);
        }
        if untried {
            return self.save_untried(&machine, &name, &target);
        }
        let known = self.machines.machine_ids(&self.projects, &machine);
        let before = link.map(|l| l.serial);
        self.start_link(machine.clone(), target.clone(), false);
        let serial = (self.machines.links.get(&machine)).map(|l| l.serial);
        let Some(serial) = serial.filter(|s| Some(*s) != before) else {
            // It couldn't start, and said so.
            return;
        };
        tracing::info!("machine {machine}: trying {target}, known as {known:?}");
        self.machines.editing = Some(EditTry {
            name: machine.clone(),
            serial,
            old_target,
            was_live,
            new_name: name,
            new_target: target,
            known,
            progress: "connecting\u{2026}".into(),
        });
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.edit_trying();
        }
        self.machines.report_machines();
    }

    /// Machine `machine` called `name` and kept at `target` without a try,
    /// as nothing there needs one: its link goes on as it is, and takes the
    /// new list the next time it starts.
    fn save_listed(&mut self, machine: &str, name: &str, target: &Addresses) {
        if name != machine
            && let Err(why) = self.rename_machine(machine, name)
        {
            return self.edit_error(why, MachinesFocus::EditName);
        }
        if let Err(why) = crate::config::write_machine(name, Some(target)) {
            tracing::warn!("machines: saving {name} at {target:?}: {why}");
            let why = format!("gerdr couldn't keep it in the settings: {why}.");
            return self.edit_error(why, MachinesFocus::EditAddress(0));
        }
        self.settings.settings_modified = crate::config::modified();
        (self.machines.saved).insert(name.to_owned(), target.clone());
        if let Some(link) = self.machines.links.get_mut(name) {
            link.addresses = target.clone();
        }
        tracing::info!("machine {name}: addresses now {target}, its link kept");
        self.machines.report_machines();
        self.show_success(format!("Saved {name}"));
        self.edit_closed(Some(name));
    }

    /// "Save anyway": machine `machine` called `name` and kept at `target`
    /// without trying it first, its link starting there.
    fn save_untried(&mut self, machine: &str, name: &str, target: &Addresses) {
        if name != machine
            && let Err(why) = self.rename_machine(machine, name)
        {
            return self.edit_error(why, MachinesFocus::EditName);
        }
        if let Err(why) = crate::config::write_machine(name, Some(target)) {
            tracing::warn!("machines: saving {name} at {target:?}: {why}");
            let why = format!("gerdr couldn't keep it in the settings: {why}.");
            return self.edit_error(why, MachinesFocus::EditAddress(0));
        }
        self.settings.settings_modified = crate::config::modified();
        (self.machines.saved).insert(name.to_owned(), target.clone());
        self.start_link(name.to_owned(), target.clone(), true);
        self.machines.report_machines();
        self.show_success(format!("Saved {name}, not connected yet"));
        self.edit_closed(Some(name));
    }

    /// Stop trying the new address: the machine's link goes back to how it
    /// was.
    pub(crate) fn stop_edit_try(&mut self) {
        let live = self.machines.edit_try().is_some();
        let Some(tried) = self.machines.editing.take() else {
            return;
        };
        if live {
            self.restore_link(&tried);
        }
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.edit_stopped();
        }
        self.machines.report_machines();
    }

    /// Machine `tried.name`'s link as it was before the try: running at its
    /// old address again, or disconnected.
    fn restore_link(&mut self, tried: &EditTry) {
        match tried.was_live {
            true => self.start_link(tried.name.clone(), tried.old_target.clone(), true),
            false => self.machines.link_off(&tried.name),
        }
    }

    /// The new address of machine `name` answered, as `info` says: the try,
    /// if that is the same machine, for its link to be up and the address
    /// kept. Another machine is refused, and the old link put back.
    pub(crate) fn edit_answered(&mut self, name: &str, info: &LinkInfo) -> Option<EditTry> {
        let tried = self.machines.editing.take()?;
        if same_machine(&tried.known, &info.site.id) {
            return Some(tried);
        }
        tracing::warn!(
            "machine {name}: {} answers as machine {}, not as one of {:?}",
            tried.new_target,
            info.site.id,
            tried.known
        );
        self.restore_link(&tried);
        self.edit_not_kept(tried, None, Failure::OtherMachine(name.to_owned()));
        None
    }

    /// The new address of machine `name` didn't connect: the old link goes
    /// back, and the form says why.
    pub(crate) fn edit_failed(&mut self, name: &str, failure: Failure) {
        // The address it ran into trouble at: the last it tried.
        let at = self
            .machines
            .edit_try()
            .map(|t| t.serial)
            .and_then(|serial| {
                let link = self.machines.links.get(name)?;
                (link.serial == serial).then(|| link.target().to_owned())
            });
        let Some(tried) = self.machines.editing.take() else {
            return;
        };
        tracing::warn!("machine {name}: trying {}: {failure:?}", tried.new_target);
        self.restore_link(&tried);
        self.edit_not_kept(tried, at, failure);
    }

    /// What the try ran into at address `at` (else its first), in the
    /// form, the keyboard on that address; in a toast if it was closed.
    fn edit_not_kept(&mut self, tried: EditTry, at: Option<String>, failure: Failure) {
        let name = tried.name.clone();
        let at = at.unwrap_or_else(|| tried.new_target.first().to_owned());
        let why = failure.why();
        let shown = (self.ui.overlays.machines_panel.as_mut())
            .is_some_and(|panel| panel.edit_failed_at(&name, at, failure));
        if !shown {
            self.show_warning(format!(
                "{name} stays at {}: {}",
                tried.old_target,
                why.trim_end_matches('.')
            ));
        }
        self.machines.report_machines();
    }

    /// The new address reached the same machine, its link up there: kept in
    /// the settings, and the new name given.
    pub(crate) fn edit_kept(&mut self, tried: EditTry) {
        let EditTry {
            name,
            new_name,
            new_target,
            ..
        } = tried;
        if let Err(why) = crate::config::write_machine(&name, Some(&new_target)) {
            tracing::warn!("machines: saving {name} at {new_target:?}: {why}");
            let at = new_target.first();
            return self.show_error(format!(
                "Connected to {name} at {at}, but gerdr couldn't keep it in the settings: {why}"
            ));
        }
        self.settings.settings_modified = crate::config::modified();
        (self.machines.saved).insert(name.clone(), new_target);
        let mut called = name.clone();
        if new_name != name {
            match self.rename_machine(&name, &new_name) {
                Ok(()) => called = new_name,
                Err(why) => self.show_warning(format!(
                    "Saved {name}, but not its new name: {}",
                    why.trim_end_matches('.')
                )),
            }
        }
        self.show_success(format!("Saved {called}"));
        self.edit_closed(Some(&called));
    }

    /// The rename toast's Undo: machine `from` is called `to` again.
    pub(crate) fn rename_machine_back(&mut self, from: &str, to: &str) {
        match self.rename_machine(from, to) {
            Ok(()) => {
                let row = self.machines.saved.keys().position(|n| n == to);
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut()
                    && let Some(row) = row
                {
                    panel.renamed_back(row);
                }
                self.show_success(format!("{from} is called {to} again"));
            }
            Err(why) => {
                let why = why.trim_end_matches('.');
                self.show_error(format!("gerdr couldn't call {from} {to} again: {why}"));
            }
        }
    }

    /// Call machine `old` `new`, keeping its link up and all gerdr keeps of
    /// it. What can't be done is said as a sentence, for the form.
    pub(crate) fn rename_machine(&mut self, old: &str, new: &str) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        if !self.machines.saved.contains_key(old) {
            return Err(format!("{old} isn't in the settings any more."));
        }
        if self.machines.saved.contains_key(new) || self.machines.links.contains_key(new) {
            return Err(format!("Another machine is called {new}."));
        }
        if self.machines.machine_busy(old) {
            return Err(format!("Wait for {old} to connect first."));
        }
        crate::config::rename_machine(old, new).map_err(|why| {
            tracing::warn!("machines: renaming {old} to {new} in the settings: {why}");
            format!("gerdr couldn't rename it in the settings: {why}.")
        })?;
        // Written here: the settings read back don't take the old name out.
        self.settings.settings_modified = crate::config::modified();
        let ids = self.machines.rename(old, new);
        self.rename_last(old, new);
        let mut trouble = false;
        let data = crate::projects::data_dir();
        for id in &ids {
            if let Err(err) = view::rename_place(&view::root(&data, id), old, new) {
                tracing::warn!("machine {new}: renaming what is kept of {id}: {err}");
                trouble = true;
            }
        }
        let changed: Vec<String> = (self.projects.projects.iter_mut())
            .filter_map(|p| p.workflow.rename_machine(old, new).then(|| p.id.clone()))
            .collect();
        if !changed.is_empty() {
            tracing::info!(
                "machines: {old} renamed to {new} in the files of {}",
                changed.join(", ")
            );
            if !self.projects.save_projects(&changed) {
                tracing::warn!("machines: couldn't save the rename of {old} in {changed:?}");
                trouble = true;
            }
        }
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.renamed(old, new);
        }
        if trouble {
            self.toast_with(
                format!("{new} is renamed, but gerdr couldn't write all it keeps of it"),
                crate::ui::toast::Level::Warning,
                Some(("Open log".to_owned(), MenuAction::OpenLog)),
            );
        }
        self.machines.report_machines();
        Ok(())
    }

    /// The Merge button of machine `keep`'s detail: asks first, as it has no
    /// undo.
    pub(crate) fn ask_merge_machines(&mut self, keep: &str, drop: &str) {
        if let Some(why) = self.machines.merge_refused(keep, drop) {
            return self.show_warning(why);
        }
        self.ask(
            format!("Merge {drop} into {keep}?"),
            merge_body(keep, drop),
            "Merge",
            crate::ui::confirm::Then::MergeMachines {
                keep: keep.to_owned(),
                drop: drop.to_owned(),
            },
        );
    }

    /// Machine `drop` is machine `keep`: its addresses join `keep`'s, after
    /// them, and it goes, without its link and without forgetting what was
    /// seen of it, as that is `keep`'s now. What was kept under its name
    /// moves to `keep`: the ids it was seen by and their `place.json`, and
    /// the projects' `machines` and `machine_folders`.
    pub(crate) fn merge_machines(&mut self, keep: &str, drop: &str) {
        if let Some(why) = self.machines.merge_refused(keep, drop) {
            return self.show_warning(why);
        }
        let (Some(kept), Some(dropped)) = (
            self.machines.saved.get(keep).cloned(),
            self.machines.saved.get(drop).cloned(),
        ) else {
            return;
        };
        let joined = joined_addresses(&kept, &dropped);
        if let Err(why) = crate::config::write_machine(keep, Some(&joined)) {
            tracing::warn!("machines: merging {drop} into {keep}: {why}");
            return self.show_error(format!(
                "gerdr couldn't merge {drop} into {keep} in the settings: {why}"
            ));
        }
        let dropped_too = crate::config::write_machine(drop, None);
        // Written here: the settings read back don't take it out again.
        self.settings.settings_modified = crate::config::modified();
        if let Err(why) = dropped_too {
            // `keep` has its addresses already: both stay, as the file says.
            tracing::warn!("machines: taking {drop} out of the settings: {why}");
            self.machines.saved.insert(keep.to_owned(), joined.clone());
            if let Some(link) = self.machines.links.get_mut(keep) {
                link.addresses = joined;
            }
            return self.show_error(format!(
                "{keep} has {drop}'s addresses now, but gerdr couldn't take {drop} out of the settings: {why}"
            ));
        }
        tracing::info!("machines: {drop} merged into {keep}, at {joined}");
        self.machines.saved.insert(keep.to_owned(), joined.clone());
        self.machines.saved.remove(drop);
        self.machines.link_off(drop);
        self.machines.links.remove(drop);
        if let Some(link) = self.machines.links.get_mut(keep) {
            link.addresses = joined.clone();
        }
        let ids = move_names(&mut self.machines.names, keep, drop);
        self.merge_remembered(keep, drop);
        let mut trouble = false;
        let data = crate::projects::data_dir();
        for id in &ids {
            if let Err(err) = view::rename_place(&view::root(&data, id), drop, keep) {
                tracing::warn!("machine {keep}: noting {id} under its name: {err}");
                trouble = true;
            }
        }
        let mut changed = Vec::new();
        for project in &mut self.projects.projects {
            let (moved, clashes) = merge_workflow(&mut project.workflow, keep, drop);
            for folder in clashes {
                tracing::warn!(
                    "machines: {} keeps {keep}'s place of {folder}, not {drop}'s",
                    project.id
                );
            }
            if moved {
                changed.push(project.id.clone());
            }
        }
        if !changed.is_empty() {
            tracing::info!(
                "machines: {drop} merged into {keep} in the files of {}",
                changed.join(", ")
            );
            if !self.projects.save_projects(&changed) {
                tracing::warn!("machines: couldn't save the merge of {drop} in {changed:?}");
                trouble = true;
            }
        }
        let up = matches!(
            self.machines.links.get(keep).map(|l| &l.state),
            Some(LinkState::Up(_))
        );
        if !up {
            self.start_link(keep.to_owned(), joined, true);
        }
        let row = self.machines.saved.keys().position(|n| n == keep);
        let count = self.machines.saved.len() + 1;
        let page = crate::chrome::machines_shown(count, self.output_size());
        if let (Some(panel), Some(row)) = (self.ui.overlays.machines_panel.as_mut(), row) {
            panel.merged(drop, row, (page, count));
        }
        self.machines.report_machines();
        match trouble {
            true => self.toast_with(
                format!("Merged {drop} into {keep}, but gerdr couldn't write all it keeps of it"),
                crate::ui::toast::Level::Warning,
                Some(("Open log".to_owned(), MenuAction::OpenLog)),
            ),
            false => self.show_success(format!("Merged {drop} into {keep}")),
        }
    }
}
