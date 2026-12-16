//! The switcher: everything gerdr can switch to (the workspaces, their tabs,
//! the coding agents, the other projects, the apps named in the config file,
//! the folders zoxide knows, and gerdr's own commands), in sections, narrowed
//! down by fuzzy search as the user types. Enter switches to the selected
//! item; a folder no workspace has yet opens as a project, an app launches
//! into a split. zoxide is optional: without it there are just no folders.
//!
//! Within a section, what was switched to often and recently comes first
//! (see `frecency`); with a query, how well it matches comes first and the
//! frecency breaks ties. The selection starts on the best match overall.
//!
//! The same panel is the run prompt: what is typed is a command to launch
//! into a split or a new tab, offered first, over the apps named in the
//! config file, the apps installed on the system and the commands typed
//! before; an app whose name starts with what is typed is selected instead.
//!
//! Alt+Enter launches the picked app or command in a new tab, wherever
//! Enter would launch it.
//!
//! A row of category chips over the list, "All" first, narrows it to one
//! section; Tab and Shift+Tab move along them. Up/Down (or Ctrl+J and
//! Ctrl+K) move the selection; Esc clears the query, then closes. The key
//! hints show in a footer.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    cmp::Reverse,
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use xkeysym::Keysym;

use crate::{
    WorkspaceKind, ZoomStep,
    agents::{AgentKey, cli::CliAgent, icons::AgentIcon, integrations},
    chrome::{self, ItemIcon, SwitcherRow, SwitcherView},
    feature::Stage,
    features::stages::{agents::ModelSlot, models::Offer},
    home_dir,
    keys::ModifiersState,
    panes::{
        app_icons::AppIcon,
        desktop as desktop_files,
        launch::{self, Place},
        profile_import,
    },
    projects::{Project, list::RowTops},
    sys::paths::tilde,
    text::fuzzy,
    ui::{
        key_table::{self, Binding, alias},
        scroll::{Bounds, Motion, Scroll},
        text_field::{Edit, TextField},
    },
};

/// What an item switches to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Workspace(usize),
    /// A tab of a workspace.
    Tab(usize, usize),
    /// An agent: herdr's in a pane, a Cursor chat.
    Agent(AgentKey),
    /// Another project, by id.
    Project(String),
    /// The project menu, to find, start or manage projects there (the
    /// welcome screen while no project is shown).
    Welcome,
    /// The key help, kept open.
    Shortcuts,
    /// The inbox panel.
    Inbox,
    /// The machines panel (see `machines_panel`).
    Machines,
    /// The dialog connecting another machine (see `machines`).
    ConnectMachine,
    /// Every agent paused, or let go on (see `agent_pause`).
    PauseAgents,
    /// An agent CLI's command, to run in a new tab of workspace `.0` (see
    /// `Gerdr::new_agent`).
    NewAgent(usize, String),
    /// An agent CLI's command, to draft a home's files (see
    /// `Gerdr::start_home_draft`).
    HomeDraft {
        project: String,
        home: std::path::PathBuf,
        command: String,
    },
    /// The config file, to edit.
    Settings,
    /// A project's file, by id, to edit in a new tab.
    ProjectFile(String),
    /// The projects file, read again after an edit.
    ReloadProjects,
    /// The shown project's checks and setup commands, in their dialog.
    ProjectCommands(String),
    /// The shown project's settings, in their panel (see `settings_panel`).
    ProjectSettings(String),
    /// A folder, opened as a project unless a workspace has it already.
    Folder(PathBuf),
    /// The command of an app named in the config file or installed, to
    /// launch.
    App(String),
    /// A command typed in the run prompt (now or before), to launch and
    /// remember.
    Command(String),
    /// The repository's page, to show in a tab of the shown workspace (see
    /// `Gerdr::open_page`).
    RepoPage(String),
    /// An app's own profile, to bring into gerdr's shared one of it.
    ImportProfile(profile_import::Source),
    /// New terminals reloading their config file, turned on or off.
    TerminalReload,
    /// Everything drawn a step bigger or smaller, or at the monitor's size.
    Zoom(ZoomStep),
    TextSize(ZoomStep),
    /// The dialog raising the inotify limit (see `sys::watch::limit`).
    RaiseInotifyLimit,
    /// Start the flow daemon again (see `Gerdr::restart_flow`).
    RestartFlow,
    /// The tasks running in the background (see `tasks`).
    Tasks,
    /// The Phone connections dialog (see `phone_devices`).
    Phones,
    /// The stats panel on the features' AI work (see `stats_panel`).
    AiStats,
    /// The new feature dialog (see `features`).
    NewFeature,
    /// The feature panel on the project's features.
    Features,
    /// What step `.1` did once the shown project's feature `.0` shipped or
    /// abandoned, undone: its workspace reopened or its worktrees brought
    /// back (see `Gerdr::undo_after_ship`).
    UndoAfter(String, crate::feature::AfterStep),
    /// A model for a feature stage's agent or a new agent, picked (see
    /// `Gerdr::open_model_picker`).
    StageModel(ModelPick),
    /// A run command of project `project` the flow daemon runs (ADR 0025),
    /// by id: started, or its console shown when it runs.
    RunCommand {
        project: String,
        id: String,
    },
    /// All of project `project`'s run commands started, or stopped.
    RunAll {
        project: String,
        start: bool,
    },
}

/// A model picked for `agent`, for what `of` says; none for what it uses on
/// its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPick {
    pub of: ModelFor,
    pub agent: String,
    pub model: Option<String>,
}

/// What a model is picked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelFor {
    /// `stage` of feature `slug`, from its next start on.
    Stage {
        project: String,
        slug: String,
        stage: Stage,
    },
    /// The agent CLI `command`, to start now in a new tab of workspace
    /// `workspace` (see `Gerdr::new_agent`).
    Free { workspace: usize, command: String },
    /// The effort of `stage` of feature `slug`, from its next start on:
    /// the pick's `model` is the effort.
    StageEffort {
        project: String,
        slug: String,
        stage: Stage,
    },
}

impl ModelPick {
    /// Whether it starts a new agent rather than set a stage's model.
    fn free(&self) -> bool {
        matches!(self.of, ModelFor::Free { .. })
    }
    /// Whether it sets a stage's effort: one of the agent's levels, none
    /// typed.
    fn effort(&self) -> bool {
        matches!(self.of, ModelFor::StageEffort { .. })
    }
}

impl Target {
    /// The section it is listed under.
    fn section(&self) -> Section {
        match self {
            Target::Workspace(_) => Section::Workspaces,
            Target::Tab(..) => Section::Tabs,
            Target::Agent(_) => Section::Agents,
            Target::Project(_) => Section::Projects,
            Target::App(_) => Section::Apps,
            Target::Folder(_) => Section::Folders,
            Target::StageModel(pick) if pick.effort() => Section::Efforts,
            Target::StageModel(_) => Section::Models,
            Target::Welcome
            | Target::Shortcuts
            | Target::Inbox
            | Target::Machines
            | Target::ConnectMachine
            | Target::PauseAgents
            | Target::NewAgent(..)
            | Target::HomeDraft { .. }
            | Target::TerminalReload
            | Target::Zoom(_)
            | Target::TextSize(_)
            | Target::RaiseInotifyLimit
            | Target::RestartFlow
            | Target::Tasks
            | Target::Phones
            | Target::AiStats
            | Target::NewFeature
            | Target::Features
            | Target::UndoAfter(..)
            | Target::Settings
            | Target::ProjectFile(_)
            | Target::ReloadProjects
            | Target::ProjectCommands(_)
            | Target::ProjectSettings(_)
            | Target::Command(_)
            | Target::RepoPage(_)
            | Target::ImportProfile(_)
            | Target::RunCommand { .. }
            | Target::RunAll { .. } => Section::Commands,
        }
    }

    /// What kind of thing it is, for the pill on its row.
    fn kind(&self) -> &'static str {
        match self {
            Target::Workspace(_) => "workspace",
            Target::Tab(..) => "tab",
            Target::Agent(_) => "agent",
            Target::Project(_) => "project",
            Target::App(_) => "app",
            Target::Folder(_) => "folder",
            Target::StageModel(pick) if pick.effort() => "effort",
            Target::StageModel(_) => "model",
            Target::Welcome
            | Target::Shortcuts
            | Target::Inbox
            | Target::Machines
            | Target::ConnectMachine
            | Target::PauseAgents
            | Target::NewAgent(..)
            | Target::HomeDraft { .. }
            | Target::TerminalReload
            | Target::Zoom(_)
            | Target::TextSize(_)
            | Target::RaiseInotifyLimit
            | Target::RestartFlow
            | Target::Tasks
            | Target::Phones
            | Target::AiStats
            | Target::NewFeature
            | Target::Features
            | Target::UndoAfter(..)
            | Target::Settings
            | Target::ProjectFile(_)
            | Target::ReloadProjects
            | Target::ProjectCommands(_)
            | Target::ProjectSettings(_)
            | Target::Command(_)
            | Target::RepoPage(_)
            | Target::ImportProfile(_)
            | Target::RunAll { .. } => "command",
            Target::RunCommand { .. } => "run",
        }
    }
}

/// The sections of the list, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// The run prompt's typed command.
    Run,
    Workspaces,
    Tabs,
    Agents,
    Projects,
    Apps,
    Folders,
    Commands,
    Models,
    Efforts,
}

