//! The project settings panel: what a project's settings are, and what a
//! setting left unset comes to, changed in place without editing the
//! project file by hand. It opens with the prefix, then `.`, or "Project
//! settings" in the switcher, on the shown project, and is painted through
//! the stats panel's table (`chrome::stats`): its pages down the left, a
//! section each and a repository each, the rows of the one picked right of
//! them, and over those the search, which looks in every section.
//!
//! The Features section has first a row per stage that starts an agent, or
//! runs on a machine, down a line as they go: its agent, the skills its
//! agent is told to use and its machine, a box each opening its menu; under
//! a heading, how features end. Repositories lists the project's, and the
//! page of each what it checks, sets up, runs in a sandbox, cleans up and
//! copies; Sandbox what their sandboxes are told, Project its start and stop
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
    chrome::{
        self, StatsColumn, StatsControl, StatsEdit, StatsFocus, StatsHit, StatsPage, StatsRow,
        StatsStop, StatsView,
    },
    geometry::{Logical, Point},
    keys::ModifiersState,
    ui::{
        key_table::{self, Binding, alias},
        text_field::{Edit, PASTE, TextField},
    },
};

use super::settings_rows::{self as rows, FEATURES, Known, REPOS, Row, Sheet};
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
    /// Run this row's command.
    Run(Item),
    /// Set this.
    Set(Setting),
    /// Save the field being edited.
    Save,
    /// Show the shared file beside what porting all that differs makes of
    /// it (see `shared_sync::compare`).
    Compare,
}

/// A row's buttons.
const RESET: &str = "Reset";
const ADD: &str = "Add";
const RUN: &str = "Run";
const MORE: &str = "\u{22ef}";

/// The panel's pages, in order: each with its name and what to know of it.
type Sheets = Vec<(Sheet, String, &'static str)>;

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
    Compare,
    Esc,
}

/// What the keys read of the panel now.
struct KeyCtx {
    searching: bool,
    on_list: bool,
    /// The selected row is set to something Del takes away.
    removable: bool,
}

