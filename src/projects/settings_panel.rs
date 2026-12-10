//! The project settings panel: what a project's settings are, and what a
//! setting left unset comes to, changed in place without editing the
//! project file by hand. It opens with the prefix, then `.`, or "Project
//! settings" in the switcher, on the shown project, and is painted through
//! the stats panel's table (`chrome::stats`): a tab per section, the rows
//! under it, and the search beside the tabs.
//!
//! The Agents section has a row per stage that starts an agent, or runs on
//! a machine: its agent, the skills its agent is told to use and its
//! machine. Enter or a click on a row opens a menu choosing them, the one
//! in use ticked; a pick saves at once, with an Undo on the toast saying
//! so. A stage with nothing set says what it gets then, and why: "Codex
//! (first installed but Build's)".
//!
//! What is saved goes in the project's settings (`projects::settings`):
//! the desktop writes them into its copy, and the flow daemon, their one
//! writer, gets them (ADR 0021). A feature's own pick on its page still
//! goes over them.

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use crate::{
    Gerdr,
    chrome::{self, StatsColumn, StatsFocus, StatsHit, StatsRow, StatsView},
    feature::{Stage, skills},
    features::stages::agents::{agent_stages, project_agent, unset_agent},
    machines::load::LEAST_BUSY,
    ui::key_table::{self, Binding},
    ui::menu::{MenuAction, MenuItem, MenuSpec},
    ui::text_field::{Edit, PASTE, TextField},
    ui::toast::{Level, ToastHit},
};

use super::Workflow;

/// The panel's sections, a tab each.
const SECTIONS: [&str; 1] = ["Agents"];

/// One stage's settings, as a pick in the menu sets them: none puts the
/// stage back to what it gets with nothing set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// The agent it starts, by the picker's name.
    Agent(Option<String>),
    /// The skills its agent is told to use: an empty list for none.
    Skills(Option<Vec<String>>),
    /// The machine it runs on, by its name in `[machines]` or `least busy`.
    Machine(Option<String>),
}

/// A change to one of a project's settings: a pick in the panel's menu, a
/// toast's Undo, or a stage page's "Use … for every feature".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub project: String,
    pub stage: Stage,
    pub to: Setting,
    /// Whether the menu it was picked from opens again after: a skill is
    /// one of several ticked.
    pub reopen: bool,
}

/// What `setting` is in `workflow` for `stage` now.
fn current(workflow: &Workflow, stage: Stage, setting: &Setting) -> Setting {
    match setting {
        Setting::Agent(_) => Setting::Agent(workflow.agents.get(&stage).cloned()),
        Setting::Skills(_) => Setting::Skills(workflow.skills.get(&stage).cloned()),
        Setting::Machine(_) => Setting::Machine(workflow.machines.get(&stage).cloned()),
    }
}

/// Put `to` in `workflow` for `stage`.
fn put(workflow: &mut Workflow, stage: Stage, to: Setting) {
    fn set<V>(map: &mut std::collections::BTreeMap<Stage, V>, stage: Stage, value: Option<V>) {
        match value {
            Some(value) => map.insert(stage, value),
            None => map.remove(&stage),
        };
    }
    match to {
        Setting::Agent(v) => set(&mut workflow.agents, stage, v),
        Setting::Skills(v) => set(&mut workflow.skills, stage, v),
        Setting::Machine(v) => set(&mut workflow.machines, stage, v),
    }
}

/// What the toast says a change to `stage` came to.
fn told(stage: Stage, to: &Setting) -> String {
    let stage = stage.label();
    match to {
        Setting::Agent(Some(name)) => format!("{stage} starts {name}"),
        Setting::Agent(None) => format!("{stage} starts the default agent"),
        Setting::Skills(None) => format!("{stage} uses the default skills"),
        Setting::Skills(Some(names)) if names.is_empty() => format!("{stage} uses no skills"),
        Setting::Skills(Some(names)) => format!("{stage} uses {}", names.join(", ")),
        Setting::Machine(None) => format!("{stage} runs on this machine"),
        Setting::Machine(Some(name)) if name == LEAST_BUSY => {
            format!("{stage} runs on the least busy machine")
        }
        Setting::Machine(Some(name)) => format!("{stage} runs on {name}"),
    }
}