impl Section {
    /// Its heading.
    pub fn label(self) -> &'static str {
        match self {
            Section::Run => "Run",
            Section::Workspaces => "Workspaces",
            Section::Tabs => "Tabs",
            Section::Agents => "Agents",
            Section::Projects => "Projects",
            Section::Apps => "Apps",
            Section::Folders => "Recent folders",
            Section::Commands => "Commands",
            Section::Models => "Models",
            Section::Efforts => "Effort",
        }
    }

    /// Its category chip's label.
    fn chip(self) -> &'static str {
        match self {
            Section::Folders => "Folders",
            section => section.label(),
        }
    }
}

/// One thing to switch to, as listed.
pub struct Item {
    pub icon: ItemIcon,
    pub label: String,
    /// More about it, shown under the label, and searched too.
    pub detail: String,
    pub section: Section,
    /// Its frecency: what orders it among the items that match alike.
    pub weight: f32,
    pub target: Target,
}

impl Item {
    /// An item in its target's section, never switched to yet.
    fn new(
        icon: ItemIcon,
        label: impl Into<String>,
        detail: impl Into<String>,
        target: Target,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            detail: detail.into(),
            section: target.section(),
            weight: 0.0,
            target,
        }
    }
}

/// An item the query matches, with the positions (in chars) of the matched
/// characters in its label and detail.
struct Match {
    item: usize,
    label: Vec<usize>,
    detail: Vec<usize>,
}

/// What a key did to the switcher.
enum Outcome {
    Open,
    Closed,
    /// Enter picked this, to launch (if it is an app or a command) in that place.
    Picked(Target, Place),
}

pub struct Switcher {
    /// Tells it from the switchers opened before and after, for what comes
    /// back for it later (a paste).
    pub serial: u64,
    /// The run prompt: the first item is the query, as a command.
    run: bool,
    /// Where Enter launches an app or a command.
    place: Place,
    query: TextField,
    items: Vec<Item>,
    /// The items `query` matches, best first.
    matches: Vec<Match>,
    /// The selected match.
    selected: usize,
    /// Where the list stands, in matches.
    scroll: Scroll,
    /// Where the matches' rows go down the list.
    places: RowTops,
    /// How high the list may be, in logical pixels (see
    /// `chrome::switcher_room`).
    room: i32,
    /// The shown row the pointer is over.
    hover: Option<usize>,
    /// The sections the items span, but the typed command's: a category
    /// chip each.
    categories: Vec<Section>,
    /// The category the list is narrowed to; all of them when `None`.
    category: Option<Section>,
    /// The category chip the pointer is over, by index among the chips.
    chip_hover: Option<usize>,
    /// The key hint under the pointer, by index into `hints()`.
    hint_hover: Option<usize>,
    /// The installed apps' icons by program, for the typed command.
    icons: HashMap<String, AppIcon>,
    /// Picking a model: what a pick is for, its model left out. The first
    /// item is the query, as a model no row offers.
    model_slot: Option<ModelPick>,
    /// What the query field says while empty, picking a model.
    model_hint: &'static str,
}

/// What a key of the launcher does (see `KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    /// Open or run the selected row: where its place says, else where the
    /// launcher puts it.
    Pick(Option<Place>),
    /// The next category chip, or the one before.
    Category(isize),
    Esc,
}

/// What the keys read of the launcher now.
struct KeyCtx {
    /// It opens in a split, so Alt+Enter has a new tab to offer.
    split: bool,
    /// It shows category chips.
    chips: bool,
}

/// The launcher's keys, in the footer's order: the handler and the footer
/// read them. Moving the selection stays `Switcher::key`'s.
const KEYS: &[Binding<KeyCtx, Key>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Pick(None)),
        footer: true,
        f1: "Open the selected row",
    },
    // Hinted where it differs from Enter.
    Binding {
        chord: "Alt+Enter",
        does: |c| c.split.then_some(Key::Pick(Some(Place::Tab))),
        footer: true,
        f1: "Open it in a new tab",
    },
    Binding {
        chord: "Alt+Enter",
        does: |_| Some(Key::Pick(Some(Place::Tab))),
        footer: false,
        f1: "",
    },
    // Tab and Shift+Tab go along the category chips, both ways.
    Binding {
        chord: "Tab",
        does: |c| c.chips.then_some(Key::Category(1)),
        footer: true,
        f1: "The next category, or the one before",
    },
    Binding {
        chord: "Shift+Tab",
        does: |c| c.chips.then_some(Key::Category(-1)),
        footer: false,
        f1: "The next category, or the one before",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Clear the query, then close",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Esc)),
    alias("Ctrl+Esc", |_| Some(Key::Esc)),
    alias("Alt+Esc", |_| Some(Key::Esc)),
    alias("Shift+Enter", |_| Some(Key::Pick(None))),
    alias("Ctrl+Enter", |_| Some(Key::Pick(None))),
    alias("Alt+Shift+Enter", |_| Some(Key::Pick(Some(Place::Tab)))),
    alias("Ctrl+Alt+Enter", |_| Some(Key::Pick(Some(Place::Tab)))),
    alias("Ctrl+Tab", |c| c.chips.then_some(Key::Category(1))),
    alias("Alt+Tab", |c| c.chips.then_some(Key::Category(1))),
    alias("Ctrl+Shift+Tab", |c| c.chips.then_some(Key::Category(-1))),
    alias("Alt+Shift+Tab", |c| c.chips.then_some(Key::Category(-1))),
];

impl Switcher {
    /// Stop the list flung; whether it was.
    pub fn stop_fling(&mut self) -> bool {
        self.scroll.stop_fling()
    }

    pub(crate) fn new(items: Vec<Item>, run: bool, place: Place) -> Self {
        static OPENED: AtomicU64 = AtomicU64::new(0);
        let mut switcher = Self {
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
            run,
            place,
            query: TextField::default(),
            items: Vec::new(),
            matches: Vec::new(),
            selected: 0,
            scroll: Scroll::default(),
            places: RowTops::default(),
            room: i32::MAX,
            hover: None,
            categories: Vec::new(),
            category: None,
            chip_hover: None,
            hint_hover: None,
            icons: HashMap::new(),
            model_slot: None,
            model_hint: "",
        };
        switcher.set_items(items);
        switcher
    }

    /// Replace the items, keeping the query, and the selection on the same
    /// target if it is still there.
    fn set_items(&mut self, mut items: Vec<Item>) {
        let picked = self.picked().cloned();
        if self.run {
            // The typed command's place; `refilter` fills it in.
            items.insert(0, typed_command("", &self.icons, self.place));
        }
        if let Some(slot) = &self.model_slot {
            items.insert(0, typed_model(slot, ""));
        }
        let mut categories: Vec<Section> = items
            .iter()
            .map(|item| item.section)
            .filter(|section| *section != Section::Run)
            .collect();
        categories.sort();
        categories.dedup();
        if self.category.is_some_and(|c| !categories.contains(&c)) {
            self.category = None;
        }
        self.categories = categories;
        self.items = items;
        self.refilter();
        if let Some(i) = picked.and_then(|target| {
            self.matches
                .iter()
                .position(|m| self.items[m.item].target == target)
        }) {
            self.selected = i;
        }
        self.reveal();
    }

    /// Whether `section` is in the category shown; the typed command's
    /// always is.
    fn shows(&self, section: Section) -> bool {
        section == Section::Run || self.category.is_none_or(|c| c == section)
    }

    /// Match the items in the category against the query again, in their
    /// sections, and select the best match. In the run prompt, the typed
    /// command goes first and is selected, unless the best match is an app
    /// or a project file command whose name starts with it.
    fn refilter(&mut self) {
        let command = self.query.trim().to_owned();
        if self.run {
            self.items[0] = typed_command(&command, &self.icons, self.place);
        }
        if let Some(slot) = &self.model_slot {
            self.items[0] = typed_model(slot, &command);
        }
        let typed = self.run.then(|| self.items[0].target.clone());
        let candidates = self
            .items
            .iter()
            .enumerate()
            .skip(usize::from(self.run || self.model_slot.is_some()))
            .filter(|(_, item)| self.shows(item.section))
            // The typed command, run before, is listed once: first.
            .filter(|(_, item)| Some(&item.target) != typed.as_ref());
        let ranked = fuzzy::rank(
            &self.query,
            candidates,
            |(_, item)| format!("{} {}", item.label, item.detail),
            |(_, item)| item.weight,
        );
        let best = ranked.first().map(|r| r.item.0);
        let mut found: Vec<Match> = ranked
            .into_iter()
            .map(|r| {
                let (i, item) = r.item;
                let n = item.label.chars().count();
                let (label, detail): (Vec<_>, Vec<_>) = r.hits.into_iter().partition(|h| *h < n);
                // The query has no whitespace, so nothing lands on the space between.
                let detail = detail.into_iter().map(|h| h - n - 1).collect();
                Match {
                    item: i,
                    label,
                    detail,
                }
            })
            .collect();
        // A stable sort: within a section the ranking stays.
        found.sort_by_key(|m| self.items[m.item].section);
        let at = |found: &[Match], item: usize| found.iter().position(|m| m.item == item);
        let named = |item: usize| {
            let item = &self.items[item];
            matches!(
                item.target,
                Target::App(_)
                    | Target::ProjectFile(_)
                    | Target::ReloadProjects
                    | Target::ProjectCommands(_)
                    | Target::ProjectSettings(_)
            ) && item
                .label
                .to_lowercase()
                .starts_with(&command.to_lowercase())
        };
        let mut selected = 0;
        if self.run && !command.is_empty() {
            found.insert(
                0,
                Match {
                    item: 0,
                    label: Vec::new(),
                    detail: Vec::new(),
                },
            );
            if let Some(best) = best.filter(|best| named(*best)) {
                selected = at(&found, best).unwrap_or(0);
            }
        } else if !command.is_empty()
            && let Some(best) = best
        {
            selected = at(&found, best).unwrap_or(0);
        }
        // A model no row offers goes last, chosen only when nothing matches.
        let typed_too = (self.model_slot.as_ref()).is_some_and(|p| !p.effort());
        if typed_too && !command.is_empty() {
            let typed = &self.items[0].target;
            if !self.items[1..].iter().any(|item| item.target == *typed) {
                found.push(Match {
                    item: 0,
                    label: Vec::new(),
                    detail: Vec::new(),
                });
                if best.is_none() {
                    selected = found.len() - 1;
                }
            }
        }
        let sections: Vec<Section> = found.iter().map(|m| self.items[m.item].section).collect();
        self.places = chrome::switcher_places(
            (0..sections.len()).map(|i| i == 0 || sections[i - 1] != sections[i]),
        );
        self.matches = found;
        self.selected = selected;
        self.scroll = Scroll::default();
        self.reveal();
    }

