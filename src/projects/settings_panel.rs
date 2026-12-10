//! The project settings panel: what a project's settings are, and what a
//! setting left unset comes to, changed in place without editing the
//! project file by hand. It opens with the prefix, then `.`, or "Project
//! settings" in the switcher, on the shown project, and is painted through
//! the stats panel's table (`chrome::stats`): a tab per section, the rows
//! under it, and the search beside the tabs.
//!
//! The Agents section has a row per stage that starts an agent, or runs on
//! a machine: its agent, the skills its agent is told to use and its
//! machine. Repos has the project's repositories, each with what it checks,
//! sets up, runs in a sandbox, cleans up and copies, a line a row; Flow how
//! features go, Sandbox what their sandboxes are told, Project its start and stop
//! commands, ticket repositories and folders on machines (what they list is
//! `settings_rows`). Enter or a click on a row opens a menu of what it can
//! be, the one in use ticked, or edits it in place: Enter saves what was
//! typed, and so does leaving it; Esc leaves it as it was. F10 opens a
//! row's menu, with what keeps it and the shared file together. Each change
//! saves at once, with an Undo on the toast saying so. What is not set says
//! what it comes to, and why: "Codex (first installed but Build's)".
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
    chrome::{self, StatsColumn, StatsEdit, StatsFocus, StatsHit, StatsRow, StatsView},
    ui::key_table::{self, Binding, alias},
    ui::menu::{MenuAction, MenuSpec},
    ui::text_field::{Edit, PASTE, TextField},
    ui::toast::{Level, ToastHit},
};

use super::settings_rows::{self as rows, AGENTS, Known, REPOS, Row, SECTIONS};
pub use super::settings_rows::{Change, Item, List, Look, Place, Setting};

/// What a key or a click asks of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Close,
    /// Change this row: in place, or from its menu.
    Enter(Item),
    /// Open this row's menu.
    Menu(Item),
    /// Take away what this row is set to.
    Remove(Item),
    /// Save the field being edited.
    Save,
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
    Menu,
    Remove,
    Search,
    Keys,
    Esc,
}