/// What the Agents section knows past the project: the agents that run
/// stages, the skills of the config file, the machines saved.
pub struct Known<'a> {
    pub agents: &'a [crate::agents::cli::CliAgent],
    pub skills: &'a skills::Settings,
    pub machines: Vec<String>,
}

/// A stage's row: its cells, and what each stage's menu offers.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    stage: Stage,
    cells: Vec<String>,
}

/// The stages the Agents section has a row for: those a new feature starts
/// an agent on, and those run on a machine.
fn agent_rows_stages() -> Vec<Stage> {
    let agents = agent_stages();
    (Stage::ALL.into_iter())
        .filter(|s| agents.contains(s) || s.facts().placed)
        .collect()
}

/// Why `stage`'s agent is the one it gets with nothing set.
fn unset_why(stage: Stage) -> &'static str {
    match stage {
        Stage::PlanReview => "first installed but Plan's",
        Stage::AiReview => "first installed but Build's",
        _ => "first installed",
    }
}

/// The Agents section's rows for `workflow`.
fn agent_rows(workflow: &Workflow, known: &Known) -> Vec<Row> {
    let agents = agent_stages();
    agent_rows_stages()
        .into_iter()
        .map(|stage| {
            let agent = match (agents.contains(&stage), workflow.agents.get(&stage)) {
                (false, _) => "\u{2014}".to_owned(),
                // AI review set to Build's agent is refused at its start.
                (true, Some(name)) => match project_agent(stage, workflow, known.agents) {
                    Ok(_) => name.clone(),
                    Err(_) if stage == Stage::AiReview => {
                        format!("{name} (refused: it is Build's too)")
                    }
                    Err(why) => format!("{name} ({why})"),
                },
                (true, None) => match unset_agent(stage, workflow, known.agents) {
                    Ok(name) => format!("{name} ({}, default)", unset_why(stage)),
                    Err(why) => format!("None: {why}"),
                },
            };
            let skills = match workflow.skills.get(&stage) {
                Some(names) if names.is_empty() => "None".to_owned(),
                Some(names) => names.join(", "),
                None => match known.skills.stages.get(&stage) {
                    Some(names) if !names.is_empty() => format!("{} (default)", names.join(", ")),
                    _ => "None (default)".to_owned(),
                },
            };
            let machine = match (stage.facts().placed, workflow.machines.get(&stage)) {
                (false, _) => "\u{2014}".to_owned(),
                (true, None) => "This machine (default)".to_owned(),
                (true, Some(name)) if name == LEAST_BUSY => "Least busy".to_owned(),
                (true, Some(name)) => name.clone(),
            };
            Row {
                stage,
                cells: vec![stage.label().to_owned(), agent, skills, machine],
            }
        })
        .collect()
}

