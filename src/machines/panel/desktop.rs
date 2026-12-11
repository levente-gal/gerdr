//! What a gerdr with a window adds to `panel`.

use super::*;
use crate::{
    Gerdr,
    chrome::{self, MachinesPanelView},
    feature::Feature,
    geometry::{Logical, Point},
};

impl Gerdr {
    /// Open the machines panel, on the machine of name `on` if given.
    /// The other panels close: it would cover them.
    pub fn open_machines(&mut self, on: Option<&str>) {
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.worktrees.close();
        self.ui.overlays.project_menu = None;
        self.ui.overlays.scrollback = None;
        self.ui.overlays.tasks_panel = None;
        if self.ui.overlays.inbox.is_open() {
            self.close_inbox();
        }
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let selected = on
            .and_then(|name| self.machines.saved.keys().position(|n| n == name))
            .unwrap_or(0);
        let count = self.machines.saved.len() + 1;
        let page = chrome::machines_shown(count, self.output_size());
        self.ui.overlays.machines_panel = Some(MachinesPanel {
            selected,
            first: reveal(0, selected, page, count),
            ..MachinesPanel::default()
        });
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Close the machines panel: a new address tried from its form stops
    /// being tried.
    pub fn close_machines(&mut self) {
        self.stop_edit_try();
        self.ui.overlays.machines_panel = None;
        self.refresh_pointer_focus();
    }

    /// What of this gerdr's features runs on the machine of `ids`, and what
    /// gone features left there: rows, and what their buttons press.
    fn machine_runs(&self, ids: &[String]) -> Vec<(MachineRunView, Vec<Press>)> {
        let on = |machine: Option<&String>| machine.is_some_and(|m| ids.contains(m));
        let viewed = self.view.features.viewed.values().flatten();
        let features: Vec<&Feature> = self
            .view
            .features
            .all
            .values()
            .flatten()
            .chain(viewed)
            .collect();
        let mut runs = Vec::new();
        for f in &features {
            for (stage, run) in &f.runs {
                let Some(pane) = run.pane.as_deref().filter(|_| on(run.machine.as_ref())) else {
                    continue;
                };
                let (status, alive) = self.view.stage_run_state(&f.project, run);
                if !alive {
                    continue;
                }
                let mut detail = vec![run.agent.clone()];
                detail.extend(run.model.clone());
                if self.pane_out_of_reach(pane) {
                    detail.push("out of reach".to_owned());
                } else {
                    detail.extend(status_word(status).map(str::to_owned));
                }
                detail.push(age(run.started));
                let what = RunRef::Agent(f.project.clone(), f.slug.clone(), *stage);
                let title = format!("{} \u{b7} {} agent", f.title, stage.label());
                let dot = status.map_or(Dot::Unknown, Dot::of_status);
                runs.push(run_entry(&what, true, title, detail.join(" \u{b7} "), dot));
            }
            if let Some(verify) =
                (f.verify.as_ref()).filter(|v| on(v.machine.as_ref()) && v.finished.is_none())
            {
                let passed = (verify.checks.iter())
                    .filter(|c| c.outcome.as_ref().is_some_and(|o| o.passed()))
                    .count();
                let detail = format!(
                    "{} of {} checks passed \u{b7} {}",
                    passed,
                    verify.checks.len(),
                    age(verify.started)
                );
                let what = RunRef::Checks(f.project.clone(), f.slug.clone());
                let title = format!("{} \u{b7} Verify checks", f.title);
                runs.push(run_entry(&what, true, title, detail, Dot::Working));
            } else if let Some(setup) = (f.setup.as_ref())
                .filter(|s| on(s.machine.as_ref()) && s.finished.is_none() && s.pane.is_some())
            {
                let what = RunRef::Checks(f.project.clone(), f.slug.clone());
                let title = format!("{} \u{b7} setup", f.title);
                let detail = format!("setting up \u{b7} {}", age(setup.started));
                runs.push(run_entry(&what, true, title, detail, Dot::Working));
            }
            if let Some(sandbox) = f.sandbox.as_ref().filter(|s| on(s.machine.as_ref())) {
                let (word, dot) = match (&sandbox.failed, sandbox.finished) {
                    (Some(_), _) => ("didn't start", Dot::Failed),
                    (None, None) => ("starting", Dot::Working),
                    (None, Some(_)) => ("running", Dot::Done),
                };
                let mut detail = vec![word.to_owned()];
                if sandbox.kept {
                    detail.push("kept there".to_owned());
                }
                detail.push(age(sandbox.started));
                let what = RunRef::Sandbox(f.project.clone(), f.slug.clone());
                let title = format!("{} \u{b7} sandbox", f.title);
                runs.push(run_entry(&what, true, title, detail.join(" \u{b7} "), dot));
            }
        }
        let mut starting: Vec<_> = (features.iter())
            .flat_map(|f| f.runs.iter().map(move |(stage, r)| (f, *stage, r)))
            .filter(|(_, _, r)| r.starting.is_some() && r.pane.is_none())
            .filter(|(_, _, r)| r.machine.as_ref().is_some_and(|id| ids.contains(id)))
            .map(|(f, stage, _)| (f, stage))
            .collect();
        starting.sort_by(|(a, s), (b, t)| (&a.project, &a.slug, s).cmp(&(&b.project, &b.slug, t)));
        for (f, stage) in starting {
            let (project, slug) = (f.project.clone(), f.slug.clone());
            let what = RunRef::Agent(project, slug, stage);
            let title = format!("{} \u{b7} {} agent", f.title, stage.label());
            runs.push(run_entry(
                &what,
                false,
                title,
                "starting".to_owned(),
                Dot::Working,
            ));
        }
        for id in ids {
            let left = self.machines.left.get(&Some(id.clone()));
            let Some(left) = left.filter(|l| !l.is_empty()) else {
                continue;
            };
            let stacks: Vec<&str> = left.iter().map(|l| l.stack.as_str()).collect();
            let what = RunRef::Left(id.clone());
            let title = "Left by gone features".to_owned();
            runs.push(run_entry(
                &what,
                true,
                title,
                stacks.join(", "),
                Dot::Blocked,
            ));
        }
        runs
    }

    /// The panel's rows, and the detail of list row `selected`.
    fn machines_content(&self, selected: usize) -> Content {
        let rows: Vec<MachineRowView> = (self.machines.saved.iter())
            .map(|(name, saved)| {
                let link = self.machines.links.get(name);
                let (state, dot) = link_chip(link.map(|l| &l.state));
                MachineRowView {
                    name: name.clone(),
                    address: link.map_or(saved.first(), |l| l.target()).to_owned(),
                    state: state.to_owned(),
                    dot,
                    armed: false,
                }
            })
            .collect();
        let Some(row) = rows.get(selected) else {
            return Content {
                rows,
                ..Content::default()
            };
        };
        let name = row.name.clone();
        let row_name = name.clone();
        let target = row.address.clone();
        let dot = row.dot;
        let link = self.machines.links.get(&name);
        let state = link.map(|l| &l.state);
        let ids = self.machines.machine_ids(&self.projects, &name);
        let same = self.machines.same_machines_as(&self.projects, &name);
        let mut facts = machine_facts(
            &target,
            state,
            link.and_then(|l| l.connected_since).map(|at| at.elapsed()),
            link.and_then(|l| l.last_seen).map(|at| at.elapsed()),
            link.and_then(|l| l.work.as_ref()).and_then(|w| w.load),
            ids.first().map(String::as_str),
        );
        // The addresses it isn't using, in the order they are tried.
        let others: Vec<&str> = (self.machines.saved.get(&name).into_iter())
            .flat_map(|a| a.0.iter().map(String::as_str))
            .filter(|a| *a != target)
            .collect();
        if !others.is_empty() {
            facts.insert(1, format!("Also: {}", others.join(", ")));
        }
        facts.extend(same.iter().map(|other| format!("Same machine as {other}")));
        let failure = link_failure(state);
        let how = failure.and_then(|f| match (f.how(&target), state) {
            (Some(how), _) => Some(how),
            (None, Some(LinkState::Retrying(_))) => Some("gerdr tries again by itself.".into()),
            (None, _) => None,
        });
        let up = matches!(state, Some(LinkState::Up(_)));
        let (runs, run_presses) = self.machine_runs(&ids).into_iter().unzip();
        let (labels, buttons) = (machine_buttons(&name, &target, state, &same).into_iter()).unzip();
        let detail = MachineDetailView {
            name,
            dot,
            facts,
            problem: failure.map(Failure::why),
            how,
            runs,
            no_runs: match up {
                true => "Nothing of this gerdr's features runs there".to_owned(),
                false => "Connect it to see what runs there".to_owned(),
            },
            buttons: labels,
            edit: None,
        };
        let asks_remove = !self.sandboxes_on(&row_name).is_empty();
        Content {
            rows,
            detail: Some(detail),
            run_presses,
            buttons,
            asks_remove,
            edit: None,
        }
    }

    /// The panel's content, and the view of it for its state now.
    fn machines_panel_parts(&self) -> Option<(Content, MachinesPanelView)> {
        let panel = self.ui.overlays.machines_panel.as_ref()?;
        if panel.tab == MachinesTab::Placement {
            let content = self.placement_content();
            // Always on a stage: the page has no list to be on.
            let focus = match panel.focus {
                MachinesFocus::Run(..) if content.stops().contains(&panel.focus) => panel.focus,
                _ => (content.stops().get(1).copied()).unwrap_or(MachinesFocus::List),
            };
            let view = MachinesPanelView {
                tab: MachinesTab::Placement,
                rows: Vec::new(),
                selected: 0,
                first: 0,
                detail: content.detail.clone(),
                focus,
                runs_first: (panel.runs_first).min(content.run_presses.len().saturating_sub(1)),
                hover: panel.hover,
                hints: placement_hints(),
            };
            return Some((content, view));
        }
        let selected = panel.selected.min(self.machines.saved.len());
        let mut content = self.machines_content(selected);
        let form = (panel.edit.as_ref()).filter(|f| content.name(selected) == Some(&f.machine));
        if let (Some(form), Some(detail)) = (form, content.detail.as_mut()) {
            let trying = self.machines.edit_try().filter(|t| t.name == form.machine);
            let (view, edit) = edit_parts(form, trying.map(|t| t.progress.as_str()));
            detail.edit = Some(view);
            content.edit = Some(edit);
        }
        let focus = match content.stops().contains(&panel.focus) {
            true => panel.focus,
            false => content.home(),
        };
        let armed = (panel.armed.as_deref()).is_some_and(|a| content.name(selected) == Some(a));
        if let Some(row) = content.rows.get_mut(selected) {
            row.armed = armed;
        }
        let runs = content.run_presses.len();
        let view = MachinesPanelView {
            tab: MachinesTab::Machines,
            rows: content.rows.clone(),
            selected,
            first: panel.first.min(content.add_row()),
            detail: content.detail.clone(),
            focus,
            runs_first: panel.runs_first.min(runs.saturating_sub(1)),
            hover: panel.hover,
            hints: hints(&content, selected, focus, armed),
        };
        Some((content, view))
    }

    pub fn machines_panel_view(&self) -> Option<MachinesPanelView> {
        self.machines_panel_parts().map(|(_, view)| view)
    }

    /// How many list rows and runs show at once.
    fn machines_pages(&self, view: &MachinesPanelView) -> (usize, usize) {
        let output = self.output_size();
        let list = chrome::machines_shown(view.rows.len() + 1, output);
        (list.max(1), chrome::machine_runs_shown(view, output).max(1))
    }

    /// A key while the machines panel has the keyboard: Up/Down (k/j,
    /// Ctrl+K/J), PgUp/PgDn, Home/End move through the machines; Tab/Shift+Tab
    /// through the runs' buttons, then the machine's; Enter presses the
    /// focused button; Del arms, and again removes; Esc closes.
    pub fn machines_panel_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let (content, view) = self.machines_panel_parts()?;
        let pages = self.machines_pages(&view);
        let panel = self.ui.overlays.machines_panel.as_mut()?;
        match view.tab {
            MachinesTab::Placement => placement_key(&content, view.focus, panel, mods, sym),
            MachinesTab::Machines => panel.key(&content, mods, (sym, typed), pages),
        }
    }

