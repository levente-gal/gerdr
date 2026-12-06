//! The project menu: a dropdown from the sidebar header, while a project is
//! shown, to find, switch to, start, rename, stop and forget projects.
//!
//! Typing filters the projects; under them, rows start a new project, named
//! as typed or in a folder zoxide knows that matches. Enter opens the
//! selected entry, Alt+1 to 9 a recent project, Ctrl+N the form for a new
//! one, F2 renames the selected project in place, Shift+F2 changes its id
//! there (see `project_rename`), Ctrl+Q stops its session, Delete twice
//! forgets it, Ctrl+R reads the projects again. The
//! form asks for the name, an optional folder (typed, picked from zoxide's,
//! or browsed for) and what the folder opens as. Ctrl+E edits the selected
//! project's start and stop commands. Esc backs out one step at a time.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use crate::{
    Gerdr, WorkspaceKind,
    chrome::{
        self, FormField, FormView, MenuEntry, MenuHit, ProjectMenuView, ProjectRow, RowButton,
        SettingsField, SettingsView,
    },
    home_dir,
    overlay::Overlay,
    projects::list::{self, PATH_CHARS, RowTops},
    sys::paths::{display, tilde},
    text::fuzzy,
    ui::anim::Hover,
    ui::key_table::{self, Binding, alias},
    ui::scroll::{Bounds, Motion, Scroll},
    ui::text_field::{Edit, Line, TextField},
    ui::toast::ToastHit,
    ui::tooltip::Tooltip,
};

/// How many of zoxide's folders the list offers as new projects.
const FOLDER_ROWS: usize = 3;
/// How many of zoxide's folders the form's folder field suggests.
const SUGGESTIONS: usize = 5;

/// The project menu's state, while it is open.
#[derive(Debug, Default)]
pub struct ProjectMenu {
    /// What the pointer is over, and its pill fading in.
    hover: Hover<MenuHit>,
    /// What was typed to filter the projects.
    query: TextField,
    /// The projects, by id, most recently used first.
    projects: Vec<(String, ProjectRow)>,
    /// Per project, the characters of "name detail" the query matched;
    /// empty for one it doesn't.
    hits: Vec<Vec<usize>>,
    /// The folders zoxide knows, the highest ranked first.
    recent: Vec<PathBuf>,
    /// The folders a project already has a workspace in.
    taken: HashSet<PathBuf>,
    /// The home folder, written "~".
    home: Option<PathBuf>,
    /// The list's entries, in order.
    items: Vec<Item>,
    /// zoxide's folders the query matches, best first, for `Item::Folder`.
    folders: Vec<PathBuf>,
    /// The selected entry, by index into `items`; never a section.
    selected: usize,
    /// Where the list stands, in entries.
    scroll: Scroll,
    /// Where the entries go down the list.
    places: RowTops,
    /// How high the list may be, in logical pixels (see
    /// `chrome::project_menu_room`).
    room: i32,
    /// The project being renamed in place.
    renaming: Option<Renaming>,
    /// The project Delete was pressed on once, by id.
    confirm_forget: Option<String>,
    /// The form for a new project, while it replaces the list.
    form: Option<Form>,
    /// The form for a project's start and stop commands, while it replaces
    /// the list.
    settings: Option<Settings>,
}

/// An entry of the list, pointing into the menu's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// A section's label.
    Section(&'static str),
    /// A project, by index into `ProjectMenu::projects`.
    Project(usize),
    /// The row to start a new project.
    New,
    /// A folder, by index into `ProjectMenu::folders`.
    Folder(usize),
}

/// What an entry stands for, to find it again once the list changes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Picked {
    Project(String),
    New,
    Folder(PathBuf),
}

/// A project's name, or its id, being edited in place.
#[derive(Clone, Debug)]
struct Renaming {
    id: String,
    /// The name or id typed so far; at first the old one, all selected,
    /// for typing to replace.
    name: TextField,
    what: Renamed,
}

/// What of a project is being edited in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Renamed {
    Name,
    Id,
}

/// The form for a new project.
#[derive(Clone, Debug)]
struct Form {
    name: TextField,
    /// The folder as typed; empty for none. Or a repository to clone.
    folder: TextField,
    /// The repository's url when the folder field names one (see
    /// `repo_url`).
    repo: Option<String>,
    /// The folder a repository is cloned under, as typed.
    into: TextField,
    kind: WorkspaceKind,
    focus: FormField,
    /// The name is the folder's: the user hasn't typed one.
    name_follows: bool,
    /// The folders offered for what was typed in the folder field; empty
    /// when the list is closed.
    suggestions: Vec<String>,
    /// The suggestion Up/Down moved to.
    suggestion: Option<usize>,
    /// Why the project can't be created, under the field at fault.
    error: Option<(FormField, String)>,
}

/// The form for a project's start and stop commands.
#[derive(Clone, Debug)]
struct Settings {
    id: String,
    /// The project's name.
    name: String,
    before: TextField,
    after: TextField,
    /// Where they run, as "~/Work/app".
    dir: String,
    focus: SettingsField,
}

/// What the project menu asks gerdr to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Show project `id`.
    Switch(String),
    /// Start a new project and show it, opening `folder` in it as `kind`.
    Create {
        name: String,
        folder: Option<PathBuf>,
        kind: WorkspaceKind,
    },
    /// Clone repository `url` into `folder`, then start project `name` on
    /// it (see `Gerdr::clone_project`).
    Clone {
        name: String,
        url: String,
        folder: PathBuf,
    },
    /// Rename project `id` (the first) to the second.
    Rename(String, String),
    /// Give project `id` (the first) the second id.
    ChangeId(String, String),
    /// Stop project `id`'s session; not the shown one.
    Stop(String),
    /// Open the form for project `id`'s start and stop commands.
    Settings(String),
    /// Open project `id`'s file, to edit.
    ProjectFile(String),
    /// Write project `id`'s shared file, or open it once there is one.
    Share(String),
    /// List what of project `id`, the one shown, differs from its shared
    /// file, each to take or port.
    ReviewShared(String),
    /// Keep project `id`'s start and stop commands, and run the start ones
    /// now if `run`.
    SaveSettings {
        id: String,
        before: String,
        after: String,
        run: bool,
    },
    /// Forget project `id`; not the shown one.
    Forget(String),
    /// Read the projects, and which of them run, again.
    Refresh,
    /// Ask zenity for the form's folder, starting in this one.
    Browse(Option<PathBuf>),
    /// Say this, keeping the menu as it is.
    Notice(String),
    /// Close the menu.
    Closed,
}

impl ProjectMenu {
    /// Stop the list flung; whether it was.
    pub fn stop_fling(&mut self) -> bool {
        self.scroll.stop_fling()
    }

    /// An empty menu; `home` is written "~".
    fn new(home: Option<PathBuf>) -> Self {
        Self {
            home,
            room: i32::MAX,
            ..Self::default()
        }
    }

    /// Replace the projects (most recently used first) and the folders
    /// zoxide knows (`taken` are those a project has), keeping the query,
    /// and the selection on the same entry if it is still there.
    fn set_lists(
        &mut self,
        projects: Vec<(String, ProjectRow)>,
        recent: Vec<PathBuf>,
        taken: HashSet<PathBuf>,
    ) {
        let picked = self.items.get(self.selected).map(|&item| self.picked(item));
        let was = self.selected;
        self.projects = projects;
        self.recent = recent;
        self.taken = taken;
        self.rebuild();
        let has = |id: &Option<String>| {
            id.as_ref()
                .is_some_and(|id| self.projects.iter().any(|(p, _)| p == id))
        };
        if !has(&self.confirm_forget) {
            self.confirm_forget = None;
        }
        if !has(&self.renaming.as_ref().map(|r| r.id.clone())) {
            self.renaming = None;
        }
        if let Some(form) = self.form.as_mut()
            && !form.suggestions.is_empty()
        {
            form.suggest(&self.recent, self.home.as_deref());
        }
        match picked {
            None => self.select_first(),
            Some(picked) => {
                match self
                    .items
                    .iter()
                    .position(|&item| self.picked(item) == picked)
                {
                    Some(i) => self.selected = i,
                    // It went: select the entry in its place.
                    None => self.selected = self.selectable_near(was),
                }
                self.reveal();
            }
        }
    }

    /// Build the list's entries again, for the query.
    fn rebuild(&mut self) {
        let found = list::matches(&self.query, &self.projects);
        self.hits = vec![Vec::new(); self.projects.len()];
        let matches: Vec<usize> = found
            .into_iter()
            .map(|(i, hits)| {
                self.hits[i] = hits;
                i
            })
            .collect();
        self.folders = if self.query.trim().is_empty() {
            Vec::new()
        } else {
            best_dirs(
                &self.query,
                self.recent.iter().filter(|dir| !self.taken.contains(*dir)),
                self.home.as_deref(),
                FOLDER_ROWS,
            )
        };
        let (current, recent): (Vec<usize>, Vec<usize>) = matches
            .into_iter()
            .partition(|&m| self.projects[m].1.current);
        let mut items = Vec::new();
        if !current.is_empty() {
            items.push(Item::Section("Current"));
            items.extend(current.into_iter().map(Item::Project));
        }
        if !recent.is_empty() {
            items.push(Item::Section("Recent"));
            items.extend(recent.into_iter().map(Item::Project));
        }
        // What was typed matches no project: say so over the rows that
        // start one.
        if items.is_empty() && !self.query.trim().is_empty() {
            items.push(Item::Section("No project matches"));
        }
        items.push(Item::New);
        items.extend((0..self.folders.len()).map(Item::Folder));
        self.places =
            chrome::project_menu_places(items.iter().map(|item| matches!(item, Item::Section(_))));
        self.items = items;
    }

    /// Build the list again for a changed query, selecting the first entry.
    fn refilter(&mut self) {
        self.rebuild();
        self.select_first();
    }

    /// Select the first recent project, else the shown one, else the
    /// button to start one.
    fn select_first(&mut self) {
        let position =
            |want: fn(&Self, Item) -> bool| self.items.iter().position(|&item| want(self, item));
        self.selected =
            position(|menu, item| matches!(item, Item::Project(p) if !menu.projects[p].1.current))
                .or_else(|| position(|_, item| matches!(item, Item::Project(_))))
                .or_else(|| position(|_, item| item == Item::New))
                .unwrap_or(0);
        self.scroll = Scroll::default();
        self.reveal();
    }

    /// What `item` stands for.
    fn picked(&self, item: Item) -> Picked {
        match item {
            Item::Project(p) => Picked::Project(self.projects[p].0.clone()),
            Item::Folder(f) => Picked::Folder(self.folders[f].clone()),
            Item::New | Item::Section(_) => Picked::New,
        }
    }

    /// The selectable entry at or after `i`, else the last one before it.
    fn selectable_near(&self, i: usize) -> usize {
        let selectable = |&j: &usize| !matches!(self.items[j], Item::Section(_));
        (i..self.items.len())
            .find(selectable)
            .or_else(|| (0..i.min(self.items.len())).rev().find(selectable))
            .unwrap_or(0)
    }