/// The menu choosing `stage`'s settings in project `project`, set as
/// `workflow` says: the agent, the skills, the machine, the one in use
/// ticked.
fn stage_menu(project: &str, stage: Stage, workflow: &Workflow, known: &Known) -> Vec<MenuItem> {
    let pick = |label: String, on: bool, to: Setting, reopen: bool| {
        let label = match on {
            true => format!("\u{2713} {label}"),
            false => label,
        };
        let change = Change {
            project: project.to_owned(),
            stage,
            to,
            reopen,
        };
        MenuItem::new(&label, MenuAction::ProjectSetting(Box::new(change)))
    };
    let mut items = Vec::new();
    if agent_stages().contains(&stage) {
        items.push(MenuItem::note("Agent"));
        let set = workflow.agents.get(&stage);
        let default = unset_agent(stage, workflow, known.agents)
            .map_or_else(|_| "Default".to_owned(), |n| format!("Default ({n})"));
        items.push(pick(default, set.is_none(), Setting::Agent(None), false));
        let runs = (known.agents.iter())
            .filter(|a| crate::agents::integrations::by_command(&a.command).runs_stages());
        for agent in runs {
            let on = set.is_some_and(|s| s.eq_ignore_ascii_case(&agent.name));
            let to = Setting::Agent(Some(agent.name.clone()));
            items.push(pick(agent.name.clone(), on, to, false));
        }
        items.push(MenuItem::note("Skills"));
        let set = workflow.skills.get(&stage);
        let default = known.skills.stages.get(&stage).filter(|n| !n.is_empty());
        let default = default.map_or_else(
            || "Default (none)".to_owned(),
            |n| format!("Default ({})", n.join(", ")),
        );
        items.push(pick(default, set.is_none(), Setting::Skills(None), false));
        let none = set.is_some_and(Vec::is_empty);
        items.push(pick(
            "None".into(),
            none,
            Setting::Skills(Some(Vec::new())),
            false,
        ));
        // Every skill a stage names, in the config file or the project.
        let mut names: Vec<&String> = (known.skills.stages.values())
            .chain(workflow.skills.values())
            .flatten()
            .collect();
        names.sort();
        names.dedup();
        // With nothing set, its defaults are what it has.
        let now = (set.or_else(|| known.skills.stages.get(&stage)))
            .cloned()
            .unwrap_or_default();
        for name in names {
            let on = now.contains(name);
            let mut next = now.clone();
            match on {
                true => next.retain(|n| n != name),
                false => next.push(name.clone()),
            }
            items.push(pick(name.clone(), on, Setting::Skills(Some(next)), true));
        }
    }
    if stage.facts().placed {
        items.push(MenuItem::note("Machine"));
        let set = workflow.machines.get(&stage);
        items.push(pick(
            "This machine (default)".into(),
            set.is_none(),
            Setting::Machine(None),
            false,
        ));
        for name in &known.machines {
            let on = set == Some(name);
            items.push(pick(
                name.clone(),
                on,
                Setting::Machine(Some(name.clone())),
                false,
            ));
        }
        let on = set.is_some_and(|s| s == LEAST_BUSY);
        let to = Setting::Machine(Some(LEAST_BUSY.to_owned()));
        items.push(pick("Least busy".into(), on, to, false));
    }
    items
}

/// What a key or a click asks of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Close,
    /// Open the menu choosing `stage`'s settings.
    Edit(Stage),
}

/// What a key does, as the panel's table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Step(isize),
    Page(isize),
    First,
    Last,
    Focus { back: bool },
    Pick(isize),
    Enter,
    Search,
    Keys,
    Esc,
}

/// What the keys read of the panel now.
struct KeyCtx {
    searching: bool,
    on_list: bool,
}

/// The panel's keys: the handler, the footer and F1 read them.
const KEYS: &[Binding<KeyCtx, Key>] = &[
    Binding {
        chord: "Up",
        does: |_| Some(Key::Step(-1)),
        footer: false,
        f1: "Move the selection",
    },
    Binding {
        chord: "Down",
        does: |_| Some(Key::Step(1)),
        footer: false,
        f1: "Move the selection",
    },
    Binding {
        chord: "Ctrl+J",
        does: |_| Some(Key::Step(1)),
        footer: false,
        f1: "Move the selection down or up",
    },
    Binding {
        chord: "Ctrl+K",
        does: |_| Some(Key::Step(-1)),
        footer: false,
        f1: "Move the selection down or up",
    },
    Binding {
        chord: "PgUp",
        does: |_| Some(Key::Page(-1)),
        footer: false,
        f1: "Move a page up or down",
    },
    Binding {
        chord: "PgDn",
        does: |_| Some(Key::Page(1)),
        footer: false,
        f1: "Move a page up or down",
    },
    Binding {
        chord: "Home",
        does: |c| (!c.searching).then_some(Key::First),
        footer: false,
        f1: "Go to the first or last row",
    },
    Binding {
        chord: "End",
        does: |c| (!c.searching).then_some(Key::Last),
        footer: false,
        f1: "Go to the first or last row",
    },
    Binding {
        chord: "Tab",
        does: |_| Some(Key::Focus { back: false }),
        footer: true,
        f1: "Go between the sections and the list",
    },
    Binding {
        chord: "Shift+Tab",
        does: |_| Some(Key::Focus { back: true }),
        footer: false,
        f1: "Go between the sections and the list",
    },
    Binding {
        chord: "Left",
        does: |c| (!c.on_list && !c.searching).then_some(Key::Pick(-1)),
        footer: false,
        f1: "Pick the section that has focus",
    },
    Binding {
        chord: "Right",
        does: |c| (!c.on_list && !c.searching).then_some(Key::Pick(1)),
        footer: false,
        f1: "Pick the section that has focus",
    },
    Binding {
        chord: "Ctrl+PgUp",
        does: |_| Some(Key::Pick(-1)),
        footer: false,
        f1: "Go to the previous or next section",
    },
    Binding {
        chord: "Ctrl+PgDn",
        does: |_| Some(Key::Pick(1)),
        footer: false,
        f1: "Go to the previous or next section",
    },
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Change the selected row's settings",
    },
    Binding {
        chord: "/",
        does: |c| (!c.searching).then_some(Key::Search),
        footer: true,
        f1: "Find a setting",
    },
    Binding {
        chord: "Ctrl+F",
        does: |_| Some(Key::Search),
        footer: false,
        f1: "Find a setting",
    },
    Binding {
        chord: "F1",
        does: |_| Some(Key::Keys),
        footer: true,
        f1: "List these keys",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Clear the search, leave it, or close",
    },
];