    /// Its text field: the query.
    pub fn field_mut(&mut self) -> &mut TextField {
        &mut self.query
    }

    /// Whether there are category chips: with more than one category.
    fn chips(&self) -> bool {
        self.categories.len() > 1
    }

    /// Show category chip `chip` (0 for all of them), keeping the query.
    fn set_category(&mut self, chip: usize) {
        let category = chip
            .checked_sub(1)
            .and_then(|i| self.categories.get(i).copied());
        if category != self.category {
            self.category = category;
            self.refilter();
        }
    }

    /// Move along the category chips by `by`, wrapping around.
    fn step_category(&mut self, by: isize) {
        let n = self.categories.len() as isize + 1;
        let at = self
            .category
            .and_then(|c| self.categories.iter().position(|s| *s == c))
            .map_or(0, |i| i as isize + 1);
        self.set_category((at + by).rem_euclid(n) as usize);
    }

    /// Select the row of `target`, if one matches.
    fn select(&mut self, target: &Target) {
        let at = (self.matches.iter()).position(|m| self.items[m.item].target == *target);
        if let Some(i) = at {
            self.selected = i;
            self.reveal();
        }
    }

    fn picked(&self) -> Option<&Target> {
        self.matches
            .get(self.selected)
            .map(|m| &self.items[m.item].target)
    }

    /// Handle a key: `sym` is the key's own symbol, `typed` the one with
    /// Shift and the layout applied.
    fn key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Outcome {
        // The query takes the keys that edit it first.
        match self.query.key(mods, sym, typed) {
            Edit::Changed => {
                self.refilter();
                return Outcome::Open;
            }
            Edit::Moved => return Outcome::Open,
            Edit::Ignored => {}
        }
        let ctrl = mods.ctrl;
        let page = self.shown().map_or(1, |(first, last)| last - first + 1) as isize;
        match key_table::press(KEYS, &self.key_ctx(), mods, sym) {
            // Esc clears the query first, then closes.
            Some(Key::Esc) if !self.query.is_empty() => {
                self.query.clear();
                self.refilter();
                return Outcome::Open;
            }
            Some(Key::Esc) => return Outcome::Closed,
            Some(Key::Pick(place)) => {
                if let Some(target) = self.picked() {
                    return Outcome::Picked(target.clone(), place.unwrap_or(self.place));
                }
                return Outcome::Open;
            }
            Some(Key::Category(by)) => {
                self.step_category(by);
                return Outcome::Open;
            }
            None => {}
        }
        match sym {
            Keysym::Up | Keysym::KP_Up => self.step(-1),
            Keysym::Down | Keysym::KP_Down => self.step(1),
            Keysym::k if ctrl => self.step(-1),
            Keysym::j if ctrl => self.step(1),
            Keysym::Page_Up | Keysym::KP_Page_Up => self.step(-page),
            Keysym::Page_Down | Keysym::KP_Page_Down => self.step(page),
            _ => {}
        }
        Outcome::Open
    }

    /// Move the selection `by` matches, scrolling to keep it shown.
    fn step(&mut self, by: isize) {
        let last = self.matches.len().saturating_sub(1) as isize;
        self.selected = (self.selected as isize + by).clamp(0, last) as usize;
        self.reveal();
    }

    /// How high the list is: as its rows, `room` at most.
    fn list_height(&self) -> f64 {
        self.places.end().min(self.room as f64)
    }

    fn bounds(&self) -> Bounds {
        self.places.bounds(&self.scroll, self.list_height())
    }

    /// Let the list be `room` high at most, keeping the selection shown.
    fn set_room(&mut self, room: i32) {
        if room != self.room {
            self.room = room;
            self.reveal();
        }
    }

    /// Scroll the list as little as shows the selection whole, at once.
    fn reveal(&mut self) {
        if self.matches.is_empty() {
            return;
        }
        let span = chrome::switcher_row_span(&self.places, self.selected);
        let to = self
            .places
            .reveal(self.scroll.pos(), span, self.list_height());
        if to != self.scroll.pos() {
            self.scroll.jump(to);
        }
    }

    /// The first and last matches shown whole, if any are.
    fn shown(&self) -> Option<(usize, usize)> {
        let (pos, h) = (self.scroll.pos(), self.list_height());
        let bottom = self.places.px(pos) + h;
        let mut whole = (self.scroll.first()..self.matches.len())
            .take_while(|&i| self.places.top(i) < bottom)
            .filter(|&i| {
                let span = chrome::switcher_row_span(&self.places, i);
                self.places.shows(pos, span, h)
            });
        let first = whole.next()?;
        Some((first, whole.last().unwrap_or(first)))
    }

    /// Move the selection as little as keeps it shown whole: scrolling the
    /// list drags it along.
    fn drag(&mut self) {
        if let Some((first, last)) = self.shown() {
            self.selected = self.selected.clamp(first, last);
        }
    }

    /// The wheel or the touchpad moved the list at `now`. Nothing is
    /// under the pointer while it moves.
    fn scroll(&mut self, motion: Motion, now: Instant) {
        self.scroll.apply(motion, now, self.bounds());
        self.drag();
        if self.scroll.moving(now) {
            self.hover = None;
        }
    }

    /// Stand the list `px` pixels down, as its scrollbar's thumb held
    /// there puts it, the selection dragged along.
    fn stand_at(&mut self, px: f64) {
        let max = self.bounds().max.max(0.0);
        self.scroll.jump(self.places.pos(px).clamp(0.0, max));
        self.drag();
    }

    /// Move the list on to `now`; whether it still moves.
    fn tick(&mut self, now: Instant) -> bool {
        let moving = self.scroll.tick(now, self.bounds());
        self.drag();
        if moving {
            self.hover = None;
        }
        moving
    }

    /// The rows in view, from the first one shown at least in part down
    /// past the list's bottom.
    fn view(&self) -> SwitcherView {
        let first = self.scroll.first().min(self.matches.len());
        let top = self.places.top(first);
        let part = self.places.px(self.scroll.pos()) - top - self.scroll.overscroll();
        let reach = self.list_height() + part.max(0.0);
        let mut last: Option<Section> = None;
        let rows: Vec<SwitcherRow> = self.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(k, _)| self.places.top(first + k) - top < reach)
            .map(|(_, m)| {
                let item = &self.items[m.item];
                // A heading over the first row shown and wherever the
                // section changes.
                let section = (last != Some(item.section)).then(|| item.section.label());
                last = Some(item.section);
                SwitcherRow {
                    icon: item.icon.clone(),
                    label: item.label.clone(),
                    detail: item.detail.clone(),
                    kind: item.target.kind(),
                    section,
                    label_hits: m.label.clone(),
                    detail_hits: m.detail.clone(),
                }
            })
            .collect();
        let selected = self.selected.checked_sub(first).filter(|i| *i < rows.len());
        let hover = self.hover.filter(|h| *h < rows.len());
        let hint = match (self.run, self.place) {
            _ if self.model_slot.is_some() => self.model_hint,
            (true, Place::Split) => "Command to run in a split…",
            (true, Place::Tab) => "Command to run in a new tab…",
            (false, _) => "Go to a workspace, tab, agent, project, app, folder or command…",
        };
        let categories: Vec<&'static str> = if self.chips() {
            std::iter::once("All")
                .chain(self.categories.iter().map(|c| c.chip()))
                .collect()
        } else {
            Vec::new()
        };
        let category = self
            .category
            .and_then(|c| self.categories.iter().position(|s| *s == c))
            .map_or(0, |i| i + 1);
        let hints = self.hints();
        SwitcherView {
            query: self.query.line(),
            hint,
            category_hover: self.chip_hover.filter(|h| *h < categories.len()),
            categories,
            category,
            rows,
            selected,
            hover,
            hint_hover: self.hint_hover.filter(|h| *h < hints.len()),
            hints,
            part,
            bar: (self.places.end() > self.list_height()).then(|| chrome::ListBar {
                down: self.places.px(self.scroll.pos()),
                total: self.places.end(),
            }),
        }
    }

    /// What the keys read of it now.
    fn key_ctx(&self) -> KeyCtx {
        KeyCtx {
            split: self.place == Place::Split,
            chips: self.chips(),
        }
    }

    /// The footer's key hints: at most `chrome::SWITCHER_HINTS`.
    fn hints(&self) -> Vec<(String, String)> {
        let label = |key: &Key| {
            match key {
                Key::Pick(Some(_)) => "in a new tab",
                Key::Pick(None) if self.run => "run",
                Key::Pick(None) if self.model_slot.as_ref().is_some_and(ModelPick::free) => "start",
                Key::Pick(None) if self.model_slot.is_some() => "pick",
                Key::Pick(None) => "open",
                Key::Category(_) => "category",
                Key::Esc if self.query.is_empty() => "close",
                Key::Esc => "clear",
            }
            .to_owned()
        };
        (key_table::hints(KEYS, &self.key_ctx(), label).into_iter())
            .map(|(keys, what)| (keys.to_owned(), what))
            .collect()
    }

    /// The target of shown row `row`.
    fn row_target(&self, row: usize) -> Option<&Target> {
        let m = self.matches.get(self.scroll.first() + row)?;
        Some(&self.items[m.item].target)
    }
}