    /// The selectable entries' indices, in order.
    fn selectable(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&i| !matches!(self.items[i], Item::Section(_)))
            .collect()
    }

    /// Handle a key: `sym` is the key's own symbol, `typed` the one with
    /// Shift and the layout applied.
    fn key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Option<Outcome> {
        if sym.is_modifier_key() {
            return None;
        }
        if self.form.is_some() {
            return self.form_key(mods, sym, typed);
        }
        if self.settings.is_some() {
            return self.settings_key(mods, sym, typed);
        }
        // Any key but Delete again takes back a first Delete.
        let armed = self.confirm_forget.take();
        if self.renaming.is_some() {
            return self.rename_key(mods, sym, typed);
        }
        // The query takes the keys that edit it first.
        match self.query.key(mods, sym, typed) {
            Edit::Changed => {
                self.refilter();
                return None;
            }
            Edit::Moved => return None,
            Edit::Ignored => {}
        }
        let page = self.whole().count().max(1) as isize;
        match key_table::press(MENU_KEYS, &(), mods, sym) {
            Some(Key::Esc) => {
                if armed.is_some() {
                    // Esc took back the Delete.
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.refilter();
                } else {
                    return Some(Outcome::Closed);
                }
            }
            Some(Key::Enter) => return self.enter(self.selected),
            Some(Key::New) => self.open_form(),
            Some(Key::ChangeId) => self.start_renaming(self.selected, Renamed::Id),
            Some(Key::Rename) => self.start_renaming(self.selected, Renamed::Name),
            Some(Key::Refresh) => return Some(Outcome::Refresh),
            Some(Key::Stop) => return self.stop(self.selected),
            Some(Key::Commands) => return self.edit_settings(self.selected),
            Some(Key::ProjectFile) => return self.project_file(self.selected),
            Some(Key::Share) => return self.share(self.selected),
            Some(Key::ReviewShared) => return self.review_shared(self.selected),
            Some(Key::Forget) => return self.forget(self.selected, armed),
            Some(_) => {}
            None => return self.move_key(mods, sym, page),
        }
        None
    }

    /// A key no row of `MENU_KEYS` took: moving the selection through
    /// `page` rows, and Alt+1..9 switching to a recent project.
    fn move_key(&mut self, mods: &ModifiersState, sym: Keysym, page: isize) -> Option<Outcome> {
        let ctrl = mods.ctrl;
        match sym {
            Keysym::Up | Keysym::KP_Up => self.step(-1),
            Keysym::Down | Keysym::KP_Down => self.step(1),
            Keysym::k if ctrl => self.step(-1),
            Keysym::j if ctrl => self.step(1),
            Keysym::Page_Up | Keysym::KP_Page_Up => self.step(-page),
            Keysym::Page_Down | Keysym::KP_Page_Down => self.step(page),
            Keysym::Home | Keysym::KP_Home => self.step(isize::MIN / 2),
            Keysym::End | Keysym::KP_End => self.step(isize::MAX / 2),
            _ if mods.alt && !ctrl && !mods.logo => {
                let digit = sym.key_char().and_then(|c| c.to_digit(10))?;
                return self.digit_project(digit).map(Outcome::Switch);
            }
            _ => {}
        }
        None
    }

    /// A key while a project is being renamed.
    fn rename_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Option<Outcome> {
        let renaming = self.renaming.as_mut()?;
        match key_table::press(RENAME_KEYS, &(), mods, sym) {
            Some(Key::Esc) => self.renaming = None,
            Some(Key::Enter) if renaming.what == Renamed::Id => {
                let new = renaming.name.trim();
                if new == renaming.id {
                    self.renaming = None;
                    return None;
                }
                // The field stays open to pick another.
                if !crate::projects::valid_id(new) {
                    return Some(Outcome::Notice(
                        "An id has only lowercase letters, digits and dashes, not first a dash"
                            .into(),
                    ));
                }
                if self.projects.iter().any(|(p, _)| p == new) {
                    return Some(Outcome::Notice(format!("Another project has the id {new}")));
                }
                let Renaming { id, name, .. } = self.renaming.take()?;
                return Some(Outcome::ChangeId(id, name.trim().to_owned()));
            }
            Some(_) => {
                let name = renaming.name.trim();
                let taken = self.projects.iter().any(|(p, row)| {
                    *p != renaming.id && row.name.to_lowercase() == name.to_lowercase()
                });
                // The field stays open to pick another.
                if taken {
                    return Some(Outcome::Notice(format!("A project named {name} exists.")));
                }
                let Renaming { id, name, .. } = self.renaming.take()?;
                let name = name.trim();
                let old = self.projects.iter().find(|(p, _)| *p == id)?;
                if !name.is_empty() && name != old.1.name {
                    return Some(Outcome::Rename(id, name.to_owned()));
                }
            }
            None => {
                renaming.name.key(mods, sym, typed);
            }
        }
        None
    }

    /// Enter on entry `i`: open a project, or the form for a new one.
    fn enter(&mut self, i: usize) -> Option<Outcome> {
        match *self.items.get(i)? {
            Item::Section(_) => None,
            Item::Project(p) => {
                let (id, row) = &self.projects[p];
                Some(if row.current {
                    Outcome::Closed
                } else {
                    Outcome::Switch(id.clone())
                })
            }
            Item::New => {
                self.open_form();
                None
            }
            Item::Folder(f) => {
                let folder = tilde(&self.folders[f], self.home.as_deref());
                let name = basename(&folder, self.home.as_deref());
                self.hover = Hover::default();
                self.form = Some(Form {
                    name: name.into(),
                    folder: folder.into(),
                    name_follows: true,
                    ..Form::new(FormField::Folder)
                });
                None
            }
        }
    }

    /// The text field with the keyboard: the focused one of a form, the
    /// name being edited, else the query.
    pub fn field_mut(&mut self) -> Option<&mut TextField> {
        if let Some(form) = &mut self.form {
            return match form.focus {
                FormField::Name => Some(&mut form.name),
                FormField::Folder => Some(&mut form.folder),
                FormField::Into => Some(&mut form.into),
                _ => None,
            };
        }
        if let Some(settings) = &mut self.settings {
            return match settings.focus {
                SettingsField::Before => Some(&mut settings.before),
                SettingsField::After => Some(&mut settings.after),
                _ => None,
            };
        }
        match &mut self.renaming {
            Some(renaming) => Some(&mut renaming.name),
            None => Some(&mut self.query),
        }
    }

    /// Open the form, named as the query.
    fn open_form(&mut self) {
        let name = self.query.trim().to_owned();
        self.hover = Hover::default();
        // A repository pasted in the query is the one to clone.
        if repo_url(&name, self.home.as_deref()).is_some() {
            let mut form = Form {
                folder: name.as_str().into(),
                ..Form::new(FormField::Name)
            };
            form.folder_changed(self.home.as_deref());
            self.form = Some(form);
            return;
        }
        self.form = Some(Form {
            name_follows: name.is_empty(),
            name: name.into(),
            ..Form::new(FormField::Name)
        });
    }

    /// Start editing `what` of entry `i` in place, if it is a project.
    fn start_renaming(&mut self, i: usize, what: Renamed) {
        if let Some(Item::Project(p)) = self.items.get(i) {
            let (id, row) = &self.projects[*p];
            let mut name = TextField::from(match what {
                Renamed::Name => row.name.as_str(),
                Renamed::Id => id.as_str(),
            });
            name.select_all();
            self.renaming = Some(Renaming {
                id: id.clone(),
                name,
                what,
            });
        }
    }

    /// Stop entry `i`'s project, if it is one other than the shown one and
    /// may be running.
    fn stop(&self, i: usize) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        let (id, row) = &self.projects[p];
        can_stop(row).then(|| Outcome::Stop(id.clone()))
    }

    /// Ask for the form for entry `i`'s project's commands, if it is one.
    fn edit_settings(&self, i: usize) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        Some(Outcome::Settings(self.projects[p].0.clone()))
    }

    /// Ask for entry `i`'s project's file, if it is a project.
    fn project_file(&self, i: usize) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        Some(Outcome::ProjectFile(self.projects[p].0.clone()))
    }

    /// Ask for entry `i`'s project's shared file, if it is a project.
    fn share(&self, i: usize) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        Some(Outcome::Share(self.projects[p].0.clone()))
    }

    /// Ask for what of entry `i`'s project differs from its shared file.
    fn review_shared(&self, i: usize) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        Some(Outcome::ReviewShared(self.projects[p].0.clone()))
    }

    /// Show the form for project `id`'s start and stop commands: `before`
    /// and `after`, run in `dir`.
    pub fn open_settings(&mut self, id: &str, before: &str, after: &str, dir: &Path) {
        let Some((_, row)) = self.projects.iter().find(|(p, _)| p == id) else {
            return;
        };
        self.hover = Hover::default();
        self.renaming = None;
        self.settings = Some(Settings {
            id: id.to_owned(),
            name: row.name.clone(),
            before: before.into(),
            after: after.into(),
            dir: display(dir, self.home.as_deref(), PATH_CHARS),
            focus: SettingsField::Before,
        });
    }

    /// The pointer is over `hit` at `now`.
    fn set_hover(&mut self, hit: Option<MenuHit>, now: Instant) {
        self.hover.track(hit, now);
    }

    /// What the pointer is over.
    fn hovered(&self) -> Option<MenuHit> {
        self.hover.over()
    }

    /// A key while the settings form is shown.
    fn settings_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let settings = self.settings.as_mut()?;
        let form = settings;
        match key_table::press(SETTINGS_KEYS, &(), mods, sym) {
            Some(Key::Esc) => self.settings = None,
            Some(Key::Next { back }) => {
                const ORDER: [SettingsField; 5] = [
                    SettingsField::Before,
                    SettingsField::After,
                    SettingsField::Cancel,
                    SettingsField::Run,
                    SettingsField::Save,
                ];
                let at = ORDER.iter().position(|f| *f == form.focus).unwrap_or(0);
                let step = if back { ORDER.len() - 1 } else { 1 };
                form.focus = ORDER[(at + step) % ORDER.len()];
            }
            Some(_) => {
                let field = form.focus;
                return self.press_setting(field);
            }
            None => match form.focus {
                SettingsField::Before => {
                    form.before.key(mods, sym, typed);
                }
                SettingsField::After => {
                    form.after.key(mods, sym, typed);
                }
                _ => {}
            },
        }
        None
    }

    /// A click on `hit` while the settings form is shown.
    fn settings_click(&mut self, hit: MenuHit) -> Option<Outcome> {
        let settings = self.settings.as_mut()?;
        match hit {
            MenuHit::Setting(field @ (SettingsField::Before | SettingsField::After)) => {
                settings.focus = field;
                None
            }
            MenuHit::Setting(field) => {
                settings.focus = field;
                self.press_setting(field)
            }
            _ => None,
        }
    }

    /// Enter on, or a click on, `field` of the settings form: Cancel closes
    /// it, Run now saves and runs the start commands, the rest save.
    fn press_setting(&mut self, field: SettingsField) -> Option<Outcome> {
        if field == SettingsField::Cancel {
            self.settings = None;
            return None;
        }
        let Settings {
            id, before, after, ..
        } = self.settings.take()?;
        self.hover = Hover::default();
        Some(Outcome::SaveSettings {
            id,
            before: before.trim().to_owned(),
            after: after.trim().to_owned(),
            run: field == SettingsField::Run,
        })
    }

    /// Delete (or the forget button) on entry `i`'s project: the second time
    /// in a row (`armed` is the first's) forgets it. Not the shown one.
    fn forget(&mut self, i: usize, armed: Option<String>) -> Option<Outcome> {
        let Item::Project(p) = *self.items.get(i)? else {
            return None;
        };
        let (id, row) = &self.projects[p];
        if row.current {
            // The project shown can't be forgotten here.
        } else if armed.as_ref() == Some(id) {
            return Some(Outcome::Forget(id.clone()));
        } else {
            self.confirm_forget = Some(id.clone());
        }
        None
    }

    /// The project Alt+`digit` opens: the `digit`th recent one.
    fn digit_project(&self, digit: u32) -> Option<String> {
        let n = usize::try_from(digit)
            .ok()
            .filter(|d| (1..=9).contains(d))?;
        self.items
            .iter()
            .filter_map(|&item| match item {
                Item::Project(p) if !self.projects[p].1.current => Some(&self.projects[p].0),
                _ => None,
            })
            .nth(n - 1)
            .cloned()
    }

    /// Move the selection `by` places among the selectable entries,
    /// scrolling to keep it shown.
    fn step(&mut self, by: isize) {
        let selectable = self.selectable();
        let Some(at) = selectable.iter().position(|&i| i == self.selected) else {
            return;
        };
        let to = (at as isize)
            .saturating_add(by)
            .clamp(0, selectable.len() as isize - 1);
        self.select(selectable[to as usize]);
    }

    /// Select entry `i`, scrolling to keep it shown.
    fn select(&mut self, i: usize) {
        self.selected = i;
        self.reveal();
    }

    /// How high the list is: as its entries, `room` at most.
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

    /// How far down the list entry `i` reaches, from its top.
    fn span(&self, i: usize) -> (f64, f64) {
        (self.places.top(i), self.places.top(i + 1))
    }

    /// Scroll the list as little as shows the selected entry whole, at
    /// once: with its section's label when it is the section's first, and
    /// it all fits.
    fn reveal(&mut self) {
        let i = self.selected;
        if i >= self.items.len() {
            return;
        }
        let h = self.list_height();
        let mut span = self.span(i);
        if i > 0 && matches!(self.items[i - 1], Item::Section(_)) {
            let label = self.places.top(i - 1);
            if span.1 - label <= h {
                span.0 = label;
            }
        }
        let to = self.places.reveal(self.scroll.pos(), span, h);
        if to != self.scroll.pos() {
            self.scroll.jump(to);
        }
    }

    /// The entries shown whole, in order.
    fn whole(&self) -> impl Iterator<Item = usize> + '_ {
        let (pos, h) = (self.scroll.pos(), self.list_height());
        let bottom = self.places.px(pos) + h;
        (self.scroll.first()..self.items.len())
            .take_while(move |&i| self.places.top(i) < bottom)
            .filter(move |&i| self.places.shows(pos, self.span(i), h))
    }

    /// Move the selection as little as keeps it shown whole: scrolling the
    /// list drags it along. With no entry to select shown, it stays.
    fn drag(&mut self) {
        let selectable = |&i: &usize| !matches!(self.items[i], Item::Section(_));
        let mut whole = self.whole().filter(selectable);
        let Some(first) = whole.next() else {
            return;
        };
        let last = whole.last().unwrap_or(first);
        self.selected = self.selected.clamp(first, last);
    }

    /// The wheel or the touchpad moved the list at `now`. Nothing on it is
    /// under the pointer while it moves.
    fn scroll(&mut self, motion: Motion, now: Instant) {
        if self.form.is_some() || self.settings.is_some() {
            return;
        }
        self.scroll.apply(motion, now, self.bounds());
        self.drag();
        if self.scroll.moving(now) {
            self.set_hover(None, now);
        }
    }

    /// Stand the list `px` pixels down, as its scrollbar's thumb held
    /// there puts it, the selection dragged along.
    fn stand_at(&mut self, px: f64) {
        if self.form.is_some() || self.settings.is_some() {
            return;
        }
        let max = self.bounds().max.max(0.0);
        self.scroll.jump(self.places.pos(px).clamp(0.0, max));
        self.drag();
    }

    /// Move the list on to `now`; whether it still moves.
    fn tick(&mut self, now: Instant) -> bool {
        let moving = self.scroll.tick(now, self.bounds());
        if self.form.is_none() && self.settings.is_none() {
            self.drag();
            if moving {
                self.set_hover(None, now);
            }
        }
        moving
    }

    /// A click on `hit`.
    fn click(&mut self, hit: MenuHit) -> Option<Outcome> {
        if self.form.is_some() {
            return self.form_click(hit);
        }
        if self.settings.is_some() {
            return self.settings_click(hit);
        }
        let armed = self.confirm_forget.take();
        let first = self.scroll.first();
        let entry = |i: usize| (first + i < self.items.len()).then_some(first + i);
        // A click anywhere but in the name being edited ends the renaming.
        let renamed = self.renaming.as_ref().map(|r| r.id.clone());
        let on_renamed = |menu: &Self, i: usize| match menu.items[i] {
            Item::Project(p) => renamed.as_ref() == Some(&menu.projects[p].0),
            _ => false,
        };
        match hit {
            MenuHit::Entry(i) => {
                let i = entry(i)?;
                if on_renamed(self, i) {
                    return None;
                }
                self.renaming = None;
                if matches!(self.items[i], Item::Section(_)) {
                    return None;
                }
                self.select(i);
                self.enter(i)
            }
            MenuHit::Button(i, button) => {
                let i = entry(i)?;
                if !on_renamed(self, i) {
                    self.renaming = None;
                }
                self.select(i);
                match button {
                    RowButton::Settings => self.edit_settings(i),
                    RowButton::ProjectFile => self.project_file(i),
                    RowButton::Share => self.share(i),
                    RowButton::Rename => {
                        self.start_renaming(i, Renamed::Name);
                        None
                    }
                    RowButton::ChangeId => {
                        self.start_renaming(i, Renamed::Id);
                        None
                    }
                    RowButton::Stop => self.stop(i),
                    RowButton::Forget => self.forget(i, armed),
                }
            }
            MenuHit::Query
            | MenuHit::Panel
            | MenuHit::Hint(_)
            | MenuHit::Field(_)
            | MenuHit::Setting(_)
            | MenuHit::Kind(_)
            | MenuHit::Suggestion(_) => {
                self.renaming = None;
                None
            }
        }
    }

    /// A key while the form is shown.
    fn form_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Option<Outcome> {
        let form = self.form.as_mut()?;
        let ctrl = mods.ctrl;
        match key_table::press(FORM_KEYS, &(), mods, sym) {
            Some(Key::Esc) => {
                if form.suggestions.is_empty() {
                    self.form = None;
                } else {
                    form.close_suggestions();
                }
                return None;
            }
            Some(Key::Browse) => return Some(Outcome::Browse(form.start(self.home.as_deref()))),
            Some(Key::Next { back }) => {
                form.tab(back);
                return None;
            }
            Some(_) => {
                if let Some(s) = form.suggestion {
                    form.take_suggestion(s, self.home.as_deref());
                    return None;
                }
                return match form.focus {
                    FormField::Browse => Some(Outcome::Browse(form.start(self.home.as_deref()))),
                    FormField::Cancel => {
                        self.form = None;
                        None
                    }
                    _ => self.create(),
                };
            }
            None => {}
        }
        match sym {
            Keysym::Up | Keysym::KP_Up if !form.suggestions.is_empty() => {
                form.suggestion = form.suggestion.and_then(|s| s.checked_sub(1));
            }
            Keysym::Down | Keysym::KP_Down if !form.suggestions.is_empty() => {
                form.suggestion = Some(
                    form.suggestion
                        .map_or(0, |s| s + 1)
                        .min(form.suggestions.len() - 1),
                );
            }
            Keysym::Left | Keysym::Right | Keysym::space
                if form.focus == FormField::Kind && !ctrl && !mods.alt && !mods.logo =>
            {
                form.toggle_kind();
            }
            _ => match form.focus {
                FormField::Name if form.name.key(mods, sym, typed).changed() => {
                    form.name_follows = form.name.trim().is_empty();
                    form.error = None;
                }
                FormField::Folder if form.folder.key(mods, sym, typed).changed() => {
                    form.folder_changed(self.home.as_deref());
                    if form.repo.is_none() {
                        form.suggest(&self.recent, self.home.as_deref());
                    } else {
                        form.close_suggestions();
                    }
                }
                FormField::Into if form.into.key(mods, sym, typed).changed() => {
                    form.error = None;
                }
                _ => {}
            },
        }
        None
    }

    /// A click on `hit` while the form is shown.
    fn form_click(&mut self, hit: MenuHit) -> Option<Outcome> {
        let form = self.form.as_mut()?;
        match hit {
            MenuHit::Field(FormField::Browse) => {
                form.focus = FormField::Browse;
                form.close_suggestions();
                Some(Outcome::Browse(form.start(self.home.as_deref())))
            }
            MenuHit::Field(FormField::Cancel) => {
                self.form = None;
                None
            }
            MenuHit::Field(FormField::Create) => {
                form.focus = FormField::Create;
                form.close_suggestions();
                self.create()
            }
            MenuHit::Field(FormField::Kind) if form.folder.trim().is_empty() => None,
            MenuHit::Field(field) => {
                if form.focus != field {
                    form.focus = field;
                    form.close_suggestions();
                }
                None
            }
            MenuHit::Kind(kind) => {
                if !form.folder.trim().is_empty() {
                    form.kind = kind;
                    form.focus = FormField::Kind;
                    form.close_suggestions();
                }
                None
            }
            MenuHit::Suggestion(s) => {
                if s < form.suggestions.len() {
                    form.take_suggestion(s, self.home.as_deref());
                }
                None
            }
            MenuHit::Query
            | MenuHit::Panel
            | MenuHit::Hint(_)
            | MenuHit::Entry(_)
            | MenuHit::Button(..)
            | MenuHit::Setting(_) => None,
        }
    }

    /// Create the project the form describes, or say on its error line why
    /// it can't be.
    fn create(&mut self) -> Option<Outcome> {
        let form = self.form.as_mut()?;
        let name = form.name.trim();
        let folder = form.folder.trim();
        let (error, focus) = if name.is_empty() {
            ("Give the project a name.".to_owned(), FormField::Name)
        } else if self
            .projects
            .iter()
            .any(|(_, row)| row.name.trim().to_lowercase() == name.to_lowercase())
        {
            (format!("A project named {name} exists."), FormField::Name)
        } else if let Some(url) = form.repo.clone() {
            let into = form.into.trim();
            let into = if into.is_empty() { "~" } else { into };
            let repo = repo_url(folder, self.home.as_deref()).map(|(_, r)| r);
            match (expand(into, self.home.as_deref()), repo) {
                (Some(dir), _) if !dir.is_dir() => {
                    (format!("No folder at {into}."), FormField::Into)
                }
                (Some(dir), Some(repo)) => {
                    let folder = dir.join(&repo);
                    if folder.join(".git").exists() {
                        // Cloned already: the project starts on it.
                        return Some(Outcome::Create {
                            name: name.to_owned(),
                            folder: Some(folder),
                            kind: WorkspaceKind::Project,
                        });
                    }
                    if folder.exists() {
                        let at = format!("{}/{repo}", into.trim_end_matches('/'));
                        (format!("{at} is there already."), FormField::Into)
                    } else {
                        return Some(Outcome::Clone {
                            name: name.to_owned(),
                            url,
                            folder,
                        });
                    }
                }
                _ => ("Name a folder to clone into.".to_owned(), FormField::Into),
            }
        } else {
            match expand(folder, self.home.as_deref()) {
                Some(dir) if !dir.is_dir() => {
                    (format!("No folder at {folder}."), FormField::Folder)
                }
                dir => {
                    return Some(Outcome::Create {
                        name: name.to_owned(),
                        folder: dir,
                        kind: form.kind,
                    });
                }
            }
        };
        // The line shows under the field at fault, which takes the keyboard.
        form.error = Some((focus, error));
        form.focus = focus;
        form.close_suggestions();
        None
    }

    /// zenity gave back `dir` for the form's folder.
    pub(crate) fn browsed(&mut self, dir: &Path) {
        if let Some(form) = self.form.as_mut() {
            form.folder.set(&tilde(dir, self.home.as_deref()));
            form.folder_changed(self.home.as_deref());
            form.close_suggestions();
        }
    }

    /// What is shown: the entries from the first one shown at least in
    /// part down past the list's bottom; `running` says whose sessions
    /// run, by id.
    fn view(&self, running: &HashMap<String, bool>, now: Instant) -> ProjectMenuView {
        let hover = self.hovered();
        let hover_alpha = self.hover.alpha_over(now);
        if let Some(form) = &self.form {
            return ProjectMenuView {
                query: Line::default(),
                entries: Vec::new(),
                selected: None,
                hover,
                form: Some(form.view()),
                settings: None,
                hints: hints(FORM_KEYS, |key| match key {
                    Key::Next { .. } => "next",
                    Key::Browse => "browse",
                    Key::Enter => "create",
                    _ => "back",
                }),
                hover_alpha,
                part: 0.0,
                bar: None,
            };
        }
        if let Some(settings) = &self.settings {
            return ProjectMenuView {
                query: Line::default(),
                entries: Vec::new(),
                selected: None,
                hover,
                form: None,
                settings: Some(settings.view()),
                hints: hints(SETTINGS_KEYS, |key| match key {
                    Key::Next { .. } => "next",
                    Key::Enter => "save",
                    _ => "back",
                }),
                hover_alpha,
                part: 0.0,
                bar: None,
            };
        }
        let first = self.scroll.first().min(self.items.len());
        let top = self.places.top(first);
        let part = self.places.px(self.scroll.pos()) - top - self.scroll.overscroll();
        let reach = self.list_height() + part.max(0.0);
        let end = (first..self.items.len())
            .find(|&i| self.places.top(i) - top >= reach)
            .unwrap_or(self.items.len());
        // The recent projects are numbered from the top, shown or not.
        let mut recent: u8 = 0;
        let entries = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, &item)| {
                if let Item::Project(p) = item
                    && !self.projects[p].1.current
                {
                    recent = recent.saturating_add(1);
                }
                if !(first..end).contains(&i) {
                    return None;
                }
                Some(match item {
                    Item::Section(label) => MenuEntry::Section(label.into()),
                    Item::Project(p) => {
                        let (id, row) = &self.projects[p];
                        let digit = (!row.current && recent <= 9).then_some(recent);
                        MenuEntry::Project {
                            row: ProjectRow {
                                running: running.get(id).copied().or(row.running),
                                ..row.clone()
                            },
                            digit,
                            renaming: self
                                .renaming
                                .as_ref()
                                .filter(|r| r.id == *id)
                                .map(|r| r.name.line()),
                            confirm_forget: self.confirm_forget.as_ref() == Some(id),
                            hits: self.hits.get(p).cloned().unwrap_or_default(),
                        }
                    }
                    Item::New => MenuEntry::New(match self.query.trim() {
                        "" => "New project…".into(),
                        query => format!("New project \"{query}\"…"),
                    }),
                    Item::Folder(f) => MenuEntry::Folder(display(
                        &self.folders[f],
                        self.home.as_deref(),
                        PATH_CHARS,
                    )),
                })
            })
            .collect();
        let hints = if let Some(renaming) = &self.renaming {
            let enter = match renaming.what {
                Renamed::Name => "save",
                Renamed::Id => "change id",
            };
            hints(RENAME_KEYS, |key| match key {
                Key::Enter => enter,
                _ => "cancel",
            })
        } else {
            let (del, esc) = match (&self.confirm_forget, self.query.is_empty()) {
                (Some(_), _) => ("again to forget", "cancel"),
                (None, true) => ("forget", "close"),
                (None, false) => ("forget", "clear"),
            };
            hints(MENU_KEYS, |key| match key {
                Key::Enter => "open",
                Key::New => "new",
                Key::Rename => "rename",
                Key::Commands => "commands",
                Key::ProjectFile => "project file",
                Key::Share => "share",
                Key::Stop => "stop",
                Key::Forget => del,
                _ => esc,
            })
        };
        ProjectMenuView {
            query: self.query.line(),
            entries,
            selected: self.selected.checked_sub(first).filter(|i| first + i < end),
            hover,
            form: None,
            settings: None,
            hints,
            hover_alpha,
            part,
            bar: (self.places.end() > self.list_height()).then(|| chrome::ListBar {
                down: self.places.px(self.scroll.pos()),
                total: self.places.end(),
            }),
        }
    }
}