/// The panel's state, while it is open.
#[derive(Debug, Default)]
pub struct SettingsPanel {
    /// The project it shows, by id.
    pub project: String,
    /// The section shown, by index into `SECTIONS`.
    tab: usize,
    focus: StatsFocus,
    /// The selected row, of those the search leaves.
    selected: usize,
    /// The first row shown.
    first: usize,
    query: TextField,
    searching: bool,
    /// Every key listed (F1), in place of the rows.
    keys: bool,
    pub hover: Option<StatsHit>,
}

impl SettingsPanel {
    pub fn new(project: String) -> Self {
        Self {
            project,
            ..Self::default()
        }
    }

    /// `rows` as the search leaves them.
    fn found(&self, rows: Vec<Row>) -> Vec<Row> {
        let query = self.query.to_lowercase();
        if query.is_empty() {
            return rows;
        }
        (rows.into_iter())
            .filter(|r| r.cells.iter().any(|c| c.to_lowercase().contains(&query)))
            .collect()
    }

    /// Put the selection on row `at` of `count`, in view of `page` rows.
    fn settle(&mut self, at: usize, count: usize, page: usize) {
        self.selected = at.min(count.saturating_sub(1));
        let page = page.max(1);
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + page {
            self.first = self.selected + 1 - page;
        }
        self.first = self.first.min(count.saturating_sub(page));
    }

    fn key_ctx(&self) -> KeyCtx {
        KeyCtx {
            searching: self.searching,
            on_list: self.focus == StatsFocus::List,
        }
    }