fn app_item(app: &launch::App, icons: &HashMap<String, AppIcon>) -> Item {
    let icon = app
        .icon
        .clone()
        .map_or_else(|| command_icon(&app.command, icons), ItemIcon::Picture);
    Item::new(
        icon,
        app.name.clone(),
        app.detail.clone(),
        Target::App(app.command.clone()),
    )
}

/// The icon of the installed app `command` starts, if any.
fn command_icon(command: &str, icons: &HashMap<String, AppIcon>) -> ItemIcon {
    launch::program_name(command)
        .and_then(|program| icons.get(&program).cloned())
        .map_or(ItemIcon::App, ItemIcon::Picture)
}

/// The item of a model typed into the picker of a model.
fn typed_model(slot: &ModelPick, typed: &str) -> Item {
    Item::new(
        ItemIcon::Command,
        format!("Use \u{201c}{typed}\u{201d}"),
        "a model not listed, by its full name or id",
        Target::StageModel(ModelPick {
            model: Some(typed.to_owned()),
            ..slot.clone()
        }),
    )
}

/// The rows of the picker of `slot`'s model for `pick`: the agent's own
/// choice, then what it offers (of `listed`, those its CLI or app listed),
/// and the model picked now if it offers none such.
fn model_rows(slot: &ModelSlot, pick: &ModelPick, listed: &[Offer]) -> Vec<Item> {
    let agent = integrations::by_command(&slot.base);
    let mut offers = agent.offers(listed);
    if let Some(id) = &slot.picked
        && !offers.iter().any(|o| o.id == *id)
    {
        offers.push(Offer {
            id: id.clone(),
            name: id.clone(),
        });
    }
    let icon = AgentIcon::from_agent(&slot.agent)
        .picture()
        .map_or(ItemIcon::Command, |picture| {
            ItemIcon::Picture(picture.clone())
        });
    let row = |label: String, detail: String, model: Option<String>| {
        // A new agent has no model picked before.
        let now = model == slot.picked && !pick.free();
        let detail = match now {
            true => format!("{detail} \u{b7} picked"),
            false => detail,
        };
        Item::new(
            icon.clone(),
            label,
            detail,
            Target::StageModel(ModelPick {
                model,
                ..pick.clone()
            }),
        )
    };
    let own = format!("{}'s own choice", slot.agent);
    let mut items = vec![row("Default".to_owned(), own, None)];
    items.extend((offers.into_iter()).map(|o| row(o.name, o.id.clone(), Some(o.id))));
    items
}

/// The rows of the picker of `slot`'s effort for `pick`: the agent's own
/// choice, then its `levels`, in their order.
fn effort_rows(slot: &ModelSlot, pick: &ModelPick, levels: &[&str]) -> Vec<Item> {
    let icon = AgentIcon::from_agent(&slot.agent)
        .picture()
        .map_or(ItemIcon::Command, |picture| {
            ItemIcon::Picture(picture.clone())
        });
    let own = format!("{}'s own choice", slot.agent);
    let levels = levels
        .iter()
        .map(|l| (l.to_string(), String::new(), Some(l.to_string())));
    let rows = std::iter::once(("Default".to_owned(), own, None)).chain(levels);
    rows.map(|(label, detail, effort)| {
        let detail = match (effort == slot.picked, detail.is_empty()) {
            (true, true) => "picked".to_owned(),
            (true, false) => format!("{detail} \u{b7} picked"),
            (false, _) => detail,
        };
        Item::new(
            icon.clone(),
            label,
            detail,
            Target::StageModel(ModelPick {
                model: effort,
                ..pick.clone()
            }),
        )
    })
    .collect()
}

/// The picker of a model for starting the agent CLI `command` in workspace
/// `w`, named as `agents` name it; none for a CLI gerdr can't tell a model,
/// which starts at once.
fn free_model_pick(w: usize, command: &str, agents: &[CliAgent]) -> Option<(ModelFor, ModelSlot)> {
    if !integrations::by_command(command).takes_model() {
        return None;
    }
    let agent = agents.iter().find(|a| a.command == command)?;
    let slot = ModelSlot {
        agent: agent.name.clone(),
        base: command.to_owned(),
        picked: None,
    };
    let of = ModelFor::Free {
        workspace: w,
        command: command.to_owned(),
    };
    Some((of, slot))
}

/// The run prompt's item for the typed `command`, to run in `place`: an
/// address, even without `https://`, opens as a web page.
fn typed_command(command: &str, icons: &HashMap<String, AppIcon>, place: Place) -> Item {
    let url = desktop_files::as_url(command);
    let detail = match (place, url.is_some()) {
        (Place::Split, false) => "run in a split",
        (Place::Tab, false) => "run in a new tab",
        (Place::Split, true) => "open in a split",
        (Place::Tab, true) => "open in a new tab",
    };
    let target = url.unwrap_or_else(|| command.to_owned());
    let mut item = Item::new(
        command_icon(command, icons),
        command,
        detail,
        Target::Command(target),
    );
    item.section = Section::Run;
    item
}

/// The frecency key of `target`, given the folder of the workspace it
/// names; none for what is always listed last.
fn frecency_key(
    target: &Target,
    workspace_dir: impl Fn(usize) -> Option<PathBuf>,
) -> Option<String> {
    Some(match target {
        Target::Workspace(w) => format!("workspace:{}", workspace_dir(*w)?.display()),
        Target::Tab(w, t) => format!("tab:{}:{t}", workspace_dir(*w)?.display()),
        Target::Agent(key) => format!("agent:{key}"),
        Target::NewAgent(_, command) | Target::HomeDraft { command, .. } => {
            format!("agent-cli:{command}")
        }
        Target::StageModel(
            pick @ ModelPick {
                of: ModelFor::StageEffort { .. },
                ..
            },
        ) => {
            format!("effort:{}:{}", pick.agent, pick.model.as_ref()?)
        }
        Target::StageModel(pick) => format!("model:{}:{}", pick.agent, pick.model.as_ref()?),
        Target::Project(id) => format!("project:{id}"),
        Target::RunCommand { project, id } => format!("run:{project}:{id}"),
        Target::Folder(dir) => format!("folder:{}", dir.display()),
        Target::App(command) | Target::Command(command) | Target::RepoPage(command) => {
            format!("app:{command}")
        }
        Target::Welcome
        | Target::Shortcuts
        | Target::Inbox
        | Target::Machines
        | Target::ConnectMachine
        | Target::PauseAgents
        | Target::Settings
        | Target::ProjectFile(_)
        | Target::ReloadProjects
        | Target::ProjectCommands(_)
        | Target::ProjectSettings(_)
        | Target::TerminalReload
        | Target::Zoom(_)
        | Target::TextSize(_)
        | Target::RaiseInotifyLimit
        | Target::RestartFlow
        | Target::Tasks
        | Target::Phones
        | Target::AiStats
        | Target::NewFeature
        | Target::Features
        | Target::UndoAfter(..)
        | Target::ImportProfile(_)
        | Target::RunAll { .. } => return None,
    })
}

/// The run prompt's rows of project `project`'s run commands, as the flow
/// daemon tells how they stand (`runs_standing`): one each, then a row to
/// start those Start would, and one to stop those running.
pub(crate) fn run_rows(project: &str, standing: &serde_json::Value) -> Vec<Item> {
    let all = standing["commands"].as_array().cloned().unwrap_or_default();
    let state = |c: &serde_json::Value| c["state"].as_str().unwrap_or_default().to_owned();
    let up = |c: &serde_json::Value| matches!(&*state(c), "running" | "starting");
    let mut items: Vec<Item> = (all.iter())
        .map(|c| {
            let said = match &*state(c) {
                "running" => "running".to_owned(),
                "starting" => "starting".to_owned(),
                "elsewhere" => "running in a terminal".to_owned(),
                "ended" => format!("ended with code {}", c["code"]),
                "stopped" => "stopped".to_owned(),
                _ => "not started".to_owned(),
            };
            let detail = format!("{} · {said}", c["repo"].as_str().unwrap_or_default());
            let target = Target::RunCommand {
                project: project.to_owned(),
                id: c["id"].as_str().unwrap_or_default().to_owned(),
            };
            let command = c["command"].as_str().unwrap_or_default();
            Item::new(ItemIcon::Command, command, detail, target)
        })
        .collect();
    let startable = |c: &&serde_json::Value| c["on"] == true && !up(c) && state(c) != "elsewhere";
    if all.iter().any(|c| startable(&c)) {
        items.push(Item::new(
            ItemIcon::Command,
            "Start all run commands",
            "those not turned off with #, in the Run workspace",
            Target::RunAll {
                project: project.to_owned(),
                start: true,
            },
        ));
    }
    if all.iter().any(up) {
        items.push(Item::new(
            ItemIcon::Command,
            "Stop all run commands",
            "Ctrl+C in each console",
            Target::RunAll {
                project: project.to_owned(),
                start: false,
            },
        ));
    }
    items
}

/// The icon of `agent`'s row.
fn agent_icon(agent: &crate::agents::cli::CliAgent) -> ItemIcon {
    (agent.icon.picture()).map_or(ItemIcon::Command, |picture| {
        ItemIcon::Picture(picture.clone())
    })
}