/// What the keys read of the panel now.
struct KeyCtx {
    searching: bool,
    on_list: bool,
    /// The selected row is set to something Del takes away.
    removable: bool,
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
        f1: "Change the selected row",
    },
    Binding {
        chord: "F10",
        does: |c| c.on_list.then_some(Key::Menu),
        footer: true,
        f1: "Open the selected row's menu",
    },
    alias("Shift+F10", |c: &KeyCtx| c.on_list.then_some(Key::Menu)),
    alias("Menu", |c: &KeyCtx| c.on_list.then_some(Key::Menu)),
    Binding {
        chord: "Del",
        does: |c| (c.on_list && !c.searching && c.removable).then_some(Key::Remove),
        footer: true,
        f1: "Remove what the selected row is set to, pressed twice",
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

/// The keys of a field being edited, past what it takes.
const EDIT_KEYS: &[Binding<(), Key>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Save what was typed",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Leave it as it was",
    },
    alias("Tab", |_| Some(Key::Enter)),
    alias("Shift+Tab", |_| Some(Key::Enter)),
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
    /// The row edited in place, and what is typed there.
    edit: Option<(Item, TextField)>,
    /// What the row edited held as it opened: it isn't saved over another.
    edit_was: String,
    /// The row Del was pressed on once.
    armed: Option<Item>,
    /// The project's repositories, or why they couldn't be found; none
    /// while they are looked for.
    repos: Option<Result<Look, String>>,
    /// Where it was opened at, and the repositories that come first there,
    /// until they are found.
    at: Option<(Place, Vec<String>)>,
    /// The feature whose sandbox goes on starting once it closes: it was
    /// opened for want of commands.
    then_sandbox: Option<String>,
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

    fn key_ctx(&self, rows: &[Row]) -> KeyCtx {
        KeyCtx {
            removable: rows.get(self.selected).is_some_and(|r| r.removable),
            searching: self.searching,
            on_list: self.focus == StatsFocus::List,
        }
    }

    /// What Esc does now, as the footer says it.
    fn esc_word(&self) -> &'static str {
        if self.armed.is_some() {
            "cancel"
        } else if !self.query.is_empty() {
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
        if let Some((_, field)) = &mut self.edit {
            match key_table::press(EDIT_KEYS, &(), mods, sym) {
                Some(Key::Enter) => return Some(Outcome::Save),
                Some(_) => self.edit = None,
                None => {
                    field.key(mods, sym, typed);
                }
            }
            return None;
        }
        if sym.is_modifier_key() {
            return None;
        }
        // Any key but Del again takes back a first Del.
        let armed = self.armed.take();
        let count = rows.len();
        // Rows may have gone since, elsewhere.
        self.settle(self.selected, count, page);
        let Some(key) = key_table::press(KEYS, &self.key_ctx(rows), mods, sym) else {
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
            Key::Esc if armed.is_some() => {}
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
            Key::Enter => {
                return rows
                    .get(self.selected)
                    .map(|r| Outcome::Enter(r.item.clone()));
            }
            Key::Menu => {
                return rows
                    .get(self.selected)
                    .map(|r| Outcome::Menu(r.item.clone()));
            }
            Key::Remove => {
                let item = rows.get(self.selected)?.item.clone();
                if armed.as_ref() == Some(&item) {
                    return Some(Outcome::Remove(item));
                }
                self.armed = Some(item);
            }
        }
        None
    }

    /// Scroll the list of `count` by `rows`. The selection stays on a row
    /// shown, so Enter never acts on one out of sight.
    fn scroll_by(&mut self, rows: isize, count: usize, page: usize) {
        // The field being edited stays in view.
        if self.edit.is_some() {
            return;
        }
        self.armed = None;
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
        self.armed = None;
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
                Some(Outcome::Enter(row.item.clone()))
            }
            _ => None,
        }
    }

    /// What the panel shows of project `name`, its rows `rows`.
    fn view(&self, name: &str, rows: Vec<Row>) -> StatsView {
        let ctx = self.key_ctx(&rows);
        let label = |key: &Key| {
            match key {
                Key::Focus { .. } => "focus",
                Key::Enter => "change",
                Key::Menu => "more",
                Key::Remove if self.armed.is_some() => "again to remove",
                Key::Remove => "remove",
                Key::Search => "find",
                Key::Keys => "keys",
                Key::Esc => self.esc_word(),
                _ => "",
            }
            .to_owned()
        };
        let note = match (&self.repos, rows.is_empty(), self.query.is_empty()) {
            (None, ..) if self.tab == REPOS => {
                Some(("Looking for the repositories\u{2026}".to_owned(), false))
            }
            // What is set still shows, to be changed.
            (Some(Err(why)), true, _) if self.tab == REPOS => {
                Some((format!("Couldn't find the repositories: {why}"), true))
            }
            (_, true, false) => Some(("No setting matches".to_owned(), false)),
            (_, true, true) => Some(("The project has no repositories".to_owned(), false)),
            _ => None,
        };
        let edit = self.edit.as_ref().and_then(|(item, field)| {
            Some(StatsEdit {
                row: rows.iter().position(|r| item.edits_at(&r.item))?,
                cell: 1,
                line: field.line(),
                placeholder: item.placeholder().to_owned(),
            })
        });
        let widths: &[i32] = match self.tab {
            AGENTS => &[90, 0, 220, 150],
            REPOS => &[230, 0, 130, 120],
            _ => &[220, 0, 120],
        };
        let columns = (rows::columns(self.tab).iter().zip(widths))
            .map(|(title, width)| StatsColumn {
                title: (*title).to_owned(),
                width: *width,
                right: false,
            })
            .collect();
        let hints = match self.edit {
            Some(_) => key_table::hints(EDIT_KEYS, &(), |key| {
                match key {
                    Key::Enter => "save",
                    _ => "leave as it was",
                }
                .to_owned()
            }),
            None => key_table::hints(KEYS, &ctx, label),
        };
        let mut rows = rows;
        if let Some((item, _)) = &self.edit
            && let Some(label) = item.editing()
            && let Some(at) = &edit
        {
            rows[at.row].cells[0] = label;
        }
        let selected = (self.focus == StatsFocus::List && !rows.is_empty())
            .then(|| self.selected.min(rows.len() - 1));
        StatsView {
            title: match self.tab {
                AGENTS => format!("Project settings \u{b7} {name} \u{b7} only yours, never shared"),
                _ => format!("Project settings \u{b7} {name}"),
            },
            tabs: SECTIONS.map(String::from).to_vec(),
            tab: self.tab,
            scope: None,
            back: false,
            focus: self.focus,
            query: self.query.line(),
            searching: self.searching,
            placeholder: "Find a setting\u{2026}".into(),
            columns: vec![columns],
            header: true,
            rows: (rows.into_iter())
                .map(|r| StatsRow {
                    cells: match self.armed.as_ref() == Some(&r.item) {
                        // What it is stays said, what Del does in its value.
                        true => (r.cells.into_iter().enumerate())
                            .map(|(i, cell)| match i {
                                1 => "Press Del again to remove it".to_owned(),
                                _ => cell,
                            })
                            .collect(),
                        false => r.cells,
                    },
                    ..StatsRow::default()
                })
                .collect(),
            first: self.first,
            selected,
            note,
            hints: (hints.into_iter())
                .map(|(k, w)| (k.to_owned(), w))
                .collect(),
            keys: match self.keys {
                true => key_table::joined(key_table::f1_rows(KEYS)),
                false => Vec::new(),
            },
            keys_title: "Keys in the project settings".into(),
            edit,
            hover: self.hover,
        }
    }
}