    /// What Esc does now, as the footer says it.
    fn esc_word(&self) -> &'static str {
        if !self.query.is_empty() {
            "clear"
        } else if self.searching {
            "back"
        } else {
            "close"
        }
    }

    /// A key, `typed` with Shift and the layout applied, over `rows` with
    /// `page` of them showing.
    fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        rows: &[Row],
        page: usize,
    ) -> Option<Outcome> {
        let bare = !(mods.ctrl || mods.alt || mods.logo || mods.shift);
        if self.keys {
            if bare && matches!(sym, Keysym::Escape | Keysym::F1 | Keysym::Return) {
                self.keys = false;
            }
            return None;
        }
        let count = rows.len();
        let Some(key) = key_table::press(KEYS, &self.key_ctx(), mods, sym) else {
            if sym == PASTE {
                self.searching = true;
            }
            if self.searching && self.query.key(mods, sym, typed) == Edit::Changed {
                self.focus = StatsFocus::List;
                self.first = 0;
                self.selected = 0;
            }
            return None;
        };
        match key {
            Key::Keys => self.keys = true,
            Key::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.settle(0, count, page);
            }
            Key::Esc if self.searching => self.searching = false,
            Key::Esc => return Some(Outcome::Close),
            Key::Focus { .. } => {
                self.searching = false;
                self.focus = match self.focus {
                    StatsFocus::List => StatsFocus::Tabs,
                    _ => StatsFocus::List,
                };
            }
            Key::Pick(by) => {
                let n = SECTIONS.len() as isize;
                self.tab = (self.tab as isize + by).rem_euclid(n) as usize;
                self.settle(0, count, page);
            }
            Key::Step(by) => self.step(by, count, page),
            Key::Page(by) => self.step(by * page.max(1) as isize, count, page),
            Key::First => self.settle(0, count, page),
            Key::Last => self.settle(usize::MAX, count, page),
            Key::Search => self.searching = true,
            Key::Enter if self.focus != StatsFocus::List => self.focus = StatsFocus::List,
            Key::Enter => return rows.get(self.selected).map(|r| Outcome::Edit(r.stage)),
        }
        None
    }

    /// Scroll the list of `count` by `rows`. The selection stays on a row
    /// shown, so Enter never acts on one out of sight.
    fn scroll_by(&mut self, rows: isize, count: usize, page: usize) {
        let page = page.max(1);
        let last = count.saturating_sub(page);
        self.first = self.first.saturating_add_signed(rows).min(last);
        let shown = self.first + page - 1;
        self.settle(self.selected.clamp(self.first, shown), count, page);
    }

    fn step(&mut self, by: isize, count: usize, page: usize) {
        self.searching = false;
        self.focus = StatsFocus::List;
        let at = (self.selected as isize + by).clamp(0, count.saturating_sub(1) as isize);
        self.settle(at as usize, count, page);
    }

    /// A left click on `hit`, over `rows` with `page` of them showing.
    fn click(&mut self, hit: StatsHit, rows: &[Row], page: usize) -> Option<Outcome> {
        match hit {
            StatsHit::Tab(i) if i < SECTIONS.len() => {
                self.focus = StatsFocus::Tabs;
                self.tab = i;
                self.settle(0, rows.len(), page);
                None
            }
            StatsHit::Query => {
                self.searching = true;
                None
            }
            StatsHit::Row(i) => {
                let row = rows.get(i)?;
                self.searching = false;
                self.focus = StatsFocus::List;
                self.settle(i, rows.len(), page);
                Some(Outcome::Edit(row.stage))
            }
            _ => None,
        }
    }

    /// What the panel shows of project `name`, its rows `rows`.
    fn view(&self, name: &str, rows: Vec<Row>) -> StatsView {
        let label = |key: &Key| {
            match key {
                Key::Focus { .. } => "focus",
                Key::Enter => "change",
                Key::Search => "find",
                Key::Keys => "keys",
                Key::Esc => self.esc_word(),
                _ => "",
            }
            .to_owned()
        };
        let col = |title: &str, width: i32| StatsColumn {
            title: title.to_owned(),
            width,
            right: false,
        };
        let note = match (rows.is_empty(), self.query.is_empty()) {
            (true, false) => Some(("No setting matches".to_owned(), false)),
            _ => None,
        };
        let selected = (self.focus == StatsFocus::List && !rows.is_empty())
            .then(|| self.selected.min(rows.len() - 1));
        StatsView {
            title: format!("Project settings \u{b7} {name}"),
            tabs: SECTIONS.map(String::from).to_vec(),
            tab: self.tab,
            scope: None,
            back: false,
            focus: self.focus,
            query: self.query.line(),
            searching: self.searching,
            placeholder: "Find a setting\u{2026}".into(),
            columns: vec![vec![
                col("Stage", 90),
                col("Agent", 0),
                col("Skills", 220),
                col("Machine", 150),
            ]],
            header: true,
            rows: (rows.into_iter())
                .map(|r| StatsRow {
                    set: 0,
                    cells: r.cells,
                    heading: false,
                    delete: false,
                })
                .collect(),
            first: self.first,
            selected,
            note,
            hints: (key_table::hints(KEYS, &self.key_ctx(), label).into_iter())
                .map(|(k, w)| (k.to_owned(), w))
                .collect(),
            keys: match self.keys {
                true => key_table::joined(key_table::f1_rows(KEYS)),
                false => Vec::new(),
            },
            hover: self.hover,
        }
    }
}