    /// Where each placeable stage of the open project runs, as rows of the
    /// detail: its stage, how many features choose their own, and a button
    /// naming its machine, which goes to the next.
    fn placement_content(&self) -> Content {
        use crate::machines::load::LEAST_BUSY;
        let project = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id));
        let Some(project) = project else {
            return Content {
                detail: Some(placement_detail(
                    "No project open".to_owned(),
                    Vec::new(),
                    "Open a project to choose where its stages run",
                )),
                ..Content::default()
            };
        };
        let features = (self.view.features.all.get(&project.id)).map_or(&[][..], Vec::as_slice);
        let up = |name: &str| {
            (self.machines.links.get(name)).is_some_and(|l| matches!(l.state, LinkState::Up(_)))
        };
        let (mut runs, mut presses) = (Vec::new(), Vec::new());
        for stage in Stage::ALL.into_iter().filter(|s| s.facts().placed) {
            let (label, dot) = match project.workflow.machines.get(&stage).map(String::as_str) {
                None => ("Runs here".to_owned(), Dot::Done),
                Some(LEAST_BUSY) => ("Least busy".to_owned(), Dot::Done),
                Some(name) if up(name) => (format!("Runs on {name}"), Dot::Done),
                Some(name) => (format!("Runs on {name}"), Dot::Blocked),
            };
            let own = (features.iter())
                .filter(|f| f.stage_machines.contains_key(&stage))
                .count();
            let detail = match own {
                0 => "Every feature follows this".to_owned(),
                1 => "1 feature chooses its own".to_owned(),
                n => format!("{n} features choose their own"),
            };
            runs.push(MachineRunView {
                title: stage.label().to_owned(),
                detail,
                dot,
                buttons: vec![label],
            });
            presses.push(vec![Press::Place { stage, back: false }]);
        }
        Content {
            detail: Some(placement_detail(project.name.clone(), runs, "")),
            run_presses: presses,
            ..Content::default()
        }
    }

    /// The open project's `stage` goes to the next machine (`back`: the one
    /// before): this one, each saved machine by name, then least busy. Kept
    /// in the project's file, under `workflow.machines`.
    fn place_stage(&mut self, stage: Stage, back: bool) {
        let Some(id) = self.project.clone() else {
            return;
        };
        let names: Vec<String> = self.machines.saved.keys().cloned().collect();
        let Some(project) = self.projects.projects.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let machines = &mut project.workflow.machines;
        match next_place(&names, machines.get(&stage).map(String::as_str), back) {
            None => machines.remove(&stage),
            Some(to) => machines.insert(stage, to),
        };
        if !self.projects.save_projects(&[id]) {
            self.show_error("gerdr couldn't write the project's file".to_owned());
        }
    }

    /// Open the edit form on machine `name`, the keyboard on its name with
    /// `on_name`.
    fn open_edit(&mut self, name: &str, on_name: bool) {
        let Some(address) = self.machines.saved.get(name).cloned() else {
            return;
        };
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.open_edit(name, &address.0, on_name);
        }
    }

    /// The edit form is done: closed with nothing kept of it, the selection
    /// on machine `name` when given, as it may have a new name.
    pub(crate) fn edit_closed(&mut self, name: Option<&str>) {
        let row = name.and_then(|name| self.machines.saved.keys().position(|n| n == name));
        let count = self.machines.saved.len() + 1;
        let page = chrome::machines_shown(count, self.output_size());
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.edit_done(name, row, (page, count));
        }
    }

    /// Do what the machines panel asked. What opens a tab closes it first;
    /// the rest leaves it open, to see what it did.
    pub fn apply_machines_panel(&mut self, outcome: Outcome) {
        let press = match outcome {
            Outcome::Close => return self.close_machines(),
            Outcome::Press(press) => press,
        };
        match press {
            Press::Add => self.open_machine_dialog(),
            Press::Connect(name) => self.connect_machine(&name),
            Press::Disconnect(name) => self.disconnect_machine(&name),
            // Asks when it holds sandboxes; else gone at once, with Undo.
            Press::Remove(name) => self.ask_remove_machine(&name),
            Press::Fix(name) => {
                let link = self.machines.links.get(&name);
                let fix = link.and_then(|l| link_failure(Some(&l.state))?.fix(l.target()));
                let Some(fix) = fix else {
                    return self.show_warning(format!("Nothing to fix on {name} now"));
                };
                if matches!(fix, crate::machines::Fix::Terminal(_)) {
                    self.close_machines();
                }
                self.run_fix(fix);
            }
            Press::Show(run) => {
                self.close_machines();
                match run {
                    RunRef::Agent(project, slug, stage) => {
                        self.show_stage_agent(&project, &slug, stage);
                    }
                    RunRef::Checks(project, slug) => self.show_checks_of(&project, &slug),
                    RunRef::Sandbox(project, slug) => self.show_sandbox_terminals(&project, &slug),
                    RunRef::Left(_) => {}
                }
            }
            Press::Stop(RunRef::Agent(project, slug, stage)) => {
                // A change: what another machine writes moves here first, as
                // from its page, and the press goes on there.
                if self.feature_writer(&project, &slug).is_some() {
                    self.close_machines();
                    self.open_feature(&project, &slug);
                    let press = crate::features::PanelOutcome::StopOnMachine(stage);
                    return self.take_feature(&project, &slug, Some(press));
                }
                self.ask_stop_on_machine(&project, &slug, stage);
            }
            // A sandbox stops from any gerdr showing it, as from its page.
            Press::Stop(RunRef::Sandbox(project, slug)) => self.ask_stop_sandbox(&project, &slug),
            Press::Stop(RunRef::Left(id)) => {
                let left = self.machines.left.get(&Some(id)).cloned();
                if let Some(left) = left.filter(|l| !l.is_empty()) {
                    self.ask_remove_sandbox_leftovers(left);
                }
            }
            // Never offered: checks stop on their page, where what they ran
            // shows.
            Press::Stop(RunRef::Checks(..)) => {}
            Press::OpenFeature(project, slug) => {
                self.close_machines();
                self.open_feature(&project, &slug);
            }
            Press::Edit(name) => {
                // F2 put the keyboard on the name already.
                let on_name = (self.ui.overlays.machines_panel.as_ref())
                    .is_some_and(|p| p.focus == MachinesFocus::EditName);
                self.open_edit(&name, on_name);
            }
            Press::Save => self.save_edit(false),
            Press::SaveAnyway => self.save_edit(true),
            Press::StopTrying => self.stop_edit_try(),
            Press::CancelEdit => {
                self.stop_edit_try();
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.close_edit();
                }
            }
            Press::EditFix => {
                let form = self
                    .ui
                    .overlays
                    .machines_panel
                    .as_ref()
                    .and_then(|p| p.edit.as_ref());
                let Some(fix) = form.and_then(EditForm::fix) else {
                    return;
                };
                if matches!(fix, crate::machines::Fix::Terminal(_)) {
                    self.close_machines();
                }
                self.run_fix(fix);
            }
            // The list waits while it is tried, as the fields do.
            Press::AddAddress | Press::RemoveAddress(_) if self.machines.edit_try().is_some() => {}
            Press::AddAddress => {
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.add_address();
                }
            }
            Press::RemoveAddress(i) => {
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.remove_address(i);
                }
            }
            Press::Merge { keep, drop } => self.ask_merge_machines(&keep, &drop),
            Press::Place { stage, back } => self.place_stage(stage, back),
        }
    }

    /// Show the terminal of feature `slug`'s checks, the one still running
    /// first, or of its setup.
    fn show_checks_of(&mut self, project: &str, slug: &str) {
        let Some(f) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let checks = f.verify.as_ref().map_or(&[][..], |v| v.checks.as_slice());
        let check = (checks
            .iter()
            .position(|c| c.pane.is_some() && c.outcome.is_none()))
        .or_else(|| checks.iter().position(|c| c.pane.is_some()));
        let setup = f.setup.as_ref().and_then(|s| s.pane.clone());
        match (check, setup) {
            (Some(index), _) => self.show_check(project, slug, index),
            (None, Some(pane)) if crate::machines::work::split_pane(&pane).is_some() => {
                if !self.show_machine_pane(&pane) {
                    self.open_setup_log(project, slug);
                }
            }
            (None, _) => self.open_setup_log(project, slug),
        }
    }

    /// A left click while the machines panel is open: off it closes it, on a
    /// row selects it (the add row adds), on a button presses it, on a key
    /// hint presses its key.
    pub fn machines_panel_click(&mut self, pos: Point<f64, Logical>) {
        let Some((content, view)) = self.machines_panel_parts() else {
            return;
        };
        let Some(layout) = self.machines_panel_drawn() else {
            return;
        };
        let hit = layout.hit(pos);
        let outcome = match hit {
            None => Some(Outcome::Close),
            Some(MachinesHit::Panel | MachinesHit::Run(_)) => None,
            Some(MachinesHit::Tab(i)) => {
                if let (Some(panel), Some(tab)) = (
                    self.ui.overlays.machines_panel.as_mut(),
                    MachinesTab::ALL.get(i),
                ) {
                    panel.show_tab(*tab);
                }
                None
            }
            Some(MachinesHit::Hint(i)) => {
                if let Some((keys, _)) = view.hints.get(i) {
                    self.press_hint(crate::overlay::Overlay::Machines, keys, pos);
                }
                None
            }
            Some(MachinesHit::Row(i)) => {
                let row = i.min(content.add_row());
                // Another machine leaves the form: what it tried stops.
                if row != view.selected {
                    self.stop_edit_try();
                }
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.select(row);
                }
                (i >= content.add_row()).then_some(Outcome::Press(Press::Add))
            }
            Some(MachinesHit::RunButton(r, b)) => {
                let focus = MachinesFocus::Run(r, b);
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.focus = focus;
                }
                content.press(view.selected, focus).map(Outcome::Press)
            }
            Some(MachinesHit::Button(b)) => {
                let focus = MachinesFocus::Button(b);
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.focus = focus;
                }
                content.press(view.selected, focus).map(Outcome::Press)
            }
            // The address list's × and "+ Add address": not while it tries.
            Some(hit @ (MachinesHit::EditRemoveAddress(_) | MachinesHit::EditAddAddress)) => {
                let busy = content.edit.as_ref().is_none_or(|e| e.busy);
                let press = match hit {
                    MachinesHit::EditRemoveAddress(i) => Press::RemoveAddress(i),
                    _ => Press::AddAddress,
                };
                (!busy).then_some(Outcome::Press(press))
            }
            // A field takes the keyboard; `press_field` puts the caret.
            Some(hit @ (MachinesHit::EditName | MachinesHit::EditAddress(_))) => {
                let busy = content.edit.as_ref().is_none_or(|e| e.busy);
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut().filter(|_| !busy) {
                    panel.focus = match hit {
                        MachinesHit::EditAddress(i) => MachinesFocus::EditAddress(i),
                        _ => MachinesFocus::EditName,
                    };
                }
                None
            }
            Some(MachinesHit::EditButton(b)) => {
                let focus = MachinesFocus::EditButton(b);
                if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
                    panel.focus = focus;
                }
                content.press(view.selected, focus).map(Outcome::Press)
            }
        };
        if let Some(outcome) = outcome {
            self.apply_machines_panel(outcome);
        }
    }

    /// The pointer moved while the machines panel is open.
    pub fn machines_panel_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self
            .machines_panel_drawn()
            .and_then(|layout| layout.hit(pos));
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.hover = hit;
        }
    }

    /// The wheel or touchpad over the machines panel: `rows` rows on, in the
    /// runs when the pointer is on them (see `MachinesPanel::hover`), else
    /// in the list.
    pub fn machines_panel_scroll(&mut self, rows: i32) {
        let Some(view) = self.machines_panel_view() else {
            return;
        };
        let (list_page, runs_page) = self.machines_pages(&view);
        let on_runs = matches!(
            view.hover,
            Some(MachinesHit::Run(_) | MachinesHit::RunButton(..))
        );
        let (count, page) = match on_runs {
            true => (view.detail.as_ref().map_or(0, |d| d.runs.len()), runs_page),
            false => (view.rows.len() + 1, list_page),
        };
        if let Some(panel) = self.ui.overlays.machines_panel.as_mut() {
            panel.scroll(rows, on_runs, count, page);
        }
    }

    /// The machines panel as the last frame drew it, while it is open.
    pub(crate) fn machines_panel_drawn(&self) -> Option<&chrome::MachinesLayout> {
        let drawn = self.chrome.drawn().machines.as_ref();
        drawn.filter(|_| self.ui.overlays.machines_panel.is_some())
    }

    /// The edit form's focused field, for the pointer and pastes; none while
    /// the form is shut or its address is tried.
    pub(crate) fn machines_panel_field_mut(
        &mut self,
    ) -> Option<&mut crate::ui::text_field::TextField> {
        if self.machines.edit_try().is_some() {
            return None;
        }
        let panel = self.ui.overlays.machines_panel.as_mut()?;
        let form = panel.edit.as_mut()?;
        match panel.focus {
            MachinesFocus::EditName => Some(&mut form.name),
            MachinesFocus::EditAddress(i) => form.addresses.get_mut(i),
            _ => None,
        }
    }
}