impl Settings {
    /// What the form shows.
    fn view(&self) -> SettingsView {
        SettingsView {
            name: self.name.clone(),
            before: self.before.line(),
            after: self.after.line(),
            dir: self.dir.clone(),
            focus: self.focus,
        }
    }
}

impl Form {
    /// An empty form, with `focus`.
    fn new(focus: FormField) -> Self {
        Self {
            name: TextField::default(),
            folder: TextField::default(),
            repo: None,
            into: "~".into(),
            kind: WorkspaceKind::Project,
            focus,
            name_follows: true,
            suggestions: Vec::new(),
            suggestion: None,
            error: None,
        }
    }

    /// Move the focus to the next field, or the one before if `back`; with
    /// no folder, past the choice of what it opens as.
    fn tab(&mut self, back: bool) {
        const ORDER: [FormField; 6] = [
            FormField::Name,
            FormField::Folder,
            FormField::Browse,
            FormField::Kind,
            FormField::Cancel,
            FormField::Create,
        ];
        let at = ORDER.iter().position(|f| *f == self.focus).unwrap_or(0);
        let step = if back { ORDER.len() - 1 } else { 1 };
        let mut to = (at + step) % ORDER.len();
        if ORDER[to] == FormField::Kind && self.folder.trim().is_empty() {
            to = (to + step) % ORDER.len();
        }
        // A repository opens as a project: its row asks where to clone it.
        if ORDER[to] == FormField::Kind && self.repo.is_some() {
            self.focus = FormField::Into;
            return self.close_suggestions();
        }
        self.focus = ORDER[to];
        self.close_suggestions();
    }

