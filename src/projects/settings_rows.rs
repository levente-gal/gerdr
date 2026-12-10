//! What the project settings panel lists (see `settings_panel`): each
//! section's rows, what the menu of a row offers, what a row's field holds
//! and what is typed there comes to, and how one setting is changed and
//! put back. Plain data in and out; the panel carries it out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{
    feature::{ShipMode, Stage, layout, skills, verify},
    features::stages::agents::{agent_stages, project_agent, unset_agent},
    inbox::issues::TicketRepo,
    machines::load::LEAST_BUSY,
    projects::shared_sync::{Mark, SharedMark},
    sys::paths::tilde,
    ui::menu::{MenuAction, MenuItem},
};

use super::{Project, Retro, Workflow};

/// The panel's sections, a tab each.
pub(super) const SECTIONS: [&str; 5] = ["Agents", "Repos", "Flow", "Sandbox", "Project"];
pub(super) const AGENTS: usize = 0;
pub(super) const REPOS: usize = 1;
const FLOW: usize = 2;
const SANDBOX: usize = 3;

/// The most branches a repository's menu lists.
const BRANCHES: usize = 10;

type Folders = BTreeMap<String, BTreeMap<String, String>>;

/// One of a project's settings, with what it is set to: none puts it back
/// to what it is with nothing set.
// shortcut: the lists (variables, tickets, folders) are set whole, so an old
// toast's Undo takes back what changed in the list since; set by entry if
// that ever bites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// The agent a stage starts, by the picker's name.
    Agent(Stage, Option<String>),
    /// The skills its agent is told to use: an empty list for none.
    Skills(Stage, Option<Vec<String>>),
    /// The machine it runs on, by its name in `[machines]` or `least busy`.
    Machine(Stage, Option<String>),
    /// The branch features start from in a repository.
    Base(String, Option<String>),
    /// Whether features leave a repository out.
    Ignored(String, bool),
    Ship(Option<ShipMode>),
    Retro(Retro),
    SameReviewer(bool),
    Timeout(Option<u64>),
    Page(Option<String>),
    Env(BTreeMap<String, String>),
    Before(String),
    After(String),
    Tickets(Vec<TicketRepo>),
    Folders(Folders),
}

/// A change to one of a project's settings: a pick in the panel's menu, a
/// field's text, a toast's Undo, or a stage page's "Use … in every feature".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub project: String,
    pub to: Setting,
    /// Whether the menu it was picked from opens again after: a skill is
    /// one of several ticked.
    pub reopen: bool,
}

/// What a row of the panel is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Stage(Stage),
    /// A repository, by its folder's name.
    Repo(String),
    Ship,
    Retro,
    SameReviewer,
    Timeout,
    Page,
    /// A variable of the sandbox; none for the row adding one.
    Env(Option<String>),
    Before,
    After,
    /// A ticket repository, as written; none for the row adding one.
    Ticket(Option<String>),
    /// A folder of this machine's on machine `.0`; none for the row adding
    /// one there.
    Folder(String, Option<String>),
}

impl Item {
    /// The keys of the shared file's items it shows (see `shared_sync`);
    /// none for what is the user's own.
    fn shared(&self) -> &'static [&'static str] {
        match self {
            Item::Repo(_) => &["workflow.base", "workflow.ignore"],
            Item::Ship => &["workflow.ship"],
            Item::Retro => &["workflow.retro"],
            Item::Timeout => &["workflow.verify_timeout"],
            Item::Page => &["workflow.sandbox_url"],
            Item::Before => &["before_start"],
            Item::After => &["after_stop"],
            Item::Ticket(_) => &["tickets"],
            Item::Stage(_) | Item::SameReviewer | Item::Env(_) | Item::Folder(..) => &[],
        }
    }

    /// Whether it is a row adding to a list, so nothing of it is set.
    fn adds(&self) -> bool {
        matches!(
            self,
            Item::Env(None) | Item::Ticket(None) | Item::Folder(_, None)
        )
    }

    /// What its empty field says.
    pub(super) fn placeholder(&self) -> &'static str {
        match self {
            Item::Repo(_) => "a branch; empty for its default one",
            Item::Timeout => "seconds",
            Item::Page => "e.g. http://localhost:3000",
            Item::Env(_) => "NAME=value",
            Item::Before => "e.g. docker compose up -d",
            Item::After => "e.g. docker compose down",
            Item::Ticket(_) => "owner/repo, or owner/repo #3 for its project 3",
            Item::Folder(_, None) => "folder here = folder there",
            Item::Folder(..) => "its folder there",
            _ => "",
        }
    }
}

