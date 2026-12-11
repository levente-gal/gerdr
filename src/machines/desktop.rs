//! What a gerdr with a window adds to `machines`.

use super::*;
use crate::{
    Gerdr, chrome,
    geometry::{Logical, Point},
};

impl Gerdr {
    pub fn machines_up(&self) -> usize {
        self.machines.machines_up()
    }

    pub fn machine_tasks(&self) -> Vec<Task> {
        self.machines.machine_tasks()
    }

    /// Connect the machines saved, and clear what gerdrs before this one
    /// left behind.
    pub fn watch_machines(&mut self, saved: BTreeMap<String, crate::config::Addresses>) {
        clear_leftovers();
        self.set_saved_machines(saved);
    }

    /// The settings say these machines: start what is new or changed, and
    /// stop what is gone. A machine disconnected stays so while unchanged.
    pub fn set_saved_machines(&mut self, saved: BTreeMap<String, crate::config::Addresses>) {
        let old = std::mem::replace(&mut self.machines.saved, saved.clone());
        for (name, target) in &old {
            if saved.get(name) != Some(target)
                && let Some(link) = self.machines.links.remove(name)
            {
                link.stop();
            }
            // Taken out of the settings, it is removed like from the dialog,
            // which says what stays there.
            if !saved.contains_key(name) {
                let stays = self.sandboxes_on(name);
                if !stays.is_empty() {
                    self.show_warning(format!(
                        "{name} is out of the settings, and keeps the sandboxes of {}",
                        stays.join(", ")
                    ));
                }
            }
        }
        for (name, target) in saved {
            if old.get(&name) != Some(&target) && !self.machines.links.contains_key(&name) {
                self.start_link(name, target, true);
            }
        }
    }