/// `what` a key hint does, as a tooltip says it: with a capital.
fn sentence(what: &str) -> String {
    let mut chars = what.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The other projects than `current`, the most recently used first, and a
/// row for the project menu (the welcome screen while no project is shown).
fn project_items(projects: &[Project], current: Option<&str>) -> Vec<Item> {
    let mut others: Vec<&Project> = projects
        .iter()
        .filter(|project| Some(project.id.as_str()) != current)
        .collect();
    others.sort_by_key(|project| Reverse(project.last_used));
    let mut items: Vec<Item> = others
        .into_iter()
        .map(|project| {
            let n = project
                .workspaces
                .iter()
                .filter(|r| !r.is_place_only())
                .count();
            let plural = if n == 1 { "" } else { "s" };
            Item::new(
                ItemIcon::Workspace(WorkspaceKind::Project),
                project.name.clone(),
                format!("project · {n} workspace{plural}"),
                Target::Project(project.id.clone()),
            )
        })
        .collect();
    items.push(Item::new(
        ItemIcon::Folder,
        "Projects…",
        "find, create, manage",
        Target::Welcome,
    ));
    items
}

/// The rows for the shown project's file (none while no project is shown),
/// to edit, and for reading the project files again after an edit.
fn project_file_items(current: Option<&str>, home: Option<&Path>) -> Vec<Item> {
    let mut items: Vec<Item> = current
        .map(|id| {
            Item::new(
                ItemIcon::Settings,
                "Project file",
                tilde(&crate::projects::project_file(id), home),
                Target::ProjectFile(id.to_owned()),
            )
        })
        .into_iter()
        .collect();
    items.push(Item::new(
        ItemIcon::Command,
        "Reload project file",
        "apply what was edited in it",
        Target::ReloadProjects,
    ));
    items.extend(current.map(|id| {
        Item::new(
            ItemIcon::Command,
            "Project settings",
            "agents, commands, flow and sandbox",
            Target::ProjectSettings(id.to_owned()),
        )
    }));
    items.extend(current.map(|id| {
        Item::new(
            ItemIcon::Command,
            "Project commands\u{2026}",
            "what Verify checks, what sets up a worktree",
            Target::ProjectCommands(id.to_owned()),
        )
    }));
    items
}

impl crate::state::Launcher {
    /// The installed apps' icons, by the program each starts.
    fn program_icons(&self) -> HashMap<String, AppIcon> {
        let mut icons = HashMap::new();
        for app in &self.installed {
            if let (Some(icon), Some(program)) = (&app.icon, launch::program_name(&app.command)) {
                icons.entry(program).or_insert_with(|| icon.clone());
            }
        }
        icons
    }
    /// Read zoxide's folders again, off the event loop, into `recent_dirs`.
    pub fn query_zoxide(&self) {
        let Some(tx) = self.zoxide.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let _ = tx.send(zoxide_dirs());
        });
    }
}

impl crate::state::Overlays {
    /// Whether the picker of a stage's model is open.
    pub(crate) fn model_picker_open(&self) -> bool {
        (self.switcher.as_ref()).is_some_and(|s| s.model_slot.is_some())
    }
    /// The switcher's rows, while it is open.
    pub fn switcher_view(&self) -> Option<SwitcherView> {
        Some(self.switcher.as_ref()?.view())
    }
}

/// The folders zoxide knows that still exist, the highest ranked first;
/// none without zoxide.
fn zoxide_dirs() -> Vec<PathBuf> {
    let out = Command::new("zoxide")
        .args(["query", "--list"])
        // zoxide leaves out the folder it runs in; "/" is no loss.
        .current_dir("/")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(out) if out.status.success() => out
            .stdout
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(crate::sys::fs::path_from_bytes)
            .collect(),
        Ok(_) => Vec::new(),
        Err(err) => {
            tracing::debug!("zoxide: {err}");
            Vec::new()
        }
    }
}