/// What `setting` is in `project` now.
pub(super) fn current(project: &Project, setting: &Setting) -> Setting {
    let w = &project.workflow;
    match setting {
        Setting::Agent(s, _) => Setting::Agent(*s, w.agents.get(s).cloned()),
        Setting::Skills(s, _) => Setting::Skills(*s, w.skills.get(s).cloned()),
        Setting::Machine(s, _) => Setting::Machine(*s, w.machines.get(s).cloned()),
        Setting::Base(r, _) => Setting::Base(r.clone(), w.base.get(r).cloned()),
        Setting::Ignored(r, _) => Setting::Ignored(r.clone(), w.ignore.contains(r)),
        Setting::Ship(_) => Setting::Ship(w.ship),
        Setting::Retro(_) => Setting::Retro(w.retro),
        Setting::SameReviewer(_) => Setting::SameReviewer(w.allow_same_reviewer),
        Setting::Timeout(_) => Setting::Timeout(w.verify_timeout),
        Setting::Page(_) => Setting::Page(w.sandbox_url.clone()),
        Setting::Env(_) => Setting::Env(w.sandbox_env.clone()),
        Setting::Before(_) => Setting::Before(project.before_start.clone()),
        Setting::After(_) => Setting::After(project.after_stop.clone()),
        Setting::Tickets(_) => Setting::Tickets(project.tickets.clone()),
        Setting::Folders(_) => Setting::Folders(w.machine_folders.clone()),
    }
}

/// Put `to` in `project`.
pub(super) fn put(project: &mut Project, to: Setting) {
    fn set<K: Ord, V>(map: &mut BTreeMap<K, V>, key: K, value: Option<V>) {
        match value {
            Some(value) => map.insert(key, value),
            None => map.remove(&key),
        };
    }
    let w = &mut project.workflow;
    match to {
        Setting::Agent(s, v) => set(&mut w.agents, s, v),
        Setting::Skills(s, v) => set(&mut w.skills, s, v),
        Setting::Machine(s, v) => set(&mut w.machines, s, v),
        Setting::Base(r, v) => set(&mut w.base, r, v),
        Setting::Ignored(r, true) => w.ignore.push(r),
        Setting::Ignored(r, false) => w.ignore.retain(|name| *name != r),
        Setting::Ship(v) => w.ship = v,
        Setting::Retro(v) => w.retro = v,
        Setting::SameReviewer(v) => w.allow_same_reviewer = v,
        Setting::Timeout(v) => w.verify_timeout = v,
        Setting::Page(v) => w.sandbox_url = v,
        Setting::Env(v) => w.sandbox_env = v,
        Setting::Before(v) => project.before_start = v,
        Setting::After(v) => project.after_stop = v,
        Setting::Tickets(v) => project.tickets = v,
        Setting::Folders(v) => w.machine_folders = v,
    }
}

/// What the toast says a change came to.
pub(super) fn told(to: &Setting) -> String {
    match to {
        Setting::Agent(s, Some(name)) => format!("{} starts {name}", s.label()),
        Setting::Agent(s, None) => format!("{} starts the default agent", s.label()),
        Setting::Skills(s, None) => format!("{} uses the default skills", s.label()),
        Setting::Skills(s, Some(names)) if names.is_empty() => {
            format!("{} uses no skills", s.label())
        }
        Setting::Skills(s, Some(names)) => format!("{} uses {}", s.label(), names.join(", ")),
        Setting::Machine(s, None) => format!("{} runs on this machine", s.label()),
        Setting::Machine(s, Some(name)) if name == LEAST_BUSY => {
            format!("{} runs on the least busy machine", s.label())
        }
        Setting::Machine(s, Some(name)) => format!("{} runs on {name}", s.label()),
        Setting::Base(r, Some(branch)) => format!("Features of {r} start from {branch}"),
        Setting::Base(r, None) => format!("Features of {r} start from its default branch"),
        Setting::Ignored(r, true) => format!("Features leave {r} out"),
        Setting::Ignored(r, false) => format!("Features can change {r}"),
        Setting::Ship(Some(ShipMode::Pr)) => "Features ship as pull requests".into(),
        Setting::Ship(Some(ShipMode::Squash)) => "Features ship as squashes".into(),
        Setting::Ship(None) => "Each repository ships by its origin".into(),
        Setting::Retro(Retro::Off) => "Shipped features get no retro".into(),
        Setting::Retro(Retro::Offer) => "Shipped features offer a retro".into(),
        Setting::Retro(Retro::Auto) => "Retros start once a feature ships".into(),
        Setting::SameReviewer(true) => "Build's agent can review its own code".into(),
        Setting::SameReviewer(false) => "Build's agent can't review its own code".into(),
        Setting::Timeout(Some(s)) => format!("A check can run {s} seconds"),
        Setting::Timeout(None) => "A check can run the default time".into(),
        Setting::Page(Some(url)) => format!("Open app opens {url}"),
        Setting::Page(None) => "Open app finds the page itself".into(),
        Setting::Env(_) => "Saved the sandbox's variables".into(),
        Setting::Before(line) if line.is_empty() => "Removed the start commands".into(),
        Setting::Before(_) => "Saved the start commands".into(),
        Setting::After(line) if line.is_empty() => "Removed the stop commands".into(),
        Setting::After(_) => "Saved the stop commands".into(),
        Setting::Tickets(_) => "Saved the ticket repositories".into(),
        Setting::Folders(_) => "Saved the machines' folders".into(),
    }
}

/// A repository of the project, as it was looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoLook {
    /// Its folder's name.
    pub name: String,
    /// The branch features start from, as set or its default.
    pub base: String,
    /// The branches they can start from, or why git didn't say.
    pub branches: Result<Vec<String>, String>,
    /// Whether features can leave it out: not the home repository, nor the
    /// only one.
    pub optional: bool,
}