    /// Open the folder as the other kind.
    fn toggle_kind(&mut self) {
        self.kind = match self.kind {
            WorkspaceKind::Project => WorkspaceKind::Terminal,
            WorkspaceKind::Terminal | WorkspaceKind::Cursor => WorkspaceKind::Project,
        };
    }

    /// The folder changed: the name follows it, if it still does.
    fn folder_changed(&mut self, home: Option<&Path>) {
        self.repo = repo_url(self.folder.trim(), home).map(|(url, _)| url);
        if self.name_follows {
            let name = match repo_url(self.folder.trim(), home) {
                Some((_, name)) => name,
                None => basename(&self.folder, home),
            };
            self.name.set(&name);
        }
        self.error = None;
    }

    /// Offer zoxide's folders (`recent`) that match what was typed in the
    /// folder field.
    fn suggest(&mut self, recent: &[PathBuf], home: Option<&Path>) {
        let chosen = self
            .suggestion
            .and_then(|s| self.suggestions.get(s))
            .cloned();
        let typed = self.folder.trim();
        self.suggestions = if typed.is_empty() {
            Vec::new()
        } else {
            // A path typed in full matches as zoxide's are written.
            let typed = tilde(Path::new(typed), home);
            best_dirs(&typed, recent.iter(), home, SUGGESTIONS)
                .iter()
                .map(|dir| tilde(dir, home))
                .collect()
        };
        // The one moved to stays chosen if it is still offered.
        self.suggestion = chosen.and_then(|c| self.suggestions.iter().position(|s| *s == c));
    }

    /// Close the list of suggested folders.
    fn close_suggestions(&mut self) {
        self.suggestions.clear();
        self.suggestion = None;
    }

    /// Fill the folder field with suggestion `s`.
    fn take_suggestion(&mut self, s: usize, home: Option<&Path>) {
        if let Some(folder) = self.suggestions.get(s) {
            self.folder.set(folder);
            self.folder_changed(home);
        }
        self.close_suggestions();
    }

    /// Where Browse starts: the typed folder if there is one.
    fn start(&self, home: Option<&Path>) -> Option<PathBuf> {
        expand(self.folder.trim(), home).filter(|dir| dir.is_dir())
    }

    /// What the form shows.
    fn view(&self) -> FormView {
        FormView {
            name: self.name.line(),
            folder: self.folder.line(),
            into: self.repo.is_some().then(|| self.into.line()),
            kind: self.kind,
            focus: self.focus,
            suggestions: self.suggestions.clone(),
            suggestion: self.suggestion,
            error: self.error.clone(),
        }
    }
}

/// Whether the menu offers to stop `row`'s session: not the shown one's, nor
/// one known to be stopped.
fn can_stop(row: &ProjectRow) -> bool {
    !row.current && row.running != Some(false)
}

/// The folder `typed` names, `~` being `home`, and a relative one taken from
/// `home`; `None` when nothing was typed.
fn expand(typed: &str, home: Option<&Path>) -> Option<PathBuf> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let Some(home) = home else {
        return Some(PathBuf::from(typed));
    };
    Some(match typed.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => home.join(typed),
    })
}

/// The repository `typed` names, and its folder's name: a git url
/// (`git@host:o/r.git`, `ssh://`, `https://`, `git://`, `file://`), or GitHub's
/// `owner/repo` unless its first part is a folder under `home`.
pub(crate) fn repo_url(typed: &str, home: Option<&Path>) -> Option<(String, String)> {
    let typed = typed.trim();
    let url = if ["git@", "ssh://", "https://", "http://", "git://", "file://"]
        .iter()
        .any(|p| typed.starts_with(p))
    {
        typed.to_owned()
    } else {
        let (owner, repo) = typed.split_once('/')?;
        let word = |w: &str| {
            !w.is_empty()
                && !w.starts_with('.')
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        };
        if !word(owner) || !word(repo) || home.is_some_and(|h| h.join(owner).exists()) {
            return None;
        }
        format!("git@github.com:{owner}/{repo}.git")
    };
    let last = url.trim_end_matches('/').rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then(|| (url.clone(), name.to_owned()))
}

/// The last part of the folder `typed`, for a project's name.
fn basename(typed: &str, home: Option<&Path>) -> String {
    expand(typed, home)
        .and_then(|dir| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// The `max` folders of `dirs` that `query` matches best, written "~/…",
/// best first; equal scores keep their order.
fn best_dirs<'a>(
    query: &str,
    dirs: impl Iterator<Item = &'a PathBuf>,
    home: Option<&Path>,
    max: usize,
) -> Vec<PathBuf> {
    let mut found: Vec<(i32, &PathBuf)> = dirs
        .filter_map(|dir| Some((fuzzy::score(query, &tilde(dir, home))?.0, dir)))
        .collect();
    // A stable sort.
    found.sort_by_key(|(score, _)| Reverse(*score));
    found
        .into_iter()
        .take(max)
        .map(|(_, dir)| dir.clone())
        .collect()
}

/// What a key of the menu does (see `MENU_KEYS` and the forms' tables).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    /// Enter: open the project, save, create or press the focused button.
    Enter,
    New,
    Rename,
    ChangeId,
    Commands,
    ProjectFile,
    Share,
    ReviewShared,
    Stop,
    Forget,
    Refresh,
    /// To the next field, or with `back` the one before.
    Next {
        back: bool,
    },
    Browse,
    Esc,
}

/// Each key of `table` as the footer hints it, with `label`'s words.
fn hints<A>(table: &[Binding<(), A>], label: impl Fn(&A) -> &'static str) -> Vec<(String, String)> {
    (key_table::hints(table, &(), |a| label(a).to_owned()).into_iter())
        .map(|(k, w)| (k.to_owned(), w))
        .collect()
}

/// The list's keys, in the footer's order: the handler and the footer read
/// them. Moving the selection and Alt+1..9 stay `ProjectMenu::key`'s.
const MENU_KEYS: &[Binding<(), Key>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Open the project",
    },
    Binding {
        chord: "Ctrl+N",
        does: |_| Some(Key::New),
        footer: true,
        f1: "A new project",
    },
    Binding {
        chord: "F2",
        does: |_| Some(Key::Rename),
        footer: true,
        f1: "Rename the project",
    },
    Binding {
        chord: "Shift+F2",
        does: |_| Some(Key::ChangeId),
        footer: false,
        f1: "Change its id",
    },
    Binding {
        chord: "Ctrl+E",
        does: |_| Some(Key::Commands),
        footer: true,
        f1: "Its commands",
    },
    Binding {
        chord: "Ctrl+O",
        does: |_| Some(Key::ProjectFile),
        footer: true,
        f1: "Open its project file",
    },
    Binding {
        // Not Ctrl+U: in the query it clears the line, as in every field.
        chord: "Ctrl+Alt+U",
        does: |_| Some(Key::Share),
        footer: false,
        f1: "Share: write its shared file, or open it once there is one",
    },
    Binding {
        chord: "Alt+Shift+U",
        does: |_| Some(Key::ReviewShared),
        footer: false,
        f1: "What of the project shown differs from its shared file, to take or port",
    },
    Binding {
        chord: "Ctrl+Q",
        does: |_| Some(Key::Stop),
        footer: true,
        f1: "Stop it",
    },
    Binding {
        chord: "Del",
        does: |_| Some(Key::Forget),
        footer: true,
        f1: "Forget it, pressed twice",
    },
    Binding {
        chord: "Ctrl+R",
        does: |_| Some(Key::Refresh),
        footer: false,
        f1: "Read the projects again",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Take back a Delete, clear the query, then close",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Esc)),
    alias("Ctrl+Esc", |_| Some(Key::Esc)),
    alias("Alt+Esc", |_| Some(Key::Esc)),
    alias("Shift+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Enter", |_| Some(Key::Enter)),
    alias("Alt+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Shift+N", |_| Some(Key::New)),
    alias("Alt+F2", |_| Some(Key::Rename)),
    alias("Alt+Shift+F2", |_| Some(Key::ChangeId)),
    alias("Ctrl+Shift+R", |_| Some(Key::Refresh)),
    alias("Ctrl+Shift+Q", |_| Some(Key::Stop)),
    alias("Ctrl+Shift+E", |_| Some(Key::Commands)),
    alias("Ctrl+Shift+O", |_| Some(Key::ProjectFile)),
    alias("Shift+Del", |_| Some(Key::Forget)),
    alias("Ctrl+Del", |_| Some(Key::Forget)),
    alias("Alt+Del", |_| Some(Key::Forget)),
];

/// The keys while a project is renamed, past what its field takes.
const RENAME_KEYS: &[Binding<(), Key>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Save the name or id",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Leave it as it was",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Esc)),
    alias("Ctrl+Esc", |_| Some(Key::Esc)),
    alias("Alt+Esc", |_| Some(Key::Esc)),
    alias("Shift+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Enter", |_| Some(Key::Enter)),
    alias("Alt+Enter", |_| Some(Key::Enter)),
];