/// The key comparing with the shared file (also its button on the web).
pub(crate) fn compare_chord() -> &'static str {
    let ctx = KeyCtx { searching: false, on_list: true, removable: false };
    (KEYS.iter())
        .find(|b| (b.does)(&ctx) == Some(Key::Compare))
        .map_or("", |b| b.chord)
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
        does: |c| (c.on_list && !c.searching).then_some(Key::Focus { back: true }),
        footer: false,
        f1: "Go to the pages, or back to the list",
    },
    Binding {
        chord: "Right",
        does: |c| (!c.on_list && !c.searching).then_some(Key::Focus { back: false }),
        footer: false,
        f1: "Go to the pages, or back to the list",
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
        chord: "Ctrl+Alt+S",
        does: |_| Some(Key::Compare),
        footer: true,
        f1: "Compare with the shared file, or go back",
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

/// The shared file's lines compared, and whether there is one (without,
/// what Share would write), or why they couldn't be.
pub(crate) type Compared = Result<(Vec<String>, bool), String>;

/// The panel's state, while it is open.
#[derive(Debug, Default)]
pub struct SettingsPanel {
    /// The project it shows, by id.
    pub project: String,
    /// The page shown.
    sheet: Sheet,
    /// The first page the rail shows, once the wheel moved it.
    rail_first: Option<usize>,
    focus: StatsFocus,
    /// The selected row, of those the search leaves.
    selected: usize,
    /// The first row shown.
    first: usize,
    query: TextField,
    searching: bool,
    /// Every key listed (F1), in place of the rows.
    keys: bool,
    /// The shared file compared (see `Outcome::Compare`), its lines in
    /// place of the rows, or why it couldn't be; with the first row shown
    /// and the one selected before, to go back to.
    compare: Option<(Compared, usize, usize)>,
    /// The row edited in place, and what is typed there.
    edit: Option<(Item, TextField)>,
    /// What the menu opened last is of.
    menu_of: Option<Item>,
    /// What the row edited held as it opened: it isn't saved over another.
    edit_was: String,
    /// The row Del was pressed on once.
    armed: Option<Item>,
    /// The project's repositories, or why they couldn't be found; none
    /// while they are looked for.
    repos: Option<Result<Look, String>>,
    /// What of a project not shown differs from its shared file, if it has
    /// one that reads: the shown one's is `life.shared`.
    shared: Option<Vec<crate::projects::shared_sync::SharedMark>>,
    /// Where it was opened at, the repositories that come first there and
    /// the page that came to, until they are found.
    at: Option<(Place, Vec<String>, Sheet)>,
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
            return rows::sheet_rows(&self.sheet, project, known);
        }
        let query = self.query.to_lowercase();
        (rows::all_rows(project, known).into_iter())
            .filter(|r| r.cells.iter().any(|c| c.to_lowercase().contains(&query)))
            .collect()
    }

    /// Show the shared file compared, `lines` or why it couldn't be, in
    /// place of the rows.
    pub(crate) fn show_compare(&mut self, lines: Compared) {
        self.compare = Some((lines, self.first, self.selected));
        self.first = 0;
    }

    /// Back from the shared file compared, to the row it was opened on.
    fn leave_compare(&mut self) {
        if let Some((_, first, selected)) = self.compare.take() {
            (self.first, self.selected) = (first, selected);
        }
    }

    /// How many rows the list has: the lines compared, while they show.
    pub(crate) fn count(&self, rows: usize) -> usize {
        match &self.compare {
            Some((Ok((lines, _)), ..)) => lines.len(),
            Some((Err(_), ..)) => 0,
            None => rows,
        }
    }

    /// A key while the shared file compared shows: they scroll it, and Esc
    /// or the key that opened it go back.
    fn compare_key(&mut self, key: Key, page: usize) {
        let count = self.count(0);
        match key {
            Key::Esc | Key::Compare => self.leave_compare(),
            Key::Step(by) => self.scroll_by(by, count, page),
            Key::Page(by) => self.scroll_by(by * page.max(1) as isize, count, page),
            Key::First => self.scroll_by(-(count as isize), count, page),
            Key::Last => self.scroll_by(count as isize, count, page),
            Key::Keys => self.keys = true,
            _ => {}
        }
    }

    /// Go to page `sheet`, leaving the search.
    fn go_to(&mut self, sheet: Sheet) {
        self.compare = None;
        self.sheet = sheet;
        self.rail_first = None;
        self.query.clear();
        self.searching = false;
        (self.first, self.selected) = (0, 0);
    }

    /// Where the page shown is in `sheets`; one gone is at its section.
    fn at_sheet(&self, sheets: &Sheets) -> usize {
        let at = |sheet: &Sheet| sheets.iter().position(|(s, ..)| s == sheet);
        at(&self.sheet)
            .or_else(|| at(&Sheet::Section(REPOS)))
            .unwrap_or(0)
    }

    /// Change the row `item`; a repository listed opens its page.
    fn enter(&mut self, item: Item) -> Option<Outcome> {
        match item {
            Item::Repo(name) if !self.finding() => {
                self.go_to(Sheet::Repo(name));
                None
            }
            item => Some(Outcome::Enter(item)),
        }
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
    /// `page` of them showing, and the panel's pages.
    fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        rows: &[Row],
        page: usize,
        sheets: &Sheets,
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
        if self.compare.is_some() {
            let ctx = KeyCtx {
                searching: false,
                on_list: true,
                removable: false,
            };
            if let Some(key) = key_table::press(KEYS, &ctx, mods, sym) {
                self.compare_key(key, page);
            }
            return None;
        }
        // Any key but Del again takes back a first Del.
        let armed = self.armed.take();
        let count = rows.len();
        // Rows may have gone since, elsewhere.
        self.settle(self.selected, count, page);
        self.off_heading(rows, false, page);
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
                let at = self.at_sheet(sheets) as isize + by;
                let at = at.rem_euclid(sheets.len().max(1) as isize) as usize;
                self.go_to(sheets.get(at)?.0.clone());
            }
            // On the pages, they pick one.
            Key::Step(_) | Key::Page(_) | Key::First | Key::Last
                if self.focus != StatsFocus::List && !self.searching =>
            {
                let last = sheets.len().saturating_sub(1);
                let at = match key {
                    Key::Step(by) => (self.at_sheet(sheets).saturating_add_signed(by)).min(last),
                    Key::Page(-1) | Key::First => 0,
                    _ => last,
                };
                self.go_to(sheets.get(at)?.0.clone());
            }
            Key::Step(by) => {
                self.step(by, count, page);
                self.off_heading(rows, by < 0, page);
            }
            Key::Page(by) => {
                self.step(by * page.max(1) as isize, count, page);
                self.off_heading(rows, by < 0, page);
            }
            Key::First => {
                self.settle(0, count, page);
                self.off_heading(rows, false, page);
            }
            Key::Last => {
                self.settle(usize::MAX, count, page);
                self.off_heading(rows, true, page);
            }
            Key::Search => self.searching = true,
            Key::Compare => return Some(Outcome::Compare),
            Key::Enter if self.focus != StatsFocus::List => self.focus = StatsFocus::List,
            Key::Enter => {
                let item = rows.get(self.selected)?.item.clone();
                return self.enter(item);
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

    /// A left click on `hit`, over `rows` with `page` of them showing, and
    /// the panel's pages.
    fn click(
        &mut self,
        hit: StatsHit,
        rows: &[Row],
        page: usize,
        sheets: &Sheets,
    ) -> Option<Outcome> {
        self.armed = None;
        match hit {
            StatsHit::Tab(i) => {
                let (sheet, ..) = sheets.get(i)?;
                self.focus = StatsFocus::Tabs;
                let first = self.rail_first;
                self.go_to(sheet.clone());
                // It stays under the pointer.
                self.rail_first = first;
                None
            }
            StatsHit::Query => {
                self.searching = true;
                None
            }
            // The lines compared are only read.
            StatsHit::Row(_) | StatsHit::Button(..) | StatsHit::Control(..)
                if self.compare.is_some() =>
            {
                None
            }
            StatsHit::Row(i) | StatsHit::Button(i, _) | StatsHit::Control(i, _) => {
                let row = rows.get(i).filter(|r| !r.item.said())?;
                let item = row.item.clone();
                self.searching = false;
                self.focus = StatsFocus::List;
                self.settle(i, rows.len(), page);
                match hit {
                    StatsHit::Button(_, k) => match *self.buttons(row).get(k)? {
                        RESET => Some(Outcome::Remove(item)),
                        RUN => Some(Outcome::Run(item)),
                        MORE => Some(Outcome::Menu(item)),
                        _ => self.enter(item),
                    },
                    StatsHit::Control(_, k) => match (&item, item.choices().get(k)) {
                        (Item::Stage(stage), _) => {
                            let part = Item::stage_parts(*stage).into_iter().nth(k - 1)?;
                            Some(Outcome::Menu(part))
                        }
                        // The one picked already stays.
                        (_, Some(_)) if row.on == k => None,
                        (_, Some((_, to))) => Some(Outcome::Set(to.clone())),
                        _ => self.enter(item),
                    },
                    _ => self.enter(item),
                }
            }
            _ => None,
        }
    }

    /// The buttons of `row`, on a page that is a form.
    fn buttons(&self, row: &Row) -> Vec<&'static str> {
        if self.in_table(&row.item) {
            return Vec::new();
        }
        match &row.item {
            Item::AddLine(_) => vec![ADD],
            item if item.adds() => vec![ADD],
            Item::Before if row.removable => vec![RUN, MORE],
            Item::After if row.removable => vec![MORE],
            Item::Line(..) if row.runs => vec![RUN, MORE],
            item if item.listed() => vec![MORE],
            Item::Base(_) | Item::Timeout if row.removable => vec![RESET],
            _ => Vec::new(),
        }
    }

    /// Whether its rows are a table, with titled columns.
    fn tabular(&self) -> bool {
        self.finding() || matches!(self.sheet, Sheet::Section(FEATURES | REPOS))
    }

    /// Whether the stages are shown, first in the Features section.
    fn in_features(&self) -> bool {
        self.sheet == Sheet::Section(FEATURES) && !self.finding()
    }

    /// Whether `item`'s row is in the table's columns: under the stages,
    /// how features end is a form.
    fn in_table(&self, item: &Item) -> bool {
        self.tabular() && !(self.in_features() && !matches!(item, Item::Stage(_)))
    }

    /// Off a heading: the selection goes on to the row after it, or before
    /// it going `up`, as nothing changes a heading.
    fn off_heading(&mut self, rows: &[Row], up: bool, page: usize) {
        if let Some(at) = acted_on(rows, self.selected, up) {
            self.settle(at, rows.len(), page);
        }
    }

    /// How `row` is painted, its value in cell `value`.
    fn painted(&self, row: Row, value: usize) -> StatsRow {
        let buttons = self.buttons(&row);
        let controls = match self.finding() {
            true => Vec::new(),
            false => row_controls(&row),
        };
        let stage = self.in_features() && matches!(row.item, Item::Stage(_));
        // Under the stages, how features end is a form.
        let tabular = self.in_table(&row.item);
        let form = self.tabular() && !tabular;
        // A heading or a note takes the whole row.
        let said = row.item.said();
        let heading = row.item == Item::Heading;
        let icon = row.icon.filter(|_| stage).map(|icon| (1, icon));
        let armed = self.armed.as_ref() == Some(&row.item);
        let mut cells = row.cells;
        // Last is how it stands beside the shared file, in a table a column
        // of its own. What it is set to stays said while armed.
        let again = || "Press Del again".to_owned();
        let mark = match tabular {
            // On the Shared file page, a word on what to do.
            false if matches!(row.item, Item::Shared(_)) => cells.pop().unwrap_or_default(),
            false => rows::shared_said(&cells.pop().unwrap_or_default()),
            true => {
                // The stages have no such column: there the title says it.
                if let Some(last) = cells.last_mut().filter(|_| armed && !stage) {
                    *last = again();
                }
                String::new()
            }
        };
        let quiet: Vec<usize> = match row.item {
            Item::Note => vec![0],
            _ => (value..cells.len())
                .filter(|k| !row.removable || rows::is_default(&cells[*k]))
                .collect(),
        };
        if said {
            cells.truncate(1);
        }
        // Said quietly is said to be a default, where room is short.
        for cell in cells.iter_mut().filter(|_| stage) {
            *cell = rows::short(cell);
        }
        let mark = match armed && !tabular {
            true => (again(), true),
            false => (mark, false),
        };
        // Without a title of its own, one of a list takes the whole row.
        let untitled = cells.first().is_some_and(String::is_empty);
        StatsRow {
            set: match said {
                true => 2,
                false => usize::from(form || (!tabular && untitled && row.item.listed())),
            },
            heading,
            inert: said,
            group: !tabular && row.item.adds(),
            cells,
            quiet,
            mark,
            buttons,
            controls,
            icon,
            ..StatsRow::default()
        }
    }

    /// What the panel shows of project `name`, its rows `rows` and its
    /// pages `sheets`.
    fn view(&self, name: &str, rows: Vec<Row>, sheets: &Sheets) -> StatsView {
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
                Key::Compare => "compare",
                Key::Keys => "keys",
                Key::Esc => self.esc_word(),
                _ => "",
            }
            .to_owned()
        };
        let in_repos = self.sheet == Sheet::Section(REPOS) && !finding;
        let in_features = self.in_features();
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
        // The forms, of a setting a row, need no titles.
        let (titles, widths): (&[&str], &[i32]) = match self.sheet {
            _ if finding => (&rows::FOUND, &[100, 200, 0, 120]),
            Sheet::Section(FEATURES) => (rows::columns(FEATURES), &[116, 155, 0, 124]),
            Sheet::Section(REPOS) => (&rows::REPO_COLUMNS, &[170, 0, 130, 120]),
            _ => (&["", ""], &[160, 0]),
        };
        let columns = |titles: &[&str], widths: &[i32]| -> Vec<StatsColumn> {
            (titles.iter().zip(widths))
                .map(|(title, width)| StatsColumn {
                    title: (*title).to_owned(),
                    width: *width,
                    right: false,
                })
                .collect()
        };
        // Those of what a list has, under its title.
        let under = if in_features { 200 } else { 8 };
        let columns = vec![
            columns(titles, widths),
            columns(&["", ""], &[under, 0]),
            columns(&[""], &[0]),
        ];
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
            // Its list's title says it already.
            && rows[at.row].item != *item
        {
            rows[at.row].cells[value - 1] = label;
        }
        let stages = (rows.iter())
            .filter(|r| matches!(r.item, Item::Stage(_)))
            .count();
        // Never on a heading or note: on the row the keys act on, else none.
        let selected = (self.focus == StatsFocus::List && !rows.is_empty())
            .then(|| self.selected.min(rows.len() - 1))
            .and_then(|at| acted_on(&rows, at, false));
        let view = StatsView {
            title: match in_features {
                true => format!("Project settings \u{b7} {name} \u{b7} stages are only yours"),
                false => format!("Project settings \u{b7} {name}"),
            },
            tabs: Vec::new(),
            rail: (sheets.iter())
                .map(|(sheet, label, tag)| StatsPage {
                    label: label.clone(),
                    tag,
                    under: matches!(sheet, Sheet::Repo(_)),
                })
                .collect(),
            rail_first: self.rail_first,
            // Found ones are of no one page: none is lit.
            tab: match finding {
                true => sheets.len(),
                false => self.at_sheet(sheets),
            },
            scope: None,
            back: false,
            focus: self.focus,
            query: self.query.line(),
            searching: self.searching,
            placeholder: "Find a setting\u{2026}".into(),
            columns,
            header: self.tabular(),
            rows: (rows.into_iter().enumerate())
                .map(|(i, row)| {
                    let stop = (in_features && i < stages).then(|| StatsStop {
                        first: i == 0,
                        last: i + 1 == stages,
                        aside: false,
                    });
                    StatsRow {
                        stop,
                        ..self.painted(row, value)
                    }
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
        };
        match &self.compare {
            Some((compared, ..)) => self.compared(view, name, compared),
            None => view,
        }
    }

    /// `view` with the shared file compared in place of its rows: lines
    /// gone and come said plainly, those kept quietly, only read.
    fn compared(&self, view: StatsView, name: &str, compared: &Compared) -> StatsView {
        let (lines, file) = match compared {
            Ok((lines, file)) => (lines.as_slice(), *file),
            Err(_) => (&[][..], true),
        };
        let changed = lines.iter().any(|l| !l.starts_with("  "));
        let note = match compared {
            Err(why) => Some((why.clone(), true)),
            Ok(_) if !changed => Some(("Your project is as its shared file says".into(), false)),
            Ok(_) => None,
        };
        let rows = (lines.iter().filter(|_| changed))
            .map(|line| StatsRow {
                cells: vec![line.clone()],
                quiet: match line.starts_with("  ") {
                    true => vec![0],
                    false => Vec::new(),
                },
                inert: true,
                ..StatsRow::default()
            })
            .collect();
        let back = |key: &Key| match key {
            Key::Esc => "back".to_owned(),
            Key::Keys => "keys".to_owned(),
            _ => String::new(),
        };
        let ctx = KeyCtx {
            searching: false,
            on_list: true,
            removable: false,
        };
        let hints = key_table::hints(KEYS, &ctx, back);
        StatsView {
            title: match file {
                true => format!("{name}'s shared file, with all that differs ported"),
                false => format!("No shared file: what Share would write for {name}"),
            },
            columns: vec![vec![StatsColumn {
                title: String::new(),
                width: 0,
                right: false,
            }]],
            header: false,
            rows,
            first: self.first,
            selected: None,
            note,
            hints: (hints.into_iter())
                .filter(|(_, w)| !w.is_empty())
                .map(|(k, w)| (k.to_owned(), w))
                .collect(),
            edit: None,
            ..view
        }
    }
}