/// Tell zoxide gerdr opened `dir`, so it ranks higher, here and in the shell.
pub fn remember(dir: &Path) {
    let mut cmd = Command::new("zoxide");
    cmd.arg("add")
        .arg("--")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Waited for on a thread, so it doesn't linger as a zombie.
    std::thread::spawn(move || {
        let _ = cmd.status();
    });
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct SwitcherPopup;

#[cfg(test)]
mod tests {
    #[test]
    fn the_run_prompt_offers_to_start_only_what_start_would() {
        let standing = |states: &[(&str, bool)]| {
            let commands: Vec<_> = (states.iter().enumerate())
                .map(|(n, (state, on))| {
                    serde_json::json!({"id": n.to_string(), "repo": "api", "command": "make",
                        "on": on, "state": state, "code": 2})
                })
                .collect();
            serde_json::json!({ "commands": commands })
        };
        let labels = |v| -> Vec<String> {
            let rows = run_rows("p", &v);
            rows.iter()
                .map(|i| format!("{} {}", i.label, i.detail))
                .collect()
        };
        assert_eq!(
            labels(standing(&[("running", true), ("ended", true)])),
            [
                "make api · running",
                "make api · ended with code 2",
                "Start all run commands those not turned off with #, in the Run workspace",
                "Stop all run commands Ctrl+C in each console",
            ]
        );
        // Typed by hand, or turned off: Start all would start none.
        assert_eq!(
            labels(standing(&[("elsewhere", true), ("idle", false)])),
            ["make api · running in a terminal", "make api · not started"]
        );
    }

    use super::*;

    #[test]
    fn closed_overlays_show_no_switcher_and_no_model_picker() {
        let overlays = crate::state::Overlays::default();
        assert!(!overlays.model_picker_open());
        assert!(overlays.switcher_view().is_none());
        let launcher = crate::state::Launcher::default();
        assert!(launcher.program_icons().is_empty());
        // Without a sender, zoxide isn't asked.
        launcher.query_zoxide();
    }

    #[test]
    fn the_key_table_agrees_with_itself() {
        let ctxs = [(false, false), (false, true), (true, false), (true, true)];
        key_table::check(KEYS, &ctxs.map(|(split, chips)| KeyCtx { split, chips }));
    }
    use std::time::Duration;

    /// How high a list of `rows` rows under one heading is.
    fn room(rows: usize) -> i32 {
        chrome::switcher_places((0..rows).map(|i| i == 0)).end() as i32
    }

    /// Move the list by `motion`, then let it come to rest, a frame at a
    /// time.
    fn settle(switcher: &mut Switcher, motion: Motion) {
        let mut now = Instant::now();
        switcher.scroll(motion, now);
        for _ in 0..250 {
            now += Duration::from_millis(8);
            switcher.tick(now);
        }
    }

    fn item(label: &str, detail: &str, w: usize) -> Item {
        Item::new(ItemIcon::Tab, label, detail, Target::Workspace(w))
    }

    fn type_in(switcher: &mut Switcher, text: &str) {
        for c in text.chars() {
            let sym = Keysym::from_char(c);
            switcher.key(&ModifiersState::default(), sym, sym);
        }
    }

    fn labels(switcher: &Switcher) -> Vec<String> {
        switcher
            .view()
            .rows
            .into_iter()
            .map(|row| row.label)
            .collect()
    }

    #[test]
    fn narrows_and_ranks() {
        let mut switcher = Switcher::new(
            vec![
                item("services-api", "~/work", 0),
                item("gerdr", "~/Personal", 1),
                item("zsh", "gerdr · tab 2", 2),
            ],
            false,
            Place::Split,
        );
        assert_eq!(labels(&switcher), ["services-api", "gerdr", "zsh"]);
        type_in(&mut switcher, "gerdr");
        assert_eq!(labels(&switcher), ["gerdr", "zsh"]);
        let view = switcher.view();
        assert_eq!(view.rows[0].label_hits, [0, 1, 2, 3, 4]);
        assert_eq!(view.rows[1].detail_hits, [0, 1, 2, 3, 4]);
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        switcher.key(&ctrl, Keysym::u, Keysym::u);
        assert_eq!(labels(&switcher).len(), 3);
    }

    #[test]
    fn sections_group_the_rows_under_headings() {
        let mut switcher = Switcher::new(
            vec![
                Item::new(ItemIcon::App, "firefox", "", Target::App("firefox".into())),
                item("gerdr", "~/Personal/gerdr", 0),
                Item::new(ItemIcon::Folder, "herdr", "", Target::Folder("/h".into())),
                Item::new(ItemIcon::Command, "Shortcuts", "", Target::Shortcuts),
                item("aft", "~/Work/aft", 1),
                Item::new(ItemIcon::Folder, "Projects…", "", Target::Welcome),
            ],
            false,
            Place::Split,
        );
        let headed = |switcher: &Switcher| -> Vec<(String, &'static str, Option<&'static str>)> {
            switcher
                .view()
                .rows
                .into_iter()
                .map(|row| (row.label, row.kind, row.section))
                .collect()
        };
        assert_eq!(
            headed(&switcher),
            [
                ("gerdr".to_string(), "workspace", Some("Workspaces")),
                ("aft".to_string(), "workspace", None),
                ("firefox".to_string(), "app", Some("Apps")),
                ("herdr".to_string(), "folder", Some("Recent folders")),
                ("Shortcuts".to_string(), "command", Some("Commands")),
                ("Projects…".to_string(), "command", None),
            ]
        );
        // Scrolled into a section, the first row shown still has its heading.
        switcher.set_room(room(2));
        settle(&mut switcher, Motion::Notches(1.0));
        let rows = switcher.view().rows;
        assert_eq!(rows[0].section, Some("Workspaces"));
        assert_eq!(rows[1].section, Some("Apps"));
        // A query keeps the sections; the selection goes to the best match.
        type_in(&mut switcher, "sho");
        let view = switcher.view();
        assert_eq!(view.rows[0].section, Some("Commands"));
        assert_eq!(view.selected, Some(0));
    }

    #[test]
    fn category_chips_narrow_the_list_to_a_section() {
        let mut switcher = Switcher::new(
            vec![
                Item::new(ItemIcon::App, "firefox", "", Target::App("firefox".into())),
                item("gerdr", "~/Personal/gerdr", 0),
                Item::new(ItemIcon::Folder, "herdr", "", Target::Folder("/h".into())),
                item("aft", "~/Work/aft", 1),
            ],
            false,
            Place::Split,
        );
        // All of them at first.
        let view = switcher.view();
        assert_eq!(view.categories, ["All", "Workspaces", "Apps", "Folders"]);
        assert_eq!(view.category, 0);
        assert_eq!(labels(&switcher), ["gerdr", "aft", "firefox", "herdr"]);
        assert!(view.hints.iter().any(|(k, _)| k == "Tab"));
        // Tab moves to the next category, keeping the query.
        let none = ModifiersState::default();
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        switcher.key(&none, Keysym::Tab, Keysym::Tab);
        assert_eq!(switcher.view().category, 1);
        assert_eq!(labels(&switcher), ["gerdr", "aft"]);
        type_in(&mut switcher, "af");
        assert_eq!(labels(&switcher), ["aft"]);
        assert_eq!(switcher.picked(), Some(&Target::Workspace(1)));
        // Shift+Tab goes back, and wraps around past "All".
        switcher.key(&shift, Keysym::ISO_Left_Tab, Keysym::ISO_Left_Tab);
        assert_eq!(switcher.view().category, 0);
        switcher.key(&shift, Keysym::ISO_Left_Tab, Keysym::ISO_Left_Tab);
        assert_eq!(switcher.view().category, 3);
        // A category gone from the items shows all of them again.
        switcher.set_items(vec![
            item("gerdr", "", 0),
            Item::new(ItemIcon::App, "x", "", Target::App("x".into())),
        ]);
        assert_eq!(switcher.view().category, 0);
        // With one category there are no chips, and Tab moves nothing:
        // it never walks the rows.
        switcher.set_items(vec![item("a", "", 0), item("b", "", 1)]);
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        switcher.key(&ctrl, Keysym::u, Keysym::u);
        let view = switcher.view();
        assert!(view.categories.is_empty());
        assert!(view.hints.iter().all(|(k, _)| k != "Tab"));
        switcher.key(&none, Keysym::Tab, Keysym::Tab);
        assert_eq!(switcher.picked(), Some(&Target::Workspace(0)));
    }

    #[test]
    fn the_run_prompt_keeps_the_typed_command_in_any_category() {
        let mut switcher = Switcher::new(
            vec![
                Item::new(ItemIcon::App, "Files", "", Target::App("nautilus".into())),
                Item::new(
                    ItemIcon::App,
                    "fish",
                    "run before",
                    Target::Command("fish".into()),
                ),
            ],
            true,
            Place::Split,
        );
        assert_eq!(switcher.view().categories, ["All", "Apps", "Commands"]);
        switcher.set_category(2);
        type_in(&mut switcher, "f");
        assert_eq!(labels(&switcher), ["f", "fish"]);
        let hints = switcher.view().hints;
        assert_eq!(hints[0], ("Enter".into(), "run".into()));
        assert_eq!(hints.len(), chrome::SWITCHER_HINTS);
    }

    #[test]
    fn frecency_orders_a_section_and_breaks_ties() {
        let weighed = |label: &str, w: usize, weight: f32| {
            let mut item = item(label, "", w);
            item.weight = weight;
            item
        };
        let mut switcher = Switcher::new(
            vec![
                weighed("alpha", 0, 1.0),
                weighed("beta", 1, 5.0),
                weighed("gamma", 2, 2.0),
                weighed("delta", 3, 2.0),
                weighed("tablet", 4, 9.0),
                Item::new(
                    ItemIcon::App,
                    "alphabet",
                    "",
                    Target::App("alphabet".into()),
                ),
            ],
            false,
            Place::Split,
        );
        let labels = |switcher: &Switcher| -> Vec<String> {
            switcher
                .view()
                .rows
                .into_iter()
                .map(|row| row.label)
                .collect()
        };
        // Nothing typed: the weight orders, equal weights keep their order.
        assert_eq!(
            labels(&switcher),
            ["tablet", "beta", "gamma", "delta", "alpha", "alphabet"]
        );
        // "a" matches every row; the word start ("alpha") wins over the
        // "a" inside the others, which the weight then orders.
        type_in(&mut switcher, "a");
        assert_eq!(
            labels(&switcher),
            ["alpha", "tablet", "beta", "gamma", "delta", "alphabet"]
        );
        assert_eq!(switcher.view().selected, Some(0));
        // "abe" is whole in "alphabet" and scattered in "tablet": the
        // better match in the later section is selected, though the
        // heavier workspace is listed first.
        type_in(&mut switcher, "be");
        assert_eq!(labels(&switcher), ["tablet", "alphabet"]);
        assert_eq!(switcher.picked(), Some(&Target::App("alphabet".into())));
        // "abet" is four letters strewn in bits over "tablet", so only
        // "alphabet" still matches it.
        type_in(&mut switcher, "t");
        assert_eq!(labels(&switcher), ["alphabet"]);
        assert_eq!(switcher.picked(), Some(&Target::App("alphabet".into())));
        // Equal matches ("et" whole in "tablet", "beta" and "alphabet"):
        // the weight picks the heaviest.
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        switcher.key(&ctrl, Keysym::u, Keysym::u);
        type_in(&mut switcher, "et");
        assert_eq!(labels(&switcher), ["tablet", "beta", "delta", "alphabet"]);
        assert_eq!(switcher.picked(), Some(&Target::Workspace(4)));
    }

    #[test]
    fn hover_names_a_row_shown() {
        let mut switcher = Switcher::new(
            (0..3).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        switcher.hover = Some(1);
        assert_eq!(switcher.view().hover, Some(1));
        switcher.hover = Some(7);
        assert_eq!(switcher.view().hover, None);
    }

    fn model_pick(model: Option<&str>) -> ModelPick {
        ModelPick {
            of: ModelFor::Stage {
                project: "p".into(),
                slug: "s".into(),
                stage: Stage::Plan,
            },
            agent: "Claude Code".into(),
            model: model.map(str::to_owned),
        }
    }

    #[test]
    fn the_effort_picker_lists_the_levels_in_order_and_takes_none_typed() {
        let slot = ModelSlot {
            agent: "Claude Code".into(),
            base: "claude".into(),
            picked: Some("high".into()),
        };
        let pick = ModelPick {
            of: ModelFor::StageEffort {
                project: "p".into(),
                slug: "s".into(),
                stage: Stage::Plan,
            },
            ..model_pick(None)
        };
        let rows = effort_rows(&slot, &pick, &["low", "high"]);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Default", "low", "high"]);
        assert_eq!(rows[2].detail, "picked");
        assert_eq!(rows[1].detail, "");
        assert!(rows.iter().all(|r| r.section == Section::Efforts));
        assert_eq!(rows[1].target.kind(), "effort");
        let mut switcher = Switcher::new(Vec::new(), false, Place::Tab);
        switcher.model_slot = Some(pick);
        switcher.set_items(rows);
        switcher.query = "huge".into();
        switcher.refilter();
        assert!(switcher.matches.is_empty(), "no typed effort row");
    }

    fn cli(name: &str, command: &str) -> CliAgent {
        CliAgent {
            name: name.into(),
            command: command.into(),
            icon: AgentIcon::from_agent(name),
        }
    }

    #[test]
    fn a_new_claude_agent_picks_its_model_first() {
        let agents = [cli("Claude Code", "claude"), cli("Codex", "codex")];
        let (of, slot) = free_model_pick(2, "claude", &agents).expect("a model step");
        let free = ModelFor::Free {
            workspace: 2,
            command: "claude".into(),
        };
        assert_eq!(of, free);
        assert_eq!(slot.agent, "Claude Code");
        let pick = ModelPick {
            of,
            agent: slot.agent.clone(),
            model: None,
        };
        let rows = model_rows(&slot, &pick, &[]);
        assert_eq!(rows[0].label, "Default");
        assert_eq!(rows[0].target, Target::StageModel(pick.clone()));
        // Nothing was picked before: no row says so.
        assert!(rows.iter().all(|r| !r.detail.contains("picked")));
        let opus = rows
            .iter()
            .find(|r| r.label == "Opus")
            .expect("an Opus row");
        let Target::StageModel(ModelPick {
            of: ModelFor::Free { workspace, command },
            model,
            ..
        }) = &opus.target
        else {
            panic!("not a new agent's pick: {:?}", opus.target)
        };
        assert_eq!(*workspace, 2);
        let with_model = crate::feature::agents::with_model;
        assert_eq!(with_model(command, model.as_deref()), "claude --model opus");
        assert_eq!(with_model(command, None), "claude");
    }

    #[test]
    fn an_agent_gerdr_cant_tell_a_model_starts_at_once() {
        let agents = [cli("Codex", "codex")];
        assert_eq!(free_model_pick(0, "codex", &agents), None);
        // Nor does one whose command no agent runs.
        assert_eq!(free_model_pick(0, "claude", &agents), None);
    }

    /// The picker of a model, offering these and each agent's own choice.
    fn model_switcher(offers: &[&str]) -> Switcher {
        let row = |model: Option<&str>| {
            Item::new(
                ItemIcon::Command,
                model.unwrap_or("Default"),
                "",
                Target::StageModel(model_pick(model)),
            )
        };
        let items = std::iter::once(row(None))
            .chain(offers.iter().map(|o| row(Some(o))))
            .collect();
        let mut switcher = Switcher::new(Vec::new(), false, Place::Tab);
        switcher.model_slot = Some(model_pick(None));
        switcher.set_items(items);
        switcher
    }

    #[test]
    fn a_new_agents_model_picker_says_enter_starts_it() {
        let mut switcher = model_switcher(&["opus"]);
        let enter = |s: &Switcher| s.hints().into_iter().find(|(k, _)| k == "Enter");
        assert_eq!(enter(&switcher).map(|(_, w)| w).as_deref(), Some("pick"));
        switcher.model_slot = Some(ModelPick {
            of: ModelFor::Free {
                workspace: 0,
                command: "claude".into(),
            },
            ..model_pick(None)
        });
        assert_eq!(enter(&switcher).map(|(_, w)| w).as_deref(), Some("start"));
    }

    fn typed_in(switcher: &mut Switcher, query: &str) {
        switcher.query.set(query);
        switcher.refilter();
    }

    #[test]
    fn a_model_picker_lists_its_rows_and_can_start_on_the_one_picked() {
        let mut switcher = model_switcher(&["opus", "sonnet"]);
        assert_eq!(switcher.matches.len(), 3);
        // The first item is the query's place: it shows only with a query.
        assert!(switcher.matches.iter().all(|m| m.item != 0));
        assert_eq!(switcher.categories, [Section::Models]);
        assert!(!switcher.chips());
        let now = Target::StageModel(model_pick(Some("sonnet")));
        switcher.select(&now);
        assert_eq!(switcher.picked(), Some(&now));
    }

    #[test]
    fn a_model_no_row_offers_can_be_typed() {
        let mut switcher = model_switcher(&["opus"]);
        typed_in(&mut switcher, "claude-x[1m]");
        assert_eq!(
            switcher.picked(),
            Some(&Target::StageModel(model_pick(Some("claude-x[1m]"))))
        );
        // A row that matches is chosen over it, which stays one key away.
        typed_in(&mut switcher, "op");
        assert_eq!(
            switcher.picked(),
            Some(&Target::StageModel(model_pick(Some("opus"))))
        );
        assert_eq!(switcher.matches.last().map(|m| m.item), Some(0));
        // One a row has isn't offered twice.
        typed_in(&mut switcher, "opus");
        assert!(switcher.matches.iter().all(|m| m.item != 0));
    }

    #[test]
    fn a_models_rows_stay_as_new_ones_come_in() {
        let mut switcher = model_switcher(&["a"]);
        let now = Target::StageModel(model_pick(Some("a")));
        switcher.select(&now);
        let row = |model: &str| {
            Item::new(
                ItemIcon::Command,
                model,
                "",
                Target::StageModel(model_pick(Some(model))),
            )
        };
        switcher.set_items(vec![row("z"), row("a")]);
        assert_eq!(switcher.picked(), Some(&now));
    }

    #[test]
    fn frecency_keys_name_the_target() {
        let dir = |w: usize| (w == 0).then(|| PathBuf::from("/home/x/gerdr"));
        let key = |t: &Target| frecency_key(t, dir);
        assert_eq!(
            key(&Target::Workspace(0)).as_deref(),
            Some("workspace:/home/x/gerdr")
        );
        assert_eq!(key(&Target::Workspace(3)), None);
        assert_eq!(
            key(&Target::StageModel(model_pick(Some("opus")))).as_deref(),
            Some("model:Claude Code:opus")
        );
        assert_eq!(key(&Target::StageModel(model_pick(None))), None);
        assert_eq!(
            key(&Target::Tab(0, 2)).as_deref(),
            Some("tab:/home/x/gerdr:2")
        );
        assert_eq!(
            key(&Target::App("imv a".into())).as_deref(),
            Some("app:imv a")
        );
        assert_eq!(
            key(&Target::Command("imv a".into())).as_deref(),
            Some("app:imv a")
        );
        assert_eq!(
            key(&Target::Folder("/tmp/x".into())).as_deref(),
            Some("folder:/tmp/x")
        );
        assert_eq!(
            key(&Target::Project("aft".into())).as_deref(),
            Some("project:aft")
        );
        assert_eq!(
            key(&Target::Agent(AgentKey::Herdr("p1".into()))).as_deref(),
            Some("agent:p1")
        );
        assert_eq!(key(&Target::Welcome), None);
        assert_eq!(key(&Target::Shortcuts), None);
        assert_eq!(key(&Target::Settings), None);
        assert_eq!(key(&Target::ProjectFile("aft".into())), None);
        assert_eq!(key(&Target::ReloadProjects), None);
    }

    #[test]
    fn selection_scrolls_and_picks() {
        let mut switcher = Switcher::new(
            (0..8).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        switcher.set_room(room(5));
        let none = ModifiersState::default();
        for _ in 0..6 {
            switcher.key(&none, Keysym::Down, Keysym::Down);
        }
        let view = switcher.view();
        assert_eq!(
            (view.rows[0].label.as_str(), view.selected),
            ("ws2", Some(4))
        );
        assert_eq!(switcher.row_target(0), Some(&Target::Workspace(2)));
        assert!(matches!(
            switcher.key(&none, Keysym::Return, Keysym::Return),
            Outcome::Picked(Target::Workspace(6), Place::Split)
        ));
        type_in(&mut switcher, "xyz");
        assert_eq!(switcher.view().selected, None);
        assert!(matches!(
            switcher.key(&none, Keysym::Return, Keysym::Return),
            Outcome::Open
        ));
    }

    #[test]
    fn wheel_scrolls_the_list_and_drags_the_selection() {
        let mut switcher = Switcher::new(
            (0..8).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        switcher.set_room(room(5));
        settle(&mut switcher, Motion::Notches(2.0));
        let view = switcher.view();
        assert_eq!(
            (view.rows[0].label.as_str(), view.selected, view.part),
            ("ws2", Some(0), 0.0)
        );
        settle(&mut switcher, Motion::Notches(10.0));
        assert_eq!(switcher.view().rows[0].label, "ws3");
        settle(&mut switcher, Motion::Notches(-10.0));
        let view = switcher.view();
        assert_eq!(
            (view.rows[0].label.as_str(), view.selected),
            ("ws0", Some(3))
        );
        // Nothing is under the pointer while the list moves.
        switcher.hover = Some(1);
        switcher.scroll(Motion::Notches(1.0), Instant::now());
        assert_eq!(switcher.view().hover, None);
        type_in(&mut switcher, "xyz");
        settle(&mut switcher, Motion::Notches(1.0));
        assert_eq!(switcher.view().selected, None);
    }

    #[test]
    fn the_scrollbar_thumb_stands_the_list_where_it_is_dragged() {
        let mut switcher = Switcher::new(
            (0..8).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        switcher.set_room(room(5));
        let row = (room(2) - room(1)) as f64;
        let bar = switcher.view().bar.unwrap();
        assert_eq!(
            (bar.down, bar.total - switcher.list_height()),
            (0.0, 3.0 * row)
        );
        // Part of a row down, the selection dragged along.
        switcher.stand_at(1.5 * row);
        let view = switcher.view();
        assert_eq!((view.rows[0].label.as_str(), view.part), ("ws1", row / 2.0));
        assert_eq!(
            (view.selected, view.bar.unwrap().down),
            (Some(1), 1.5 * row)
        );
        // No further than the end.
        switcher.stand_at(1000.0);
        assert_eq!(labels(&switcher), ["ws3", "ws4", "ws5", "ws6", "ws7"]);
        // With all of them shown, there is none.
        switcher.set_room(room(9));
        assert_eq!(switcher.view().bar, None);
    }

    #[test]
    fn a_touchpad_scrolls_by_parts_of_a_row() {
        let mut switcher = Switcher::new(
            (0..8).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        switcher.set_room(room(5));
        let row = (room(2) - room(1)) as f64;
        let now = Instant::now();
        switcher.scroll(
            Motion::Finger {
                px: 1.5 * row,
                time: 0,
            },
            now,
        );
        let view = switcher.view();
        assert_eq!(view.part, row / 2.0);
        // The row shown in part under the list too; the selection is
        // dragged to the first row shown whole.
        assert_eq!(
            labels(&switcher)[..6],
            ["ws1", "ws2", "ws3", "ws4", "ws5", "ws6"]
        );
        assert_eq!(view.selected, Some(1));
        // Pulled on past the end, the rows go up past it, and come back
        // once let go.
        switcher.scroll(Motion::Finger { px: 400.0, time: 8 }, now);
        let view = switcher.view();
        assert_eq!(view.rows[0].label, "ws3");
        assert!(
            view.part > 0.0 && view.part < room(5) as f64,
            "{}",
            view.part
        );
        settle(&mut switcher, Motion::Lift { time: 16 });
        assert_eq!(switcher.view().part, 0.0);
        assert_eq!(labels(&switcher), ["ws3", "ws4", "ws5", "ws6", "ws7"]);
        // A key moving the list drops the part.
        switcher.scroll(
            Motion::Finger {
                px: -row / 2.0,
                time: 3000,
            },
            now,
        );
        assert_eq!(switcher.view().part, row / 2.0);
        let none = ModifiersState::default();
        switcher.key(&none, Keysym::Page_Up, Keysym::Page_Up);
        assert_eq!(switcher.view().part, 0.0);
        // As does typing, which starts the list over.
        switcher.scroll(
            Motion::Finger {
                px: row / 2.0,
                time: 3008,
            },
            now,
        );
        assert_eq!(switcher.view().part, row / 2.0);
        type_in(&mut switcher, "w");
        assert_eq!(switcher.view().part, 0.0);
    }

    #[test]
    fn new_items_keep_the_selection() {
        let mut switcher = Switcher::new(
            vec![item("a", "", 0), item("b", "", 1)],
            false,
            Place::Split,
        );
        switcher.key(&ModifiersState::default(), Keysym::Down, Keysym::Down);
        switcher.set_items(vec![item("c", "", 2), item("a", "", 0), item("b", "", 1)]);
        assert_eq!(switcher.picked(), Some(&Target::Workspace(1)));
    }

    fn project(id: &str, last_used: u64, workspaces: usize) -> Project {
        let record = crate::projects::WorkspaceRecord {
            id: "w1".into(),
            herdr_id: Some("w1".into()),
            label: id.into(),
            kind: crate::projects::Kind::Project,
            dir: PathBuf::from("/tmp"),
            venv: Default::default(),
            tabs: Vec::new(),
            panes: Vec::new(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
            unopened: false,
            checks_open: false,
        };
        Project {
            id: id.into(),
            name: id.to_uppercase(),
            session: format!("gerdr-{id}"),
            created: 0,
            last_used,
            state: Default::default(),
            workspaces: vec![record; workspaces],
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Default::default(),
            shared_base: None,
        }
    }

    #[test]
    fn lists_the_other_projects_and_the_project_menu() {
        let projects = [project("a", 3, 1), project("b", 1, 2), project("c", 2, 0)];
        let items = project_items(&projects, Some("a"));
        let listed: Vec<_> = items
            .iter()
            .map(|item| (item.label.as_str(), item.detail.as_str(), &item.target))
            .collect();
        assert_eq!(
            listed,
            [
                ("C", "project · 0 workspaces", &Target::Project("c".into())),
                ("B", "project · 2 workspaces", &Target::Project("b".into())),
                ("Projects…", "find, create, manage", &Target::Welcome),
            ]
        );
        let items = project_items(&projects, None);
        assert_eq!(items[0].detail, "project · 1 workspace");
        assert_eq!(items.len(), 4);
    }

    #[test]
    fn run_prompt_opens_an_address_as_a_web_page() {
        let mut switcher = Switcher::new(Vec::new(), true, Place::Split);
        type_in(&mut switcher, "github.com/o/r");
        assert_eq!(labels(&switcher), ["github.com/o/r"]);
        let none = ModifiersState::default();
        assert!(
            matches!(switcher.key(&none, Keysym::Return, Keysym::Return), Outcome::Picked(Target::Command(c), Place::Split) if c == "https://github.com/o/r")
        );
    }

    #[test]
    fn run_prompt_offers_the_typed_command_first() {
        let command =
            |c: &str| Item::new(ItemIcon::App, c, "run before", Target::Command(c.into()));
        let app = Item::new(
            ItemIcon::App,
            "browser",
            "firefox",
            Target::App("firefox".into()),
        );
        let mut switcher = Switcher::new(
            vec![app, command("imv a.png"), command("imv")],
            true,
            Place::Split,
        );
        assert_eq!(labels(&switcher), ["browser", "imv a.png", "imv"]);
        type_in(&mut switcher, "imv");
        // "imv" run before shows once, as what's typed.
        assert_eq!(labels(&switcher), ["imv", "imv a.png"]);
        let none = ModifiersState::default();
        assert!(
            matches!(switcher.key(&none, Keysym::Return, Keysym::Return), Outcome::Picked(Target::Command(c), Place::Split) if c == "imv")
        );
        // Alt+Enter runs it in a new tab instead.
        let alt = ModifiersState {
            alt: true,
            ..Default::default()
        };
        assert!(
            matches!(switcher.key(&alt, Keysym::Return, Keysym::Return), Outcome::Picked(Target::Command(c), Place::Tab) if c == "imv")
        );
        type_in(&mut switcher, " a");
        switcher.key(&none, Keysym::Down, Keysym::Down);
        assert_eq!(labels(&switcher), ["imv a", "imv a.png"]);
        assert_eq!(
            switcher.picked(),
            Some(&Target::Command("imv a.png".into()))
        );
    }

    #[test]
    fn takes_a_paste_and_ctrl_c_never_closes() {
        let mut switcher = Switcher::new(Vec::new(), true, Place::Split);
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        assert!(matches!(
            switcher.key(&ctrl, Keysym::c, Keysym::c),
            Outcome::Open
        ));
        type_in(&mut switcher, "echo ");
        let none = ModifiersState::default();
        crate::ui::text_field::pasting("a\tb\nc\n", |sym| switcher.key(&none, sym, sym));
        assert_eq!(&*switcher.query, "echo a b c");
    }

    #[test]
    fn esc_clears_the_query_then_closes() {
        let mut switcher = Switcher::new(
            (0..3).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        let none = ModifiersState::default();
        let esc = |s: &Switcher| s.hints().last().map(|(_, what)| what.clone());
        type_in(&mut switcher, "ws1");
        assert_eq!(esc(&switcher).as_deref(), Some("clear"));
        assert!(matches!(
            switcher.key(&none, Keysym::Escape, Keysym::Escape),
            Outcome::Open
        ));
        assert!(switcher.query.is_empty());
        assert_eq!(labels(&switcher).len(), 3);
        assert_eq!(esc(&switcher).as_deref(), Some("close"));
        assert!(matches!(
            switcher.key(&none, Keysym::Escape, Keysym::Escape),
            Outcome::Closed
        ));
    }

    #[test]
    fn ctrl_j_and_k_move_and_ctrl_n_and_p_do_not() {
        let mut switcher = Switcher::new(
            (0..3).map(|w| item(&format!("ws{w}"), "", w)).collect(),
            false,
            Place::Split,
        );
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        switcher.key(&ctrl, Keysym::j, Keysym::j);
        assert_eq!(switcher.view().selected, Some(1));
        switcher.key(&ctrl, Keysym::n, Keysym::n);
        switcher.key(&ctrl, Keysym::p, Keysym::p);
        assert_eq!(switcher.view().selected, Some(1));
        switcher.key(&ctrl, Keysym::k, Keysym::k);
        assert_eq!(switcher.view().selected, Some(0));
    }

    #[test]
    fn run_prompt_in_a_new_tab() {
        let mut switcher = Switcher::new(Vec::new(), true, Place::Tab);
        type_in(&mut switcher, "imv");
        assert_eq!(switcher.view().rows[0].detail, "run in a new tab");
        assert_eq!(switcher.view().hint, "Command to run in a new tab…");
        let none = ModifiersState::default();
        assert!(matches!(
            switcher.key(&none, Keysym::Return, Keysym::Return),
            Outcome::Picked(Target::Command(_), Place::Tab)
        ));
    }

    #[test]
    fn run_prompt_selects_a_named_app() {
        let app = |name: &str, command: &str| {
            Item::new(ItemIcon::App, name, "", Target::App(command.into()))
        };
        let mut switcher = Switcher::new(
            vec![
                app("Files", "nautilus --new-window"),
                app("Firefox", "firefox"),
            ],
            true,
            Place::Split,
        );
        type_in(&mut switcher, "fi");
        // The typed command stays first, under its own heading; the app
        // named with it is what Enter picks.
        assert_eq!(labels(&switcher), ["fi", "Files", "Firefox"]);
        let view = switcher.view();
        assert_eq!(view.rows[0].section, Some("Run"));
        assert_eq!(view.rows[1].section, Some("Apps"));
        assert_eq!(view.rows[2].section, None);
        assert_eq!(view.selected, Some(1));
        type_in(&mut switcher, "l");
        assert_eq!(
            switcher.picked(),
            Some(&Target::App("nautilus --new-window".into()))
        );
        type_in(&mut switcher, "es -x");
        assert_eq!(switcher.picked(), Some(&Target::Command("files -x".into())));
    }

    #[test]
    fn run_prompt_offers_the_project_file() {
        let home = home_dir();
        let home = home.as_deref();
        assert_eq!(
            project_file_items(None, home)
                .iter()
                .map(|item| &item.target)
                .collect::<Vec<_>>(),
            [&Target::ReloadProjects]
        );
        let items = project_file_items(Some("aft"), home);
        assert_eq!(items[0].label, "Project file");
        assert!(
            items[0]
                .detail
                .ends_with("/.local/share/gerdr/projects/aft.json")
        );
        let history = Item::new(
            ItemIcon::App,
            "imv",
            "run before",
            Target::Command("imv".into()),
        );
        let mut switcher = Switcher::new(
            std::iter::once(history).chain(items).collect(),
            true,
            Place::Split,
        );
        assert_eq!(
            labels(&switcher),
            [
                "imv",
                "Project file",
                "Reload project file",
                "Project settings",
                "Project commands\u{2026}"
            ]
        );
        // Named, it is what Enter picks, past the typed command.
        type_in(&mut switcher, "proj");
        assert_eq!(labels(&switcher)[0], "proj");
        let none = ModifiersState::default();
        assert!(matches!(
            switcher.key(&none, Keysym::Return, Keysym::Return),
            Outcome::Picked(Target::ProjectFile(id), _) if id == "aft"
        ));
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        switcher.key(&ctrl, Keysym::u, Keysym::u);
        type_in(&mut switcher, "reload");
        assert_eq!(switcher.picked(), Some(&Target::ReloadProjects));
    }
}