/// The new project form's keys, past what its fields take; the
/// suggestions' Up / Down and the kind's Left / Right / Space stay
/// `form_key`'s.
const FORM_KEYS: &[Binding<(), Key>] = &[
    Binding {
        chord: "Tab",
        does: |_| Some(Key::Next { back: false }),
        footer: true,
        f1: "The next field, or the one before",
    },
    Binding {
        chord: "Shift+Tab",
        does: |_| Some(Key::Next { back: true }),
        footer: false,
        f1: "The next field, or the one before",
    },
    Binding {
        chord: "Ctrl+O",
        does: |_| Some(Key::Browse),
        footer: true,
        f1: "Pick the folder",
    },
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Create it, or press the focused button",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Close the suggestions, then back",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Esc)),
    alias("Ctrl+Esc", |_| Some(Key::Esc)),
    alias("Alt+Esc", |_| Some(Key::Esc)),
    alias("Shift+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Enter", |_| Some(Key::Enter)),
    alias("Alt+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Tab", |_| Some(Key::Next { back: false })),
    alias("Alt+Tab", |_| Some(Key::Next { back: false })),
    alias("Ctrl+Shift+Tab", |_| Some(Key::Next { back: true })),
    alias("Alt+Shift+Tab", |_| Some(Key::Next { back: true })),
    alias("Ctrl+Shift+O", |_| Some(Key::Browse)),
];

/// The commands form's keys, past what its fields take.
const SETTINGS_KEYS: &[Binding<(), Key>] = &[
    Binding {
        chord: "Tab",
        does: |_| Some(Key::Next { back: false }),
        footer: true,
        f1: "The next field, or the one before",
    },
    Binding {
        chord: "Shift+Tab",
        does: |_| Some(Key::Next { back: true }),
        footer: false,
        f1: "The next field, or the one before",
    },
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Enter),
        footer: true,
        f1: "Save, or press the focused button",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Back, unsaved",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Esc)),
    alias("Ctrl+Esc", |_| Some(Key::Esc)),
    alias("Alt+Esc", |_| Some(Key::Esc)),
    alias("Shift+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Enter", |_| Some(Key::Enter)),
    alias("Alt+Enter", |_| Some(Key::Enter)),
    alias("Ctrl+Tab", |_| Some(Key::Next { back: false })),
    alias("Alt+Tab", |_| Some(Key::Next { back: false })),
    alias("Ctrl+Shift+Tab", |_| Some(Key::Next { back: true })),
    alias("Alt+Shift+Tab", |_| Some(Key::Next { back: true })),
];

impl Gerdr {
    /// Open the project menu, and find out which projects' sessions run.
    pub fn open_project_menu(&mut self) {
        // One popup at a time: it doesn't open over another.
        self.ui.overlays.switcher = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.repos.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.project_menu = Some(ProjectMenu::new(home_dir()));
        self.refresh_project_menu();
        self.check_running();
        self.launcher.query_zoxide();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Open the project menu, or close it if it is open.
    pub fn toggle_project_menu(&mut self) {
        if self.ui.overlays.project_menu.is_some() {
            self.apply_project_menu(Outcome::Closed);
        } else {
            self.open_project_menu();
        }
    }

    /// A key while the project menu has the keyboard; what to do once the
    /// keyboard is free again, if anything.
    pub fn project_menu_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let room = self.project_menu_room();
        let menu = self.ui.overlays.project_menu.as_mut()?;
        menu.set_room(room);
        menu.key(mods, sym, typed)
    }

