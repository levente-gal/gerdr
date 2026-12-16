//! What a gerdr with a window adds to `switcher`.

use super::*;
use crate::{
    Gerdr,
    agents::integrations::PickedFor,
    chrome::status_label,
    features::stages::{agents::PickKind, models::Reading},
    geometry::{Logical, Point},
    git,
    overlay::Overlay,
    ui::{
        toast::{Level, ToastHit},
        tooltip::Tooltip,
    },
};
use calloop::channel;
use std::{collections::HashSet, time::SystemTime};

impl Gerdr {
    /// See `Overlays::model_picker_open` (here for `stage_models`).
    pub(crate) fn model_picker_open(&self) -> bool {
        self.ui.overlays.model_picker_open()
    }

    /// Close what the switcher opens in place of, as the other popups do
    /// when they open: one popup at a time, no key repeating into it, no
    /// menu or tooltip left over it.
    fn make_room_for_switcher(&mut self) {
        self.ui.overlays.project_menu = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.repos.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
    }

    /// Open the switcher, and ask zoxide for its folders again meanwhile.
    pub fn open_switcher(&mut self) {
        self.make_room_for_switcher();
        let mut switcher = Switcher::new(self.switcher_items(), false, Place::Split);
        switcher.set_room(self.switcher_room());
        self.ui.overlays.switcher = Some(switcher);
        self.launcher.query_zoxide();
    }

    /// Open the switcher on the shown project's feature rows (New feature,
    /// and the shipped features whose workspace or worktrees can come back),
    /// when it has such a shipped one: what opening its features offers with
    /// none open.
    /// Whether it opened.
    pub fn open_feature_picker(&mut self) -> bool {
        let items = self.feature_entries();
        if !(items.iter()).any(|item| matches!(item.target, Target::UndoAfter(..))) {
            return false;
        }
        self.make_room_for_switcher();
        let mut switcher = Switcher::new(self.weighed(items), false, Place::Tab);
        switcher.set_room(self.switcher_room());
        self.ui.overlays.switcher = Some(switcher);
        true
    }

    /// How many of the shown project's features its history lists: shipped
    /// or abandoned, with a closed workspace or removed worktrees to come
    /// back.
    pub fn feature_history_count(&self) -> usize {
        (self.feature_entries().iter())
            .filter(|item| matches!(item.target, Target::UndoAfter(..)))
            .count()
    }

    /// Open the shown project's history: the launcher on its feature rows,
    /// those shipped or abandoned first to come back; or say it has none.
    pub fn open_feature_history(&mut self) {
        if !self.open_feature_picker() {
            self.show_notice("No closed or removed feature to bring back".into());
        }
    }

    /// Open the switcher as the agent picker: a row per installed agent
    /// CLI, to start in a new tab of workspace `w`.
    pub fn open_agent_picker(&mut self, w: usize) {
        self.refresh_cli_agents();
        let items = self.agent_entries(w);
        self.pick_agent_of(items);
    }

    /// Open the switcher as the picker of the agent drafting the files of
    /// project `project`'s home in `home`: the ones that can be told to.
    pub(crate) fn open_draft_picker(&mut self, project: &str, home: &Path) {
        self.refresh_cli_agents();
        let items = (self.launcher.cli_agents.iter())
            .filter(|agent| integrations::by_command(&agent.command).adds_dirs())
            .map(|agent| {
                let target = Target::HomeDraft {
                    project: project.to_owned(),
                    home: home.to_owned(),
                    command: agent.command.clone(),
                };
                let text = format!("Draft with {}", agent.name);
                let place = crate::sys::paths::tilde(home, crate::home_dir().as_deref());
                Item::new(agent_icon(agent), text, format!("in {place}"), target)
            })
            .collect();
        self.pick_agent_of(items);
    }