    /// Where a link's thread sends what it comes to; set up the first time.
    fn machines_sender(&mut self) -> Option<channel::Sender<(String, u64, LinkEvent)>> {
        if self.machines.jobs.tx.is_none() {
            let (tx, rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((name, serial, event)) = event {
                    state.link_event(name, serial, event);
                }
            });
            match inserted {
                Ok(_) => self.machines.jobs.tx = Some(tx),
                Err(err) => {
                    tracing::warn!("machines: {err}");
                    return None;
                }
            }
        }
        self.machines.jobs.tx.clone()
    }

    /// Start the thread of machine `name`'s link, to its addresses in turn:
    /// the one that answered last first, and only as the machine it was
    /// seen to be (`machine_ids`).
    pub(crate) fn start_link(
        &mut self,
        name: String,
        addresses: crate::config::Addresses,
        retry: bool,
    ) {
        if self.machines_sender().is_none() {
            return self.show_error(format!("gerdr couldn't start connecting to {name}"));
        }
        let projects = &self.projects;
        if let Err(err) = self.machines.start_link(projects, name, addresses, retry) {
            self.show_error(format!("gerdr couldn't start connecting: {err}"));
        }
    }

    /// What a link's thread came to. The thread says the name it started
    /// under, but the link is found by its serial: a machine renamed keeps its
    /// link, under the new name.
    fn link_event(&mut self, _started_as: String, serial: u64, event: LinkEvent) {
        let Some(name) = self.machines.link_named(serial) else {
            // Stopped or replaced since it said so.
            return;
        };
        // A new address tried from the edit form: it isn't the machine's link
        // coming, going or lost until it is kept.
        let trying = (self.machines.editing.as_ref()).is_some_and(|t| t.serial == serial);
        let mut kept = None;
        if trying {
            match &event {
                LinkEvent::Step { text, .. } => self.machines.edit_progress(text.clone()),
                // Its thread passed over another machine at that address
                // already; this checks it again, as the try's own say.
                LinkEvent::Up { info, .. } => match self.edit_answered(&name, info) {
                    Some(tried) => kept = Some(tried),
                    None => return,
                },
                LinkEvent::Down { failure, .. } => {
                    return self.edit_failed(&name, failure.clone());
                }
            }
        }
        let Some(link) = self.machines.links.get_mut(&name) else {
            return;
        };
        let was_up = matches!(link.state, LinkState::Up(_));
        let was_away = matches!(link.state, LinkState::Retrying(_));
        let asked = self.ui.overlays.connect.asked(&name);
        match event {
            LinkEvent::Step { target, text } => {
                // Trying again, it stays away until it is back: a chip going
                // back and forth says nothing, and the address its failure
                // is for stays with it.
                if !was_away {
                    link.target = target;
                    link.state = LinkState::Connecting(text.clone());
                }
                if asked {
                    self.ui.overlays.connect.progress(text);
                }
            }
            LinkEvent::Up { target, info } => {
                tracing::info!(
                    "machine {name} connected at {target}: herdr {}",
                    info.site.version
                );
                link.target = target.clone();
                link.state = LinkState::Up(info.clone());
                link.connected_since = Some(Instant::now());
                link.last_seen = link.connected_since;
                let link_was_lost = std::mem::take(&mut link.lost);
                self.answered_at(&name, &target, &info.site.id);
                self.start_work(&name, target.clone(), *info);
                if let Some(tried) = kept {
                    self.edit_kept(tried);
                } else if asked {
                    self.machine_connected(name, target);
                } else if link_was_lost {
                    self.show_success(format!("{name} is back"));
                }
            }
            LinkEvent::Down {
                target,
                mut failure,
                retrying,
            } => {
                // Its thread says the name it started under: renamed since,
                // the machine is called as it is now.
                if let Failure::OtherMachine(called) = &mut failure {
                    called.clone_from(&name);
                }
                // Away, it is tried again every minute: told once, and again
                // only when it fails another way.
                if matches!(&link.state, LinkState::Retrying(was) if *was == failure) {
                    tracing::debug!("machine {name} at {target}: {failure:?}");
                } else {
                    tracing::warn!("machine {name} at {target}: {failure:?}");
                }
                link.target = target.clone();
                link.lost |= was_up;
                link.work = None;
                link.connected_since = None;
                link.state = if retrying {
                    LinkState::Retrying(failure.clone())
                } else {
                    LinkState::Failed(failure.clone())
                };
                if asked {
                    // Never saved: the dialog holds what it tried.
                    self.machines.links.remove(&name);
                    self.ui.overlays.connect.failed(target, failure);
                } else if was_up {
                    let tail = if retrying { ", trying again" } else { "" };
                    self.show_warning(format!("Lost {name}{tail}"));
                }
            }
        }
        self.machines.report_machines();
    }

    /// Machine `name` answered at address `target`: tried first next time
    /// (`try_order`), in `state.json`.
    fn answered_at(&mut self, name: &str, target: &str, id: &str) {
        let last = &mut self.projects.machine_last;
        let mut changed = last.get(name).is_none_or(|t| t != target);
        last.insert(name.to_owned(), target.to_owned());
        let ids = self
            .projects
            .machine_ids
            .entry(name.to_owned())
            .or_default();
        if !id.is_empty() && !ids.iter().any(|i| i == id) {
            ids.push(id.to_owned());
            changed = true;
        }
        if changed {
            self.projects.save();
        }
    }

    /// Machine `old` is called `new` now: the address it answered at last
    /// and the ids it answered as move with it.
    pub(crate) fn rename_last(&mut self, old: &str, new: &str) {
        let ids = moved_last(&mut self.projects.machine_ids, old, new);
        if moved_last(&mut self.projects.machine_last, old, new) || ids {
            self.projects.save();
        }
    }

    /// Machine `drop` was merged into `keep`: the ids it answered as are
    /// `keep`'s too, and its last address goes (`keep`'s own stays first).
    pub(crate) fn merge_remembered(&mut self, keep: &str, drop: &str) {
        let had_last = self.projects.machine_last.remove(drop).is_some();
        let dropped = self.projects.machine_ids.remove(drop).unwrap_or_default();
        let ids = self
            .projects
            .machine_ids
            .entry(keep.to_owned())
            .or_default();
        for id in &dropped {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        if had_last || !dropped.is_empty() {
            self.projects.save();
        }
    }

    /// The machine asked for in the dialog is up: kept, and the dialog done.
    fn machine_connected(&mut self, name: String, target: String) {
        self.ui.overlays.connect.connected();
        let addresses = crate::config::Addresses::one(&target);
        self.machines.saved.insert(name.clone(), addresses.clone());
        self.refresh_pointer_focus();
        match crate::config::write_machine(&name, Some(&addresses)) {
            Ok(()) => {
                // Written here: no need to read it back and say so.
                self.settings.settings_modified = crate::config::modified();
                self.show_success(format!("Connected to {name}"));
            }
            Err(why) => {
                tracing::warn!("machines: saving {name}: {why}");
                self.show_error(format!(
                    "Connected to {name}, but gerdr couldn't keep it in the settings: {why}"
                ));
            }
        }
    }

    /// Open the dialog connecting a machine, with what was typed before.
    pub fn open_machine_dialog(&mut self) {
        if !self.ui.overlays.connect.open() {
            return;
        }
        self.ui.overlays.context_menu = None;
        self.stop_key_repeat();
        self.refresh_pointer_focus();
    }

    pub fn machine_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<MachineOutcome> {
        self.ui.overlays.connect.key(mods, sym, typed)
    }

    /// Do what the dialog asked.
    pub fn apply_machine(&mut self, outcome: MachineOutcome) {
        match outcome {
            MachineOutcome::Cancel => {
                if let Some(name) = self.ui.overlays.connect.cancel()
                    && let Some(link) = self.machines.links.remove(&name)
                {
                    link.stop();
                }
                self.refresh_pointer_focus();
            }
            MachineOutcome::Stop => {
                let attempt = self.ui.overlays.connect.stop();
                if let Some(link) = attempt.and_then(|name| self.machines.links.remove(&name)) {
                    link.stop();
                }
            }
            MachineOutcome::Connect => self.connect_from_dialog(),
            MachineOutcome::Fix => {
                if let Some(fix) = self.ui.overlays.connect.fix() {
                    self.run_fix(fix);
                }
            }
        }
    }

    /// Press the button fixing what failed: copy its command, or run it in a
    /// new tab.
    pub(crate) fn run_fix(&mut self, fix: Fix) {
        match fix {
            Fix::Copy(command) => {
                self.show_success(format!("Copied: {command}"));
                self.copy_text(command);
            }
            Fix::Terminal(command) => self.run_in_new_tab(command),
        }
    }

    /// Press Connect: start a link to what the form says, or say what is
    /// wrong with it.
    fn connect_from_dialog(&mut self) {
        let Some((name, target)) = self.ui.overlays.connect.connect(&self.machines.saved) else {
            return;
        };
        self.start_link(name, crate::config::Addresses::one(&target), false);
    }

    /// Open a tab running `command` in the workspace shown, for what SSH
    /// has to ask in a terminal; the dialog steps aside for it, what was
    /// typed kept.
    fn run_in_new_tab(&mut self, command: String) {
        let w = self.active_workspace;
        let Some(dir) = self.workspaces.get(w).map(|w| w.dir.clone()) else {
            self.show_warning(format!(
                "Open a project first, or run this yourself: {command}"
            ));
            return;
        };
        self.apply_machine(MachineOutcome::Cancel);
        self.new_tab_running(w, &dir, command);
    }

    /// A left click while the dialog is open.
    pub fn machine_click(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.machine_drawn().cloned() else {
            return;
        };
        let outcome = self.ui.overlays.connect.click(layout.hit(pos));
        if let Some(outcome) = outcome {
            self.apply_machine(outcome);
        }
    }

    pub fn machine_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.machine_drawn().and_then(|layout| layout.hit(pos));
        self.ui.overlays.connect.hover(hit);
    }

    /// The one-machine dialog as the last frame drew it, while it is open.
    fn machine_drawn(&self) -> Option<&chrome::MachineLayout> {
        let drawn = self.chrome.drawn().machine.as_ref();
        drawn.filter(|_| self.ui.overlays.connect.is_open())
    }

    /// The dialog's focused field, for the pointer and pastes; none while it
    /// connects, as its fields wait then.
    pub(crate) fn machine_field_mut(&mut self) -> Option<&mut TextField> {
        self.ui.overlays.connect.field_mut()
    }

    pub fn machine_view(&self) -> Option<MachineView> {
        self.ui.overlays.connect.view()
    }

    /// Connect a saved machine again, from its task: the flow daemon's link
    /// too, which this one rides.
    pub fn connect_machine(&mut self, name: &str) {
        self.flow_retry_machine(name);
        if let Some(target) = self.machines.saved.get(name).cloned() {
            self.start_link(name.to_owned(), target, true);
            self.machines.report_machines();
        }
    }

    /// Stop a machine's link, from its task. What runs there keeps running.
    pub fn disconnect_machine(&mut self, name: &str) {
        // A new address tried for it ends with it: its link says nothing more.
        if (self.machines.editing.as_ref()).is_some_and(|t| t.name == name) {
            self.machines.editing = None;
        }
        let Some(link) = self.machines.links.get_mut(name) else {
            return;
        };
        link.stop();
        link.work = None;
        link.connected_since = None;
        link.state = LinkState::Off;
        self.machines.report_machines();
        self.show_success(format!(
            "Disconnected {name}; its herdr keeps running there"
        ));
    }

    /// The Remove button of a machine's task: asks only if sandboxes this gerdr
    /// answers for are there, as nothing here will know of them after.
    pub fn ask_remove_machine(&mut self, name: &str) {
        let stays = self.sandboxes_on(name);
        if stays.is_empty() {
            return self.remove_machine(name);
        }
        self.ask(
            format!("Remove {name}?"),
            remove_machine_body(&stays),
            "Remove",
            crate::ui::confirm::Then::RemoveMachine(name.to_owned()),
        );
    }

    /// Forget a machine, from its task or the machines panel, with an Undo
    /// toast. What runs there keeps running.
    pub fn remove_machine(&mut self, name: &str) {
        let target = self.machines.saved.get(name).cloned();
        if let Some(link) = self.machines.links.remove(name) {
            link.stop();
        }
        self.machines.saved.remove(name);
        self.machines.report_machines();
        match crate::config::write_machine(name, None) {
            Ok(()) => {
                self.settings.settings_modified = crate::config::modified();
                let undo = target.map(|addresses| {
                    let name = name.to_owned();
                    (
                        "Undo".to_owned(),
                        MenuAction::RestoreMachine { name, addresses },
                    )
                });
                self.toast_with(
                    format!("Removed {name}; its herdr keeps running there"),
                    crate::ui::toast::Level::Success,
                    undo,
                );
            }
            Err(why) => {
                tracing::warn!("machines: removing {name}: {why}");
                self.show_error(format!(
                    "gerdr couldn't take {name} out of the settings: {why}"
                ));
            }
        }
    }

    /// Undo removing machine `name`: back in the settings at `addresses`, and
    /// connecting.
    pub(crate) fn restore_machine(&mut self, name: &str, addresses: crate::config::Addresses) {
        if self.machines.saved.contains_key(name) {
            return self.show_warning(format!("{name} is there already"));
        }
        if let Err(why) = crate::config::write_machine(name, Some(&addresses)) {
            tracing::warn!("machines: restoring {name}: {why}");
            return self.show_error(format!(
                "gerdr couldn't put {name} back in the settings: {why}"
            ));
        }
        self.settings.settings_modified = crate::config::modified();
        (self.machines.saved).insert(name.to_owned(), addresses.clone());
        self.start_link(name.to_owned(), addresses, true);
        self.machines.report_machines();
    }
}

impl crate::overlay::Popup for ConnectPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the connect a machine dialog", true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.connect.is_open())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.machine_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.machine_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.machine_drawn()).is_some_and(|l| l.buttons.iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.machine_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.machine_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_machine(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_machine(MachineOutcome::Cancel);
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::machine_field(&g.machine_view()?, g.machine_drawn()?, g.scale())
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.machine_field_mut()
    }
}
