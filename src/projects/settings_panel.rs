//! The project settings panel: what a project's settings are, and what a
//! setting left unset comes to, changed in place without editing the
//! project file by hand. It opens with the prefix, then `.`, or "Project
//! settings" in the switcher, on the shown project, and is painted through
//! the stats panel's table (`chrome::stats`): a tab per section, the rows
//! under it, and the search beside the tabs, which looks in every section.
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

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(all(test, feature = "desktop"))]
pub(crate) use desktop::control;

use xkeysym::Keysym;

use crate::{
    chrome::{self, StatsColumn, StatsEdit, StatsFocus, StatsHit, StatsRow, StatsView},
    geometry::{Logical, Point},
    keys::ModifiersState,
    ui::{
        key_table::{self, Binding, alias},
        text_field::{Edit, PASTE, TextField},
    },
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
        f1: "Reset the selected row, or remove it from its list, pressed twice",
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

    /// Whether what shows is what a search found, in every section.
    fn finding(&self) -> bool {
        !self.query.is_empty()
    }

    /// The rows that show of `project`: the section's, or what the search
    /// finds.
    fn rows(&self, project: &super::Project, known: &Known) -> Vec<Row> {
        if !self.finding() {
            return rows::rows(self.tab, project, known);
        }
        let query = self.query.to_lowercase();
        (rows::all_rows(project, known).into_iter())
            .filter(|r| r.cells.iter().any(|c| c.to_lowercase().contains(&query)))
            .collect()
    }

    /// Go to section `tab`, leaving the search.
    fn go_to(&mut self, tab: usize) {
        self.tab = tab;
        self.query.clear();
        self.searching = false;
        (self.first, self.selected) = (0, 0);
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
                self.go_to((self.tab as isize + by).rem_euclid(n) as usize);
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
                self.go_to(i);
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
        let finding = self.finding();
        let resets = (rows.get(self.selected)).is_some_and(|r| r.item.resets());
        // Where a row's value is: found ones name their section first.
        let value = if finding { 2 } else { 1 };
        let label = |key: &Key| {
            match key {
                Key::Focus { .. } => "focus",
                Key::Enter => "change",
                Key::Menu => "more",
                Key::Remove => match (self.armed.is_some(), resets) {
                    (true, true) => "again to reset",
                    (true, false) => "again to remove",
                    (false, true) => "reset",
                    (false, false) => "remove",
                },
                Key::Search => "find",
                Key::Keys => "keys",
                Key::Esc => self.esc_word(),
                _ => "",
            }
            .to_owned()
        };
        let in_repos = self.tab == REPOS && !finding;
        let note = match (&self.repos, rows.is_empty(), !finding) {
            // Theirs may be what it looks for.
            (Some(Err(why)), true, false) => Some((
                format!("No setting matches, but the repositories couldn't be found: {why}"),
                true,
            )),
            (None, true, false) => Some(("Looking for the repositories\u{2026}".to_owned(), false)),
            (None, ..) if in_repos => {
                Some(("Looking for the repositories\u{2026}".to_owned(), false))
            }
            // What is set still shows, to be changed.
            (Some(Err(why)), true, _) if in_repos => {
                Some((format!("Couldn't find the repositories: {why}"), true))
            }
            (_, true, false) => Some(("No setting matches".to_owned(), false)),
            (_, true, true) => Some(("The project has no repositories".to_owned(), false)),
            _ => None,
        };
        let edit = self.edit.as_ref().and_then(|(item, field)| {
            Some(StatsEdit {
                row: rows.iter().position(|r| item.edits_at(&r.item))?,
                cell: value,
                line: field.line(),
                placeholder: item.placeholder().to_owned(),
            })
        });
        let widths: &[i32] = match self.tab {
            _ if finding => &[80, 220, 0, 120],
            AGENTS => &[90, 0, 220, 150],
            REPOS => &[230, 0, 130, 120],
            _ => &[220, 0, 120],
        };
        let titles = match finding {
            true => &rows::FOUND,
            false => rows::columns(self.tab),
        };
        let columns = (titles.iter().zip(widths))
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
            rows[at.row].cells[value - 1] = label;
        }
        let selected = (self.focus == StatsFocus::List && !rows.is_empty())
            .then(|| self.selected.min(rows.len() - 1));
        StatsView {
            title: match self.tab {
                AGENTS if !finding => {
                    format!("Project settings \u{b7} {name} \u{b7} only yours, never shared")
                }
                _ => format!("Project settings \u{b7} {name}"),
            },
            tabs: SECTIONS.map(String::from).to_vec(),
            // Found ones are of no one section: none is lit.
            tab: if finding { SECTIONS.len() } else { self.tab },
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
                        // What it is set to stays said.
                        true => {
                            let mut cells = r.cells;
                            if let Some(last) = cells.last_mut() {
                                *last = "Press Del again".to_owned();
                            }
                            cells
                        }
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

pub(crate) struct SettingsPopup;

/// The panel as the golden pictures show it.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::projects::settings_rows::RepoLook;
    use crate::projects::shared_sync::{Mark, SharedMark};

    /// Its Repos section, its Flow one armed for Del, and its Project one
    /// with a line being edited; its Sandbox one, and a search.
    pub(crate) fn views() -> [StatsView; 5] {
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
            parts: [("api".to_owned(), mark)].into(),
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
        [(REPOS, ""), (2, ""), (4, ""), (3, ""), (AGENTS, "command")].map(|(tab, query)| {
            let mut panel = SettingsPanel::new("app".into());
            panel.tab = tab;
            panel.query = query.into();
            panel.searching = !query.is_empty();
            panel.repos = Some(Ok(Look {
                repos: repos.clone(),
                pages: Vec::new(),
            }));
            let rows = panel.rows(&project, &known);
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
        // Its value stays to be read.
        assert_eq!(shown.rows[1].cells[1..], ["B", "Press Del again"]);
        let says = |v: &StatsView| v.hints.iter().any(|(_, w)| w == "again to remove");
        assert!(says(&shown));
        assert_eq!(
            press(&mut panel, Keysym::Delete, &rows),
            Some(Outcome::Remove(Item::After))
        );
    }

    #[test]
    fn a_setting_with_a_default_says_del_resets_it() {
        let rows = [row(Item::Repo("api".into()))];
        let panel = SettingsPanel::new("p".into());
        let hints = panel.view("app", rows.to_vec()).hints;
        assert!(hints.iter().any(|(k, w)| k == "Del" && w == "reset"));
    }

    #[test]
    fn a_search_is_left_by_picking_a_section() {
        let rows = [row(Item::Before)];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::slash, &rows);
        press(&mut panel, Keysym::a, &rows);
        let shown = panel.view("app", Vec::new());
        assert_eq!(shown.columns[0].len(), rows::FOUND.len());
        // The repositories may still be what it looks for.
        assert!(shown.note.unwrap().0.starts_with("Looking for"));
        panel.click(StatsHit::Tab(2), &rows, 10);
        assert!(!panel.finding() && !panel.searching);
        assert_eq!(panel.view("app", rows.to_vec()).tab, 2);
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