    /// Do what the project menu asked.
    pub fn apply_project_menu(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Switch(id) => {
                self.ui.overlays.project_menu = None;
                // The project shown is already shown.
                if self.project.as_deref() != Some(id.as_str()) {
                    self.switch_project(&id);
                }
            }
            Outcome::Create { name, folder, kind } => {
                self.ui.overlays.project_menu = None;
                self.create_project_with(&name, folder, kind);
            }
            Outcome::Clone { name, url, folder } => {
                self.ui.overlays.project_menu = None;
                self.clone_project(&name, &url, folder);
            }
            // Each lists the projects again once done: a rename at once,
            // a stop or forget once it is (after its question, if asked).
            Outcome::Rename(id, name) => self.rename_project(&id, &name),
            Outcome::ChangeId(id, new) => self.change_project_id(&id, &new),
            Outcome::Stop(id) => self.stop_project(&id, crate::projects::Stops::ALL),
            Outcome::Settings(id) => {
                let found = self.engine.projects.project(&id).map(|p| {
                    let dir = super::home::dir(p);
                    (p.before_start.clone(), p.after_stop.clone(), dir)
                });
                if let (Some((before, after, dir)), Some(menu)) =
                    (found, self.ui.overlays.project_menu.as_mut())
                {
                    menu.open_settings(&id, &before, &after, &dir);
                }
            }
            Outcome::ProjectFile(id) => {
                self.ui.overlays.project_menu = None;
                self.open_project_file(&id);
            }
            Outcome::Share(id) => {
                self.ui.overlays.project_menu = None;
                self.share_project(&id);
            }
            Outcome::ReviewShared(id) => {
                self.ui.overlays.project_menu = None;
                if self.project.as_deref() == Some(id.as_str()) {
                    self.open_shared_review();
                } else {
                    let name = self.engine.projects.project(&id).map(|p| p.name.clone());
                    let name = name.unwrap_or(id);
                    self.show_warning(format!(
                        "Switch to {name} first: its review is of the project shown"
                    ));
                }
            }
            Outcome::SaveSettings {
                id,
                before,
                after,
                run,
            } => {
                self.set_project_commands(&id, before, after);
                if run {
                    self.run_start_commands(&id);
                }
            }
            Outcome::Forget(id) => self.forget_project(&id),
            Outcome::Refresh => {
                self.refresh_project_menu();
                self.check_running();
                self.launcher.query_zoxide();
            }
            Outcome::Browse(start) => self.pick_folder_for_menu(start),
            // A refusal: the field stays open to try another.
            Outcome::Notice(text) => self.show_warning(text),
            Outcome::Closed => self.ui.overlays.project_menu = None,
        }
        // Gone, the client under the pointer gets it back.
        if self.ui.overlays.project_menu.is_none() {
            self.refresh_pointer_focus();
        }
    }

    /// A left click while the project menu is open: outside it closes it,
    /// but on a toast presses that.
    pub fn project_menu_click(&mut self, pos: Point<f64, Logical>) {
        let Some(view) = self.project_menu_view() else {
            return;
        };
        let Some(layout) = self.project_menu_drawn() else {
            return;
        };
        let outcome = match chrome::project_menu_hit(&view, layout, pos) {
            // A key hint: its key, pressed.
            Some(MenuHit::Hint(i)) => {
                return self.press_hint(Overlay::ProjectMenu, &view.hints[i].0, pos);
            }
            Some(hit) => match self.ui.overlays.project_menu.as_mut() {
                Some(menu) => menu.click(hit),
                None => None,
            },
            None => match self.toast_press(pos) {
                Some(hit) => {
                    if let ToastHit::Action(action) = hit {
                        self.menu_action(action);
                    }
                    None
                }
                None => Some(Outcome::Closed),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_project_menu(outcome);
        }
    }

    /// The pointer moved while the project menu is open: what it is over
    /// lights up. The Browse button's tooltip, when the pointer is on it.
    pub fn project_menu_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let view = self.project_menu_view()?;
        let layout = self.project_menu_drawn()?.clone();
        let now = Instant::now();
        let menu = self.ui.overlays.project_menu.as_mut()?;
        // Entries passing under the pointer don't light up.
        let moving = menu.scroll.moving(now);
        let hit = chrome::project_menu_hit(&view, &layout, pos)
            .filter(|hit| !moving || !matches!(hit, MenuHit::Entry(_) | MenuHit::Button(..)));
        menu.set_hover(hit, now);
        match hit? {
            MenuHit::Field(FormField::Browse) => {
                Some(Tooltip::new("Pick a folder", layout.form?.browse).key("Ctrl+O"))
            }
            MenuHit::Button(i, button) => {
                let (_, rect) = layout
                    .entries
                    .get(i)?
                    .1
                    .iter()
                    .find(|(b, _)| *b == button)?;
                let (text, key) = button.tip();
                Some(Tooltip::new(text, *rect).key(key))
            }
            // A project's mark says whether it runs.
            MenuHit::Entry(i) => {
                let MenuEntry::Project {
                    row,
                    confirm_forget: false,
                    ..
                } = view.entries.get(i)?
                else {
                    return None;
                };
                row.running?;
                let mark = chrome::menu_mark(layout.entries.get(i)?.0);
                mark.to_f64()
                    .contains(pos)
                    .then(|| Tooltip::new(chrome::running_label(row.running), mark))
            }
            _ => None,
        }
    }

    /// The wheel or the touchpad moved the project menu's list.
    pub fn project_menu_scroll(&mut self, motion: Motion) {
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.scroll(motion, Instant::now());
        }
    }

    /// Stand the project menu's list `px` pixels down, as its scrollbar's
    /// thumb held there puts it.
    pub fn project_menu_scroll_to(&mut self, px: f64) {
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.stand_at(px);
        }
    }

    /// Move the project menu's list on to `now` if it moves on its own; whether it
    /// still moves (see `Scroll::moving`). Run before every frame, it also
    /// fits the list to the output as it is now, resized or not.
    pub fn project_menu_scroll_tick(&mut self, now: Instant) -> bool {
        if self.ui.overlays.project_menu.is_none() {
            return false;
        }
        let room = self.project_menu_room();
        let Some(menu) = self.ui.overlays.project_menu.as_mut() else {
            return false;
        };
        menu.set_room(room);
        menu.tick(now)
    }

    /// The project menu as the last frame drew it, while it is open.
    pub(crate) fn project_menu_drawn(&self) -> Option<&chrome::ProjectMenuLayout> {
        let drawn = self.chrome.drawn().project_menu.as_ref();
        drawn.filter(|_| self.ui.overlays.project_menu.is_some())
    }

    /// What the project menu shows, while it is open.
    pub fn project_menu_view(&self) -> Option<ProjectMenuView> {
        let menu = self.ui.overlays.project_menu.as_ref()?;
        Some(menu.view(&self.life.running, Instant::now()))
    }

    /// The projects, or which of them run, changed: show them again.
    pub fn refresh_project_menu(&mut self) {
        if self.ui.overlays.project_menu.is_none() {
            return;
        }
        let rows = self
            .project_rows()
            .into_iter()
            .map(|(id, row)| {
                let running = self.life.running.get(&id).copied().or(row.running);
                (id, ProjectRow { running, ..row })
            })
            .collect();
        let taken = self
            .engine
            .projects
            .projects
            .iter()
            .flat_map(|p| p.workspaces.iter().map(|w| w.dir.clone()))
            .collect();
        let recent = self.launcher.recent_dirs.clone();
        let room = self.project_menu_room();
        if let Some(menu) = self.ui.overlays.project_menu.as_mut() {
            menu.set_room(room);
            menu.set_lists(rows, recent, taken);
        }
    }

    /// How high the project menu's list may be.
    fn project_menu_room(&self) -> i32 {
        chrome::project_menu_room(self.output_size())
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ProjectMenuPopup;

impl crate::overlay::Popup for ProjectMenuPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the project menu", crate::Action::Projects, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.project_menu.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.project_menu_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.project_menu_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        let (Some(view), Some(layout)) = (g.project_menu_view(), g.project_menu_drawn()) else {
            return false;
        };
        chrome::project_menu_control(&view, layout, pos)
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.project_menu_hover(pos)
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<Motion>) {
        if let Some(motion) = motion {
            g.project_menu_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.project_menu_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_project_menu(outcome)
        }))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_project_menu(Outcome::Closed);
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        chrome::project_menu_field(&g.project_menu_view()?, g.project_menu_drawn()?, g.scale())
    }

    fn field_mut<'g>(
        &self,
        g: &'g mut crate::Gerdr,
    ) -> Option<&'g mut crate::ui::text_field::TextField> {
        g.ui.overlays.project_menu.as_mut()?.field_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_tables_agree_with_themselves() {
        key_table::check(MENU_KEYS, &[()]);
        key_table::check(RENAME_KEYS, &[()]);
        key_table::check(FORM_KEYS, &[()]);
        key_table::check(SETTINGS_KEYS, &[()]);
    }

    /// A home folder that has a `src` folder in it.
    fn home() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn row(name: &str, current: bool) -> (String, ProjectRow) {
        let row = ProjectRow {
            name: name.into(),
            detail: format!("~/x/{name}"),
            ago: "2h".into(),
            running: None,
            current,
        };
        (name.into(), row)
    }

    /// A menu with `aft` shown and `names` after it, most recent first, and
    /// zoxide knowing a few folders, `~/Sites/blog` taken by a project.
    fn menu(names: &[&str]) -> ProjectMenu {
        let home = home();
        let mut menu = ProjectMenu::new(Some(home.clone()));
        let mut rows = vec![row("aft", true)];
        rows.extend(names.iter().map(|n| row(n, false)));
        let recent = [
            "Sites/blogging",
            "Sites/blog",
            "blob",
            "blot",
            "blow",
            "src",
        ]
        .iter()
        .map(|d| home.join(d))
        .collect();
        menu.set_lists(rows, recent, HashSet::from([home.join("Sites/blog")]));
        menu
    }

    /// How high `n` rows are.
    fn rows(n: i32) -> i32 {
        n * chrome::project_menu_entry_height(false)
    }

    /// Move the list by `motion`, then let it come to rest, a frame at a
    /// time.
    fn settle(m: &mut ProjectMenu, motion: Motion) {
        let mut now = Instant::now();
        m.scroll(motion, now);
        for _ in 0..250 {
            now += std::time::Duration::from_millis(8);
            m.tick(now);
        }
    }

    fn ctrl() -> ModifiersState {
        ModifiersState {
            ctrl: true,
            ..Default::default()
        }
    }

    fn alt() -> ModifiersState {
        ModifiersState {
            alt: true,
            ..Default::default()
        }
    }

    fn press(m: &mut ProjectMenu, sym: Keysym) -> Option<Outcome> {
        m.key(&ModifiersState::default(), sym, sym)
    }

    fn chord(m: &mut ProjectMenu, mods: ModifiersState, sym: Keysym) -> Option<Outcome> {
        m.key(&mods, sym, sym)
    }

    fn type_text(m: &mut ProjectMenu, text: &str) {
        for c in text.chars() {
            let sym = Keysym::from_char(c);
            assert_eq!(m.key(&ModifiersState::default(), sym, sym), None);
        }
    }

    fn view(m: &ProjectMenu) -> ProjectMenuView {
        m.view(&HashMap::new(), Instant::now())
    }

    /// The entries in view, as text: "# Current" for a section.
    fn labels(m: &ProjectMenu) -> Vec<String> {
        view(m)
            .entries
            .into_iter()
            .map(|entry| match entry {
                MenuEntry::Section(label) => format!("# {label}"),
                MenuEntry::Project { row, .. } => row.name,
                MenuEntry::New(label) | MenuEntry::Folder(label) => label,
            })
            .collect()
    }

    /// The selected entry, as text.
    fn selected(m: &ProjectMenu) -> String {
        let i = view(m).selected.expect("an entry is selected");
        labels(m)[i].clone()
    }

    fn form(m: &ProjectMenu) -> FormView {
        view(m).form.expect("the form is shown")
    }

    #[test]
    fn ctrl_u_clears_the_query_and_ctrl_alt_u_shares() {
        let mut m = menu(&["gerdr"]);
        type_text(&mut m, "ger");
        assert_eq!(chord(&mut m, ctrl(), Keysym::u), None);
        assert_eq!(
            labels(&m),
            ["# Current", "aft", "# Recent", "gerdr", "New project…"]
        );
        // With the query empty, it still shares nothing.
        assert_eq!(chord(&mut m, ctrl(), Keysym::u), None);
        let ctrl_alt = ModifiersState {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        let shared = chord(&mut m, ctrl_alt, Keysym::u);
        assert!(matches!(shared, Some(Outcome::Share(_))), "{shared:?}");
    }

    #[test]
    fn entries_come_in_sections_and_filter() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            labels(&m),
            [
                "# Current",
                "aft",
                "# Recent",
                "gerdr",
                "blog",
                "New project…"
            ]
        );
        // Without the shown project, and with zoxide's folders no project has.
        type_text(&mut m, "blo");
        assert_eq!(
            labels(&m),
            [
                "# Recent",
                "blog",
                "New project \"blo\"…",
                "~/Sites/blogging",
                "~/blob",
                "~/blot",
            ]
        );
        m.key(&ctrl(), Keysym::u, Keysym::u);
        type_text(&mut m, "aft");
        assert_eq!(labels(&m), ["# Current", "aft", "New project \"aft\"…"]);
        assert_eq!(selected(&m), "aft");
        type_text(&mut m, "zzz");
        // It says nothing matches, over the row starting one.
        assert_eq!(
            labels(&m),
            ["# No project matches", "New project \"aftzzz\"…"]
        );
        assert_eq!(selected(&m), "New project \"aftzzz\"…");
    }

    #[test]
    fn the_selection_skips_sections() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(selected(&m), "gerdr");
        press(&mut m, Keysym::Up);
        assert_eq!(selected(&m), "aft");
        press(&mut m, Keysym::Up);
        assert_eq!(selected(&m), "aft");
        press(&mut m, Keysym::Down);
        assert_eq!(selected(&m), "gerdr");
        press(&mut m, Keysym::End);
        assert_eq!(selected(&m), "New project…");
        press(&mut m, Keysym::Down);
        assert_eq!(selected(&m), "New project…");
        press(&mut m, Keysym::Home);
        assert_eq!(selected(&m), "aft");
        press(&mut m, Keysym::Page_Down);
        assert_eq!(selected(&m), "New project…");
    }

    #[test]
    fn the_list_scrolls_with_the_selection_and_shows_its_section() {
        let mut m = menu(&["gerdr", "blog"]);
        m.set_room(rows(3));
        let key = |m: &mut ProjectMenu, sym| m.key(&ModifiersState::default(), sym, sym);
        key(&mut m, Keysym::End);
        assert_eq!(labels(&m), ["gerdr", "blog", "New project…"]);
        key(&mut m, Keysym::Up);
        key(&mut m, Keysym::Up);
        // The label over it too; the row under them shown in part.
        assert_eq!(labels(&m), ["# Recent", "gerdr", "blog", "New project…"]);
        assert_eq!(view(&m).selected, Some(1));
    }

    #[test]
    fn the_wheel_scrolls_and_keeps_the_selection_in_view() {
        let names: Vec<String> = (0..8).map(|i| format!("p{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut m = menu(&refs);
        m.set_room(rows(4));
        assert_eq!(selected(&m), "p0");
        settle(&mut m, Motion::Notches(4.0));
        assert_eq!(labels(&m), ["p1", "p2", "p3", "p4"]);
        assert_eq!(selected(&m), "p1");
        settle(&mut m, Motion::Notches(100.0));
        assert_eq!(labels(&m), ["p5", "p6", "p7", "New project…"]);
        assert_eq!(selected(&m), "p5");
        settle(&mut m, Motion::Notches(-100.0));
        assert_eq!(labels(&m)[0], "# Current");
        assert_eq!(selected(&m), "p0");
        // Nothing on the list is under the pointer while it moves.
        m.set_hover(Some(MenuHit::Entry(1)), Instant::now());
        m.scroll(Motion::Notches(1.0), Instant::now());
        assert_eq!(view(&m).hover, None);
    }

    #[test]
    fn a_touchpad_scrolls_by_parts_of_a_row() {
        let names: Vec<String> = (0..8).map(|i| format!("p{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut m = menu(&refs);
        m.set_room(rows(4));
        let now = Instant::now();
        // Half the first entry, a section's label.
        m.scroll(Motion::Finger { px: 11.0, time: 0 }, now);
        assert_eq!(view(&m).part, 11.0);
        // The entries shown in part under the list too.
        assert_eq!(
            labels(&m),
            ["# Current", "aft", "# Recent", "p0", "p1", "p2"]
        );
        assert_eq!(selected(&m), "p0");
        // Pulled down past the start, the entries come down, and go back
        // once let go.
        m.scroll(Motion::Finger { px: -50.0, time: 8 }, now);
        assert!(view(&m).part < 0.0);
        settle(&mut m, Motion::Lift { time: 16 });
        assert_eq!(view(&m).part, 0.0);
        // A key moving the list drops the part.
        m.scroll(
            Motion::Finger {
                px: 20.0,
                time: 3000,
            },
            now,
        );
        assert_eq!(view(&m).part, 20.0);
        press(&mut m, Keysym::End);
        assert_eq!(view(&m).part, 0.0);
    }

    #[test]
    fn alt_digits_open_recent_projects() {
        let mut m = menu(&["gerdr", "blog"]);
        let digits: Vec<Option<u8>> = view(&m)
            .entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Project { digit, .. } => Some(*digit),
                _ => None,
            })
            .collect();
        assert_eq!(digits, [None, Some(1), Some(2)]);
        assert_eq!(
            chord(&mut m, alt(), Keysym::_2),
            Some(Outcome::Switch("blog".into()))
        );
        assert_eq!(
            chord(&mut m, alt(), Keysym::_1),
            Some(Outcome::Switch("gerdr".into()))
        );
        assert_eq!(chord(&mut m, alt(), Keysym::_3), None);
        // Alt doesn't type.
        assert_eq!(chord(&mut m, alt(), Keysym::a), None);
        assert_eq!(m.query, "");
    }

    #[test]
    fn enter_opens_each_kind_of_entry() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Switch("gerdr".into()))
        );
        press(&mut m, Keysym::Home);
        assert_eq!(press(&mut m, Keysym::Return), Some(Outcome::Closed));
        press(&mut m, Keysym::End);
        assert_eq!(press(&mut m, Keysym::Return), None);
        let f = form(&m);
        assert_eq!((f.name.as_str(), f.focus), ("", FormField::Name));
        press(&mut m, Keysym::Escape);
        type_text(&mut m, "blo");
        press(&mut m, Keysym::End);
        assert_eq!(selected(&m), "~/blot");
        assert_eq!(press(&mut m, Keysym::Return), None);
        let f = form(&m);
        assert_eq!(
            (f.name.as_str(), f.folder.as_str(), f.focus),
            ("blot", "~/blot", FormField::Folder)
        );
        assert!(f.suggestions.is_empty());
        assert_eq!(view(&m).hints[0], ("Tab".into(), "next".into()));
    }

    #[test]
    fn ctrl_n_names_the_project_as_typed() {
        let mut m = menu(&["gerdr"]);
        type_text(&mut m, " blo ");
        assert_eq!(chord(&mut m, ctrl(), Keysym::n), None);
        assert_eq!(form(&m).name, "blo");
        // A name from the query doesn't follow the folder.
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/src");
        assert_eq!(form(&m).name, "blo");
    }

    #[test]
    fn shift_f2_changes_the_id_refusing_a_bad_or_taken_one() {
        let mut m = menu(&["gerdr", "blog"]);
        let shift = ModifiersState {
            shift: true,
            ..ModifiersState::default()
        };
        let field = |m: &ProjectMenu| {
            view(m).entries.iter().find_map(|e| match e {
                MenuEntry::Project { renaming, .. } => renaming.clone(),
                _ => None,
            })
        };
        let clear = |m: &mut ProjectMenu| {
            for _ in 0..20 {
                press(m, Keysym::BackSpace);
            }
        };
        assert_eq!(chord(&mut m, shift, Keysym::F2), None);
        assert_eq!(field(&m).as_deref(), Some("gerdr"));
        assert_eq!(view(&m).hints[0], ("Enter".into(), "change id".into()));
        // The same id: nothing to do.
        assert_eq!(press(&mut m, Keysym::Return), None);
        assert_eq!(field(&m), None);
        chord(&mut m, shift, Keysym::F2);
        type_text(&mut m, "Gerdr app");
        assert!(matches!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Notice(_))
        ));
        // The field stays open to pick another.
        clear(&mut m);
        type_text(&mut m, "blog");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Notice("Another project has the id blog".into()))
        );
        clear(&mut m);
        type_text(&mut m, "gerdr-app");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::ChangeId("gerdr".into(), "gerdr-app".into()))
        );
        assert_eq!(field(&m), None);
        // F2 alone still renames.
        press(&mut m, Keysym::F2);
        assert_eq!(view(&m).hints[0], ("Enter".into(), "save".into()));
    }

    #[test]
    fn renaming_saves_cancels_and_ignores_an_empty_name() {
        let mut m = menu(&["gerdr", "blog"]);
        press(&mut m, Keysym::F2);
        let renaming = |m: &ProjectMenu| {
            view(m).entries.iter().find_map(|e| match e {
                MenuEntry::Project { renaming, .. } => renaming.clone(),
                _ => None,
            })
        };
        assert_eq!(renaming(&m).as_deref(), Some("gerdr"));
        assert_eq!(view(&m).hints[0], ("Enter".into(), "save".into()));
        // The old name is selected: typing replaces it.
        type_text(&mut m, "x");
        type_text(&mut m, " y");
        assert_eq!(renaming(&m).as_deref(), Some("x y"));
        // Arrows don't move the selection meanwhile.
        press(&mut m, Keysym::Down);
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Rename("gerdr".into(), "x y".into()))
        );
        assert_eq!(renaming(&m), None);

        press(&mut m, Keysym::F2);
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert_eq!(renaming(&m), None);
        // Esc took back the renaming only.
        assert_eq!(press(&mut m, Keysym::Escape), Some(Outcome::Closed));

        press(&mut m, Keysym::F2);
        press(&mut m, Keysym::Right);
        press(&mut m, Keysym::BackSpace);
        assert_eq!(renaming(&m).as_deref(), Some("gerd"));
        chord(&mut m, ctrl(), Keysym::u);
        type_text(&mut m, "  ");
        assert_eq!(press(&mut m, Keysym::Return), None);
        assert_eq!(renaming(&m), None);
        // The shown project can be renamed too.
        press(&mut m, Keysym::Home);
        press(&mut m, Keysym::F2);
        type_text(&mut m, "aft2");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Rename("aft".into(), "aft2".into()))
        );
    }

    #[test]
    fn the_query_takes_editing_keys_and_leaves_the_rest_to_the_list() {
        let mut m = menu(&["gerdr", "blog"]);
        type_text(&mut m, "gx");
        press(&mut m, Keysym::Left);
        // With text after the caret, Delete edits the query.
        assert_eq!(press(&mut m, Keysym::Delete), None);
        assert_eq!((view(&m).query.as_str(), view(&m).query.caret), ("g", 1));
        assert_eq!(selected(&m), "gerdr");
        // Without, it is the selected project's.
        press(&mut m, Keysym::Delete);
        let confirming = view(&m)
            .entries
            .iter()
            .any(|e| matches!(e, MenuEntry::Project { confirm_forget, .. } if *confirm_forget));
        assert!(confirming);
        // So is End with the caret at the end, and Home at the start.
        press(&mut m, Keysym::End);
        let last = selected(&m);
        assert_ne!(last, "gerdr");
        press(&mut m, Keysym::Home);
        assert_eq!(view(&m).query.caret, 0);
        assert_eq!(selected(&m), last);
        press(&mut m, Keysym::Home);
        assert_eq!(selected(&m), "gerdr");
    }

    #[test]
    fn delete_twice_forgets_and_another_key_takes_it_back() {
        let mut m = menu(&["gerdr", "blog"]);
        press(&mut m, Keysym::Down);
        assert_eq!(press(&mut m, Keysym::Delete), None);
        let confirm = |m: &ProjectMenu| {
            view(m).entries.iter().position(
                |e| matches!(e, MenuEntry::Project { confirm_forget, .. } if *confirm_forget),
            )
        };
        assert_eq!(confirm(&m), Some(4));
        // A modifier on its own doesn't count.
        press(&mut m, Keysym::Shift_L);
        assert_eq!(
            press(&mut m, Keysym::Delete),
            Some(Outcome::Forget("blog".into()))
        );
        press(&mut m, Keysym::Delete);
        press(&mut m, Keysym::Up);
        assert_eq!(confirm(&m), None);
        assert_eq!(press(&mut m, Keysym::Delete), None);
        assert_eq!(confirm(&m), Some(3));
        // Not the shown project.
        press(&mut m, Keysym::Home);
        assert_eq!(press(&mut m, Keysym::Delete), None);
        assert_eq!(press(&mut m, Keysym::Delete), None);
        assert_eq!(confirm(&m), None);
    }

    #[test]
    fn ctrl_r_refreshes_and_esc_says_what_it_does() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(chord(&mut m, ctrl(), Keysym::r), Some(Outcome::Refresh));
        let esc = |m: &ProjectMenu| view(m).hints.last().cloned().map(|(_, what)| what);
        assert_eq!(esc(&m).as_deref(), Some("close"));
        type_text(&mut m, "bl");
        assert_eq!(esc(&m).as_deref(), Some("clear"));
        press(&mut m, Keysym::Escape);
        assert_eq!(esc(&m).as_deref(), Some("close"));
        press(&mut m, Keysym::Down);
        press(&mut m, Keysym::Delete);
        assert_eq!(esc(&m).as_deref(), Some("cancel"));
        // Ctrl+N makes, it never moves the selection.
        let before = selected(&m);
        chord(&mut m, ctrl(), Keysym::p);
        assert_eq!(selected(&m), before);
        chord(&mut m, ctrl(), Keysym::j);
        assert_ne!(selected(&m), before);
        chord(&mut m, ctrl(), Keysym::k);
        assert_eq!(selected(&m), before);
    }

    #[test]
    fn stop_is_only_for_other_projects_that_may_run() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::q),
            Some(Outcome::Stop("gerdr".into()))
        );
        press(&mut m, Keysym::Home);
        assert_eq!(chord(&mut m, ctrl(), Keysym::q), None);
        let mut rows = vec![row("aft", true), row("gerdr", false), row("blog", false)];
        rows[2].1.running = Some(false);
        m.set_lists(rows, Vec::new(), HashSet::new());
        press(&mut m, Keysym::End);
        press(&mut m, Keysym::Up);
        assert_eq!(selected(&m), "blog");
        assert_eq!(chord(&mut m, ctrl(), Keysym::q), None);
    }

    #[test]
    fn ctrl_o_opens_a_projects_file() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::o),
            Some(Outcome::ProjectFile("gerdr".into()))
        );
        // The current project's too; not on the other entries.
        press(&mut m, Keysym::Home);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::o),
            Some(Outcome::ProjectFile("aft".into()))
        );
        press(&mut m, Keysym::End);
        assert_eq!(chord(&mut m, ctrl(), Keysym::o), None);
        // In the form it still browses.
        chord(&mut m, ctrl(), Keysym::n);
        assert!(matches!(
            chord(&mut m, ctrl(), Keysym::o),
            Some(Outcome::Browse(_))
        ));
    }

    #[test]
    fn ctrl_e_edits_a_projects_commands() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::e),
            Some(Outcome::Settings("gerdr".into()))
        );
        // The current project's too, and the button does the same.
        press(&mut m, Keysym::Home);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::e),
            Some(Outcome::Settings("aft".into()))
        );
        assert_eq!(
            m.click(MenuHit::Button(4, RowButton::Settings)),
            Some(Outcome::Settings("blog".into()))
        );

        m.open_settings("gerdr", "make up", "", Path::new("/work/gerdr"));
        let settings = |m: &ProjectMenu| view(m).settings.unwrap();
        let shown = settings(&m);
        assert_eq!(
            (
                shown.name.as_str(),
                shown.before.as_str(),
                shown.dir.as_str()
            ),
            ("gerdr", "make up", "/work/gerdr")
        );
        assert_eq!(shown.focus, SettingsField::Before);
        type_text(&mut m, " -d");
        press(&mut m, Keysym::Tab);
        assert_eq!(settings(&m).focus, SettingsField::After);
        type_text(&mut m, " make down ");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::SaveSettings {
                id: "gerdr".into(),
                before: "make up -d".into(),
                after: "make down".into(),
                run: false,
            })
        );
        // Back to the list.
        assert!(view(&m).settings.is_none());
        assert_eq!(selected(&m), "blog");
    }

    #[test]
    fn run_now_saves_and_runs_and_cancel_keeps_nothing() {
        let mut m = menu(&["gerdr"]);
        m.open_settings("gerdr", "", "", Path::new("/w"));
        type_text(&mut m, "./up.sh");
        assert_eq!(
            m.click(MenuHit::Setting(SettingsField::Run)),
            Some(Outcome::SaveSettings {
                id: "gerdr".into(),
                before: "./up.sh".into(),
                after: String::new(),
                run: true,
            })
        );
        m.open_settings("gerdr", "", "", Path::new("/w"));
        type_text(&mut m, "x");
        // Back past Save and Run now to Cancel.
        for _ in 0..3 {
            press(&mut m, Keysym::ISO_Left_Tab);
        }
        assert_eq!(press(&mut m, Keysym::Return), None);
        assert!(view(&m).settings.is_none());
        m.open_settings("gerdr", "", "", Path::new("/w"));
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert!(view(&m).settings.is_none());
        // Esc again closes the menu.
        assert_eq!(press(&mut m, Keysym::Escape), Some(Outcome::Closed));
    }

    #[test]
    fn escape_backs_out_of_the_list_a_step_at_a_time() {
        let mut m = menu(&["gerdr"]);
        type_text(&mut m, "ge");
        press(&mut m, Keysym::Delete);
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert_eq!((m.confirm_forget.as_deref(), &*m.query), (None, "ge"));
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert_eq!(m.query, "");
        assert_eq!(press(&mut m, Keysym::Escape), Some(Outcome::Closed));
    }

    #[test]
    fn escape_backs_out_of_the_form_a_step_at_a_time() {
        let mut m = menu(&["gerdr"]);
        type_text(&mut m, "x");
        chord(&mut m, ctrl(), Keysym::n);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "sr");
        assert!(form(&m).suggestions.contains(&"~/src".to_string()));
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert!(form(&m).suggestions.is_empty());
        assert_eq!(press(&mut m, Keysym::Escape), None);
        assert_eq!(view(&m).form, None);
        assert_eq!(m.query, "x");
    }

    #[test]
    fn tab_goes_round_the_form_skipping_the_kind_without_a_folder() {
        use FormField::*;
        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        let mut order = vec![form(&m).focus];
        for _ in 0..5 {
            press(&mut m, Keysym::Tab);
            order.push(form(&m).focus);
        }
        assert_eq!(order, [Name, Folder, Browse, Cancel, Create, Name]);
        press(&mut m, Keysym::ISO_Left_Tab);
        assert_eq!(form(&m).focus, Create);
        // Shift+Tab, as the key's own symbol gives it.
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        m.key(&shift, Keysym::Tab, Keysym::ISO_Left_Tab);
        assert_eq!(form(&m).focus, Cancel);
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/src");
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Tab);
        assert_eq!(form(&m).focus, Kind);
        press(&mut m, Keysym::Right);
        assert_eq!(form(&m).kind, WorkspaceKind::Terminal);
        press(&mut m, Keysym::space);
        assert_eq!(form(&m).kind, WorkspaceKind::Project);
        press(&mut m, Keysym::Tab);
        assert_eq!(form(&m).focus, Cancel);
        assert_eq!(press(&mut m, Keysym::Return), None);
        assert_eq!(view(&m).form, None);
    }

    #[test]
    fn the_name_follows_the_folder_until_typed() {
        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/Sites/blog");
        assert_eq!(form(&m).name, "blog");
        m.browsed(&home().join("Work/aft"));
        assert_eq!(
            (form(&m).name.as_str(), form(&m).folder.as_str()),
            ("aft", "~/Work/aft")
        );
        press(&mut m, Keysym::ISO_Left_Tab);
        type_text(&mut m, "2");
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::BackSpace);
        assert_eq!(
            (form(&m).name.as_str(), form(&m).folder.as_str()),
            ("aft2", "~/Work/af")
        );
        // Cleared, it follows again.
        press(&mut m, Keysym::ISO_Left_Tab);
        chord(&mut m, ctrl(), Keysym::u);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "t");
        assert_eq!(form(&m).name, "aft");
    }

    #[test]
    fn a_suggestion_is_taken_by_enter_or_click() {
        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "sr");
        assert_eq!(form(&m).suggestions, ["~/src"]);
        assert_eq!(form(&m).suggestion, None);
        press(&mut m, Keysym::Down);
        press(&mut m, Keysym::Down);
        assert_eq!(form(&m).suggestion, Some(0));
        assert_eq!(press(&mut m, Keysym::Return), None);
        let f = form(&m);
        assert_eq!(
            (f.folder.as_str(), f.name.as_str(), f.suggestions.len()),
            ("~/src", "src", 0)
        );
        // At most five, best first.
        chord(&mut m, ctrl(), Keysym::u);
        type_text(&mut m, "~/b");
        assert_eq!(form(&m).suggestions.len(), 5);
        assert_eq!(form(&m).suggestions[0], "~/blob");
        assert_eq!(m.click(MenuHit::Suggestion(1)), None);
        assert_eq!(form(&m).folder, "~/blot");
        assert!(form(&m).suggestions.is_empty());
    }

    #[test]
    fn each_validation_error_shows() {
        let mut m = menu(&["gerdr"]);
        chord(&mut m, ctrl(), Keysym::n);
        assert_eq!(press(&mut m, Keysym::Return), None);
        // The text goes under the field at fault, which takes the keyboard.
        let error = |m: &ProjectMenu| form(m).error;
        assert_eq!(
            error(&m),
            Some((FormField::Name, "Give the project a name.".into()))
        );
        type_text(&mut m, "GERDR ");
        assert_eq!(error(&m), None);
        assert_eq!(press(&mut m, Keysym::Return), None);
        assert_eq!(
            error(&m),
            Some((FormField::Name, "A project named GERDR exists.".into()))
        );
        chord(&mut m, ctrl(), Keysym::u);
        type_text(&mut m, "new");
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/nope");
        assert_eq!(press(&mut m, Keysym::Return), None);
        let f = form(&m);
        assert_eq!(
            f.error,
            Some((FormField::Folder, "No folder at ~/nope.".into()))
        );
        assert_eq!(f.focus, FormField::Folder);
        // Typing in the folder takes the line away; the name stays.
        type_text(&mut m, "x");
        assert_eq!(error(&m), None);
        assert_eq!(form(&m).name, "new");
    }

    #[test]
    fn matched_characters_reach_the_entries_and_the_hover_fades_in() {
        let mut m = menu(&["gerdr", "blog"]);
        type_text(&mut m, "blo");
        let hits: Vec<Vec<usize>> = view(&m)
            .entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Project { hits, .. } => Some(hits.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(hits, vec![vec![0, 1, 2]]);
        let start = Instant::now();
        m.set_hover(Some(MenuHit::Entry(1)), start);
        let at = |m: &ProjectMenu, now| {
            let v = m.view(&HashMap::new(), now);
            (v.hover, v.hover_alpha)
        };
        assert_eq!(at(&m, start), (Some(MenuHit::Entry(1)), 0));
        assert_eq!(
            at(&m, start + crate::ui::anim::FAST),
            (Some(MenuHit::Entry(1)), 16)
        );
        m.set_hover(None, start);
        assert_eq!(at(&m, start), (None, 0));
        // Folders and the settings' folder show squeezed.
        let long = home().join("a/very/long/way/down/into/the/folders/of/this/home/x");
        m.set_lists(vec![row("aft", true)], vec![long.clone()], HashSet::new());
        chord(&mut m, ctrl(), Keysym::u);
        type_text(&mut m, "x");
        let folder = view(&m).entries.into_iter().find_map(|e| match e {
            MenuEntry::Folder(f) => Some(f),
            _ => None,
        });
        let squeezed = "~/…/down/into/the/folders/of/this/home/x";
        assert_eq!(folder.as_deref(), Some(squeezed));
        m.open_settings("aft", "", "", &long);
        assert_eq!(view(&m).settings.unwrap().dir, squeezed);
    }

    #[test]
    fn create_with_and_without_a_folder() {
        let mut m = menu(&["gerdr"]);
        chord(&mut m, ctrl(), Keysym::n);
        type_text(&mut m, " new ");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Create {
                name: "new".into(),
                folder: None,
                kind: WorkspaceKind::Project,
            })
        );
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/src");
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Left);
        let create = Some(Outcome::Create {
            name: "new".into(),
            folder: Some(home().join("src")),
            kind: WorkspaceKind::Terminal,
        });
        assert_eq!(press(&mut m, Keysym::Return), create);
        assert_eq!(m.click(MenuHit::Field(FormField::Create)), create);
    }

    #[test]
    fn a_repository_in_the_folder_field_is_cloned() {
        let h = home();
        let gh = |r: &str| Some((format!("git@github.com:{r}.git"), r[2..].to_owned()));
        assert_eq!(repo_url("o/app", Some(&h)), gh("o/app"));
        assert_eq!(
            repo_url("https://github.com/o/app.git/", Some(&h)),
            Some(("https://github.com/o/app.git/".into(), "app".into()))
        );
        assert_eq!(
            repo_url("git@host:team/dev-setup", None),
            Some(("git@host:team/dev-setup".into(), "dev-setup".into()))
        );
        // A folder under the home, or a path, is no repository.
        assert_eq!(repo_url("src/x", Some(&h)), None);
        assert_eq!(repo_url("~/a/b", Some(&h)), None);
        assert_eq!(repo_url("../a", Some(&h)), None);

        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "o/app");
        let f = form(&m);
        assert_eq!(f.name.text, "app");
        assert_eq!(f.into.map(|l| l.text).as_deref(), Some("~"));
        // Tab goes past Browse to where it is cloned, not what it opens as.
        press(&mut m, Keysym::Tab);
        press(&mut m, Keysym::Tab);
        assert_eq!(form(&m).focus, FormField::Into);
        let clone = Some(Outcome::Clone {
            name: "app".into(),
            url: "git@github.com:o/app.git".into(),
            folder: h.join("app"),
        });
        assert_eq!(press(&mut m, Keysym::Return), clone);
        // A folder there already, not that repository's clone, is in the way.
        m.form.as_mut().unwrap().into.set("~/src/..");
        m.form.as_mut().unwrap().folder.set("git@h:o/docs.git");
        m.form.as_mut().unwrap().folder_changed(Some(&h));
        assert_eq!(press(&mut m, Keysym::Return), None);
        let error = form(&m).error.map(|(f, e)| (f, e));
        assert_eq!(
            error,
            Some((FormField::Into, "~/src/../docs is there already.".into()))
        );
        // Pasted in the query, it opens the form filled.
        let mut m = menu(&[]);
        type_text(&mut m, "o/app");
        m.open_form();
        assert_eq!(form(&m).folder.text, "o/app");
        assert_eq!(form(&m).name.text, "app");
    }

    #[test]
    fn browse_starts_in_the_folder_typed() {
        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        assert_eq!(
            chord(&mut m, ctrl(), Keysym::o),
            Some(Outcome::Browse(None))
        );
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/src");
        let browse = Some(Outcome::Browse(Some(home().join("src"))));
        assert_eq!(chord(&mut m, ctrl(), Keysym::o), browse);
        press(&mut m, Keysym::Tab);
        assert_eq!(form(&m).focus, FormField::Browse);
        assert_eq!(press(&mut m, Keysym::Return), browse);
        assert_eq!(m.click(MenuHit::Field(FormField::Browse)), browse);
    }

    #[test]
    fn clicks_open_rename_stop_and_forget() {
        let mut m = menu(&["gerdr", "blog"]);
        assert_eq!(
            m.click(MenuHit::Entry(4)),
            Some(Outcome::Switch("blog".into()))
        );
        assert_eq!(m.click(MenuHit::Entry(0)), None);
        assert_eq!(m.click(MenuHit::Button(3, RowButton::Forget)), None);
        assert_eq!(m.confirm_forget.as_deref(), Some("gerdr"));
        assert_eq!(
            m.click(MenuHit::Button(3, RowButton::Forget)),
            Some(Outcome::Forget("gerdr".into()))
        );
        // A click elsewhere takes back the first.
        m.click(MenuHit::Button(3, RowButton::Forget));
        m.click(MenuHit::Panel);
        assert_eq!(m.click(MenuHit::Button(3, RowButton::Forget)), None);
        assert_eq!(
            m.click(MenuHit::Button(4, RowButton::Stop)),
            Some(Outcome::Stop("blog".into()))
        );
        assert_eq!(
            m.click(MenuHit::Button(4, RowButton::ProjectFile)),
            Some(Outcome::ProjectFile("blog".into()))
        );
        m.click(MenuHit::Button(1, RowButton::Rename));
        assert_eq!(m.renaming.as_ref().map(|r| r.id.as_str()), Some("aft"));
        // Clicking in the name keeps it; elsewhere ends it.
        m.click(MenuHit::Entry(1));
        assert!(m.renaming.is_some());
        m.click(MenuHit::Query);
        assert!(m.renaming.is_none());
        assert_eq!(m.click(MenuHit::Entry(5)), None);
        assert!(m.form.is_some());
        m.click(MenuHit::Field(FormField::Cancel));
        assert!(m.form.is_none());
    }

    #[test]
    fn refreshing_keeps_the_selection_on_its_project() {
        let mut m = menu(&["gerdr", "blog", "notes"]);
        press(&mut m, Keysym::Down);
        assert_eq!(selected(&m), "blog");
        let mut rows = vec![row("aft", true), row("blog", false), row("gerdr", false)];
        rows[1].1.running = Some(true);
        m.set_lists(rows.clone(), Vec::new(), HashSet::new());
        assert_eq!(selected(&m), "blog");
        // Forgotten, the entry in its place is selected.
        rows.remove(1);
        m.set_lists(rows, Vec::new(), HashSet::new());
        assert_eq!(selected(&m), "gerdr");
        // The running status shows from gerdr's.
        let running = HashMap::from([("gerdr".to_string(), false)]);
        let dots: Vec<Option<bool>> = m
            .view(&running, Instant::now())
            .entries
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Project { row, .. } => Some(row.running),
                _ => None,
            })
            .collect();
        assert_eq!(dots, [None, Some(false)]);
    }

    #[test]
    fn ctrl_keys_edit_the_query_and_dont_type() {
        let mut m = menu(&["gerdr"]);
        type_text(&mut m, "foo bar");
        chord(&mut m, ctrl(), Keysym::w);
        assert_eq!(m.query, "foo ");
        chord(&mut m, ctrl(), Keysym::x);
        assert_eq!(m.query, "foo ");
        press(&mut m, Keysym::BackSpace);
        assert_eq!(m.query, "foo");
        let logo = ModifiersState {
            logo: true,
            ..Default::default()
        };
        chord(&mut m, logo, Keysym::a);
        assert_eq!(m.query, "foo");
    }

    #[test]
    fn folders_expand_from_home() {
        let home = home();
        assert_eq!(expand("  ", Some(&home)), None);
        assert_eq!(expand("~", Some(&home)), Some(home.clone()));
        assert_eq!(expand("~/src", Some(&home)), Some(home.join("src")));
        assert_eq!(expand("src", Some(&home)), Some(home.join("src")));
        assert_eq!(expand("/tmp", Some(&home)), Some(PathBuf::from("/tmp")));
        assert_eq!(basename("~/Sites/blog/", Some(&home)), "blog");
    }

    #[test]
    fn renaming_to_a_name_in_use_keeps_the_field_open() {
        let mut m = menu(&["gerdr", "blog"]);
        press(&mut m, Keysym::F2);
        type_text(&mut m, "BLOG");
        assert_eq!(
            press(&mut m, Keysym::Return),
            Some(Outcome::Notice("A project named BLOG exists.".into()))
        );
        let renaming = view(&m).entries.iter().find_map(|e| match e {
            MenuEntry::Project { renaming, .. } => renaming.clone(),
            _ => None,
        });
        assert_eq!(renaming.as_deref(), Some("BLOG"));
    }

    #[test]
    fn a_refresh_keeps_the_suggestion_moved_to() {
        let mut m = menu(&[]);
        chord(&mut m, ctrl(), Keysym::n);
        press(&mut m, Keysym::Tab);
        type_text(&mut m, "~/b");
        press(&mut m, Keysym::Down);
        press(&mut m, Keysym::Down);
        let chosen = form(&m).suggestions[1].clone();
        let (projects, recent, taken) = (m.projects.clone(), m.recent.clone(), m.taken.clone());
        m.set_lists(projects, recent, taken);
        let f = form(&m);
        assert_eq!(f.suggestion.map(|s| f.suggestions[s].clone()), Some(chosen));
    }
}