/// Where a project's repositories are looked for.
pub(super) struct Search {
    pub dirs: Vec<PathBuf>,
    /// The other projects' workspaces.
    pub others: Vec<PathBuf>,
    pub ignore: Vec<String>,
    pub bases: Vec<(String, String)>,
}

impl Search {
    /// The project's repositories, those features leave out too. Runs git:
    /// off the event loop.
    pub(super) fn look(&self) -> Result<Vec<RepoLook>, String> {
        let from = (self.dirs.first()).ok_or("The project has no workspace to look in yet")?;
        let find = |ignore: &[String]| {
            layout::find_project_root(from, &self.dirs, &self.others, ignore, &self.bases)
        };
        // One left out may have no branch to start from, which fails them
        // all.
        let root = find(&[]).or_else(|_| find(&self.ignore))?;
        let multi = root.multi;
        let repos = (root.home.into_iter().map(|r| (r, false)))
            .chain(root.repos.into_iter().map(|r| (r, multi)));
        Ok(repos
            .map(|(r, optional)| RepoLook {
                branches: layout::branches_of(&r.main),
                name: r.name,
                base: r.base,
                optional,
            })
            .collect())
    }
}

/// What the panel knows past the project: the agents that run stages, the
/// skills of the config file, the machines saved, the repositories found
/// (none while they are looked for) and what differs from the shared file.
pub struct Known<'a> {
    pub agents: &'a [crate::agents::cli::CliAgent],
    pub skills: &'a skills::Settings,
    pub machines: Vec<String>,
    pub repos: &'a [RepoLook],
    pub marks: &'a [SharedMark],
    /// The user's home, for a folder written from `~`.
    pub home: Option<PathBuf>,
}

/// A row of the panel: what it is, its cells, and whether Del takes what it
/// is set to away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub item: Item,
    pub cells: Vec<String>,
    pub removable: bool,
}

/// The rows of section `tab` for `project`.
pub(super) fn rows(tab: usize, project: &Project, known: &Known) -> Vec<Row> {
    if tab == AGENTS {
        return agent_rows(&project.workflow, known);
    }
    let w = &project.workflow;
    let row = |item: Item, mut cells: Vec<String>| {
        cells.push(match item.shared() {
            [] => "Never shared".to_owned(),
            keys => (mark_of(known.marks, keys)).map_or_else(String::new, |m| m.word().into()),
        });
        Row {
            removable: removed(project, &item).is_some(),
            item,
            cells,
        }
    };
    match tab {
        REPOS => repo_names(w, known.repos)
            .into_iter()
            .map(|name| {
                let found = known.repos.iter().find(|r| r.name == name);
                let base = match (w.base.get(&name), found) {
                    (Some(set), _) => set.clone(),
                    (None, Some(found)) => format!("{} (default)", found.base),
                    (None, None) => "Its default branch".into(),
                };
                let changes = match (w.ignore.contains(&name), found) {
                    (true, _) => "Left out",
                    (false, Some(found)) if !found.optional => "Always",
                    _ => "Yes",
                };
                let label = match found {
                    Some(_) => name.clone(),
                    None => format!("{name} (not found)"),
                };
                row(Item::Repo(name), vec![label, base, changes.into()])
            })
            .collect(),
        FLOW => {
            let ship = match w.ship {
                Some(mode) => ship_word(mode).to_owned(),
                None => "Pull request on GitHub, else a squash (default)".to_owned(),
            };
            let reviewer = match w.allow_same_reviewer {
                true => "Yes",
                false => "No (default)",
            };
            let timeout = match w.verify_timeout {
                Some(s) => format!("{s} seconds"),
                None => format!("{} seconds (default)", verify::TIMEOUT.as_secs()),
            };
            vec![
                row(Item::Ship, vec!["Features ship as".into(), ship]),
                row(Item::Retro, vec!["Retro".into(), retro_word(w.retro)]),
                row(
                    Item::SameReviewer,
                    vec!["Build's agent reviews too".into(), reviewer.into()],
                ),
                row(Item::Timeout, vec!["A check runs at most".into(), timeout]),
            ]
        }
        SANDBOX => {
            let page = match (w.sandbox_pages.first(), &w.sandbox_url) {
                (Some(page), _) => format!("{} (set in Commands, on its Pages tab)", page.url),
                (None, Some(url)) => url.clone(),
                (None, None) => "What its commands tell of (default)".into(),
            };
            let mut rows = vec![row(Item::Page, vec!["Open app opens".into(), page])];
            rows.extend((w.sandbox_env.iter()).map(|(name, value)| {
                row(
                    Item::Env(Some(name.clone())),
                    vec![name.clone(), value.clone()],
                )
            }));
            rows.push(row(
                Item::Env(None),
                vec!["Add a variable\u{2026}".into(), String::new()],
            ));
            rows
        }
        _ => {
            let line = |line: &str| match line.is_empty() {
                true => "None".to_owned(),
                false => line.to_owned(),
            };
            let mut rows = vec![
                row(
                    Item::Before,
                    vec!["Start commands".into(), line(&project.before_start)],
                ),
                row(
                    Item::After,
                    vec!["Stop commands".into(), line(&project.after_stop)],
                ),
            ];
            rows.extend((project.tickets.iter()).map(|t| {
                let item = Item::Ticket(Some(t.repo.clone()));
                row(item, vec!["Ticket repository".into(), ticket_text(t)])
            }));
            rows.push(row(
                Item::Ticket(None),
                vec!["Add a ticket repository\u{2026}".into(), String::new()],
            ));
            for (machine, folders) in &w.machine_folders {
                rows.extend(folders.iter().map(|(here, there)| {
                    let item = Item::Folder(machine.clone(), Some(here.clone()));
                    let here = tilde(Path::new(here), known.home.as_deref());
                    row(
                        item,
                        vec![
                            format!("Folder on {machine}"),
                            format!("{here} is {there} there"),
                        ],
                    )
                }));
            }
            rows.extend(known.machines.iter().map(|machine| {
                row(
                    Item::Folder(machine.clone(), None),
                    vec![format!("Add a folder on {machine}\u{2026}"), String::new()],
                )
            }));
            rows
        }
    }
}