    fn pick_agent_of(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            self.toast("No agent CLI found on PATH".into(), Level::Info);
            return;
        }
        self.make_room_for_switcher();
        let mut switcher = Switcher::new(self.weighed(items), false, Place::Tab);
        switcher.set_room(self.switcher_room());
        self.ui.overlays.switcher = Some(switcher);
    }

    /// Open the switcher as the picker of a model for what `of` says, for
    /// the agent of `slot`, on the row of the model picked now.
    pub(crate) fn open_model_picker(&mut self, of: ModelFor, slot: ModelSlot) {
        if !matches!(of, ModelFor::StageEffort { .. })
            && integrations::by_command(&slot.base).models_read()
        {
            self.read_listed_models(&slot.base);
        }
        self.make_room_for_switcher();
        let pick = ModelPick {
            of,
            agent: slot.agent.clone(),
            model: None,
        };
        let now = Target::StageModel(ModelPick {
            model: slot.picked.clone(),
            ..pick.clone()
        });
        let mut switcher = Switcher::new(Vec::new(), false, Place::Tab);
        switcher.model_hint = self.model_hint(&slot, &pick.of);
        switcher.model_slot = Some(pick);
        switcher.set_items(self.model_items(&slot, switcher.model_slot.as_ref()));
        switcher.select(&now);
        switcher.set_room(self.switcher_room());
        self.ui.overlays.switcher = Some(switcher);
    }

    /// Bring the open picker of a model up to date, after a read of the
    /// models it offers.
    pub(crate) fn refresh_model_picker(&mut self) {
        let Some(mut switcher) = self
            .ui
            .overlays
            .switcher
            .take_if(|s| s.model_slot.is_some())
        else {
            return;
        };
        let slot = (switcher.model_slot.as_ref()).and_then(|p| match &p.of {
            ModelFor::Stage {
                project,
                slug,
                stage,
            } => self.slot_of(project, slug, *stage, PickKind::Model),
            ModelFor::Free { command, .. } => Some(ModelSlot {
                agent: p.agent.clone(),
                base: command.clone(),
                picked: None,
            }),
            ModelFor::StageEffort {
                project,
                slug,
                stage,
            } => self.slot_of(project, slug, *stage, PickKind::Effort),
        });
        if let (Some(slot), Some(of)) = (slot, switcher.model_slot.as_ref().map(|p| p.of.clone())) {
            switcher.model_hint = self.model_hint(&slot, &of);
            switcher.set_items(self.model_items(&slot, switcher.model_slot.as_ref()));
        }
        self.ui.overlays.switcher = Some(switcher);
    }

    /// What the picker of `slot`'s model says over its list, for what `of`
    /// says: a stage, a new agent or a chat's.
    fn model_hint(&self, slot: &ModelSlot, of: &ModelFor) -> &'static str {
        let agent = integrations::by_command(&slot.base);
        if matches!(of, ModelFor::StageEffort { .. }) {
            return "Effort for this stage's next start…";
        }
        let models = &self.desktop.listed_models;
        if agent.models_read() && models.offers.is_empty() {
            return match models.reading {
                Reading::Busy => agent.reading_hint(false),
                Reading::Failed => agent.reading_hint(true),
                Reading::Idle => "Type a model's id…",
            };
        }
        let of = match of {
            ModelFor::Stage { .. } | ModelFor::StageEffort { .. } => PickedFor::Stage,
            ModelFor::Free { .. } => PickedFor::Start,
        };
        agent.model_hint(of).unwrap_or(match of {
            PickedFor::Stage => "Model for this stage's next start…",
            PickedFor::Start | PickedFor::Chat => "Model for this agent…",
        })
    }

    /// The rows of the picker of `slot`'s model (see `model_rows`).
    fn model_items(&self, slot: &ModelSlot, pick: Option<&ModelPick>) -> Vec<Item> {
        let Some(pick) = pick else {
            return Vec::new();
        };
        let agent = integrations::by_command(&slot.base);
        if let ModelFor::StageEffort {
            project,
            slug,
            stage,
        } = &pick.of
        {
            // The levels of the model picked beside it.
            let model = self.slot_of(project, slug, *stage, PickKind::Model);
            let levels = agent.efforts(model.as_ref().and_then(|m| m.picked.as_deref()));
            return effort_rows(slot, pick, &levels);
        }
        let listed = match agent.models_read() {
            true => self.desktop.listed_models.offers.clone(),
            false => Vec::new(),
        };
        self.weighed(model_rows(slot, pick, &listed))
    }

    /// Open the switcher as the run prompt, for a command to launch in
    /// `place`, and look for installed apps again meanwhile.
    pub fn open_run_prompt(&mut self, place: Place) {
        self.make_room_for_switcher();
        // The commands run before there was frecency start it off, once.
        let history: Vec<String> = launch::history()
            .iter()
            .map(|command| format!("app:{command}"))
            .collect();
        if !history.is_empty() {
            self.launcher.frecency.seed(&history, SystemTime::now());
        }
        if let Some(dir) = self.workspace().map(|ws| ws.dir.clone()) {
            self.git
                .repo_pages
                .entry(dir)
                .or_insert_with_key(|dir| git::web_url(dir));
        }
        self.runs_look();
        let mut switcher = Switcher::new(Vec::new(), true, place);
        switcher.icons = self.launcher.program_icons();
        switcher.set_items(self.run_items());
        switcher.set_room(self.switcher_room());
        self.ui.overlays.switcher = Some(switcher);
        self.launcher.scan_installed_apps();
    }

    /// Project `project` changed, its run commands maybe: the open run
    /// prompt showing them asks the flow daemon again.
    pub(crate) fn runs_came(&mut self, project: &str) {
        // What this window asked is done: a failure is told here, as the
        // daemon works on after it answered.
        if self.life.runs_asked.contains(project) {
            let ask = crate::projects::run_commands::Ask::Standing;
            let standing = self.flow_runs(project, ask).unwrap_or_default();
            if standing["doing"].is_null() {
                self.life.runs_asked.remove(project);
                if let Some(why) = standing["failed"].as_str() {
                    self.show_warning(why.to_owned());
                }
            }
        }
        // Kept fresh for the run prompt and the workspace card's restart
        // (`run_command_of`).
        if self.project.as_deref() == Some(project) {
            self.runs_look();
            if (self.ui.overlays.switcher.as_ref()).is_some_and(|s| s.run) {
                self.refresh_run_prompt();
            }
        }
    }

    /// Bring the open run prompt's items up to date.
    pub fn refresh_run_prompt(&mut self) {
        if let Some(mut switcher) = self.ui.overlays.switcher.take_if(|s| s.run) {
            switcher.icons = self.launcher.program_icons();
            switcher.set_items(self.run_items());
            self.ui.overlays.switcher = Some(switcher);
        }
    }

    /// What the run prompt offers: the page of the workspace's repository,
    /// the apps named in the config file and the installed apps, the
    /// commands typed before, then the inbox, the rows importing other
    /// apps' profiles and the project file's commands.
    fn run_items(&self) -> Vec<Item> {
        let icons = self.launcher.program_icons();
        let page = self
            .workspace()
            .and_then(|ws| self.git.repo_pages.get(&ws.dir).cloned().flatten());
        let mut items: Vec<Item> = page
            .iter()
            .map(|url| {
                let shown = url.split_once("://").map_or(&**url, |(_, rest)| rest);
                Item::new(
                    ItemIcon::App,
                    "Repo page",
                    shown,
                    Target::RepoPage(url.clone()),
                )
            })
            .collect();
        items.extend(self.app_items());
        items.extend(
            self.launcher
                .installed
                .iter()
                .map(|app| app_item(app, &icons)),
        );
        let history = launch::history()
            .into_iter()
            .filter(|command| page.as_ref() != Some(command));
        items.extend(history.map(|command| {
            Item::new(
                command_icon(&command, &icons),
                command.clone(),
                "run before",
                Target::Command(command),
            )
        }));
        items.extend(self.run_command_entries());
        items.extend(self.agent_entries(self.active_workspace));
        items.push(self.inbox_entry());
        items.push(self.tasks_entry());
        items.extend(self.phones_entry());
        items.push(Item::new(
            ItemIcon::Command,
            "AI work stats",
            "what the features' agents and checks came to",
            Target::AiStats,
        ));
        items.extend(self.machines_entries());
        items.push(self.pause_entry());
        items.extend(self.feature_entries());
        let home = home_dir();
        if let Some(home) = &home {
            items.extend(profile_import::sources(home).into_iter().map(|source| {
                Item::new(
                    command_icon(&source.key, &icons),
                    format!("Import {} profile", source.name),
                    format!("into gerdr, from {}", tilde(&source.from, Some(home))),
                    Target::ImportProfile(source),
                )
            }));
        }
        items.extend(project_file_items(self.project.as_deref(), home.as_deref()));
        self.weighed(items)
    }

    /// A row per run command of the shown project the flow daemon runs, as
    /// it last told (`runs_look`), then rows starting or stopping them all.
    fn run_command_entries(&self) -> Vec<Item> {
        (self.life.runs.as_ref())
            .filter(|(of, _)| self.project.as_deref() == Some(of))
            .map_or(Vec::new(), |(project, standing)| {
                run_rows(project, standing)
            })
    }

    /// A row per installed agent, starting it in workspace `w`, naming it;
    /// none without the workspace.
    fn agent_entries(&self, w: usize) -> Vec<Item> {
        let Some(ws) = self.workspaces.get(w) else {
            return Vec::new();
        };
        self.launcher
            .cli_agents
            .iter()
            .map(|agent| {
                let target = Target::NewAgent(w, agent.command.clone());
                Item::new(
                    agent_icon(agent),
                    format!("New {} agent", agent.name),
                    format!("in {}", ws.name),
                    target,
                )
            })
            .collect()
    }

    /// The row opening the inbox, saying how many items its button counts.
    fn inbox_entry(&self) -> Item {
        let detail = match self.inbox_count_now() {
            0 => "agents, Git, GitHub and todos".to_owned(),
            1 => "1 needs you".to_owned(),
            n => format!("{n} need you"),
        };
        Item::new(ItemIcon::Command, "Inbox", detail, Target::Inbox)
    }

    /// The row pausing every agent, or letting them go on.
    fn pause_entry(&self) -> Item {
        match self.agents_paused() {
            true => Item::new(
                ItemIcon::Command,
                "Resume agents",
                "let the paused agents go on",
                Target::PauseAgents,
            ),
            false => Item::new(
                ItemIcon::Command,
                "Pause all agents",
                "stop them where they are, on this machine",
                Target::PauseAgents,
            ),
        }
    }

    /// The rows opening the machines panel, saying how many are connected,
    /// and connecting another machine.
    fn machines_entries(&self) -> [Item; 2] {
        let detail = match (self.machines_up(), self.machines.saved.len()) {
            (_, 0) => "none saved yet".to_owned(),
            (up, saved) => format!("{up} of {saved} connected"),
        };
        [
            Item::new(ItemIcon::Command, "Machines", detail, Target::Machines),
            Item::new(
                ItemIcon::Command,
                "Connect a machine\u{2026}",
                "run agents and checks elsewhere",
                Target::ConnectMachine,
            ),
        ]
    }

    /// The row opening the Phone connections dialog, once the phone view
    /// is set up or ran.
    fn phones_entry(&self) -> Option<Item> {
        let phone = &self.keep.phone;
        if phone.server.is_none() && !phone.unit && phone.devices.is_empty() {
            return None;
        }
        let detail = match &phone.server {
            None => "the web view is stopped".to_owned(),
            Some(_) => match self.keep.phone.task(crate::sys::clock::now_secs()) {
                Some(task) => task.detail,
                None => String::new(),
            },
        };
        Some(Item::new(
            ItemIcon::Command,
            "Phone connections",
            detail,
            Target::Phones,
        ))
    }

    fn tasks_entry(&self) -> Item {
        let detail = match Self::running_tasks(&self.tasks()) {
            0 => "nothing runs".to_owned(),
            1 => "1 runs".to_owned(),
            n => format!("{n} run"),
        };
        Item::new(ItemIcon::Command, "Background tasks", detail, Target::Tasks)
    }

    /// The rows starting a feature in the shown project, and opening its
    /// features when it has some.
    fn feature_entries(&self) -> Vec<Item> {
        let Some(project) = &self.project else {
            return Vec::new();
        };
        let open = self
            .view
            .features
            .all
            .get(project)
            .map_or(0, |all| crate::features::listed(all).len());
        let mut items = vec![Item::new(
            ItemIcon::Command,
            "New feature\u{2026}",
            "worktrees and stages for a change",
            Target::NewFeature,
        )];
        if open > 0 {
            let detail = match open {
                1 => "1 open".to_owned(),
                n => format!("{n} open"),
            };
            items.push(Item::new(
                ItemIcon::Command,
                "Features",
                detail,
                Target::Features,
            ));
        }
        // The history: what was shipped or abandoned, to bring back: its
        // removed worktrees, else its closed workspace; newest first.
        use crate::feature::{AfterStep, Status};
        let mut history = Vec::new();
        let now = crate::feature::now();
        let all = self
            .view
            .features
            .all
            .get(project)
            .map_or(&[][..], Vec::as_slice);
        for feature in all {
            let steps = [AfterStep::Remove, AfterStep::Close, AfterStep::CloseTabs];
            let undoable = steps.into_iter().find_map(|step| {
                let done = feature.after_done(step)?;
                let open = step == AfterStep::Close
                    && self.feature_workspace(project, &feature.slug).is_some();
                let refused =
                    crate::features::shipping::after::after_refusal(feature, step).is_some();
                (!open && !refused).then_some((step, done))
            });
            let Some((step, done)) = undoable else {
                continue;
            };
            let when = crate::sys::clock::ago(now, done.at);
            let title = &feature.title;
            let (label, detail) = match (step, feature.status) {
                (AfterStep::Close, _) => (
                    format!("Reopen \u{201c}{title}\u{201d}"),
                    format!("history \u{b7} workspace closed {when}"),
                ),
                (AfterStep::CloseTabs, _) => (
                    format!("Reopen the tabs of \u{201c}{title}\u{201d}"),
                    format!("history \u{b7} tabs closed {when}"),
                ),
                (AfterStep::Remove, Status::Abandoned) => (
                    format!("Restore \u{201c}{title}\u{201d}"),
                    format!("history \u{b7} abandoned {when}"),
                ),
                (AfterStep::Remove, _) => (
                    format!("Restore the worktrees of \u{201c}{title}\u{201d}"),
                    format!("history \u{b7} shipped, removed {when}"),
                ),
            };
            let item = Item::new(
                ItemIcon::Command,
                label,
                detail,
                Target::UndoAfter(feature.slug.clone(), step),
            );
            history.push((done.at, item));
        }
        history.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        items.extend(history.into_iter().map(|(_, item)| item));
        items
    }

    /// `items` with their frecency.
    fn weighed(&self, mut items: Vec<Item>) -> Vec<Item> {
        let now = SystemTime::now();
        for item in &mut items {
            if let Some(key) = self.frecency_key(&item.target) {
                item.weight = self.launcher.frecency.score(&key, now);
            }
        }
        items
    }

    /// The frecency key of `target` (see `frecency`).
    fn frecency_key(&self, target: &Target) -> Option<String> {
        frecency_key(target, |w| Some(self.workspaces.get(w)?.dir.clone()))
    }

    /// The pointer moved to `pos` while the switcher is open: the row under
    /// it lights up.
    pub fn switcher_motion(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let view = self.ui.overlays.switcher_view()?;
        let layout = self.switcher_drawn()?.clone();
        let hover = chrome::switcher_row_at(&layout, pos);
        let chip = layout
            .chips
            .iter()
            .position(|chip| chip.to_f64().contains(pos));
        let hint = chrome::switcher_hint(&view, &layout, pos);
        if let Some(switcher) = self.ui.overlays.switcher.as_mut() {
            // Rows passing under the pointer don't light up.
            let moving = switcher.scroll.moving(Instant::now());
            let hover = hover.filter(|_| !moving);
            switcher.hover = hover;
            switcher.chip_hover = chip;
            switcher.hint_hover = hint;
        }
        // A chip says what it narrows the list to, a key hint what it
        // does; Tab steps through the chips.
        if let Some(i) = chip {
            let text = match view.categories.get(i)? {
                &"All" => "Show every section".to_owned(),
                label => format!("Show only {label}"),
            };
            return Some(Tooltip::new(&text, layout.chips[i]).key("Tab"));
        }
        if let Some(i) = hint {
            let (keys, what) = view.hints.get(i)?;
            let (_, spot) = layout.hints.iter().find(|(h, _)| *h == i)?;
            return Some(Tooltip::new(&sentence(what), *spot).key(keys));
        }
        // An agent's mark says how it is doing.
        let i = hover?;
        let ItemIcon::Agent(_, status) = view.rows.get(i)?.icon else {
            return None;
        };
        let icon = chrome::switcher_icon(layout.rows[i]);
        icon.to_f64().contains(pos).then(|| {
            let text = format!("Agent {}", status_label(status));
            Tooltip::new(&text, icon)
        })
    }

    /// Bring the open switcher's items up to date.
    pub fn refresh_switcher(&mut self) {
        // What the run prompt and the picker of a model list is their own.
        if let Some(mut switcher) = self
            .ui
            .overlays
            .switcher
            .take_if(|s| !s.run && s.model_slot.is_none())
        {
            let items = self.switcher_items();
            switcher.set_items(items);
            self.ui.overlays.switcher = Some(switcher);
        }
    }

    /// A key pressed while the switcher is open (see `Switcher::key`):
    /// returns what Enter picked, and where to launch it.
    pub fn switcher_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<(Target, Place)> {
        let room = self.switcher_room();
        let switcher = self.ui.overlays.switcher.as_mut()?;
        switcher.set_room(room);
        match switcher.key(mods, sym, typed) {
            Outcome::Open => None,
            Outcome::Closed => {
                self.ui.overlays.switcher = None;
                None
            }
            Outcome::Picked(target, place) => {
                self.ui.overlays.switcher = None;
                Some((target, place))
            }
        }
    }

    /// The wheel or the touchpad moved the switcher's list.
    pub fn switcher_scroll(&mut self, motion: Motion) {
        let room = self.switcher_room();
        if let Some(switcher) = self.ui.overlays.switcher.as_mut() {
            switcher.set_room(room);
            switcher.scroll(motion, Instant::now());
        }
    }

    /// Stand the switcher's list `px` pixels down, as its scrollbar's
    /// thumb held there puts it.
    pub fn switcher_scroll_to(&mut self, px: f64) {
        let room = self.switcher_room();
        if let Some(switcher) = self.ui.overlays.switcher.as_mut() {
            switcher.set_room(room);
            switcher.stand_at(px);
        }
    }

    /// Move the switcher's list on to `now` if it moves on its own; whether it
    /// still moves (see `Scroll::moving`). Run before every frame, it also
    /// fits the list to the output as it is now, resized or not.
    pub fn switcher_scroll_tick(&mut self, now: Instant) -> bool {
        if self.ui.overlays.switcher.is_none() {
            return false;
        }
        let room = self.switcher_room();
        let Some(switcher) = self.ui.overlays.switcher.as_mut() else {
            return false;
        };
        switcher.set_room(room);
        switcher.tick(now)
    }

    /// A button pressed while the switcher is open: on a row it switches to
    /// that row's target, on a category chip it shows that category,
    /// outside the panel it closes the switcher, but on a toast presses
    /// that.
    pub fn switcher_click(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.switcher_drawn().cloned() else {
            return;
        };
        // A key hint: its key, pressed.
        if let Some(view) = self.ui.overlays.switcher_view()
            && let Some(i) = chrome::switcher_hint(&view, &layout, pos)
        {
            return self.press_hint(Overlay::Switcher, &view.hints[i].0, pos);
        }
        let Some(mut switcher) = self.ui.overlays.switcher.take() else {
            return;
        };
        if let Some(chip) = layout
            .chips
            .iter()
            .position(|chip| chip.to_f64().contains(pos))
        {
            switcher.set_category(chip);
            self.ui.overlays.switcher = Some(switcher);
            return;
        }
        match chrome::switcher_row_at(&layout, pos) {
            Some(row) => {
                if let Some(target) = switcher.row_target(row).cloned() {
                    self.switch_to(target, switcher.place);
                }
            }
            None if layout.panel.to_f64().contains(pos) => {
                self.ui.overlays.switcher = Some(switcher)
            }
            // A toast takes the click, and the switcher stays.
            None => {
                if let Some(hit) = self.toast_press(pos) {
                    self.ui.overlays.switcher = Some(switcher);
                    if let ToastHit::Action(action) = hit {
                        self.menu_action(action);
                    }
                }
            }
        }
    }

    /// Switch to `target`; an app or a command launches in `place`. It
    /// counts for the frecency.
    pub fn switch_to(&mut self, target: Target, place: Place) {
        if let Some(key) = self.frecency_key(&target) {
            self.launcher.frecency.touch(&key);
            self.launcher.frecency.save();
        }
        match target {
            Target::Workspace(w) => self.switch_workspace(w),
            Target::Tab(w, t) => {
                if let Some(ws) = self.workspaces.get_mut(w)
                    && t < ws.tabs.len()
                {
                    ws.active_tab = t;
                    self.switch_workspace(w);
                }
            }
            Target::Agent(key) => self.focus_agent(&key),
            Target::Project(id) => self.switch_project(&id),
            // What Shift+P opens: the project menu while a project is
            // shown, else the welcome screen.
            Target::Welcome if self.project.is_some() => self.open_project_menu(),
            Target::Welcome => self.open_welcome(true),
            Target::Shortcuts => self.ui.hover.help_pinned = true,
            Target::Inbox => self.open_inbox(None),
            Target::Machines => self.open_machines(None),
            Target::ConnectMachine => self.open_machine_dialog(),
            Target::PauseAgents => self.toggle_agents_paused(),
            Target::NewAgent(w, command) => {
                match free_model_pick(w, &command, &self.launcher.cli_agents) {
                    Some((of, slot)) => self.open_model_picker(of, slot),
                    None => self.new_agent(w, &command),
                }
            }
            Target::HomeDraft {
                project,
                home,
                command,
            } => self.start_home_draft(project, home, command),
            Target::TerminalReload => self.toggle_terminal_reload(),
            Target::Zoom(step) => self.step_zoom(step),
            Target::TextSize(step) => self.step_text_size(step),
            Target::RaiseInotifyLimit => self.ask_raise_inotify(),
            Target::RestartFlow => self.restart_flow(),
            Target::Tasks => self.open_tasks(0),
            Target::Phones => self.open_phones(),
            Target::AiStats => self.open_ai_stats(),
            Target::NewFeature => self.open_new_feature(None),
            Target::Features => self.open_features(),
            Target::UndoAfter(slug, step) => {
                if let Some(project) = self.project.clone() {
                    self.undo_after_ship(&project, &slug, step);
                }
            }
            Target::StageModel(pick) => match pick.of {
                ModelFor::Stage {
                    project,
                    slug,
                    stage,
                } => self.set_stage_pick(
                    &project,
                    &slug,
                    stage,
                    &pick.agent,
                    PickKind::Model,
                    pick.model,
                ),
                ModelFor::Free { workspace, command } => self.new_agent(
                    workspace,
                    &crate::feature::agents::with_model(&command, pick.model.as_deref()),
                ),
                ModelFor::StageEffort {
                    project,
                    slug,
                    stage,
                } => self.set_stage_pick(
                    &project,
                    &slug,
                    stage,
                    &pick.agent,
                    PickKind::Effort,
                    pick.model,
                ),
            },
            Target::Settings => self.open_settings(place),
            Target::ProjectFile(id) => self.open_project_file(&id),
            Target::ReloadProjects => self.reload_projects(),
            Target::ProjectSettings(id) => self.toggle_project_settings(Some(id)),
            Target::ProjectCommands(id) => {
                use crate::projects::settings_panel::{List, Place};
                self.open_project_commands(&id, None, Place::Lines(List::Checks));
            }
            Target::Folder(dir) => match self.workspaces.iter().position(|ws| ws.dir == dir) {
                Some(w) => self.switch_workspace(w),
                None => self.open_project(dir),
            },
            Target::App(command) => self.launch(&command, place),
            Target::Command(command) => {
                launch::remember(&command);
                self.launch(&command, place);
            }
            Target::RepoPage(url) => self.open_page(self.active_workspace, url),
            Target::ImportProfile(source) => self.import_profile(source),
            Target::RunCommand { project, id } => self.run_command_picked(&project, &id),
            Target::RunAll {
                project,
                start: true,
            } => self.run_start(&project, None),
            Target::RunAll {
                project,
                start: false,
            } => {
                let ask = crate::projects::run_commands::Ask::Stop { only: None };
                self.flow_runs(&project, ask);
            }
        }
    }

    /// Open the config file, made first when there is none: in the active
    /// workspace's Zed, shown, when it has one; else with `xdg-open`, in
    /// `place`.
    pub(crate) fn open_settings(&mut self, place: Place) {
        let path = crate::config::config_file();
        if let Err(err) = crate::config::ensure_file(&path) {
            let path = tilde(&path, home_dir().as_deref());
            return self.toast(format!("Can't make {path}: {err}"), Level::Error);
        }
        self.open_in_zed(&path, place, "the settings file");
    }

    /// Open gerdr's log file (see `crate::log_path`), as the settings file
    /// is opened.
    pub(crate) fn open_log(&mut self, place: Place) {
        let path = crate::log_path();
        self.open_in_zed(&path, place, "the log file");
    }

    /// Open project `id`'s file in a new Zed window, in a new tab of the
    /// active workspace: saved first (made if missing) so it shows what is
    /// on screen when the project is shown, and again once the tab is in
    /// it. Edits in it apply once reloaded.
    pub fn open_project_file(&mut self, id: &str) {
        if self.projects.project(id).is_none() {
            return;
        }
        let path = crate::projects::project_file(id);
        if self.project.as_deref() == Some(id) {
            self.record_tabs();
        }
        self.projects.save();
        if !path.exists() {
            let path = tilde(&path, home_dir().as_deref());
            return self.toast(format!("Can't make {path}"), Level::Error);
        }
        let zed = format!(
            "zed -n {}",
            desktop_files::shell_quote(&path.to_string_lossy())
        );
        self.launch(&zed, Place::Tab);
        if self.record_tabs() {
            self.projects.save();
        }
    }

    /// Open `path` in the active workspace's Zed, shown, when it has one;
    /// else with `xdg-open`, in `place`. `what` names it in a toast.
    pub(crate) fn open_in_zed(&mut self, path: &Path, place: Place, what: &str) {
        if !self.in_workspace_zed(path, what) {
            let open = format!(
                "xdg-open {}",
                desktop_files::shell_quote(&path.to_string_lossy())
            );
            self.launch(&open, place);
        }
    }

    /// Open the file a link in a markdown file or a chat points to (see
    /// `md_blocks::file_target`) at its line, in the active workspace's
    /// Zed, else in a Zed of its own in a new tab: never `xdg-open`, as
    /// the link is an agent's and could name a program. One that isn't
    /// there says so.
    pub(crate) fn open_linked_file(&mut self, (path, line): (PathBuf, Option<u32>)) {
        if !path.exists() {
            let shown = tilde(&path, home_dir().as_deref());
            return self.show_warning(format!("No file at {shown}"));
        }
        let at = match line {
            Some(n) => PathBuf::from(format!("{}:{n}", path.display())),
            None => path,
        };
        if !self.in_workspace_zed(&at, "the file") {
            let zed = format!(
                "zed -n {}",
                desktop_files::shell_quote(&at.to_string_lossy())
            );
            self.launch(&zed, Place::Tab);
        }
    }

    /// Open `path` in the active workspace's Zed, shown; false when it has
    /// none.
    fn in_workspace_zed(&mut self, path: &Path, what: &str) -> bool {
        let zed = self.workspace().and_then(|ws| {
            ws.tabs.iter().enumerate().find_map(|(t, tab)| {
                let pane = tab.panes.iter().find(|p| crate::is_zed(&p.window))?;
                Some((t, pane.window.clone(), ws.dir.clone()))
            })
        });
        let Some((t, window, dir)) = zed else {
            return false;
        };
        self.switch_tab(t);
        self.focus(Some(window));
        // `--existing`: in the Zed window used last, the one just focused.
        let mut zed = Command::new("zed");
        zed.arg("--user-data-dir")
            .arg(&self.zed_data)
            .arg("--existing")
            .arg(path);
        if self.spawn(zed, &dir, "zed").is_none() {
            self.toast(format!("Zed didn't open {what}"), Level::Error);
        }
        true
    }

    /// The switcher as the last frame drew it, while it is open.
    pub(crate) fn switcher_drawn(&self) -> Option<&chrome::SwitcherLayout> {
        let drawn = self.chrome.drawn().switcher.as_ref();
        drawn.filter(|_| self.ui.overlays.switcher.is_some())
    }

    /// How high the switcher's list may be.
    fn switcher_room(&self) -> i32 {
        chrome::switcher_room(self.content_rect())
    }

    /// The apps named in the config file, with the icons of the installed
    /// apps they start.
    fn app_items(&self) -> Vec<Item> {
        let icons = self.launcher.program_icons();
        self.launcher
            .apps
            .iter()
            .map(|app| app_item(app, &icons))
            .collect()
    }

    /// Everything to switch to: the workspaces, their tabs (of those with
    /// more than one), the agents, the other projects, the apps, zoxide's
    /// folders not open yet, then gerdr's own commands: the project menu,
    /// the shortcuts, the settings file and the project file's commands.
    /// The sections sort them.
    fn switcher_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let home = home_dir();
        for (w, (ws, (view, tabs))) in self
            .workspaces
            .iter()
            .zip(self.workspace_views())
            .enumerate()
        {
            let detail: Vec<String> = [Some(tilde(&ws.dir, home.as_deref())), view.branch]
                .into_iter()
                .flatten()
                .collect();
            let icon = match view.icon {
                Some(picture) => ItemIcon::Picture(picture),
                None => ItemIcon::Workspace(ws.kind),
            };
            items.push(Item::new(
                icon,
                ws.name.clone(),
                detail.join(" · "),
                Target::Workspace(w),
            ));
            if tabs.len() > 1 {
                for (t, tab) in tabs.into_iter().enumerate() {
                    let detail = format!("{} · tab {}", ws.name, t + 1);
                    items.push(Item::new(
                        ItemIcon::Tab,
                        tab.title,
                        detail,
                        Target::Tab(w, t),
                    ));
                }
            }
        }
        for (w, cards) in self.agent_views().into_iter().enumerate() {
            for card in cards {
                let mut detail = vec![status_label(card.status), self.workspaces[w].name.as_str()];
                detail.extend(card.title().map(str::trim).filter(|t| !t.is_empty()));
                items.push(Item::new(
                    ItemIcon::Agent(card.badge(), card.status),
                    card.label(),
                    detail.join(" · "),
                    Target::Agent(card.key.clone()),
                ));
            }
        }
        items.extend(project_items(
            &self.projects.projects,
            self.project.as_deref(),
        ));
        items.extend(self.app_items());
        let open: HashSet<&Path> = self.workspaces.iter().map(|ws| ws.dir.as_path()).collect();
        for dir in self
            .launcher
            .recent_dirs
            .iter()
            .filter(|dir| !open.contains(dir.as_path()))
        {
            let label = dir.file_name().map_or_else(
                || dir.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            items.push(Item::new(
                ItemIcon::Folder,
                label,
                tilde(dir, home.as_deref()),
                Target::Folder(dir.clone()),
            ));
        }
        items.push(self.inbox_entry());
        items.push(Item::new(
            ItemIcon::Command,
            "Shortcuts",
            "every key binding, kept on screen",
            Target::Shortcuts,
        ));
        items.push(Item::new(
            ItemIcon::Settings,
            "Settings file",
            tilde(&crate::config::config_file(), home.as_deref()),
            Target::Settings,
        ));
        // Settings' `[terminal] live_config_reload`, written there.
        items.push(if self.settings.live_config_reload {
            Item::new(
                ItemIcon::Command,
                "Turn off terminal config reload in Settings",
                "saves an inotify instance per terminal \u{b7} [terminal] live_config_reload = false",
                Target::TerminalReload,
            )
        } else {
            Item::new(
                ItemIcon::Command,
                "Turn on terminal config reload in Settings",
                "new terminals follow changes to their config \u{b7} [terminal] live_config_reload",
                Target::TerminalReload,
            )
        });
        // Settings' `[ui] zoom`, written there.
        let zoom = self.settings.zoom;
        items.push(Item::new(
            ItemIcon::Command,
            "Make everything bigger",
            format!("now {zoom}% \u{b7} panes too \u{b7} [ui] zoom"),
            Target::Zoom(ZoomStep::In),
        ));
        items.push(Item::new(
            ItemIcon::Command,
            "Make everything smaller",
            format!("now {zoom}% \u{b7} panes too \u{b7} [ui] zoom"),
            Target::Zoom(ZoomStep::Out),
        ));
        if zoom != 100 {
            items.push(Item::new(
                ItemIcon::Command,
                "Draw everything at the monitor's size",
                format!("now {zoom}%, back to 100%"),
                Target::Zoom(ZoomStep::Reset),
            ));
        }
        // Settings' `[ui] text_size`, written there.
        let px = crate::chrome::text_size();
        items.push(Item::new(
            ItemIcon::Command,
            "Bigger text",
            format!("now {px} px \u{b7} gerdr's own text \u{b7} [ui] text_size"),
            Target::TextSize(ZoomStep::In),
        ));
        items.push(Item::new(
            ItemIcon::Command,
            "Smaller text",
            format!("now {px} px \u{b7} gerdr's own text \u{b7} [ui] text_size"),
            Target::TextSize(ZoomStep::Out),
        ));
        if px != crate::chrome::DEFAULT_TEXT {
            items.push(Item::new(
                ItemIcon::Command,
                "Reset text size",
                format!("now {px} px, back to {} px", crate::chrome::DEFAULT_TEXT),
                Target::TextSize(ZoomStep::Reset),
            ));
        }
        if self.inotify.is_low() {
            items.push(Item::new(
                ItemIcon::Command,
                "Raise inotify limit…",
                "running low: Zed and terminals need them to start",
                Target::RaiseInotifyLimit,
            ));
        }
        if self.flow_is_down() {
            items.push(Item::new(
                ItemIcon::Command,
                "Restart flow daemon",
                "not running: what moves features on, also with gerdr closed",
                Target::RestartFlow,
            ));
        }
        // A shipped feature whose worktrees went is found here too.
        items.extend(self.feature_entries());
        items.extend(project_file_items(self.project.as_deref(), home.as_deref()));
        self.weighed(items)
    }

    /// Take in the folders zoxide knows, which `query_zoxide` reads off the
    /// event loop, and read them once now.
    pub fn watch_zoxide(&mut self) {
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(dirs) = event {
                state.launcher.recent_dirs = dirs;
                state.refresh_switcher();
                state.refresh_project_menu();
            }
        });
        match inserted {
            Ok(_) => {
                self.launcher.zoxide = Some(tx);
                self.launcher.query_zoxide();
            }
            Err(err) => tracing::warn!("zoxide: {err}"),
        }
    }
}