impl Gerdr {
    /// What the open panel knows past its project.
    fn settings_known(&self) -> Known<'_> {
        let panel = self.ui.overlays.project_settings.as_ref();
        let shown = panel.is_some_and(|p| self.project.as_deref() == Some(p.project.as_str()));
        let look = panel.and_then(|p| p.repos.as_ref()?.as_ref().ok());
        Known {
            agents: &self.launcher.cli_agents,
            skills: &self.settings.skills,
            machines: self.machines.saved.keys().cloned().collect(),
            repos: look.map_or(&[], |l| &l.repos),
            pages: look.map_or(&[], |l| &l.pages),
            listening: panel.and_then(|p| rows::listening(&self.view, &p.project)),
            shown,
            // Only the shown project is set against its shared file.
            marks: match shown {
                true => self.life.shared.marks(),
                false => &[],
            },
            home: crate::home_dir(),
        }
    }

    /// The open panel's rows, as the search leaves them, and its project's
    /// name.
    fn settings_rows(&self) -> Option<(String, Vec<Row>)> {
        let panel = self.ui.overlays.project_settings.as_ref()?;
        let project = self.projects.project(&panel.project)?;
        let rows = rows::rows(panel.tab, project, &self.settings_known());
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
        if !self.save_project_field() {
            return;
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
        self.ui.overlays.project_settings = Some(SettingsPanel::new(id.clone()));
        if self.project.as_deref() == Some(id.as_str()) {
            self.refresh_shared_marks();
        }
        self.find_settings_repos(id);
        self.refresh_pointer_focus();
    }

    /// Open the panel on project `project` at `to`, for feature `slug` of it
    /// if one is given: at its repositories first.
    pub(crate) fn open_project_commands(&mut self, project: &str, slug: Option<&str>, to: Place) {
        let panel = self.ui.overlays.project_settings.as_ref();
        if !panel.is_some_and(|p| p.project == project) {
            self.toggle_project_settings(Some(project.to_owned()));
        } else if !self.save_project_field() {
            return;
        }
        let feature = slug.and_then(|slug| self.feature(project, slug));
        let repos: Vec<String> = (feature.into_iter())
            .flat_map(|f| f.touched())
            .filter(|r| r.project.is_none())
            .map(|r| r.name.clone())
            .collect();
        if let Some(panel) = self.ui.overlays.project_settings.as_mut()
            && panel.project == project
        {
            panel.query.clear();
            panel.searching = false;
            panel.focus = StatsFocus::List;
            panel.tab = rows::place_tab(to);
            panel.at = Some((to, repos));
        }
        self.settle_settings_place();
    }

    /// Select the row the panel was opened at.
    fn settle_settings_place(&mut self) {
        let Some((_, all)) = self.settings_rows() else {
            return;
        };
        let page = self.settings_page();
        if let Some(panel) = self.ui.overlays.project_settings.as_mut()
            && let Some((to, repos)) = &panel.at
            // Gone elsewhere meanwhile, the selection stays there.
            && panel.tab == rows::place_tab(*to)
        {
            let at = rows::place_row(*to, &all, repos);
            panel.settle(at, all.len(), page);
        }
    }

    /// Have the sandbox of feature `slug` go on starting once the open panel
    /// closes, with commands to run then.
    pub(crate) fn sandbox_after_settings(&mut self, slug: &str) {
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.then_sandbox = Some(slug.to_owned());
        }
    }

    /// The service commands seen in the terminals of `project`, each with
    /// its folder: what its sandbox commands can be.
    fn commands_seen_running(&self, project: &str) -> Vec<(std::path::PathBuf, String)> {
        let Some(p) = self.projects.project(project) else {
            return Vec::new();
        };
        let mut seen = Vec::new();
        for record in &p.workspaces {
            for pane in &record.panes {
                let Some(command) = pane.restart_command() else {
                    continue;
                };
                if self.may_be_service(command) {
                    let dir = pane.cwd.as_ref().unwrap_or(&record.dir);
                    seen.push((dir.clone(), command.to_owned()));
                }
            }
        }
        seen
    }

    /// Run the command of the panel's row `item`, in a tab of the shown
    /// project in its repository's folder. The panel closes, to show it.
    pub(crate) fn run_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        let Some((dir, command)) = rows::run_of(project, &item, self.settings_known().repos) else {
            return;
        };
        if self.workspaces.is_empty() {
            return self.show_warning("Open a workspace first, for the command's tab".into());
        }
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.then_sandbox = None;
        }
        self.close_project_settings();
        let w =
            (self.workspaces.iter().position(|ws| ws.dir == dir)).unwrap_or(self.active_workspace);
        self.new_tab_running(w, &dir, command);
    }

    /// The pages of `project`'s sandbox app were set: its running sandboxes
    /// open them from now, with no restart. Emptied, they open what their
    /// commands told of as they started.
    fn sandbox_pages_set(&mut self, project: &str) {
        let Some(w) = self.projects.project(project).map(|p| p.workflow.clone()) else {
            return;
        };
        for (slug, change) in rows::pages_changed(&self.view, project, &w) {
            self.sandbox_change::<()>(project, &slug, change);
        }
    }

    /// Look for the repositories of project `id`, off the event loop, for
    /// the panel's Repos section.
    fn find_settings_repos(&mut self, id: String) {
        let Some(project) = self.projects.project(&id) else {
            return;
        };
        let (dirs, ignore, bases) = crate::features::root_search(project);
        let search = rows::Search {
            dirs,
            others: self.projects.other_projects_dirs(&id),
            ignore,
            bases,
            seen: self.commands_seen_running(&id),
            run: project.workflow.run.clone(),
        };
        self.feature_work(None, move |_| crate::features::Done::SettingsRepos {
            result: search.look(),
            project: id,
        });
    }

    /// The repositories of `project` were looked for: dropped when its
    /// panel closed, as a new one looks again.
    pub(crate) fn settings_repos_found(&mut self, project: &str, result: Result<Look, String>) {
        if let Err(why) = &result {
            tracing::warn!("finding the repositories of {project}: {why}");
        }
        let panel = self.ui.overlays.project_settings.as_mut();
        if let Some(panel) = panel.filter(|p| p.project == project) {
            let failed = result.as_ref().err().cloned();
            panel.repos = Some(result);
            // What it was opened for shows no note saying so.
            if let Some(why) = failed
                && panel.tab == REPOS
            {
                self.show_error(format!("Couldn't find the repositories: {why}"));
            }
        }
        self.settle_settings_place();
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.at = None;
        }
    }

    /// Close the panel, what is typed in its field saved first; it stays
    /// open on what can't be.
    pub(crate) fn close_project_settings(&mut self) {
        if !self.save_project_field() {
            return;
        }
        let panel = self.ui.overlays.project_settings.take();
        self.refresh_pointer_focus();
        // What it was opened for goes on, if there is what to run.
        if let Some(panel) = panel
            && let Some(slug) = panel.then_sandbox
            && self.sandbox_has_commands(&panel.project, &slug)
        {
            self.ask_start_sandbox(&panel.project, &slug);
        }
    }

    /// Project `project`'s settings changed elsewhere: what the panel has
    /// open on a row of them is another's, maybe.
    pub(crate) fn settings_panel_stale(&mut self, project: &str) {
        let panel = self.ui.overlays.project_settings.as_mut();
        if let Some(panel) = panel.filter(|p| p.project == project) {
            panel.armed = None;
            self.close_menu();
        }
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
            Outcome::Enter(item) => self.enter_project_setting(item),
            Outcome::Menu(item) => self.open_setting_menu(item),
            Outcome::Remove(item) => {
                if let Some(project) = self.settings_project()
                    && let Some(to) = rows::removed(project, &item)
                {
                    let project = project.id.clone();
                    self.change_project_setting(Change {
                        project,
                        to,
                        reopen: false,
                    });
                }
            }
            Outcome::Save => {
                self.save_project_field();
            }
        }
    }

    /// The open panel's project.
    fn settings_project(&self) -> Option<&super::Project> {
        let panel = self.ui.overlays.project_settings.as_ref()?;
        self.projects.project(&panel.project)
    }

    /// Change the row `item`: a switch turns, a line is edited in place,
    /// the rest is picked from its menu.
    fn enter_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        match item {
            Item::Stage(_) | Item::Repo(_) | Item::AddLine(_) | Item::Ship | Item::Retro => {
                self.open_setting_menu(item)
            }
            // A page found can be picked.
            Item::Page(None) if !self.settings_known().pages.is_empty() => {
                self.open_setting_menu(item)
            }
            Item::SameReviewer => {
                let to = Setting::SameReviewer(!project.workflow.allow_same_reviewer);
                let project = project.id.clone();
                self.change_project_setting(Change {
                    project,
                    to,
                    reopen: false,
                });
            }
            item => self.edit_project_setting(item),
        }
    }

    /// Edit the row `item` in place.
    pub(crate) fn edit_project_setting(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        let Some(text) = rows::field_text(project, &item) else {
            if matches!(item, Item::Line(_, _, Some(_))) {
                self.show_warning(
                    "It takes several lines: edit it in the project's settings file".into(),
                );
            }
            return;
        };
        let at = self.settings_rows().and_then(|(_, rows)| {
            let at = rows.iter().position(|r| item.edits_at(&r.item))?;
            Some((at, rows.len()))
        });
        let page = self.settings_page();
        let Some(panel) = self.ui.overlays.project_settings.as_mut() else {
            return;
        };
        panel.searching = false;
        panel.focus = StatsFocus::List;
        if let Some((at, count)) = at {
            panel.settle(at, count, page);
            panel.edit = Some((item, TextField::from(text.clone())));
            panel.edit_was = text;
        }
    }

    /// Save what is typed in the panel's field and leave it: whether it
    /// was left. What can't be set is said, and stays to be put right.
    pub(crate) fn save_project_field(&mut self) -> bool {
        let panel = self.ui.overlays.project_settings.as_ref();
        let Some((item, text)) = panel
            .and_then(|p| p.edit.as_ref())
            .map(|(item, field)| (item.clone(), field.to_string()))
        else {
            return true;
        };
        let was = panel.map(|p| p.edit_was.clone());
        let to = match self.settings_project() {
            // Its row may be another's by now.
            Some(project) if rows::field_text(project, &item) != was => {
                Err("This setting changed elsewhere: press Esc to leave it".into())
            }
            Some(project) => rows::typed(project, &item, &text, &self.settings_known())
                .map(|to| to.map(|to| (project.id.clone(), to))),
            None => Ok(None),
        };
        let to = match to {
            Ok(to) => to,
            Err(why) => {
                self.show_error(why);
                return false;
            }
        };
        if let Some(panel) = self.ui.overlays.project_settings.as_mut() {
            panel.edit = None;
        }
        if let Some((project, to)) = to {
            self.change_project_setting(Change {
                project,
                to,
                reopen: false,
            });
        }
        true
    }

    /// Open the menu of the row `item`, under it.
    fn open_setting_menu(&mut self, item: Item) {
        let Some(project) = self.settings_project() else {
            return;
        };
        let items = rows::menu(project, &item, &self.settings_known());
        // Nothing to pick: its edit says why, if there is a why.
        if items.is_empty() {
            return self.edit_project_setting(item);
        }
        let anchor = self.settings_rows().and_then(|(_, rows)| {
            let i = rows.iter().position(|r| r.item == item)?;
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
            to,
            reopen,
        } = change;
        if self.projects.file_changed(&id) {
            return self.toast_with(
                "The project file was edited outside gerdr: reload it to save here".into(),
                Level::Error,
                Some(("Reload".into(), MenuAction::ReloadProjects)),
            );
        }
        let Some(project) = self.projects.projects.iter_mut().find(|p| p.id == id) else {
            return self.show_error(format!("There is no project {id}"));
        };
        let was = rows::current(project, &to);
        if was == to {
            return;
        }
        rows::put(project, to.clone());
        if !self.projects.save_projects(std::slice::from_ref(&id)) {
            if let Some(project) = self.projects.project_mut(&id) {
                rows::put(project, was);
            }
            return self.show_error("gerdr couldn't write the project's file".into());
        }
        if matches!(to, Setting::Pages(..)) {
            self.sandbox_pages_set(&id);
        }
        let undo = Change {
            project: id.clone(),
            to: was,
            reopen: false,
        };
        let undo = MenuAction::ProjectSetting(Box::new(undo));
        self.toast_with(rows::told(&to), Level::Success, Some(("Undo".into(), undo)));
        if self.project.as_deref() == Some(id.as_str()) {
            self.refresh_shared_marks();
        }
        if reopen
            && self.ui.overlays.project_settings.is_some()
            && let Setting::Skills(stage, _) = to
        {
            self.open_setting_menu(Item::Stage(stage));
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
        let hit = chrome::stats_hit(&view, &layout, pos);
        // A press in the field places its caret (see `field_spot`); one off
        // it leaves it, saved, but for a hint, which is its key.
        match hit {
            Some(StatsHit::Edit) => return,
            Some(StatsHit::Hint(_)) | None => {}
            Some(_) => {
                if !self.save_project_field() {
                    return;
                }
            }
        }
        let outcome = match hit {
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

/// Whether the pointer at `pos` is a hand over the panel.
pub(crate) fn control(
    view: &StatsView,
    layout: &chrome::StatsLayout,
    pos: Point<f64, Logical>,
) -> bool {
    matches!(
        chrome::stats_hit(view, layout, pos),
        Some(StatsHit::Tab(_) | StatsHit::Row(_) | StatsHit::Hint(_))
    )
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
        control(&view, layout, pos)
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
        let panel = g.ui.overlays.project_settings.as_mut()?;
        match &mut panel.edit {
            Some((_, field)) => Some(field),
            None => Some(&mut panel.query),
        }
    }
}

/// The panel as the golden pictures show it.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::projects::settings_rows::RepoLook;
    use crate::projects::shared_sync::{Mark, SharedMark};

    /// Its Repos section, its Flow one armed for Del, and its Project one
    /// with a line being edited.
    pub(crate) fn views() -> [StatsView; 4] {
        let project: crate::projects::Project = serde_json::from_value(serde_json::json!({
            "id": "app", "name": "app", "session": "app", "created": 0, "last_used": 0,
            "before_start": "docker compose up -d",
            "tickets": [{"repo": "acme/board", "project": 3}],
            "workflow": {
                "base": {"api": "develop"},
                "ignore": ["docs"],
                "verify_timeout": 900,
                "verify": {"api": ["cargo test", "cargo clippy -- -D warnings"]},
                "run": {"api": ["./runlocal.sh"]},
                "sandbox_pages": [{"name": "App", "url": "http://localhost:3000"}],
                "sandbox_outside": [5432],
                "machine_folders": {"box": {"/home/me/app": "/srv/app"}},
            },
        }))
        .unwrap();
        let repos: Vec<RepoLook> = [("api", "develop"), ("docs", "main"), ("web", "main")]
            .map(|(name, base)| RepoLook {
                name: name.into(),
                main: format!("/src/{name}").into(),
                suggested: Default::default(),
                base: base.into(),
                branches: Ok(vec![base.into()]),
                optional: true,
            })
            .to_vec();
        let marks = [
            ("workflow.base", Mark::OnlyYours),
            ("before_start", Mark::SharedChanged),
        ]
        .map(|(key, mark)| SharedMark {
            key: key.into(),
            label: key.into(),
            mark,
            record: None,
        });
        let known = Known {
            agents: &[],
            skills: &Default::default(),
            machines: vec!["box".into()],
            repos: &repos,
            marks: &marks,
            pages: &[],
            listening: Some(vec![3000, 8000]),
            shown: true,
            home: Some("/home/me".into()),
        };
        [REPOS, 2, 4, 3].map(|tab| {
            let mut panel = SettingsPanel::new("app".into());
            panel.tab = tab;
            panel.repos = Some(Ok(Look {
                repos: repos.clone(),
                pages: Vec::new(),
            }));
            let rows = rows::rows(tab, &project, &known);
            match tab {
                2 => {
                    panel.selected = 3;
                    panel.armed = Some(Item::Timeout);
                }
                4 => panel.edit = Some((Item::Before, "docker compose up -d --wait".into())),
                _ => {}
            }
            panel.view("app", rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            removable: true,
        });
        key_table::check(KEYS, &ctxs);
    }

    fn row(item: Item) -> Row {
        Row {
            item,
            cells: vec!["A".into(), "B".into(), String::new()],
            removable: true,
        }
    }

    fn press(panel: &mut SettingsPanel, sym: Keysym, rows: &[Row]) -> Option<Outcome> {
        panel.key(&ModifiersState::default(), sym, sym, rows, 10)
    }

    #[test]
    fn a_row_is_removed_by_the_second_del_in_a_row() {
        let rows = [row(Item::Before), row(Item::After)];
        let mut panel = SettingsPanel::new("p".into());
        assert_eq!(press(&mut panel, Keysym::Delete, &rows), None);
        // Moved off it, the next Del is a first one again.
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(press(&mut panel, Keysym::Delete, &rows), None);
        let shown = panel.view("app", rows.to_vec());
        assert_eq!(shown.rows[1].cells[1], "Press Del again to remove it");
        assert_eq!(
            press(&mut panel, Keysym::Delete, &rows),
            Some(Outcome::Remove(Item::After))
        );
    }

    #[test]
    fn a_field_takes_the_keys_until_enter_or_esc() {
        let rows = [row(Item::Before)];
        let mut panel = SettingsPanel::new("p".into());
        panel.edit = Some((Item::Before, "make u".into()));
        // Keys the list takes are typed, and it can't be scrolled away.
        press(&mut panel, Keysym::slash, &rows);
        press(&mut panel, Keysym::p, &rows);
        panel.scroll_by(3, 20, 4);
        assert_eq!(panel.first, 0);
        let shown = panel.view("app", rows.to_vec()).edit.unwrap();
        assert_eq!((shown.row, shown.cell), (0, 1));
        assert_eq!(shown.line, "make u/p");
        assert_eq!(
            press(&mut panel, Keysym::Return, &rows),
            Some(Outcome::Save)
        );
        // Esc leaves it as it was, and the panel open.
        assert_eq!(press(&mut panel, Keysym::Escape, &rows), None);
        assert!(panel.edit.is_none());
    }

    #[test]
    fn the_repositories_not_found_say_why() {
        let mut panel = SettingsPanel::new("p".into());
        panel.tab = REPOS;
        let note = |p: &SettingsPanel| p.view("app", Vec::new()).note.unwrap();
        assert!(note(&panel).0.starts_with("Looking for"));
        panel.repos = Some(Err("not a git repository".into()));
        let (text, error) = note(&panel);
        assert!(error && text.ends_with("not a git repository"));
        panel.repos = Some(Ok(Look::default()));
        assert!(!note(&panel).1);
    }
}