impl crate::overlay::Popup for MachinesPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the machines panel", crate::Action::Machines, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.machines_panel.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.machines_panel_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.machines_panel_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.machines_panel_drawn()
            .is_some_and(|layout| layout.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(
        &self,
        g: &mut crate::Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.machines_panel_hover(pos);
        None
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g
            .machines_panel_drawn()
            .map_or(&[][..], |layout| &layout.rows);
        let rows = g.motion_rows(motion, crate::overlay::row_pitch(rows));
        if rows != 0 {
            g.machines_panel_scroll(rows as i32);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.machines_panel_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_machines_panel(outcome)
        }))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_machines_panel(Outcome::Close);
    }

    // Over the others, it makes way for the panel asked for, and the tasks.
    fn makes_way(&self, g: &mut crate::Gerdr, action: &crate::Action) {
        if crate::overlay::opens_panel(action) || *action == crate::Action::Tasks {
            g.close_machines();
        }
    }

    // Its fields hold lines: it places their carets itself.
    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        chrome::machines_panel_field(
            &g.machines_panel_view()?,
            g.machines_panel_drawn()?,
            g.scale(),
        )
    }

    fn field_mut<'g>(&self, g: &'g mut crate::Gerdr) -> Option<&'g mut TextField> {
        g.machines_panel_field_mut()
    }
}