/// The repositories the Repos section lists: those found, and those a
/// setting names.
fn repo_names(w: &Workflow, found: &[RepoLook]) -> Vec<String> {
    let mut names: Vec<String> = found.iter().map(|r| r.name.clone()).collect();
    for name in w.base.keys().chain(&w.ignore) {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

fn ship_word(mode: ShipMode) -> &'static str {
    match mode {
        ShipMode::Pr => "Pull request",
        ShipMode::Squash => "Squash into the base branch",
    }
}

fn retro_word(retro: Retro) -> String {
    match retro {
        Retro::Off => "Never",
        Retro::Offer => "When you press Retro (default)",
        Retro::Auto => "Once a feature ships",
    }
    .into()
}

fn ticket_text(t: &TicketRepo) -> String {
    match t.project {
        Some(n) => format!("{} #{n}", t.repo),
        None => t.repo.clone(),
    }
}

/// How an item of `keys` differs from the shared file, the team's change
/// first.
fn mark_of(marks: &[SharedMark], keys: &[&str]) -> Option<Mark> {
    let of = || (marks.iter()).filter(|m| keys.contains(&m.key.as_str()));
    of().find(|m| m.mark == Mark::SharedChanged)
        .or_else(|| of().next())
        .map(|m| m.mark)
}

/// What takes `item` of `project` away: its list without it, or nothing
/// set. None where nothing is.
pub(super) fn removed(project: &Project, item: &Item) -> Option<Setting> {
    let w = &project.workflow;
    let to = match item {
        Item::Repo(name) => Setting::Base(name.clone(), None),
        Item::Ship => Setting::Ship(None),
        Item::Retro => Setting::Retro(Retro::Offer),
        Item::SameReviewer => Setting::SameReviewer(false),
        Item::Timeout => Setting::Timeout(None),
        Item::Page if w.sandbox_pages.is_empty() => Setting::Page(None),
        Item::Before => Setting::Before(String::new()),
        Item::After => Setting::After(String::new()),
        Item::Env(Some(name)) => {
            let mut env = w.sandbox_env.clone();
            env.remove(name);
            Setting::Env(env)
        }
        Item::Ticket(Some(repo)) => {
            let mut tickets = project.tickets.clone();
            tickets.retain(|t| t.repo != *repo);
            Setting::Tickets(tickets)
        }
        Item::Folder(machine, Some(here)) => {
            Setting::Folders(folder_set(&w.machine_folders, machine, here, None))
        }
        _ => return None,
    };
    (current(project, &to) != to).then_some(to)
}

/// `folders` with `here` on `machine` at `there`, or not said.
fn folder_set(folders: &Folders, machine: &str, here: &str, there: Option<String>) -> Folders {
    let mut folders = folders.clone();
    let on = folders.entry(machine.to_owned()).or_default();
    match there {
        Some(there) => on.insert(here.to_owned(), there),
        None => on.remove(here),
    };
    if on.is_empty() {
        folders.remove(machine);
    }
    folders
}

/// What the field of `item` holds as it opens; none for one picked from
/// its menu.
pub(super) fn field_text(project: &Project, item: &Item) -> Option<String> {
    let w = &project.workflow;
    Some(match item {
        item if item.adds() => String::new(),
        Item::Repo(name) => w.base.get(name).cloned().unwrap_or_default(),
        Item::Timeout => w.verify_timeout.map_or_else(String::new, |s| s.to_string()),
        Item::Page if w.sandbox_pages.is_empty() => w.sandbox_url.clone().unwrap_or_default(),
        Item::Before => project.before_start.clone(),
        Item::After => project.after_stop.clone(),
        Item::Env(Some(name)) => format!("{name}={}", w.sandbox_env.get(name)?),
        Item::Ticket(Some(repo)) => ticket_text(project.tickets.iter().find(|t| t.repo == *repo)?),
        Item::Folder(machine, Some(here)) => w.machine_folders.get(machine)?.get(here)?.clone(),
        _ => return None,
    })
}

/// What `text`, typed for `item` of `project`, sets: nothing when none is
/// typed to add; else why it can't, for a toast.
pub(super) fn typed(
    project: &Project,
    item: &Item,
    text: &str,
    known: &Known,
) -> Result<Option<Setting>, String> {
    let text = text.trim();
    let w = &project.workflow;
    if text.is_empty() {
        return Ok(removed(project, item));
    }
    Ok(Some(match item {
        Item::Repo(name) => {
            let found = known.repos.iter().find(|r| r.name == *name);
            if let Some(Ok(branches)) = found.map(|r| &r.branches)
                && !branches.iter().any(|b| b == text)
            {
                return Err(format!("{name} has no branch {text}"));
            }
            Setting::Base(name.clone(), Some(text.to_owned()))
        }
        Item::Timeout => match text.parse::<u64>() {
            Ok(s) if s > 0 => Setting::Timeout(Some(s)),
            _ => return Err("The time is a whole number of seconds above 0".into()),
        },
        Item::Page => match text.starts_with("http://") || text.starts_with("https://") {
            true => Setting::Page(Some(text.to_owned())),
            false => return Err("The page starts with http:// or https://".into()),
        },
        Item::Before => Setting::Before(text.to_owned()),
        Item::After => Setting::After(text.to_owned()),
        Item::Env(was) => {
            let (name, value) = (text.split_once('=')).ok_or("A variable is written NAME=value")?;
            let (name, value) = (name.trim(), value.trim());
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            if name.is_empty()
                || !name.chars().all(word)
                || name.starts_with(|c: char| c.is_ascii_digit())
            {
                return Err(format!("\u{201c}{name}\u{201d} can't be a variable's name"));
            }
            let mut env = w.sandbox_env.clone();
            if let Some(was) = was {
                env.remove(was);
            }
            if env.contains_key(name) {
                return Err(format!("{name} is set already"));
            }
            env.insert(name.to_owned(), value.to_owned());
            Setting::Env(env)
        }
        Item::Ticket(was) => {
            let (repo, number) = match text.split_once('#') {
                Some((repo, n)) => {
                    let n = (n.trim().parse())
                        .map_err(|_| "After the # goes a project's number".to_owned())?;
                    (repo.trim(), Some(n))
                }
                None => (text, None),
            };
            let repo = TicketRepo {
                repo: repo.to_owned(),
                project: number,
            };
            if repo.place().is_err() {
                return Err("A ticket repository is owner/repo or host/owner/repo".into());
            }
            let mut tickets = project.tickets.clone();
            let at = (was.as_ref()).and_then(|was| tickets.iter().position(|t| t.repo == *was));
            let twice = |(i, t): (usize, &TicketRepo)| Some(i) != at && t.key() == repo.key();
            if tickets.iter().enumerate().any(twice) {
                return Err(format!("{} is a ticket repository already", repo.repo));
            }
            match at {
                Some(i) => tickets[i] = repo,
                None => tickets.push(repo),
            }
            Setting::Tickets(tickets)
        }
        Item::Folder(machine, here) => {
            let (here, there) = match here {
                Some(here) => (here.clone(), text),
                None => {
                    let (here, there) = (text.split_once('='))
                        .ok_or("A folder is written: folder here = folder there")?;
                    let here = here.trim();
                    let here = match (here.strip_prefix('~'), &known.home) {
                        (Some(rest), Some(home)) => format!("{}{rest}", home.display()),
                        _ => here.to_owned(),
                    };
                    (here.trim_end_matches('/').to_owned(), there.trim())
                }
            };
            if !here.starts_with('/') || !there.starts_with('/') {
                return Err("Both folders start with /".into());
            }
            let there = Some(there.trim_end_matches('/').to_owned());
            Setting::Folders(folder_set(&w.machine_folders, machine, &here, there))
        }
        Item::Stage(_) | Item::Ship | Item::Retro | Item::SameReviewer => return Ok(None),
    }))
}

/// A row of a menu that sets project `project`'s setting to `to`, ticked
/// when it is.
fn pick(project: &Project, label: &str, to: Setting, reopen: bool) -> MenuItem {
    tick(project, label, current(project, &to) == to, to, reopen)
}

fn tick(project: &Project, label: &str, on: bool, to: Setting, reopen: bool) -> MenuItem {
    let label = match on {
        true => format!("\u{2713} {label}"),
        false => label.to_owned(),
    };
    let change = Change {
        project: project.id.clone(),
        to,
        reopen,
    };
    MenuItem::new(&label, MenuAction::ProjectSetting(Box::new(change)))
}

/// The menu of `item`: what it can be set to, the one in use ticked, then
/// what puts it and the shared file together.
pub(super) fn menu(project: &Project, item: &Item, known: &Known) -> Vec<MenuItem> {
    let w = &project.workflow;
    let edit = |label: &str| MenuItem::new(label, MenuAction::EditSetting(item.clone()));
    let mut items = match item {
        Item::Stage(stage) => stage_menu(project, *stage, known),
        Item::Repo(name) => {
            let base = |to: Option<String>| Setting::Base(name.clone(), to);
            let found = known.repos.iter().find(|r| r.name == *name);
            let default = match found.filter(|_| !w.base.contains_key(name)) {
                Some(found) => format!("Default ({})", found.base),
                None => "Default".to_owned(),
            };
            let mut items = vec![
                MenuItem::note("Features start from"),
                pick(project, &default, base(None), false),
            ];
            let branches = found.and_then(|r| r.branches.as_ref().ok());
            let mut names: Vec<&String> = branches.into_iter().flatten().take(BRANCHES).collect();
            if let Some(set) = w.base.get(name)
                && !names.contains(&set)
            {
                names.insert(0, set);
            }
            items.extend(
                (names.into_iter()).map(|b| pick(project, b, base(Some(b.clone())), false)),
            );
            items.push(edit("Type a branch\u{2026}"));
            if w.ignore.contains(name) || found.is_some_and(|r| r.optional) {
                items.push(MenuItem::note("Features can change it"));
                for (label, out) in [("Yes", false), ("Leave it out", true)] {
                    items.push(pick(
                        project,
                        label,
                        Setting::Ignored(name.clone(), out),
                        false,
                    ));
                }
            }
            items
        }
        Item::Ship => {
            let default = "Pull request on GitHub, else a squash (default)";
            let mut items = vec![pick(project, default, Setting::Ship(None), false)];
            items.extend(
                [ShipMode::Pr, ShipMode::Squash]
                    .map(|mode| pick(project, ship_word(mode), Setting::Ship(Some(mode)), false)),
            );
            items
        }
        Item::Retro => [Retro::Offer, Retro::Auto, Retro::Off]
            .map(|r| pick(project, &retro_word(r), Setting::Retro(r), false))
            .to_vec(),
        Item::SameReviewer => [("No (default)", false), ("Yes", true)]
            .map(|(label, on)| pick(project, label, Setting::SameReviewer(on), false))
            .to_vec(),
        item => {
            let mut items = Vec::new();
            if field_text(project, item).is_some() {
                items.push(edit(if item.adds() {
                    "Add\u{2026}"
                } else {
                    "Edit\u{2026}"
                }));
            }
            if *item == Item::Before && !project.before_start.trim().is_empty() {
                let run = MenuAction::RunStartCommands(project.id.clone());
                items.push(MenuItem::new("Run now", run));
            }
            if let Some(to) = removed(project, item) {
                items.push(tick(project, "Remove", false, to, false));
            }
            items
        }
    };
    let marks = (known.marks.iter()).filter(|m| item.shared().contains(&m.key.as_str()));
    let shared: Vec<MenuItem> = marks
        .map(|m| match m.mark {
            Mark::SharedChanged => MenuItem::new(
                &format!("Take shared {}", m.label),
                MenuAction::TakeShared(Some(m.key.clone())),
            ),
            mark => MenuItem::new(
                &format!("Port {} to shared ({})", m.label, mark.word()),
                MenuAction::PortShared(m.key.clone()),
            ),
        })
        .collect();
    if !shared.is_empty() {
        items.push(MenuItem::note("Shared file"));
        items.extend(shared);
    }
    items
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
                item: Item::Stage(stage),
                removable: false,
                cells: vec![stage.label().to_owned(), agent, skills, machine],
            }
        })
        .collect()
}