/// The row of `rows` nearest `at` that something changes, `at` itself
/// unless it is only said: the next one, or going `up` the one before,
/// else the other way. None where all are said.
fn acted_on(rows: &[Row], at: usize, up: bool) -> Option<usize> {
    if !rows.get(at).is_some_and(|r| r.item.said()) {
        return Some(at);
    }
    let acted = |i: &usize| !rows[*i].item.said();
    let (back, on) = ((0..at).rev().find(acted), (at..rows.len()).find(acted));
    match up {
        true => back.or(on),
        false => on.or(back),
    }
}

/// What the cells of `row` are set with, on its page.
fn row_controls(row: &Row) -> Vec<(usize, StatsControl)> {
    let choices = row.item.choices();
    if !choices.is_empty() {
        let labels = choices.into_iter().map(|(label, _)| label).collect();
        return vec![(1, StatsControl::Choice(labels, row.on))];
    }
    match row.item {
        // A dash stands for what the stage doesn't have.
        Item::Stage(_) => (1..row.cells.len())
            .filter(|k| row.cells[*k] != "\u{2014}")
            .map(|k| (k, StatsControl::Menu))
            .collect(),
        Item::Base(_) => vec![(1, StatsControl::Menu)],
        Item::Timeout | Item::Before | Item::After => vec![(1, StatsControl::Field)],
        _ => Vec::new(),
    }
}