impl Gerdr {
    /// What the Agents section knows past the project.
    fn settings_known(&self) -> Known<'_> {
        Known {
            agents: &self.launcher.cli_agents,
            skills: &self.settings.skills,
            machines: self.machines.saved.keys().cloned().collect(),
        }
    }

    /// The open panel's rows, as the search leaves them, and its project's
    /// name.
    fn settings_rows(&self) -> Option<(String, Vec<Row>)> {
        let panel = self.ui.overlays.project_settings.as_ref()?;
        let project = self.projects.project(&panel.project)?;
        let rows = agent_rows(&project.workflow, &self.settings_known());
        Some((project.name.clone(), panel.found(rows)))
    }

    /// How many rows the panel's list shows.
    fn settings_page(&self) -> usize {
        chrome::stats_page(self.output_size())
    }

    /// Open the panel on the project `id`, or the shown one; or close it,
    /// open on that one already.
    pub(crate) fn toggle_project_settings(&mut self, id: Option<String>) {
        let Some(id) = id.or_else(|| self.project.clone()) else {
            return self.show_warning("Open a project to see its settings".into());
        };
        if self.projects.project(&id).is_none() {
            return self.show_error(format!("There is no project {id}"));
        }
        if (self.ui.overlays.project_settings.as_ref()).is_some_and(|p| p.project == id) {
            return self.close_project_settings();
        }
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.worktrees.close();
        self.ui.overlays.project_menu = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.ai_stats = None;
        self.ui.overlays.ai_stats_behind = None;
        self.ui.overlays.tasks_panel = None;
        self.close_machines();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.project_settings = Some(SettingsPanel::new(id));
        self.refresh_pointer_focus();
    }

    pub(crate) fn close_project_settings(&mut self) {
        self.ui.overlays.project_settings = None;
        self.refresh_pointer_focus();
    }

    /// The panel as the last frame drew it, while it is open.
    pub(crate) fn project_settings_drawn(&self) -> Option<&chrome::StatsLayout> {
        let drawn = self.chrome.drawn().settings.as_ref();
        drawn.filter(|_| self.ui.overlays.project_settings.is_some())
    }

    /// What the panel shows, while it is open.
    pub(crate) fn project_settings_view(&self) -> Option<StatsView> {
        let (name, rows) = self.settings_rows()?;
        Some(
            self.ui
                .overlays
                .project_settings
                .as_ref()?
                .view(&name, rows),
        )
    }

    fn project_settings_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let page = self.settings_page();
        // Its project gone, nothing shows: any key closes it.
        let Some((_, rows)) = self.settings_rows() else {
            return Some(Outcome::Close);
        };
        let panel = self.ui.overlays.project_settings.as_mut()?;
        panel.key(mods, sym, typed, &rows, page)
    }

    fn apply_project_settings(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Close => self.close_project_settings(),
            Outcome::Edit(stage) => self.open_stage_settings(stage),
        }
    }

    /// Open the menu choosing `stage`'s settings, under its row.
    fn open_stage_settings(&mut self, stage: Stage) {
        let Some(id) = (self.ui.overlays.project_settings.as_ref()).map(|p| p.project.clone())
        else {
            return;
        };
        let Some(project) = self.projects.project(&id) else {
            return;
        };
        let items = stage_menu(&id, stage, &project.workflow, &self.settings_known());
        let anchor = self.settings_rows().and_then(|(_, rows)| {
            let i = rows.iter().position(|r| r.stage == stage)?;
            let layout = self.project_settings_drawn()?;
            let (_, rect) = layout.rows.iter().find(|(r, _)| *r == i)?;
            Some(*rect)
        });
        let anchor = anchor.or_else(|| self.project_settings_drawn().map(|l| l.list));
        if let Some(anchor) = anchor {
            self.open_menu(MenuSpec { anchor, items });
        }
    }

    /// Make `change` to a project's settings, saved at once, with a toast
    /// saying so and offering it undone.
    pub(crate) fn change_project_setting(&mut self, change: Change) {
        let Change {
            project: id,
            stage,
            to,
            reopen,
        } = change;
        let Some(project) = self.projects.projects.iter_mut().find(|p| p.id == id) else {
            return self.show_error(format!("There is no project {id}"));
        };
        let was = current(&project.workflow, stage, &to);
        if was == to {
            return;
        }
        put(&mut project.workflow, stage, to.clone());
        if !self.projects.save_projects(std::slice::from_ref(&id)) {
            return self.show_error("gerdr couldn't write the project's file".into());
        }
        let undo = Change {
            project: id,
            stage,
            to: was,
            reopen: false,
        };
        let undo = MenuAction::ProjectSetting(Box::new(undo));
        self.toast_with(
            told(stage, &to),
            Level::Success,
            Some(("Undo".into(), undo)),
        );
        if reopen && self.ui.overlays.project_settings.is_some() {
            self.open_stage_settings(stage);
        }
    }

    /// A left click while the panel is open.
    fn project_settings_click(&mut self, pos: Point<f64, Logical>) {
        let (Some(view), Some(layout)) = (
            self.project_settings_view(),
            self.project_settings_drawn().cloned(),
        ) else {
            return;
        };
        let outcome = match chrome::stats_hit(&view, &layout, pos) {
            Some(StatsHit::Hint(i)) => {
                if let Some((keys, _)) = view.hints.get(i) {
                    self.press_hint(crate::overlay::Overlay::ProjectSettings, keys, pos);
                }
                return;
            }
            Some(hit) => {
                let page = self.settings_page();
                let Some((_, rows)) = self.settings_rows() else {
                    return;
                };
                let panel = self.ui.overlays.project_settings.as_mut();
                panel.and_then(|panel| panel.click(hit, &rows, page))
            }
            None => match self.toast_press(pos) {
                Some(ToastHit::Action(action)) => {
                    self.menu_action(action);
                    None
                }
                Some(_) => None,
                None => Some(Outcome::Close),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_project_settings(outcome);
        }
    }

    /// The wheel or the touchpad moved the list.
    fn project_settings_scroll(&mut self, motion: crate::ui::scroll::Motion) {
        let rows = self.motion_rows(motion, chrome::stats_row() as f64);
        let page = self.settings_page();
        let Some((_, all)) = self.settings_rows() else {
            return;
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.scroll_by(rows, all.len(), page);
        }
    }

    /// Put the list where its scrollbar's thumb was dragged: `pos` rows
    /// (in pixels) down.
    pub(crate) fn project_settings_scroll_to(&mut self, pos: f64) {
        let page = self.settings_page();
        let Some((_, all)) = self.settings_rows() else {
            return;
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            let row = (pos / chrome::stats_row() as f64).round() as isize;
            panel.scroll_by(row - panel.first as isize, all.len(), page);
        }
    }
}