impl crate::overlay::Popup for SwitcherPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the switcher", crate::Action::Switcher, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.switcher.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.switcher_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.switcher_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.switcher_drawn().is_some_and(|layout| {
            (layout.rows.iter().chain(&layout.chips)).any(|r| r.to_f64().contains(pos))
        })
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.switcher_motion(pos)
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<Motion>) {
        if let Some(motion) = motion {
            g.switcher_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let (target, place) = g.switcher_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.switch_to(target, place)))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.ui.overlays.switcher = None;
        g.refresh_pointer_focus();
    }

    fn serial(&self, ui: &crate::ui::Ui) -> u64 {
        ui.overlays.switcher.as_ref().map_or(0, |s| s.serial)
    }

    // Held, any key but Esc and Enter repeats.
    fn repeats(&self, sym: Keysym, _took: bool) -> bool {
        !matches!(sym, Keysym::Escape | Keysym::Return | Keysym::KP_Enter)
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        let view = g.ui.overlays.switcher_view()?;
        Some(chrome::switcher_field(
            &view,
            g.switcher_drawn()?,
            g.scale(),
        ))
    }

    fn field_mut<'g>(&self, g: &'g mut crate::Gerdr) -> Option<&'g mut TextField> {
        Some(g.ui.overlays.switcher.as_mut()?.field_mut())
    }
}