pub(crate) struct SettingsPopup;

/// The panel as the golden pictures show it.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::agents::{cli::CliAgent, icons::AgentIcon};
    use crate::projects::settings_rows::RepoLook;
    use crate::projects::shared_sync::{self, Mark, SharedMark};

    /// Its Repositories section, its Features one armed for Del, and its Project
    /// one with a line being edited; its Sandbox one, and a search; then its
    /// Stages, and the page of a repository, and of one being added to;
    /// last, a repository whose checks the shared file gives.
    pub(crate) fn views() -> [StatsView; 11] {
        let project: crate::projects::Project = serde_json::from_value(serde_json::json!({
            "id": "app", "name": "app", "session": "app", "created": 0, "last_used": 0,
            "before_start": "docker compose up -d",
            "tickets": [{"repo": "acme/board", "project": 3}],
            "workflow": {
                "base": {"api": "develop"},
                "agents": {"ai-review": "Codex"},
                "machines": {"verify": "least busy"},
                "sandbox_env": {"DEBUG": "1"},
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
            label: shared_sync::label(key, &[]),
            mark,
            parts: [("api".to_owned(), mark)].into(),
            record: None,
            shared: Some(serde_json::json!("make db")),
            base: None,
            mine: Some(match key {
                "before_start" => serde_json::json!("docker compose up -d --wait"),
                _ => serde_json::json!({ "api": "develop" }),
            }),
        });
        let agents = [
            ("Claude Code", "claude", AgentIcon::Claude),
            ("Codex", "codex", AgentIcon::Codex),
        ]
        .map(|(name, command, icon)| CliAgent {
            name: name.into(),
            command: command.into(),
            icon,
        });
        let known = Known {
            agents: &agents,
            skills: &Default::default(),
            machines: vec!["box".into()],
            repos: &repos,
            marks: &marks,
            pages: &[],
            listening: Some(vec![3000, 8000]),
            shown: true,
            shared_file: true,
            home: Some("/home/me".into()),
            file: None,
        };
        let repo = |name: &str| Sheet::Repo(name.to_owned());
        let section = Sheet::Section;
        [
            (section(REPOS), ""),
            (section(FEATURES), ""),
            (section(3), ""),
            (section(rows::SANDBOX), ""),
            (section(FEATURES), "command"),
            (section(FEATURES), ""),
            (repo("api"), ""),
            (repo("docs"), ""),
            (section(FEATURES), ""),
            (section(rows::SHARED), ""),
            (repo("web"), ""),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (sheet, query))| {
            let mut panel = SettingsPanel::new("app".into());
            panel.sheet = sheet;
            panel.query = query.into();
            panel.searching = !query.is_empty();
            panel.repos = Some(Ok(Look {
                repos: repos.clone(),
                pages: Vec::new(),
            }));
            let mut file = crate::projects::shared::SharedWorkflow::default();
            file.verify
                .insert("web".into(), vec!["npm test".into(), "npm run lint".into()]);
            let with_file = Known {
                file: Some(file),
                ..known.clone()
            };
            let known = match i {
                10 => &with_file,
                _ => &known,
            };
            let rows = panel.rows(&project, known);
            match &panel.sheet {
                // How features end, under the stages.
                Sheet::Section(FEATURES) if i == 1 => {
                    let at = rows.iter().position(|r| r.item == Item::Timeout).unwrap();
                    panel.settle(at, rows.len(), 12);
                    panel.armed = Some(Item::Timeout);
                }
                Sheet::Repo(name) if name == "docs" => panel.focus = StatsFocus::Tabs,
                Sheet::Section(3) => {
                    panel.edit = Some((Item::Before, "docker compose up -d --wait".into()))
                }
                // The shared file compared.
                Sheet::Section(FEATURES) if i == 8 => {
                    let lines = [
                        "  name = \"app\"",
                        "- before_start = \"make db\"",
                        "+ before_start = \"docker compose up -d --wait\"",
                        "",
                        "  [workflow]",
                        "+ ship = \"pr\"",
                    ];
                    let lines = lines.map(|l| l.to_owned()).to_vec();
                    panel.show_compare(Ok((lines, true)));
                }
                _ => {}
            }
            panel.view("app", rows, &rows::sheets(&project, known))
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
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
            runs: true,
            on: 1,
            icon: None,
        }
    }

    /// Its sections, and a repository under its own.
    fn sheets() -> Sheets {
        let sheet = |s| (s, "x".to_owned(), "");
        let repo = Sheet::Repo("api".into());
        let section = Sheet::Section;
        [section(FEATURES), section(REPOS), repo, section(2)]
            .map(sheet)
            .to_vec()
    }

    fn press(panel: &mut SettingsPanel, sym: Keysym, rows: &[Row]) -> Option<Outcome> {
        panel.key(&ModifiersState::default(), sym, sym, rows, 10, &sheets())
    }

    #[test]
    fn a_row_is_removed_by_the_second_del_in_a_row() {
        let rows = [row(Item::Before), row(Item::After)];
        let mut panel = SettingsPanel::new("p".into());
        panel.sheet = Sheet::Section(REPOS);
        assert_eq!(press(&mut panel, Keysym::Delete, &rows), None);
        // Moved off it, the next Del is a first one again.
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(press(&mut panel, Keysym::Delete, &rows), None);
        let shown = panel.view("app", rows.to_vec(), &sheets());
        // Its value stays to be read.
        assert_eq!(shown.rows[1].cells[1], "B");
        assert_eq!(shown.rows[1].cells[2], "Press Del again");
        let says = |v: &StatsView| v.hints.iter().any(|(_, w)| w == "again to remove");
        assert!(says(&shown));
        assert_eq!(
            press(&mut panel, Keysym::Delete, &rows),
            Some(Outcome::Remove(Item::After))
        );
    }

    #[test]
    fn compare_shows_in_place_of_the_rows_and_esc_goes_back_to_the_row() {
        let rows: Vec<Row> = (0..5).map(|_| row(Item::Ship)).collect();
        let mut panel = SettingsPanel::new("p".into());
        panel.settle(3, rows.len(), 10);
        let ctrl_alt = ModifiersState {
            ctrl: true,
            alt: true,
            ..ModifiersState::default()
        };
        let s = Keysym::s;
        let asked = panel.key(&ctrl_alt, s, s, &rows, 10, &sheets());
        assert_eq!(asked, Some(Outcome::Compare));
        let lines = ["  a", "- b", "+ c"].map(|l| l.to_owned()).to_vec();
        panel.show_compare(Ok((lines, true)));
        let shown = panel.view("app", rows.clone(), &sheets());
        assert_eq!(shown.rows.len(), 3);
        assert_eq!(
            (shown.rows[0].quiet.clone(), shown.selected),
            (vec![0], None)
        );
        // Its rows are only read.
        assert_eq!(panel.click(StatsHit::Row(1), &rows, 10, &sheets()), None);
        press(&mut panel, Keysym::Escape, &rows);
        assert_eq!((panel.compare.is_none(), panel.selected), (true, 3));
        // Nothing differs: it says so.
        panel.show_compare(Ok((vec!["  a".into()], true)));
        let shown = panel.view("app", rows.clone(), &sheets());
        assert!(shown.rows.is_empty() && shown.note.is_some());
    }

    #[test]
    fn up_and_down_and_a_click_step_over_a_heading() {
        let stage = Item::Stage(crate::feature::Stage::Build);
        let rows = [row(stage.clone()), row(Item::Heading), row(Item::Ship)];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(panel.selected, 2);
        press(&mut panel, Keysym::Up, &rows);
        assert_eq!(panel.selected, 0);
        assert_eq!(panel.click(StatsHit::Row(1), &rows, 10, &sheets()), None);
        assert_eq!(panel.selected, 0);
        // Past the last row that changes, notes alone: it stays.
        let rows = [
            row(Item::Heading),
            row(Item::Ship),
            row(Item::Note),
            row(Item::Note),
        ];
        let mut panel = SettingsPanel::new("p".into());
        assert_eq!(
            panel.view("app", rows.to_vec(), &sheets()).selected,
            Some(1)
        );
        press(&mut panel, Keysym::End, &rows);
        assert_eq!(panel.selected, 1);
        // Notes alone, as a Take that empties the Shared file tab leaves:
        // nothing selected.
        let rows = [row(Item::Note), row(Item::Note)];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(panel.view("app", rows.to_vec(), &sheets()).selected, None);
    }

    #[test]
    fn an_armed_stage_keeps_its_machine() {
        let mut stage = row(Item::Stage(crate::feature::Stage::Build));
        stage.cells.push("This machine".into());
        let rows = [stage];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::Delete, &rows);
        let shown = panel.view("app", rows.to_vec(), &sheets());
        assert_eq!(shown.rows[0].cells[3], "This machine");
    }

    #[test]
    fn a_setting_with_a_default_says_del_resets_it() {
        let rows = [row(Item::Repo("api".into()))];
        let panel = SettingsPanel::new("p".into());
        let hints = panel.view("app", rows.to_vec(), &sheets()).hints;
        assert!(hints.iter().any(|(k, w)| k == "Del" && w == "reset"));
    }

    #[test]
    fn a_search_is_left_by_picking_a_section() {
        let rows = [row(Item::Before)];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::slash, &rows);
        press(&mut panel, Keysym::a, &rows);
        let shown = panel.view("app", Vec::new(), &sheets());
        assert_eq!(shown.columns[0].len(), rows::FOUND.len());
        // The repositories may still be what it looks for.
        assert!(shown.note.unwrap().0.starts_with("Looking for"));
        panel.click(StatsHit::Tab(2), &rows, 10, &sheets());
        assert!(!panel.finding() && !panel.searching);
        assert_eq!(panel.view("app", rows.to_vec(), &sheets()).tab, 2);
    }

    #[test]
    fn its_pages_are_walked_and_a_repository_listed_opens_its_own() {
        let rows = [row(Item::Repo("api".into()))];
        let mut panel = SettingsPanel::new("p".into());
        press(&mut panel, Keysym::Left, &rows);
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(panel.sheet, Sheet::Section(REPOS));
        // Back to the list, whose rows Up and Down walk again.
        press(&mut panel, Keysym::Right, &rows);
        press(&mut panel, Keysym::Down, &rows);
        assert_eq!(panel.sheet, Sheet::Section(REPOS));
        assert_eq!(press(&mut panel, Keysym::Return, &rows), None);
        assert_eq!(panel.sheet, Sheet::Repo("api".into()));
        // Past the last page, the first.
        panel.go_to(Sheet::Section(2));
        let ctrl = ModifiersState {
            ctrl: true,
            ..ModifiersState::default()
        };
        let next = Keysym::Page_Down;
        panel.key(&ctrl, next, next, &rows, 10, &sheets());
        assert_eq!(panel.sheet, Sheet::Section(FEATURES));
    }

    #[test]
    fn a_repositorys_rows_have_their_buttons() {
        let line = Item::Line(List::Checks, "api".into(), Some(0));
        let features = Item::InFeatures("api".into());
        let rows = [row(line.clone()), row(features.clone())];
        let mut panel = SettingsPanel::new("p".into());
        panel.sheet = Sheet::Repo("api".into());
        let shown = panel.view("app", rows.to_vec(), &sheets());
        assert_eq!(shown.rows[0].buttons, [RUN, MORE]);
        let mut click = |hit| panel.click(hit, &rows, 10, &sheets());
        assert_eq!(
            click(StatsHit::Button(0, 0)),
            Some(Outcome::Run(line.clone()))
        );
        assert_eq!(click(StatsHit::Button(0, 1)), Some(Outcome::Menu(line)));
        // Set to be left out, pressed again it stays so.
        assert_eq!(click(StatsHit::Control(1, 1)), None);
        assert_eq!(
            click(StatsHit::Control(1, 0)),
            Some(Outcome::Set(Setting::Ignored("api".into(), false)))
        );
    }

    #[test]
    fn a_stages_boxes_open_their_own_menus() {
        let stage = crate::feature::Stage::Build;
        let rows = [row(Item::Stage(stage))];
        let mut panel = SettingsPanel::new("p".into());
        let mut click = |k| panel.click(StatsHit::Control(0, k), &rows, 10, &sheets());
        assert_eq!(click(1), Some(Outcome::Menu(Item::Agent(stage))));
        assert_eq!(click(2), Some(Outcome::Menu(Item::Skills(stage))));
        assert_eq!(click(3), Some(Outcome::Menu(Item::Machine(stage))));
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
        let shown = panel.view("app", rows.to_vec(), &sheets()).edit.unwrap();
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
        panel.sheet = Sheet::Section(REPOS);
        let note = |p: &SettingsPanel| p.view("app", Vec::new(), &sheets()).note.unwrap();
        assert!(note(&panel).0.starts_with("Looking for"));
        panel.repos = Some(Err("not a git repository".into()));
        let (text, error) = note(&panel);
        assert!(error && text.ends_with("not a git repository"));
        panel.repos = Some(Ok(Look::default()));
        assert!(!note(&panel).1);
    }
}