pub(crate) struct SettingsPopup;

impl crate::overlay::Popup for SettingsPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the project settings", crate::Action::ProjectSettings, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.project_settings.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.project_settings_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.project_settings_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        let (Some(view), Some(layout)) = (g.project_settings_view(), g.project_settings_drawn())
        else {
            return false;
        };
        matches!(
            chrome::stats_hit(&view, layout, pos),
            Some(StatsHit::Tab(_) | StatsHit::Row(_) | StatsHit::Hint(_))
        )
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        let hit = (g.project_settings_view())
            .zip(g.project_settings_drawn())
            .and_then(|(view, layout)| chrome::stats_hit(&view, layout, pos));
        if let Some(panel) = g.ui.overlays.project_settings.as_mut() {
            panel.hover = hit;
        }
        None
    }

    fn unhover(&self, g: &mut Gerdr) {
        if let Some(panel) = g.ui.overlays.project_settings.as_mut() {
            panel.hover = None;
        }
    }

    fn scroll(&self, g: &mut Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.project_settings_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.project_settings_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_project_settings(outcome)
        }))
    }

    fn close(&self, g: &mut Gerdr) {
        g.close_project_settings();
    }

    // Over the others, it makes way for the panel asked for.
    fn makes_way(&self, g: &mut Gerdr, action: &crate::Action) {
        if crate::overlay::opens_panel(action) || *action == crate::Action::Tasks {
            g.close_project_settings();
        }
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::stats_field(
            &g.project_settings_view()?,
            g.project_settings_drawn()?,
            g.scale(),
        )
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        Some(&mut g.ui.overlays.project_settings.as_mut()?.query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::cli::CliAgent;

    fn agent(name: &str, command: &str) -> CliAgent {
        CliAgent {
            name: name.into(),
            command: command.into(),
            icon: crate::agents::icons::AgentIcon::Generic,
        }
    }

    fn known<'a>(agents: &'a [CliAgent], skills: &'a skills::Settings) -> Known<'a> {
        Known {
            agents,
            skills,
            machines: vec!["box".into()],
        }
    }

    #[test]
    fn an_unset_reviewer_says_which_agent_it_gets_and_why() {
        let agents = [agent("Claude Code", "claude"), agent("Codex", "codex")];
        let skills = skills::Settings::default();
        let rows = agent_rows(&Workflow::default(), &known(&agents, &skills));
        let ai = rows.iter().find(|r| r.stage == Stage::AiReview).unwrap();
        assert_eq!(ai.cells[1], "Codex (first installed but Build's, default)");
        let mut set = Workflow::default();
        set.agents.insert(Stage::AiReview, "Claude Code".into());
        let rows = agent_rows(&set, &known(&agents, &skills));
        let ai = rows.iter().find(|r| r.stage == Stage::AiReview).unwrap();
        // Build's agent too: AI review would be refused.
        assert!(ai.cells[1].starts_with("Claude Code (refused"));
        set.allow_same_reviewer = true;
        let rows = agent_rows(&set, &known(&agents, &skills));
        let ai = rows.iter().find(|r| r.stage == Stage::AiReview).unwrap();
        assert_eq!(ai.cells[1], "Claude Code");
        // Verify starts no agent, but runs on a machine.
        let verify = rows.iter().find(|r| r.stage == Stage::Verify).unwrap();
        assert_eq!(verify.cells[1], "\u{2014}");
        assert_eq!(verify.cells[3], "This machine (default)");
    }

    #[test]
    fn a_change_puts_its_setting_and_its_undo_puts_back_what_was() {
        let mut w = Workflow::default();
        let to = Setting::Agent(Some("Claude Code".into()));
        let was = current(&w, Stage::AiReview, &to);
        put(&mut w, Stage::AiReview, to.clone());
        assert_eq!(
            w.agents.get(&Stage::AiReview).map(String::as_str),
            Some("Claude Code")
        );
        assert_eq!(was, Setting::Agent(None));
        put(&mut w, Stage::AiReview, was);
        assert!(w.agents.is_empty());
    }

    #[test]
    fn a_skill_picked_is_ticked_and_picked_again_goes() {
        let agents = [agent("Claude Code", "claude")];
        let skills = skills::Settings::default();
        let mut w = Workflow::default();
        w.skills.insert(Stage::Build, vec!["tdd".into()]);
        let items = stage_menu("p", Stage::Build, &w, &known(&agents, &skills));
        let tdd = items.iter().find(|i| i.label == "\u{2713} tdd").unwrap();
        let MenuAction::ProjectSetting(change) = &tdd.action else {
            panic!("not a setting");
        };
        assert_eq!(change.to, Setting::Skills(Some(Vec::new())));
        assert!(change.reopen);
        let other = items.iter().find(|i| i.label == "grilling").unwrap();
        let MenuAction::ProjectSetting(change) = &other.action else {
            panic!("not a setting");
        };
        let both = vec!["tdd".to_owned(), "grilling".to_owned()];
        assert_eq!(change.to, Setting::Skills(Some(both)));
    }

    #[test]
    fn a_skill_unticked_from_the_defaults_leaves_the_others() {
        let skills = skills::Settings::default();
        let items = stage_menu(
            "p",
            Stage::Build,
            &Workflow::default(),
            &known(&[], &skills),
        );
        let tdd = items.iter().find(|i| i.label == "\u{2713} tdd").unwrap();
        let MenuAction::ProjectSetting(change) = &tdd.action else {
            panic!("not a setting");
        };
        let left = vec!["diagnosing-bugs".to_owned()];
        assert_eq!(change.to, Setting::Skills(Some(left)));
    }

    #[test]
    fn scrolled_the_selection_stays_on_a_row_shown() {
        let mut panel = SettingsPanel::new("p".into());
        panel.scroll_by(3, 10, 4);
        assert_eq!((panel.first, panel.selected), (3, 3));
        panel.settle(9, 10, 4);
        panel.scroll_by(-6, 10, 4);
        assert_eq!((panel.first, panel.selected), (0, 3));
    }

    #[test]
    fn its_keys_hold_together() {
        let ctxs = [false, true].map(|searching| KeyCtx {
            searching,
            on_list: true,
        });
        key_table::check(KEYS, &ctxs);
    }
}