/// The menu choosing `stage`'s settings in `project`: the agent, the
/// skills, the machine, the one in use ticked.
fn stage_menu(project: &Project, stage: Stage, known: &Known) -> Vec<MenuItem> {
    let workflow = &project.workflow;
    let pick =
        |label: String, on: bool, to: Setting, reopen: bool| tick(project, &label, on, to, reopen);
    let mut items = Vec::new();
    if agent_stages().contains(&stage) {
        items.push(MenuItem::note("Agent"));
        let set = workflow.agents.get(&stage);
        let default = unset_agent(stage, workflow, known.agents)
            .map_or_else(|_| "Default".to_owned(), |n| format!("Default ({n})"));
        items.push(pick(
            default,
            set.is_none(),
            Setting::Agent(stage, None),
            false,
        ));
        let runs = (known.agents.iter())
            .filter(|a| crate::agents::integrations::by_command(&a.command).runs_stages());
        for agent in runs {
            let on = set.is_some_and(|s| s.eq_ignore_ascii_case(&agent.name));
            let to = Setting::Agent(stage, Some(agent.name.clone()));
            items.push(pick(agent.name.clone(), on, to, false));
        }
        items.push(MenuItem::note("Skills"));
        let set = workflow.skills.get(&stage);
        let default = known.skills.stages.get(&stage).filter(|n| !n.is_empty());
        let default = default.map_or_else(
            || "Default (none)".to_owned(),
            |n| format!("Default ({})", n.join(", ")),
        );
        items.push(pick(
            default,
            set.is_none(),
            Setting::Skills(stage, None),
            false,
        ));
        let none = set.is_some_and(Vec::is_empty);
        items.push(pick(
            "None".into(),
            none,
            Setting::Skills(stage, Some(Vec::new())),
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
            items.push(pick(
                name.clone(),
                on,
                Setting::Skills(stage, Some(next)),
                true,
            ));
        }
    }
    if stage.facts().placed {
        items.push(MenuItem::note("Machine"));
        let set = workflow.machines.get(&stage);
        items.push(pick(
            "This machine (default)".into(),
            set.is_none(),
            Setting::Machine(stage, None),
            false,
        ));
        for name in &known.machines {
            let on = set == Some(name);
            items.push(pick(
                name.clone(),
                on,
                Setting::Machine(stage, Some(name.clone())),
                false,
            ));
        }
        let on = set.is_some_and(|s| s == LEAST_BUSY);
        let to = Setting::Machine(stage, Some(LEAST_BUSY.to_owned()));
        items.push(pick("Least busy".into(), on, to, false));
    }
    items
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
            repos: &[],
            marks: &[],
            home: Some("/home/me".into()),
        }
    }

    #[test]
    fn an_unset_reviewer_says_which_agent_it_gets_and_why() {
        let agents = [agent("Claude Code", "claude"), agent("Codex", "codex")];
        let skills = skills::Settings::default();
        let rows = agent_rows(&Workflow::default(), &known(&agents, &skills));
        let ai = rows
            .iter()
            .find(|r| r.item == Item::Stage(Stage::AiReview))
            .unwrap();
        assert_eq!(ai.cells[1], "Codex (first installed but Build's, default)");
        let mut set = Workflow::default();
        set.agents.insert(Stage::AiReview, "Claude Code".into());
        let rows = agent_rows(&set, &known(&agents, &skills));
        let ai = rows
            .iter()
            .find(|r| r.item == Item::Stage(Stage::AiReview))
            .unwrap();
        // Build's agent too: AI review would be refused.
        assert!(ai.cells[1].starts_with("Claude Code (refused"));
        set.allow_same_reviewer = true;
        let rows = agent_rows(&set, &known(&agents, &skills));
        let ai = rows
            .iter()
            .find(|r| r.item == Item::Stage(Stage::AiReview))
            .unwrap();
        assert_eq!(ai.cells[1], "Claude Code");
        // Verify starts no agent, but runs on a machine.
        let verify = rows
            .iter()
            .find(|r| r.item == Item::Stage(Stage::Verify))
            .unwrap();
        assert_eq!(verify.cells[1], "\u{2014}");
        assert_eq!(verify.cells[3], "This machine (default)");
    }

    fn project() -> Project {
        serde_json::from_value(serde_json::json!({
            "id": "p", "name": "p", "session": "p", "created": 0, "last_used": 0,
        }))
        .unwrap()
    }

    fn nothing() -> skills::Settings {
        skills::Settings::default()
    }

    #[test]
    fn every_change_puts_its_setting_and_its_undo_puts_back_what_was() {
        let env = BTreeMap::from([("A".to_owned(), "1".to_owned())]);
        let on = BTreeMap::from([("/a".to_owned(), "/b".to_owned())]);
        let ticket = TicketRepo {
            repo: "o/r".into(),
            project: None,
        };
        for to in [
            Setting::Agent(Stage::AiReview, Some("Claude Code".into())),
            Setting::Skills(Stage::Build, Some(Vec::new())),
            Setting::Machine(Stage::Verify, Some("box".into())),
            Setting::Base("api".into(), Some("develop".into())),
            Setting::Ignored("docs".into(), true),
            Setting::Ship(Some(ShipMode::Squash)),
            Setting::Retro(Retro::Auto),
            Setting::SameReviewer(true),
            Setting::Timeout(Some(900)),
            Setting::Page(Some("http://localhost:3000".into())),
            Setting::Env(env),
            Setting::Before("make up".into()),
            Setting::After("make down".into()),
            Setting::Tickets(vec![ticket]),
            Setting::Folders(BTreeMap::from([("box".to_owned(), on)])),
        ] {
            let mut p = project();
            let was = current(&p, &to);
            assert_ne!(was, to);
            put(&mut p, to.clone());
            assert_eq!(current(&p, &to), to);
            put(&mut p, was);
            assert_eq!(p, project(), "{to:?}");
        }
    }

    #[test]
    fn a_skill_picked_is_ticked_and_picked_again_goes() {
        let agents = [agent("Claude Code", "claude")];
        let skills = skills::Settings::default();
        let mut p = project();
        p.workflow.skills.insert(Stage::Build, vec!["tdd".into()]);
        let items = stage_menu(&p, Stage::Build, &known(&agents, &skills));
        let tdd = items.iter().find(|i| i.label == "\u{2713} tdd").unwrap();
        let MenuAction::ProjectSetting(change) = &tdd.action else {
            panic!("not a setting");
        };
        assert_eq!(change.to, Setting::Skills(Stage::Build, Some(Vec::new())));
        assert!(change.reopen);
        let other = items.iter().find(|i| i.label == "grilling").unwrap();
        let MenuAction::ProjectSetting(change) = &other.action else {
            panic!("not a setting");
        };
        let both = vec!["tdd".to_owned(), "grilling".to_owned()];
        assert_eq!(change.to, Setting::Skills(Stage::Build, Some(both)));
    }

    #[test]
    fn a_skill_unticked_from_the_defaults_leaves_the_others() {
        let skills = skills::Settings::default();
        let items = stage_menu(&project(), Stage::Build, &known(&[], &skills));
        let tdd = items.iter().find(|i| i.label == "\u{2713} tdd").unwrap();
        let MenuAction::ProjectSetting(change) = &tdd.action else {
            panic!("not a setting");
        };
        let left = vec!["diagnosing-bugs".to_owned()];
        assert_eq!(change.to, Setting::Skills(Stage::Build, Some(left)));
    }

    #[test]
    fn a_variable_typed_is_set_renamed_and_removed() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        let add = Item::Env(None);
        assert_eq!(typed(&p, &add, " ", &known), Ok(None));
        assert!(typed(&p, &add, "no value", &known).is_err());
        assert!(typed(&p, &add, "1A=x", &known).is_err());
        let to = typed(&p, &add, "URL = http://x?a=b", &known)
            .unwrap()
            .unwrap();
        put(&mut p, to);
        assert_eq!(p.workflow.sandbox_env["URL"], "http://x?a=b");
        // Added twice, the one there isn't written over.
        assert!(typed(&p, &add, "URL=y", &known).is_err());
        let item = Item::Env(Some("URL".into()));
        assert_eq!(field_text(&p, &item).unwrap(), "URL=http://x?a=b");
        let to = typed(&p, &item, "API=y", &known).unwrap().unwrap();
        put(&mut p, to);
        assert_eq!(p.workflow.sandbox_env.len(), 1);
        // Emptied, it goes.
        let item = Item::Env(Some("API".into()));
        let to = typed(&p, &item, "", &known).unwrap().unwrap();
        put(&mut p, to);
        assert!(p.workflow.sandbox_env.is_empty());
    }

    #[test]
    fn a_ticket_repository_keeps_its_place_and_its_project() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        for text in ["o/one", "o/two #3"] {
            let to = typed(&p, &Item::Ticket(None), text, &known)
                .unwrap()
                .unwrap();
            put(&mut p, to);
        }
        assert_eq!(p.tickets[1].project, Some(3));
        assert!(typed(&p, &Item::Ticket(None), "o/one", &known).is_err());
        assert!(typed(&p, &Item::Ticket(None), "one", &known).is_err());
        assert!(typed(&p, &Item::Ticket(None), "o/x #a", &known).is_err());
        let one = Item::Ticket(Some("o/one".into()));
        let to = typed(&p, &one, "o/three", &known).unwrap().unwrap();
        put(&mut p, to);
        let names: Vec<&str> = p.tickets.iter().map(|t| t.repo.as_str()).collect();
        assert_eq!(names, ["o/three", "o/two"]);
    }

    #[test]
    fn a_machines_folder_is_said_from_here_to_there() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        let add = Item::Folder("box".into(), None);
        assert!(typed(&p, &add, "~/app", &known).is_err());
        assert!(typed(&p, &add, "~/app = srv", &known).is_err());
        let to = typed(&p, &add, "~/app/ = /srv/app", &known)
            .unwrap()
            .unwrap();
        put(&mut p, to);
        assert_eq!(
            p.workflow.machine_folders["box"]["/home/me/app"],
            "/srv/app"
        );
        let item = Item::Folder("box".into(), Some("/home/me/app".into()));
        let to = removed(&p, &item).unwrap();
        put(&mut p, to);
        assert!(p.workflow.machine_folders.is_empty());
    }

    #[test]
    fn a_repository_says_where_its_features_start_and_refuses_a_branch_it_lacks() {
        let skills = nothing();
        let found = [RepoLook {
            name: "api".into(),
            base: "main".into(),
            branches: Ok(vec!["main".into(), "develop".into()]),
            optional: true,
        }];
        let known = Known {
            repos: &found,
            ..known(&[], &skills)
        };
        let mut p = project();
        p.workflow.ignore = vec!["gone".into()];
        let cells = |p: &Project| rows(REPOS, p, &known)[0].cells.clone();
        assert_eq!(cells(&p), ["api", "main (default)", "Yes", ""]);
        // One only a setting names is listed too, to be taken back.
        assert_eq!(rows(REPOS, &p, &known)[1].cells[0], "gone (not found)");
        let api = Item::Repo("api".into());
        assert!(typed(&p, &api, "nope", &known).is_err());
        let to = typed(&p, &api, "develop", &known).unwrap().unwrap();
        put(&mut p, to);
        put(&mut p, Setting::Ignored("api".into(), true));
        assert_eq!(cells(&p), ["api", "develop", "Left out", ""]);
        let labels: Vec<String> = menu(&p, &api, &known)
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert!(
            labels.contains(&"\u{2713} develop".to_owned()),
            "{labels:?}"
        );
        assert!(labels.contains(&"\u{2713} Leave it out".to_owned()));
    }

    #[test]
    fn a_row_that_differs_from_the_shared_file_says_so_and_offers_it() {
        let skills = nothing();
        let marks = [SharedMark {
            key: "before_start".into(),
            label: "start commands".into(),
            mark: Mark::Changed,
            record: None,
        }];
        let known = Known {
            marks: &marks,
            ..known(&[], &skills)
        };
        let mut p = project();
        p.before_start = "make up".into();
        let all = rows(4, &p, &known);
        assert_eq!(all[0].cells, ["Start commands", "make up", "Changed"]);
        assert_eq!(all[1].cells[2], "");
        let folder = all.iter().find(|r| r.item.shared().is_empty()).unwrap();
        assert_eq!(folder.cells[2], "Never shared");
        let actions: Vec<MenuAction> = (menu(&p, &Item::Before, &known).into_iter())
            .map(|i| i.action)
            .collect();
        assert!(actions.contains(&MenuAction::RunStartCommands("p".into())));
        assert!(actions.contains(&MenuAction::PortShared("before_start".into())));
    }

    #[test]
    fn pages_set_in_commands_go_over_the_one_address() {
        let mut p = project();
        assert_eq!(field_text(&p, &Item::Page).as_deref(), Some(""));
        p.workflow.sandbox_pages = vec![crate::feature::sandbox_pages::Page::default()];
        assert_eq!(field_text(&p, &Item::Page), None);
        assert_eq!(removed(&p, &Item::Page), None);
    }
}
