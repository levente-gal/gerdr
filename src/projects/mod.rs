//! Projects: a named set of workspaces (usually one per repository) that
//! lives in a herdr session of its own, so it can keep running while gerdr is
//! closed and come back after a reboot. herdr restores the layout and the
//! folders by itself; what ran in the panes, the venvs and the apps gerdr
//! launched outside herdr are remembered here, a file per project in
//! `~/.local/share/gerdr/projects/<id>.json`; the rest (the project shown
//! last, the quit choice, which of Cursor's idle chats stay shown, how the
//! repositories panel lists files, the tabs to go back and forward
//! through, the address each machine answered at last) in
//! `~/.local/share/gerdr/state.json`.

pub(crate) mod clones;
#[cfg(test)]
pub(crate) mod fixtures;
pub(crate) mod home;
pub(crate) mod home_setup;
pub(crate) mod hooks;
pub(crate) mod keeper;
pub(crate) mod list;
pub(crate) mod lock;
pub(crate) mod menu;
pub(crate) mod opening;
pub(crate) mod press;
pub(crate) mod quit;
pub(crate) mod reboot;
#[cfg(feature = "desktop")]
pub(crate) mod records;
#[cfg(feature = "desktop")]
pub(crate) mod reload;
pub(crate) mod rename;
pub(crate) mod restart;
pub(crate) mod run_commands;
pub(crate) mod services;
pub(crate) mod settings;
pub(crate) mod settings_panel;
pub(crate) mod settings_rows;
pub(crate) mod shared;
#[cfg(feature = "desktop")]
pub(crate) mod shared_clone;
#[cfg(feature = "desktop")]
mod shared_open;
pub(crate) mod shared_sync;
pub(crate) mod team;
pub(crate) mod trust;
pub(crate) mod welcome;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use keeper::Kept;

use crate::flow::ask::{self, Asked, Failed};
use crate::{
    agents::cursor::History,
    git::repos::Grouping,
    home_dir,
    nav::history::{NavHistory, Visit},
    panes::desktop::shell_quote,
    panes::herdr,
    panes::layout::SavedNode,
};

/// The store's format.
const VERSION: u32 = 1;
/// The session gerdr used before it had projects, and the project made of it.
const LEGACY: &str = "gerdr";
/// What a pane's idle shell may be called: with one of these leading the
/// foreground process group, nothing worth running again runs.
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "fish", "dash", "nu", "herdr"];

/// Everything gerdr remembers about the projects. Also the format of the
/// old single file, `projects.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    pub version: u32,
    /// The project gerdr showed last, by id.
    #[serde(default)]
    pub last_active: Option<String>,
    /// What closing gerdr does without asking, once "Don't ask again" was
    /// checked.
    #[serde(default)]
    pub quit_choice: Option<QuitChoice>,
    /// What the quit or switch dialog was last told to stop, checked
    /// again the next time it asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_picks: Option<Stops>,
    #[serde(default)]
    pub projects: Vec<Project>,
    /// Which of Cursor's idle chats stay shown and which were deleted.
    #[serde(default, skip_serializing_if = "History::is_empty")]
    pub cursor_history: History,
    /// The pull requests whose CI is watched, by repository.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ci_watched: crate::github::ci::Watched,
    /// How the repositories panel lists changed files, as last picked.
    #[serde(default, skip_serializing_if = "Grouping::is_list")]
    pub repo_grouping: Grouping,
    /// The features whose worktrees the repositories panel shows under
    /// their heading, by name, by project: the others' are folded. (Saved
    /// under a new key: `repo_open_groups` was one list for all.)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub open_feature_groups: BTreeMap<String, BTreeSet<String>>,
    /// Whether the criteria strip over a sandbox's app was left folded to
    /// its chip (see `criteria_strip`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub criteria_folded: bool,
    /// Whether the criteria strip's arrows step through passed criteria
    /// too: by default they skip them (see `criteria_strip`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub criteria_passed: bool,
    /// The agents paused, to let go (see `agent_pause`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paused_agents: Vec<crate::agents::pause::Paused>,
    /// How wide the sidebar was left, in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<i32>,
    /// The review's share of the output's width beside its file's
    /// preview, as last dragged (see `doc_tab`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_share: Option<f64>,
    /// How big gerdr's window was left, in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<(i32, i32)>,
    /// Where reading each service's output for errors left off, by
    /// `<herdr session>|<pane id>` (see `service_watch`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub service_anchors: BTreeMap<String, crate::projects::services::errors::Anchor>,
    /// The services' errors found, the newest first (see `services`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub service_errors: Vec<crate::projects::services::ErrorGroup>,
    /// The services' errors the user ignores: one per project and
    /// fingerprint, still counted as they come (see `services`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_errors: Vec<crate::projects::services::ErrorGroup>,
    /// The tabs shown, to go back and forward through, each parked (see
    /// `nav_history`).
    #[serde(default, skip_serializing_if = "NavHistory::is_empty")]
    pub nav: NavHistory<Visit>,
    /// Which criteria on each feature's Manual test page show their steps,
    /// and which the user read, by `<project>/<slug>` (see `manual::Folds`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub criteria_folds: BTreeMap<String, crate::feature::manual::Folds>,
    /// The address of each machine that answered last, by its name: tried
    /// first next time, while it is still one of the machine's (see
    /// `machines::try_order`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machine_last: BTreeMap<String, String>,
    /// The gerdr machine ids each machine answered as, by its name: who it
    /// is, even while away (an address answering as another is passed
    /// over; two names sharing one are one machine).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machine_ids: BTreeMap<String, Vec<String>>,
    #[serde(skip)]
    books: Books,
}

/// What `state.json` holds: the store but its projects.
#[derive(Debug, Serialize, Deserialize)]
struct State {
    version: u32,
    #[serde(default)]
    last_active: Option<String>,
    #[serde(default)]
    quit_choice: Option<QuitChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stop_picks: Option<Stops>,
    #[serde(default, skip_serializing_if = "History::is_empty")]
    cursor_history: History,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ci_watched: crate::github::ci::Watched,
    #[serde(default, skip_serializing_if = "Grouping::is_list")]
    repo_grouping: Grouping,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    open_feature_groups: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    criteria_folded: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    criteria_passed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paused_agents: Vec<crate::agents::pause::Paused>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sidebar_width: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock_share: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_size: Option<(i32, i32)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    service_anchors: BTreeMap<String, crate::projects::services::errors::Anchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    service_errors: Vec<crate::projects::services::ErrorGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ignored_errors: Vec<crate::projects::services::ErrorGroup>,
    #[serde(default, skip_serializing_if = "NavHistory::is_empty")]
    nav: NavHistory<Visit>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    criteria_folds: BTreeMap<String, crate::feature::manual::Folds>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    machine_last: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    machine_ids: BTreeMap<String, Vec<String>>,
}

/// Where the store lives and what gerdr last read or wrote of its files.
#[derive(Clone, Debug, Default)]
struct Books {
    /// The folder of the files; `None` for `~/.local/share/gerdr`.
    root: Option<PathBuf>,
    /// Per project id, its file.
    files: BTreeMap<String, Disk>,
    /// The ids whose file couldn't be read nor set aside: saving would lose
    /// it, so it is never written nor removed.
    frozen: BTreeSet<String>,
    /// The old `projects.json` couldn't be read nor set aside: nothing is
    /// saved, lest the files made in its place hide it.
    legacy_frozen: bool,
    /// A digest of `state.json`'s bytes, as gerdr last read or wrote them.
    state: Option<u64>,
    /// What `state.json` held then: the base another gerdr's changes to it
    /// are merged against (see `merge3`).
    state_base: Value,
    /// Per project id, the stamp of its settings as the flow daemon last
    /// had them (`settings::ProjectSettings::stamp`).
    settings: BTreeMap<String, String>,
    /// The projects whose settings were edited by hand in their file since:
    /// the desktop sends them to the daemon, the one writer of their file.
    settings_out: BTreeSet<String>,
    /// The flow daemon saves the files (`Store::through_daemon`): a window's
    /// store, not a test's nor the one that moves an old store over.
    daemon: bool,
    /// It didn't answer: see `Store::daemon_down`.
    down: bool,
}

/// Whether to log that the settings file at `path` couldn't be read
/// (`why`), or `None`, that it reads: the store is read again and again (by
/// the flow daemon every few seconds), and the log says each error once.
pub(crate) fn first_unreadable(path: &Path, why: Option<&str>) -> bool {
    static SAID: std::sync::Mutex<BTreeMap<PathBuf, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    match why {
        None => {
            said.remove(path);
            false
        }
        Some(why) => said.insert(path.to_owned(), why.to_owned()).as_deref() != Some(why),
    }
}

/// Bookkeeping, not part of what a store holds.
impl PartialEq for Books {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Books {
    fn root(&self) -> PathBuf {
        self.root.clone().unwrap_or_else(data_dir)
    }

    /// Have a project's file saved or removed, as `asked` asks.
    fn keep<A: Asked<Answer = Kept>>(&mut self, asked: A) -> Result<Kept, String> {
        if !self.daemon {
            return keeper::Keeper::default().done(&self.root(), &asked.into());
        }
        if self.down {
            return Err("the flow daemon isn't running".into());
        }
        crate::flow::client::keep(asked).map_err(|failed| {
            self.down |= matches!(failed, Failed::Down(_));
            failed.into()
        })
    }
}

/// What gerdr last read or wrote of a project's file, to tell an edit made
/// outside gerdr (in Zed, say) from its own, and not save over it.
#[derive(Clone, Debug, Default)]
struct Disk {
    /// A digest of the file's bytes, as gerdr last read or wrote them.
    written: Option<u64>,
    /// The file changed outside gerdr: its saves wait until it is reloaded,
    /// or put back as it was.
    conflict: bool,
    /// The user was told about the conflict.
    told: bool,
    /// The stamp of the settings the file holds, to tell a hand edit of
    /// them from others having come from the flow daemon since.
    settings: Option<String>,
    /// A digest of the project with settings the daemon sent, and nothing
    /// else unsaved: not worth a write, which another gerdr showing the
    /// project would find as an edit.
    settled: Option<u64>,
    /// The project in the file, as last read: what changed here since is
    /// told by it, and what others changed taken (`Store::file_read`).
    base: Option<Box<Project>>,
}

/// What `Store::file_read` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRead {
    /// Nothing new.
    Same,
    /// Another client changed the project.
    Changed,
    /// Another client added the project.
    Added,
    /// The file of a project here is gone.
    Gone,
}

fn digest(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// What `Store::load` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The saved store. A project file that can't be read is set aside as
    /// `<id>.json.bad-<unix time>`, or, if even that failed, left where it
    /// is and never saved over.
    File,
    /// No store yet: the old single file, `projects.json`, split into a file
    /// per project (and kept as `projects.json.migrated`); else the session
    /// gerdr used before it had projects, made a project, on disk only once
    /// saved.
    Migrated,
    /// No store yet, and nothing to make one of.
    Empty,
    /// A store that can't be read: the old `projects.json` set aside as
    /// `projects.json.bad-<unix time>` for the user to rescue, or, if even
    /// that failed, left where it is and nothing saved; or the projects
    /// folder can't be listed.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuitChoice {
    /// Keep the project's session running in the background.
    Keep,
    /// Stop the project's session and its apps kept running.
    Stop,
    /// Stop what is checked.
    Stops(Stops),
}

impl QuitChoice {
    /// What quitting stops.
    pub fn stops(self) -> Stops {
        match self {
            Self::Keep => Stops::default(),
            Self::Stop => Stops::ALL,
            Self::Stops(stops) => stops,
        }
    }
}

/// What of a project to stop when gerdr quits or shows another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stops {
    /// Its herdr session: its terminals and agents.
    #[serde(default)]
    pub session: bool,
    /// Its apps kept running (see `keep`), Cursor by default.
    #[serde(default)]
    pub apps: bool,
    /// The flow daemon, on quitting: not the project's own, it moves the
    /// features of every project on, and every gerdr's.
    #[serde(default)]
    pub flow: bool,
}

impl Stops {
    /// All of the project's own.
    pub const ALL: Self = Self {
        session: true,
        apps: true,
        flow: false,
    };

    /// Whether it stops anything.
    pub fn any(self) -> bool {
        self.session || self.apps || self.flow
    }
}

/// Whether the project was left running. A crash or a reboot leaves it
/// `Kept`: only stopping it on quit makes it `Stopped`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    #[default]
    Kept,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Unique, from `slugify`.
    pub id: String,
    pub name: String,
    /// The herdr session holding it: `session_name(id)`, or `gerdr` for the
    /// session gerdr used before it had projects.
    pub session: String,
    /// Unix seconds.
    pub created: u64,
    pub last_used: u64,
    #[serde(default)]
    pub state: RunState,
    #[serde(default)]
    pub workspaces: Vec<WorkspaceRecord>,
    /// A shell line run before its session starts, when it isn't running:
    /// `docker compose up -d`, a script. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before_start: String,
    /// A shell line run after its session stops. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after_stop: String,
    /// Repositories that hold only tickets: their issues assigned to the
    /// user show in the inbox's Tickets, in the order of their board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tickets: Vec<crate::inbox::issues::TicketRepo>,
    /// How features are made in it (see `feature`).
    #[serde(default, skip_serializing_if = "Workflow::is_empty")]
    pub workflow: Workflow,
    /// Its shared file (see `shared`) as last taken from or ported to: an
    /// item that differs from it is the user's, or the team's, change (see
    /// `shared_sync`). `None` until the project meets a shared file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_base: Option<Box<shared::Shared>>,
}

/// A project's feature settings, in its store file under `"workflow"`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    /// Repositories features leave out, by folder name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    /// The branch features start from, by repository folder name, where
    /// `origin/HEAD` isn't the one.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub base: std::collections::BTreeMap<String, String>,
    /// How features ship, for every repository; without it, per
    /// repository by its `origin` (see `feature::ship::mode_of`). The way Ship's page starts
    /// from; the page can pick another per feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ship: Option<crate::feature::ShipMode>,
    /// The agent each stage starts, by the picker's name ("Claude Code")
    /// or command (`claude`); without one, the first agent CLI installed.
    /// A feature's own pick on a stage's page goes over it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub agents: std::collections::BTreeMap<crate::feature::Stage, String>,
    /// The skills each stage's agent is told to use, by name, where they
    /// are installed for its CLI; an empty list for none. A stage without
    /// an entry names `feature::skills::DEFAULTS`'.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub skills: std::collections::BTreeMap<crate::feature::Stage, Vec<String>>,
    /// The machine each stage's agent, Verify's checks or the sandbox runs on, by
    /// its name in `[machines]` or `least busy`; without one, this machine. A
    /// feature's own pick on a stage's page goes over it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub machines: std::collections::BTreeMap<crate::feature::Stage, String>,
    /// Where this project's folders are on a machine, by its name in
    /// `[machines]`, then this machine's folder: without one, a folder goes to
    /// the same place under the home there.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub machine_folders:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// The commands that set up a new feature's worktree, by repository
    /// folder name (see `feature::setup`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub setup: std::collections::BTreeMap<String, Vec<String>>,
    /// The commands run in a feature's worktree just before it is removed
    /// (abandoned, or its worktrees removed once it ended), by repository
    /// folder name: what it left outside its folder, its test databases
    /// say (see `feature::setup::cleanup`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cleanup: std::collections::BTreeMap<String, Vec<String>>,
    /// Ignored paths copied into a new feature's worktree besides the ones
    /// gerdr picks itself, by repository folder name (see `feature::setup`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub copy: std::collections::BTreeMap<String, Vec<String>>,
    /// The checks Verify runs, by repository folder name or `_feature`
    /// (see `feature::verify`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub verify: std::collections::BTreeMap<String, Vec<String>>,
    /// How long one Verify check may run, in seconds; without it,
    /// `feature::verify::TIMEOUT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_timeout: Option<u64>,
    /// What a feature's sandbox runs, a terminal per command, by repository
    /// folder name. A line starting with `#` starts unchecked when a sandbox
    /// asks what to run (see `feature_sandbox`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub run: std::collections::BTreeMap<String, Vec<String>>,
    /// What a sandbox runs once before that, in its namespace, by repository
    /// folder name: a migration on its copy of the data.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub prepare: std::collections::BTreeMap<String, Vec<String>>,
    /// Variables set in a sandbox over what its files say: to keep it from
    /// sending real mail, say.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sandbox_env: std::collections::BTreeMap<String, String>,
    /// TCP ports a sandbox reaches outside itself, on its machine, under the
    /// same numbers: a service of another project running in its own
    /// workspace, which the sandbox has no copy of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_outside: Vec<u16>,
    /// The page a sandbox's Open app opens, when what listens in it doesn't
    /// tell (see `sandbox_run::app_port`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_url: Option<String>,
    /// The sandbox's pages, each a button on Manual test's page, the first
    /// the one Open app opens; over `sandbox_url` and what the commands tell
    /// (see `feature::sandbox_pages`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_pages: Vec<crate::feature::sandbox_pages::Page>,
    /// Let AI review run with the same agent as Build; by default gerdr
    /// refuses, as a model reviewing its own code misses what it missed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_same_reviewer: bool,
    /// When a shipped feature's retro runs (see `feature_retro`).
    #[serde(default, skip_serializing_if = "Retro::is_offer")]
    pub retro: Retro,
}

/// The workflow of the shared file `feature` reads for its project `link`
/// (`None`: its home one), ADR 0030: the one in its feature folder, where a
/// worktree is that folder (the home repository's, a single repository's),
/// so a branch brings its own; else, a home that isn't a repository, the
/// home's own.
fn feature_file(
    feature: &crate::feature::Feature,
    link: Option<&str>,
) -> Result<Option<shared::SharedWorkflow>, String> {
    let (root, dir) = match link {
        None => (&feature.root, &feature.dir),
        Some(id) => match feature.link(id) {
            Some(l) => (&l.root, &l.dir),
            None => return Ok(None),
        },
    };
    let worktree = feature.repos_of(link).any(|r| r.worktree == *dir);
    shared::workflow_in(if worktree { dir } else { root })
}

/// When a shipped feature's retro runs: its agent proposes what would stop
/// the feature's problems happening again, as a new feature's brief.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Retro {
    /// Never: its Ship page has no Retro.
    Off,
    /// When the user presses Retro on its Ship page.
    #[default]
    Offer,
    /// As soon as it has shipped, while its worktrees stay.
    Auto,
}

impl Retro {
    fn is_offer(&self) -> bool {
        *self == Retro::Offer
    }
}

impl Workflow {
    /// Machine `old` is called `new` now: the stages run on it and its
    /// folders say so. Whether anything changed.
    pub fn rename_machine(&mut self, old: &str, new: &str) -> bool {
        let mut changed = false;
        for name in self.machines.values_mut().filter(|name| *name == old) {
            *name = new.to_owned();
            changed = true;
        }
        // Folders kept under the new name were of a machine gone by that name:
        // this machine's own go over them.
        if let Some(folders) = self.machine_folders.remove(old) {
            self.machine_folders.insert(new.to_owned(), folders);
            changed = true;
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        // All of it: a field left out here would be dropped on save.
        *self == Self::default()
    }
}

/// What gerdr kept of a workspace of a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    /// gerdr's id for it, stable for as long as it is kept: the herdr id
    /// it had first for one saved before records had their own (`w6`),
    /// else `g1`, `g2`… (see `Store::new_workspace_id`).
    #[serde(default)]
    pub id: String,
    /// The herdr workspace it mirrors (`w6`), while it has one: stable
    /// across a server restart. One with only apps has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub herdr_id: Option<String>,
    pub label: String,
    pub kind: Kind,
    pub dir: PathBuf,
    #[serde(default)]
    pub venv: VenvSetting,
    /// Its tabs' layouts, in tab order.
    #[serde(default)]
    pub tabs: Vec<TabRecord>,
    #[serde(default)]
    pub panes: Vec<PaneRecord>,
    /// Whether it was folded or unfolded by hand in the sidebar; `None`
    /// leaves it to fold while quiet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folded: Option<bool>,
    /// Whether it shows among the sides (`Some(true)`) or the project's
    /// own workspaces, as the user moved it; `None` leaves it to its folder
    /// (see `shared::default_side`). The user's alone: never shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<bool>,
    /// Whether restarting the workspace runs each command again, as the
    /// user last chose: which rows its restart dialog checks (see
    /// `restart::checks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restart_choices: Vec<RestartChoice>,
    /// No window opened it yet: added from a browser, or a new project's
    /// home. The first window to show its project does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unopened: bool,
    /// Whether its Checks group was unfolded in the sidebar: it starts
    /// folded. The user's alone: never shared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checks_open: bool,
}

/// Whether restarting a workspace runs `command` again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartChoice {
    pub command: String,
    pub restart: bool,
}

/// What a workspace opens with: mirrors `WorkspaceKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Zed over a terminal. GitHub workspaces, which were once a kind of
    /// their own, open as one.
    #[serde(alias = "github")]
    Project,
    Terminal,
    /// The project's Cursor.
    Cursor,
}

/// Which Python venv the workspace's shells activate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VenvSetting {
    /// The `.venv` or `venv` folder found from the pane's folder up to the
    /// workspace's.
    #[default]
    Auto,
    Off,
    Path(PathBuf),
}

/// A tab's layout, including the panes herdr knows nothing about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabRecord {
    /// The herdr tab id (`w6:t2`), if it holds herdr panes.
    #[serde(default)]
    pub herdr_tab: Option<String>,
    pub layout: SavedNode,
    /// The name the tab was given, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The feature's file it shows, if it is a file's tab (see `doc_tab`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<crate::features::doc_tab::DocRecord>,
}

/// What ran in a herdr pane, to run again when its server restarts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneRecord {
    /// The herdr pane id (`w6:p3`): stable across a server restart.
    pub pane_id: String,
    /// Fallback key if the id is gone: the tab's place in the workspace and
    /// the pane's place in the tab, in herdr's order.
    #[serde(default)]
    pub tab: usize,
    #[serde(default)]
    pub index: usize,
    /// The foreground command last seen running, shell-quoted; `None` once
    /// the shell has been idle for a while.
    #[serde(default)]
    pub command: Option<String>,
    /// Where the command ran, if not in the pane's own folder.
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// The command's environment worth restoring: `VIRTUAL_ENV`,
    /// `MISE_*_VERSION`, `MISE_ENV`.
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// Commands the user said not to run again in this pane.
    #[serde(default)]
    pub skip: Vec<String>,
    /// The leaf of the shared file it was started from, or matched to
    /// (see `shared::pin`): what it is in the file, whatever runs in it
    /// now, as that changes when a script execs or ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
    /// The last command that ran here, kept after it ends and after a
    /// gerdr restart, until the pane closes: what its Restart button runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Captured>,
}

/// A pane's foreground command, as read from herdr and `/proc`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captured {
    pub command: String,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

impl Store {
    /// The saved store; the first time, the old single file `projects.json`
    /// split into a file per project, or the session gerdr used before it
    /// had projects (see `migrate`); else an empty one. Says which.
    pub fn load() -> (Self, Loaded) {
        Self::load_from(&data_dir(), Self::first_run)
    }

    /// `load`, from the files under `root`.
    fn load_from(root: &Path, first_run: impl FnOnce() -> Option<Self>) -> (Self, Loaded) {
        let books = Books {
            root: Some(root.to_owned()),
            ..Books::default()
        };
        let dir = projects_in(root);
        match project_files(&dir) {
            Ok(files) => {
                let mut store = Self {
                    books,
                    ..Self::empty()
                };
                store.load_state(&root.join("state.json"));
                for (id, path) in files {
                    store.load_project(&id, &path);
                }
                (store, Loaded::File)
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                Self::load_legacy(&root.join("projects.json"), books, first_run)
            }
            Err(err) => {
                crate::problems::report(
                    "store",
                    format!("Couldn't read the projects in {}: {err}", dir.display()),
                );
                let mut store = Self {
                    books,
                    ..Self::empty()
                };
                store.load_state(&root.join("state.json"));
                (store, Loaded::Failed)
            }
        }
    }

    /// Take `state.json` in; one that can't be parsed is set aside.
    fn load_state(&mut self, path: &Path) {
        // What this gerdr changes is told from defaults until a file reads.
        self.books.state_base = serde_json::to_value(self.state()).unwrap_or_default();
        match read_state(path) {
            Ok(Some((state, written))) => {
                self.books.state_base = serde_json::to_value(&state).unwrap_or_default();
                self.set_state(state);
                self.books.state = Some(written);
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                // Only a file that reads but doesn't parse is broken; a read
                // error (permissions, I/O) leaves a healthy file in place,
                // merged later into what this gerdr changes from defaults.
                if std::fs::read(path).is_ok() {
                    set_aside(path);
                } else {
                    crate::problems::report(STATE_PROBLEM, unreadable_state(path));
                }
            }
        }
    }

    fn set_state(&mut self, state: State) {
        self.version = state.version;
        self.last_active = state.last_active;
        self.quit_choice = state.quit_choice;
        self.stop_picks = state.stop_picks;
        self.cursor_history = state.cursor_history;
        self.ci_watched = state.ci_watched;
        self.repo_grouping = state.repo_grouping;
        self.open_feature_groups = state.open_feature_groups;
        self.criteria_folded = state.criteria_folded;
        self.criteria_passed = state.criteria_passed;
        self.paused_agents = state.paused_agents;
        self.sidebar_width = state.sidebar_width;
        self.dock_share = state.dock_share;
        self.window_size = state.window_size;
        self.service_anchors = state.service_anchors;
        self.service_errors = state.service_errors;
        self.ignored_errors = state.ignored_errors;
        self.nav = state.nav;
        self.criteria_folds = state.criteria_folds;
        self.machine_last = state.machine_last;
        self.machine_ids = state.machine_ids;
    }

    fn state(&self) -> State {
        State {
            version: self.version,
            last_active: self.last_active.clone(),
            quit_choice: self.quit_choice,
            stop_picks: self.stop_picks,
            cursor_history: self.cursor_history.clone(),
            ci_watched: self.ci_watched.clone(),
            repo_grouping: self.repo_grouping,
            open_feature_groups: self.open_feature_groups.clone(),
            criteria_folded: self.criteria_folded,
            criteria_passed: self.criteria_passed,
            paused_agents: self.paused_agents.clone(),
            sidebar_width: self.sidebar_width,
            dock_share: self.dock_share,
            window_size: self.window_size,
            service_anchors: self.service_anchors.clone(),
            service_errors: self.service_errors.clone(),
            ignored_errors: self.ignored_errors.clone(),
            nav: self.nav.clone(),
            criteria_folds: self.criteria_folds.clone(),
            machine_last: self.machine_last.clone(),
            machine_ids: self.machine_ids.clone(),
        }
    }

    /// Take project file `path` in. One that can't be read is set aside, or,
    /// if even that failed, never saved over.
    fn load_project(&mut self, id: &str, path: &Path) {
        match read_project(id, path) {
            Ok((mut project, written)) => {
                let disk = Disk {
                    written: Some(written),
                    base: Some(Box::new(project.clone())),
                    ..Disk::default()
                };
                self.books.files.insert(project.id.clone(), disk);
                self.own_settings(&mut project, None);
                self.projects.push(project);
            }
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                if !set_aside(path) && valid_id(id) {
                    self.books.frozen.insert(id.to_owned());
                }
            }
        }
    }

    /// The store in the old single file at `path`, written out as a file per
    /// project, the old one kept as `projects.json.migrated` once they all
    /// are; without one, `first_run`'s.
    fn load_legacy(
        path: &Path,
        books: Books,
        first_run: impl FnOnce() -> Option<Self>,
    ) -> (Self, Loaded) {
        let failed = |err: &dyn std::fmt::Display| {
            tracing::warn!("reading {}: {err}", path.display());
            let books = Books {
                legacy_frozen: !set_aside(path),
                ..books.clone()
            };
            let store = Self {
                books,
                ..Self::empty()
            };
            (store, Loaded::Failed)
        };
        match std::fs::read(path) {
            Ok(raw) => match serde_json::from_slice::<Self>(&raw) {
                Ok(mut store) => {
                    store
                        .projects
                        .iter_mut()
                        .for_each(Project::fill_workspace_ids);
                    let mut store = Self {
                        books: books.clone(),
                        ..store
                    };
                    if store.write() {
                        let mut migrated = path.as_os_str().to_owned();
                        migrated.push(".migrated");
                        if let Err(err) = std::fs::rename(path, &migrated) {
                            tracing::warn!("moving {} aside: {err}", path.display());
                        }
                    } else {
                        tracing::warn!("{} not all written out: kept", path.display());
                    }
                    (store, Loaded::Migrated)
                }
                Err(err) => failed(&err),
            },
            Err(err) if err.kind() == ErrorKind::NotFound => match first_run() {
                Some(store) => (Self { books, ..store }, Loaded::Migrated),
                None => (
                    Self {
                        books,
                        ..Self::empty()
                    },
                    Loaded::Empty,
                ),
            },
            Err(err) => failed(&err),
        }
    }

    /// The ids of the projects whose file changed outside gerdr since the
    /// user was last told; each once.
    pub fn take_conflicts(&mut self) -> Vec<String> {
        let mut ids = Vec::new();
        for (id, disk) in &mut self.books.files {
            if disk.conflict && !disk.told {
                disk.told = true;
                ids.push(id.clone());
            }
        }
        ids
    }

    /// The store in the files now, for a reload. A file that can't be read
    /// is left where it is, to be fixed and reloaded: its project stays as
    /// it is in `self` and its saves stay paused, and `errors` names it. A
    /// project whose file is gone was deleted. What isn't any one project's
    /// stays as it is in `self`: `state.json` isn't for editing.
    pub fn reread(&self) -> Reread {
        let dir = projects_in(&self.books.root());
        let files = match project_files(&dir) {
            Ok(files) => files,
            Err(err) => {
                return Reread {
                    store: self.clone(),
                    errors: vec![format!("{}: {err}", dir.display())],
                };
            }
        };
        let mut store = Self {
            projects: Vec::new(),
            books: Books {
                files: BTreeMap::new(),
                ..self.books.clone()
            },
            ..self.clone()
        };
        let mut errors = Vec::new();
        for (id, path) in files {
            match read_project(&id, &path) {
                Ok((project, written)) => {
                    let disk = Disk {
                        written: Some(written),
                        base: Some(Box::new(project.clone())),
                        ..Disk::default()
                    };
                    // Readable again: fixed.
                    store.books.frozen.remove(&project.id);
                    store.books.files.insert(project.id.clone(), disk);
                    let mut project = project;
                    let was = self.books.files.get(&id).and_then(|d| d.settings.clone());
                    store.own_settings(&mut project, was);
                    store.projects.push(project);
                }
                Err(err) => {
                    errors.push(format!("{id}.json: {err}"));
                    let Some(project) = self.project(&id) else {
                        continue;
                    };
                    // Told by `errors`.
                    let disk = Disk {
                        conflict: true,
                        told: true,
                        ..self.books.files.get(&id).cloned().unwrap_or_default()
                    };
                    store.books.files.insert(id, disk);
                    store.projects.push(project.clone());
                }
            }
        }
        Reread { store, errors }
    }

    fn empty() -> Self {
        Self {
            version: VERSION,
            ..Self::default()
        }
    }

    /// The store before one was ever saved: the legacy session as a project,
    /// if there is one.
    fn first_run() -> Option<Self> {
        let dir = herdr::session_dir(LEGACY);
        if !dir.exists() {
            return None;
        }
        let live = herdr::is_running(LEGACY)
            .then(|| herdr::Herdr::on_socket(herdr::socket_path(LEGACY)).workspace_list())
            .and_then(|list| list.map_err(|err| tracing::warn!("{err}")).ok());
        let session_json = std::fs::read_to_string(dir.join("session.json")).ok();
        let project = migrate(live.as_deref(), session_json.as_deref())?;
        Some(Self {
            last_active: Some(project.id.clone()),
            projects: vec![project],
            ..Self::empty()
        })
    }

    /// Write out what changed, each file atomically (temporary file, then
    /// rename). A project's file that changed outside gerdr since gerdr last
    /// read or wrote it isn't saved over, nor removed once the project is
    /// gone; the other projects save on.
    pub fn save(&mut self) {
        self.write();
    }

    /// `save`; whether the files of projects `ids` now hold what they do
    /// here. Trouble with any other file doesn't count: it has its own
    /// toast.
    pub fn save_projects(&mut self, ids: &[String]) -> bool {
        self.write();
        ids.iter().all(|id| self.on_file(id))
    }

    /// Whether project `id`'s file holds what it does here.
    fn on_file(&self, id: &str) -> bool {
        let Some(project) = self.project(id) else {
            return false;
        };
        let (books, Ok(json)) = (&self.books, serde_json::to_vec_pretty(project)) else {
            return false;
        };
        !books.legacy_frozen
            && !books.frozen.contains(id)
            && (books.files.get(id)).is_some_and(|disk| {
                let now = Some(digest(&json));
                !disk.conflict && (disk.written == now || disk.settled == now)
            })
    }

    /// Whether project `id`'s file can't take a save now: it changed since
    /// gerdr last read or wrote it, or can't be read. A reload ends that.
    pub fn file_changed(&self, id: &str) -> bool {
        let books = &self.books;
        if books.legacy_frozen || books.frozen.contains(id) {
            return true;
        }
        let path = projects_in(&books.root()).join(format!("{id}.json"));
        (books.files.get(id))
            .is_some_and(|disk| disk.conflict || on_disk(&path, disk.written) != disk.written)
    }

    /// `save`; whether all of it is on disk.
    fn write(&mut self) -> bool {
        let root = self.books.root();
        if self.books.legacy_frozen {
            let legacy = root.join("projects.json");
            tracing::warn!("not saving while {} can't be read", legacy.display());
            return false;
        }
        let mut all = true;
        if let Err(err) = self.write_state(&root.join("state.json")) {
            tracing::warn!("saving state.json: {err}");
            all = false;
        }
        let dir = projects_in(&root);
        let mut saved = Vec::new();
        for project in &self.projects {
            let id = &project.id;
            if !valid_id(id) {
                tracing::warn!("not saving project {id:?}: it isn't a valid id");
                all = false;
                continue;
            }
            let path = dir.join(format!("{id}.json"));
            if self.books.frozen.contains(id) {
                tracing::warn!("not saving over the unreadable {}", path.display());
                all = false;
                continue;
            }
            let json = match serde_json::to_vec_pretty(project) {
                Ok(json) => json,
                Err(err) => {
                    tracing::warn!("saving {}: {err}", path.display());
                    all = false;
                    continue;
                }
            };
            let disk = self.books.files.entry(id.clone()).or_default();
            let written = digest(&json);
            if disk.written == Some(written) || disk.settled == Some(written) {
                continue;
            }
            let save = keeper::Save {
                changed: match &disk.base {
                    Some(base) => keeper::differing(base, project).into_iter().collect(),
                    None => Vec::new(),
                },
                seen: disk.written,
                project: Box::new(project.clone()),
            };
            match self.books.keep(ask::SaveProject { save }) {
                Ok(Kept::Saved) => saved.push(id.clone()),
                Ok(Kept::Edited) => {
                    all = false;
                    let disk = self.books.files.entry(id.clone()).or_default();
                    if !disk.conflict {
                        tracing::warn!(
                            "{} changed outside gerdr: not saving over it",
                            path.display()
                        );
                    }
                    disk.conflict = true;
                }
                Err(err) => {
                    tracing::warn!("saving {}: {err}", path.display());
                    all = false;
                }
            }
        }
        for id in saved {
            self.file_read(&id);
        }
        // The files of the projects gone, unless edited outside gerdr.
        let gone: Vec<(String, Option<u64>)> = (self.books.files.iter())
            .filter(|(id, _)| self.project(id).is_none())
            .map(|(id, disk)| (id.clone(), disk.written))
            .collect();
        for (id, seen) in gone {
            let forget = ask::ForgetProject {
                project: id.clone(),
                seen,
            };
            match self.books.keep(forget) {
                Ok(Kept::Saved) => {}
                Ok(Kept::Edited) => {
                    tracing::warn!("project {id}'s file changed outside gerdr: not removing it");
                }
                Err(err) => {
                    tracing::warn!("removing project {id}'s file: {err}");
                    all = false;
                    if self.books.down {
                        // Asked again once the daemon runs.
                        continue;
                    }
                }
            }
            self.books.files.remove(&id);
        }
        all
    }

    /// From now on the flow daemon saves and removes the projects' files for
    /// this store, as it does for any window's (ADR 0024).
    pub fn through_daemon(&mut self) {
        self.books.daemon = true;
    }

    /// Whether the flow daemon didn't answer a save: none is asked of it
    /// until `daemon_back`.
    pub fn daemon_down(&self) -> bool {
        self.books.down
    }

    /// The flow daemon runs again: the next save asks it.
    pub fn daemon_back(&mut self) {
        self.books.down = false;
    }

    /// The ids of the projects here and of those on file.
    pub fn ids_anywhere(&self) -> BTreeSet<String> {
        let files = project_files(&projects_in(&self.books.root())).unwrap_or_default();
        (files.into_iter().map(|(id, _)| id))
            .chain(self.projects.iter().map(|p| p.id.clone()))
            .collect()
    }

    /// Project `id`'s file was saved, here or by another client: take what
    /// others changed of it, but where it changed here too. Its settings
    /// come on their own (`settings_came`).
    pub fn file_read(&mut self, id: &str) -> FileRead {
        let path = projects_in(&self.books.root()).join(format!("{id}.json"));
        let (theirs, written) = match read_project(id, &path) {
            Ok(read) => read,
            // One not saved yet has no file, and isn't gone.
            Err(_)
                if !path.exists()
                    && self.project(id).is_some()
                    && self
                        .books
                        .files
                        .get(id)
                        .is_some_and(|d| d.written.is_some()) =>
            {
                return FileRead::Gone;
            }
            Err(err) => {
                tracing::debug!("reading {}: {err}", path.display());
                return FileRead::Same;
            }
        };
        let Some(ours) = self.project(id) else {
            self.load_project(id, &path);
            return FileRead::Added;
        };
        let disk = self.books.files.get(id);
        if disk.is_some_and(|d| d.conflict || d.written == Some(written)) {
            return FileRead::Same;
        }
        let mut theirs_only = keeper::differing(ours, &theirs);
        let base = disk.and_then(|d| d.base.as_deref());
        let ours_changed = base.map_or_else(BTreeSet::new, |b| keeper::differing(b, ours));
        let fresh = disk.is_some_and(|d| d.written.is_none());
        theirs_only.retain(|key| {
            !fresh && !ours_changed.contains(key) && !keeper::SETTINGS.contains(&key.as_str())
        });
        let keys = theirs_only.iter().map(String::as_str);
        let merged = match keeper::with_fields(ours, &theirs, keys) {
            Ok(merged) => merged,
            Err(err) => {
                tracing::warn!("taking {}: {err}", path.display());
                return FileRead::Same;
            }
        };
        // With nothing but settings apart, there is nothing to save.
        let settled = (keeper::differing(&merged, &theirs).iter())
            .all(|key| keeper::SETTINGS.contains(&key.as_str()))
            .then(|| serde_json::to_vec_pretty(&merged).ok())
            .flatten()
            .map(|json| digest(&json));
        let disk = Disk {
            written: Some(written),
            settings: Some(settings::ProjectSettings::of(&theirs).stamp()),
            settled,
            base: Some(Box::new(theirs)),
            ..Disk::default()
        };
        self.books.files.insert(id.to_owned(), disk);
        if theirs_only.is_empty() {
            return FileRead::Same;
        }
        if let Some(project) = self.project_mut(id) {
            *project = merged;
        }
        FileRead::Changed
    }

    /// Project `id`'s file is gone, removed by another client: it goes here too.
    pub fn file_gone(&mut self, id: &str) {
        self.projects.retain(|p| p.id != id);
        self.books.files.remove(id);
        if self.last_active.as_deref() == Some(id) {
            self.last_active = None;
        }
    }

    /// Project `project`, just read from its file: the settings in its
    /// settings file over the file's (`settings`). But where the file's
    /// were edited since gerdr read or wrote it (`was` their stamp then),
    /// they stay, to be sent to the flow daemon: a hand edit of the file
    /// still works.
    fn own_settings(&mut self, project: &mut Project, was: Option<String>) {
        let id = project.id.clone();
        let root = self.books.root();
        let read = settings::read(&root, &id);
        let why = read.as_ref().err().map(String::as_str);
        let first = first_unreadable(&settings::path(&root, &id), why);
        if let Some(why) = why.filter(|_| first) {
            tracing::warn!("reading project {id}'s settings: {why}");
        }
        let own = read.unwrap_or(None);
        let file = settings::ProjectSettings::of(project);
        let stamp = file.stamp();
        let edited = was.is_some_and(|was| was != stamp);
        if let Some(disk) = self.books.files.get_mut(&id) {
            disk.settings = Some(stamp);
        }
        let base = own.as_ref().unwrap_or(&file).stamp();
        self.books.settings.insert(id.clone(), base);
        if edited {
            self.books.settings_out.insert(id);
        } else if let Some(own) = own {
            own.apply(project);
        }
    }

    /// The projects whose settings were edited by hand in their file since
    /// the flow daemon had them (`own_settings`): each id and its settings
    /// now, to send it. Nothing else changes them here first (ADR 0036).
    pub fn hand_edits(&mut self) -> Vec<(String, settings::ProjectSettings)> {
        let out = std::mem::take(&mut self.books.settings_out);
        (out.into_iter())
            .filter_map(|id| {
                let now = settings::ProjectSettings::of(self.project(&id)?);
                let base = self.books.settings.get(&id);
                (base != Some(&now.stamp())).then_some((id, now))
            })
            .collect()
    }

    /// Have `hand_edits` look at every project's settings.
    pub fn settings_all_out(&mut self) {
        let ids = self.projects.iter().map(|p| p.id.clone());
        self.books.settings_out.extend(ids);
    }

    /// The stamp of the flow daemon's last settings of project `id`, as
    /// heard here; none before any.
    pub fn settings_stamp(&self, id: &str) -> Option<&str> {
        self.books.settings.get(id).map(String::as_str)
    }

    /// Where project `id`'s settings file is.
    pub fn settings_file(&self, id: &str) -> PathBuf {
        settings::path(&self.books.root(), id)
    }

    /// Why project `id`'s settings file doesn't read now, if it doesn't.
    pub fn settings_unreadable(&self, id: &str) -> Option<String> {
        self.settings_now(id).err()
    }

    /// Project `id`'s settings file as it reads now; `None` without one.
    pub fn settings_now(&self, id: &str) -> Result<Option<settings::ProjectSettings>, String> {
        settings::read(&self.books.root(), id)
    }

    /// The flow daemon's settings of project `id` are `now`: here too, from
    /// now on. Whether they changed anything.
    pub fn settings_came(&mut self, id: &str, now: settings::ProjectSettings) -> bool {
        self.books.settings.insert(id.to_owned(), now.stamp());
        let Some(project) = self.project_mut(id) else {
            return false;
        };
        if settings::ProjectSettings::of(project) == now {
            return false;
        }
        let json = |p: &Project| serde_json::to_vec_pretty(p).ok().map(|j| digest(&j));
        let was = json(project);
        now.apply(project);
        let settled = json(project);
        if let Some(disk) = self.books.files.get_mut(id)
            && was.is_some()
            && (was == disk.written || was == disk.settled)
        {
            disk.settled = settled;
        }
        true
    }

    /// Whether project `id`'s settings are as the flow daemon last had them.
    pub fn settings_unchanged(&self, id: &str) -> bool {
        self.project(id).is_some_and(|p| {
            self.books.settings.get(id) == Some(&settings::ProjectSettings::of(p).stamp())
        })
    }

    /// Write `state.json` if it changed here. If another gerdr wrote it
    /// since this one last read or wrote it, its changes are merged in first.
    fn write_state(&mut self, path: &Path) -> std::io::Result<()> {
        let mut json = serde_json::to_vec_pretty(&self.state())?;
        if self.books.state == Some(digest(&json)) {
            return Ok(());
        }
        let disk = on_disk(path, self.books.state);
        if disk.is_none() && path.exists() {
            // It can't be read: writing could put defaults over what it holds.
            crate::problems::report(STATE_PROBLEM, unreadable_state(path));
            return Err(std::io::Error::other("it can't be read"));
        }
        if disk != self.books.state
            && let Ok(Some((theirs, _))) = read_state(path)
        {
            let ours = serde_json::to_value(self.state())?;
            let theirs = serde_json::to_value(theirs)?;
            let base = &self.books.state_base;
            let mut merged = merge3(Some(base), Some(&ours), Some(&theirs));
            // Not sets: a size is a pair, and nav is one ordered history
            // listing each tab once; item by item they'd mix, so ours whole.
            for key in ["window_size", "nav"] {
                if let Some(Value::Object(m)) = merged.as_mut()
                    && ours.get(key) != base.get(key)
                {
                    match ours.get(key) {
                        Some(v) => m.insert(key.to_owned(), v.clone()),
                        None => m.remove(key),
                    };
                }
            }
            match merged.map(serde_json::from_value::<State>) {
                Some(Ok(mut state)) => {
                    newest_once(&mut state.service_errors);
                    newest_once(&mut state.ignored_errors);
                    self.set_state(state)
                }
                other => tracing::warn!("merging {}: {other:?}; ours wins", path.display()),
            }
            json = serde_json::to_vec_pretty(&self.state())?;
        }
        write_atomic(path, &json)?;
        crate::problems::clear(STATE_PROBLEM);
        self.books.state = Some(digest(&json));
        self.books.state_base = serde_json::to_value(self.state())?;
        Ok(())
    }

    /// The id a new project called `name` gets. A herdr session or project
    /// file left behind by a forgotten project isn't reused.
    pub fn new_id(&self, name: &str) -> String {
        let mut taken: Vec<String> = self.projects.iter().map(|p| p.id.clone()).collect();
        loop {
            let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
            let id = slugify(name, &refs);
            let left_behind =
                herdr::session_dir(&session_name(&id)).exists() || project_file(&id).exists();
            if !left_behind || taken.len() > 1000 {
                break id;
            }
            taken.push(id);
        }
    }

    /// The project (id and name) whose home is `folder`, when `folder`
    /// holds a shared file.
    pub fn sharing(&self, folder: &Path) -> Option<(String, String)> {
        if !folder.join(shared::FILE).is_file() {
            return None;
        }
        let canon = |dir: PathBuf| crate::sys::fs::canonical(&dir).unwrap_or(dir);
        let folder = canon(folder.to_path_buf());
        let project = (self.projects.iter())
            .find(|p| home::of(p).is_some_and(|home| canon(home) == folder))?;
        Some((project.id.clone(), project.name.clone()))
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// `of` each project's workflow that feature `feature` spans: its home
    /// project's, and each linked one's by id (a project gone from the
    /// store is left out, so its repositories get none). Workflow lookups
    /// for a repository then go to its own project's, by its plain name.
    /// The shared file in the feature's folder sets its `shared::LIVE`
    /// keys over the project's (ADR 0030); one that doesn't read sets
    /// none, and `shared_error` says why.
    pub fn workflows<T: Default>(
        &self,
        feature: &crate::feature::Feature,
        of: impl Fn(&Workflow) -> T,
    ) -> crate::feature::PerProject<T> {
        let of_project = |id: &str, link: Option<&str>| {
            let p = self.project(id)?;
            Some(match feature_file(feature, link) {
                Ok(Some(file)) => {
                    let mut w = p.workflow.clone();
                    file.over(&mut w);
                    of(&w)
                }
                _ => of(&p.workflow),
            })
        };
        crate::feature::PerProject {
            home: of_project(&feature.project, None).unwrap_or_default(),
            links: (feature.links.iter())
                .filter_map(|l| {
                    Some((l.project.clone(), of_project(&l.project, Some(&l.project))?))
                })
                .collect(),
        }
    }

    /// Why a shared file of `feature`'s projects doesn't read, the first
    /// one's: its `shared::LIVE` keys are then the project's.
    pub fn shared_error(&self, feature: &crate::feature::Feature) -> Option<String> {
        (feature.folders().into_iter()).find_map(|(link, _)| feature_file(feature, link).err())
    }

    /// The repositories (or `verify::FEATURE_KEY`) whose checks come from
    /// a shared file in `feature`'s folders, per project.
    pub fn checks_from_file(
        &self,
        feature: &crate::feature::Feature,
    ) -> crate::feature::PerProject<std::collections::BTreeSet<String>> {
        let keys = |link: Option<&str>| match feature_file(feature, link) {
            Ok(Some(file)) => file.verify.into_keys().collect(),
            _ => Default::default(),
        };
        crate::feature::PerProject {
            home: keys(None),
            links: (feature.links.iter())
                .map(|l| (l.project.clone(), keys(Some(&l.project))))
                .collect(),
        }
    }

    /// The names of `feature`'s projects: its home's and each link's, an
    /// id standing in for a project gone from the store.
    pub fn names(&self, feature: &crate::feature::Feature) -> crate::feature::PerProject<String> {
        let name = |id: &str| {
            self.project(id)
                .map_or_else(|| id.to_owned(), |p| p.name.clone())
        };
        crate::feature::PerProject {
            home: name(&feature.project),
            // Those of its context repositories and of those taken out too:
            // neither needs a link.
            links: (feature.links.iter().map(|l| l.project.as_str()))
                .chain(feature.context.iter().filter_map(|c| c.project.as_deref()))
                .chain(feature.removed.iter().filter_map(|r| r.project.as_deref()))
                .map(|id| (id.to_owned(), name(id)))
                .collect(),
        }
    }

    pub fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.projects.iter_mut().find(|p| p.id == id)
    }

    /// Give project `rewrite.old` the id `rewrite.new`, and change what else
    /// the store holds of it (its paths, the state's errors and tab history;
    /// see `project_rename`). Saved by `save`: its new file written, the old
    /// one removed.
    pub fn change_id(&mut self, rewrite: &crate::projects::rename::Rewrite) -> Result<(), String> {
        let (old, new) = (rewrite.old.as_str(), rewrite.new.as_str());
        if self.project(new).is_some() {
            return Err(format!("another project has the id {new}"));
        }
        let Some(project) = self.project_mut(old) else {
            return Err(format!("no project {old}"));
        };
        let mut changed = project.clone();
        rewrite.typed(&mut changed)?;
        changed.id = new.to_owned();
        let mut service_errors = self.service_errors.clone();
        let mut ignored_errors = self.ignored_errors.clone();
        let mut nav = self.nav.clone();
        rewrite.typed(&mut service_errors)?;
        rewrite.typed(&mut ignored_errors)?;
        rewrite.typed(&mut nav)?;
        if let Some(project) = self.project_mut(old) {
            *project = changed;
        }
        self.service_errors = service_errors;
        self.ignored_errors = ignored_errors;
        self.nav = nav;
        if self.last_active.as_deref() == Some(old) {
            self.last_active = Some(new.to_owned());
        }
        Ok(())
    }

    /// Put project `project`'s workspaces in `order` (record ids) among the
    /// places they hold; those not in it (a workspace not open just now,
    /// such as the Cursor one between two windows) keep theirs, to come
    /// back there. Whether that moved any.
    pub fn order_workspaces(&mut self, project: &str, order: &[&str]) -> bool {
        let Some(project) = self.project_mut(project) else {
            return false;
        };
        let records = &mut project.workspaces;
        let place = |id: &str| order.iter().position(|o| *o == id);
        let slots: Vec<usize> = (0..records.len())
            .filter(|&i| place(&records[i].id).is_some())
            .collect();
        let mut sorted = slots.clone();
        sorted.sort_by_key(|&i| place(&records[i].id));
        if sorted == slots {
            return false;
        }
        let moved: Vec<WorkspaceRecord> = sorted.iter().map(|&i| records[i].clone()).collect();
        for (slot, record) in slots.into_iter().zip(moved) {
            records[slot] = record;
        }
        true
    }

    /// Project `project`'s workspace record `id`.
    /// Project `project`'s record of workspace `id`.
    pub fn record(&self, project: &str, id: &str) -> Option<&WorkspaceRecord> {
        self.project(project)?
            .workspaces
            .iter()
            .find(|w| w.id == id)
    }

    pub fn record_mut(&mut self, project: &str, id: &str) -> Option<&mut WorkspaceRecord> {
        self.project_mut(project)?
            .workspaces
            .iter_mut()
            .find(|w| w.id == id)
    }

    /// Project `project`'s record of herdr workspace `herdr_id`.
    pub fn herdr_record_mut(
        &mut self,
        project: &str,
        herdr_id: &str,
    ) -> Option<&mut WorkspaceRecord> {
        self.project_mut(project)?
            .workspaces
            .iter_mut()
            .find(|w| w.mirrors(herdr_id))
    }
}

impl Project {
    /// A new, empty project called `name`.
    pub fn new(id: String, name: String) -> Self {
        let now = crate::sys::clock::now_secs();
        Self {
            session: session_name(&id),
            id,
            name,
            created: now,
            last_used: now,
            state: RunState::Kept,
            workspaces: Vec::new(),
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Workflow::default(),
            shared_base: None,
        }
    }

    /// Take `shared`'s settings, its shared file's, as its base. The start
    /// commands are asked about before they run (`trust`); what features
    /// run on their own they read from the file anyway (ADR 0030).
    pub fn take_shared(&mut self, shared: &shared::Shared) {
        let shared = shared.clone();
        self.before_start = shared.before_start.clone();
        self.after_stop = shared.after_stop.clone();
        self.tickets = shared.tickets.clone();
        shared.workflow.apply(&mut self.workflow);
        self.shared_base = Some(Box::new(shared));
    }

    /// Keep a workspace of `kind` on `dir` for the first window that shows
    /// the project to open, unless one is kept so already.
    pub fn add_unopened(&mut self, dir: &Path, kind: Kind) {
        if !self.workspaces.iter().any(|w| w.unopened && w.dir == dir) {
            let id = self.new_workspace_id();
            self.workspaces
                .push(WorkspaceRecord::unopened(id, dir, kind));
        }
    }

    /// Saved commands, freed of what a launcher added to them: they would
    /// fail when run again (see `feature::agents::without_launcher`).
    fn clean_saved_commands(&mut self) {
        let clean = |command: &mut String| {
            if let Some(line) = crate::feature::agents::without_launcher(command) {
                *command = line;
            }
        };
        for record in &mut self.workspaces {
            for pane in &mut record.panes {
                pane.command.iter_mut().for_each(clean);
                pane.skip.iter_mut().for_each(clean);
            }
            for choice in &mut record.restart_choices {
                clean(&mut choice.command);
            }
        }
    }

    /// Give the workspace records saved before they had ids of their own
    /// one: their herdr workspace's id, else a new one.
    fn fill_workspace_ids(&mut self) {
        for record in &mut self.workspaces {
            if record.id.is_empty() {
                record.id = record.herdr_id.clone().unwrap_or_default();
            }
        }
        for i in 0..self.workspaces.len() {
            if self.workspaces[i].id.is_empty() {
                self.workspaces[i].id = self.new_workspace_id();
            }
        }
    }

    /// An id for a new workspace record, unlike any it has.
    pub fn new_workspace_id(&self) -> String {
        (1..)
            .map(|n| format!("g{n}"))
            .find(|id| self.workspaces.iter().all(|r| r.id != *id))
            .expect("only finitely many ids are taken")
    }

    /// Its record of herdr workspace `herdr_id`.
    pub fn herdr_record(&self, herdr_id: &str) -> Option<&WorkspaceRecord> {
        self.workspaces.iter().find(|r| r.mirrors(herdr_id))
    }
}

impl WorkspaceRecord {
    /// The record of the workspace of `kind` on `dir`, for a window to
    /// open.
    pub fn unopened(id: String, dir: &Path, kind: Kind) -> Self {
        Self {
            id,
            herdr_id: None,
            label: crate::sys::paths::folder_name(dir),
            kind,
            dir: dir.to_owned(),
            venv: VenvSetting::Auto,
            tabs: Vec::new(),
            panes: Vec::new(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
            unopened: true,
            checks_open: false,
        }
    }

    /// Whether it mirrors herdr workspace `herdr_id`.
    pub fn mirrors(&self, herdr_id: &str) -> bool {
        self.herdr_id.as_deref() == Some(herdr_id)
    }

    /// Whether it keeps its place once its windows are gone, rather than
    /// being forgotten: the Cursor workspace, opened again where it was
    /// when Cursor starts again.
    pub fn keeps_place(&self) -> bool {
        self.kind == Kind::Cursor && self.herdr_id.is_none()
    }

    /// Whether only its place is kept: nothing of it to bring back.
    pub fn is_place_only(&self) -> bool {
        self.keeps_place() && self.tabs.is_empty()
    }
}

/// What `Store::reread` found.
#[derive(Debug)]
pub struct Reread {
    pub store: Store,
    /// The files that couldn't be read, each with why, ready to show.
    pub errors: Vec<String>,
}

/// The folder of gerdr's files.
pub(crate) fn data_dir() -> PathBuf {
    home_dir().unwrap_or_default().join(".local/share/gerdr")
}

/// The folder holding a file per project.
pub fn projects_dir() -> PathBuf {
    projects_in(&data_dir())
}

fn projects_in(root: &Path) -> PathBuf {
    root.join("projects")
}

/// Project `id`'s file.
pub fn project_file(id: &str) -> PathBuf {
    projects_dir().join(format!("{id}.json"))
}

/// Whether `id` can be a project's, and so a file's name: lowercase
/// `[a-z0-9-]`, not starting with a dash, as `slugify` makes them.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The project files in `dir`, as (id, path), by name: `<id>.json`, not
/// hidden. Leftovers (`.json.tmp`, `.json.bad-<unix time>`) aren't.
fn project_files(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if name.ends_with(settings::SUFFIX) {
            continue;
        }
        if let Some(id) = name.strip_suffix(".json") {
            files.push((id.to_owned(), entry.path()));
        }
    }
    files.sort();
    Ok(files)
}

/// The project in file `path`, and a digest of its bytes; it must be
/// project `id`'s.
fn read_project(id: &str, path: &Path) -> Result<(Project, u64), String> {
    let raw = std::fs::read(path).map_err(|err| err.to_string())?;
    let mut project: Project = serde_json::from_slice(&raw).map_err(|err| err.to_string())?;
    project.fill_workspace_ids();
    project.clean_saved_commands();
    if !valid_id(&project.id) {
        return Err(format!("{:?} isn't a valid id", project.id));
    }
    if project.id != id {
        return Err(format!("id {:?} doesn't match the file name", project.id));
    }
    Ok((project, digest(&raw)))
}

/// The source of the problem of a `state.json` that can't be read.
const STATE_PROBLEM: &str = "state";

/// What the user is told of `state.json` at `path` that can't be read.
fn unreadable_state(path: &Path) -> String {
    format!(
        "gerdr can't read {}: layout, history and other state changes aren't saved until it can",
        path.display()
    )
}

/// What `state.json` at `path` holds, and a digest of its bytes; `None` if
/// there is none.
fn read_state(path: &Path) -> Result<Option<(State, u64)>, String> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
    };
    let state = serde_json::from_slice(&raw).map_err(|err| err.to_string())?;
    Ok(Some((state, digest(&raw))))
}

/// A digest of the file at `path` now: `written` if it is gone, as there is
/// nothing to lose; `None` if it can't be read.
fn on_disk(path: &Path, written: Option<u64>) -> Option<u64> {
    match std::fs::read(path) {
        Ok(raw) => Some(digest(&raw)),
        Err(err) if err.kind() == ErrorKind::NotFound => written,
        Err(_) => None,
    }
}

/// A three-way merge of `base` changed into `ours` and into `theirs`: a
/// value only one side changed takes that side's change (an add or a
/// removal alike), maps both changed merge key by key, lists both changed
/// item by item (theirs, less what ours took out, then what ours added;
/// items alike by value), anything else both changed is ours.
fn merge3(base: Option<&Value>, ours: Option<&Value>, theirs: Option<&Value>) -> Option<Value> {
    if ours == base {
        return theirs.cloned();
    }
    if theirs == base || theirs == ours {
        return ours.cloned();
    }
    if let (Some(Value::Array(o)), Some(Value::Array(t))) = (ours, theirs) {
        let b = base
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let kept = t.iter().filter(|v| !b.contains(v) || o.contains(v));
        let added = o.iter().filter(|v| !b.contains(v) && !t.contains(v));
        return Some(Value::Array(kept.chain(added).cloned().collect()));
    }
    let (Some(Value::Object(o)), Some(Value::Object(t))) = (ours, theirs) else {
        return ours.cloned();
    };
    let b = base.and_then(Value::as_object);
    let keys: BTreeSet<&String> = o
        .keys()
        .chain(t.keys())
        .chain(b.into_iter().flat_map(|b| b.keys()))
        .collect();
    let merged = keys.into_iter().filter_map(|key| {
        merge3(b.and_then(|b| b.get(key)), o.get(key), t.get(key)).map(|v| (key.clone(), v))
    });
    Some(Value::Object(merged.collect()))
}

/// An error list merged item by item (see `merge3`): newest first again,
/// and each group once, the newest, should both gerdrs have changed it.
fn newest_once(groups: &mut Vec<crate::projects::services::ErrorGroup>) {
    groups.sort_by_key(|g| std::cmp::Reverse(g.last_secs));
    let mut seen = BTreeSet::new();
    groups.retain(|g| seen.insert((g.project.clone(), g.pane_id.clone(), g.fingerprint.clone())));
}

/// Write `bytes` to `path` whole or not at all (see `ai_work::write::atomic`).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::ai_work::write::atomic(path, bytes)
}

/// Move the unreadable file at `path` out of the way of the next save, as
/// `<path>.bad-<unix time>`; whether it is out of the way.
///
/// What it did goes to the problems list (see `problems`): the user may
/// want what was in it.
pub(crate) fn set_aside(path: &Path) -> bool {
    let bad = bad_name(path, crate::sys::clock::now_secs());
    match std::fs::rename(path, &bad) {
        Ok(()) => {
            let name = bad.file_name().unwrap_or_default().to_string_lossy();
            crate::problems::report(
                "store",
                format!(
                    "{} couldn't be read: it is kept as {name} (see the log)",
                    path.display()
                ),
            );
            true
        }
        Err(err) => {
            tracing::warn!("setting {} aside: {err}", path.display());
            crate::problems::report(
                "store",
                format!(
                    "{} couldn't be read nor set aside: it won't be saved over",
                    path.display()
                ),
            );
            false
        }
    }
}

fn bad_name(path: &Path, now: u64) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".bad-{now}"));
    PathBuf::from(name)
}

impl PaneRecord {
    /// Whether what ran here ran in a feature's sandbox.
    pub fn in_sandbox(&self) -> bool {
        (self.env.iter()).any(|(key, _)| key == crate::feature::sandbox_run::SANDBOX_VAR)
    }

    /// The command to run when the pane comes back, unless the user said not
    /// to or it is never run again (see `DENY`).
    pub fn restart_command(&self) -> Option<&str> {
        // A sandbox's: outside its namespace it would reach main's database.
        if self.in_sandbox() {
            return None;
        }
        self.command
            .as_deref()
            .filter(|command| !self.skip.iter().any(|s| s == command))
            .filter(|command| !denied_command(command))
    }
}

/// A unique id for a project called `name`: lowercase `[a-z0-9-]`, with
/// `-2`, `-3`, … added if `taken` has it already.
pub fn slugify(name: &str, taken: &[&str]) -> String {
    let mut slug = String::new();
    // Anything else, however long a run of it, becomes one dash between
    // words and nothing at the ends.
    let mut gap = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            gap = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    if slug.is_empty() {
        slug = "project".to_owned();
    }
    if !taken.contains(&slug.as_str()) {
        return slug;
    }
    (2..)
        .map(|n| format!("{slug}-{n}"))
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap_or(slug)
}

/// Project `id` as its file has it, and the file's digest.
pub(crate) fn read_saved(id: &str) -> Result<(Project, u64), String> {
    read_project(id, &project_file(id))
}

/// The herdr session of a new project: `gerdr-<id>`, apart from the user's
/// own sessions.
pub fn session_name(id: &str) -> String {
    format!("gerdr-{id}")
}

/// What runs in the foreground of a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foreground {
    /// Its shell waits at its prompt (or a bare shell runs in it).
    Idle,
    /// A command worth running again, led by process `pid`.
    Busy { pid: i32, captured: Captured },
    /// Something led by process `pid` that isn't to be run again: `denied`
    /// if it is never run again (see `DENY`), else its command line can't be
    /// read back (a process title rewritten by setproctitle, like gunicorn's
    /// `gunicorn: master [app]` or celery's `[celeryd: …]`).
    Untracked { pid: i32, denied: bool },
}

/// When running a program again is out of the question.
enum Deny {
    Always,
    /// When its first word (flags aside) is one of these: it changes what
    /// is installed.
    FirstArg(&'static [&'static str]),
    /// When it runs no script: an interactive prompt.
    NoScript,
}

const NODE_CHANGES: &[&str] = &[
    "install",
    "i",
    "add",
    "remove",
    "uninstall",
    "update",
    "upgrade",
    "ci",
    "publish",
];
const PACKAGE_CHANGES: &[&str] = &[
    "install",
    "add",
    "remove",
    "uninstall",
    "update",
    "upgrade",
    "sync",
    "lock",
];

/// Programs never run again after a restart, by name: they page, reach
/// other machines, or change files or the system.
const DENY: &[(&[&str], Deny)] = &[
    // Pagers.
    (&["less", "more", "man", "most", "bat"], Deny::Always),
    // Other machines.
    (
        &["ssh", "mosh", "scp", "sftp", "rsync", "telnet"],
        Deny::Always,
    ),
    // Version control.
    (&["git", "lazygit", "gh", "tig"], Deny::Always),
    // Files.
    (&["rm", "mv", "cp", "dd", "shred"], Deny::Always),
    // Privileges.
    (&["sudo", "doas", "su"], Deny::Always),
    (
        &["npm", "pnpm", "yarn", "bun"],
        Deny::FirstArg(NODE_CHANGES),
    ),
    (
        &[
            "pip", "pip3", "uv", "poetry", "pipx", "cargo", "brew", "apt", "apt-get", "dnf", "yum",
            "pacman", "flatpak", "snap", "mise", "rustup",
        ],
        Deny::FirstArg(PACKAGE_CHANGES),
    ),
    (&["python", "python3", "node", "ipython"], Deny::NoScript),
];

/// Interpreters whose script names the program (`python3 ~/.local/bin/pip`).
const INTERPRETERS: [&str; 5] = ["python", "python3", "node", "bun", "deno"];

/// The last part of a path.
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `python3.12` is `python3`, `python3` is `python3`.
fn program_name(name: &str) -> &str {
    let base = basename(name);
    match base.strip_prefix("python3.") {
        Some(minor) if !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit()) => "python3",
        _ => base,
    }
}

/// Whether `program` run with `args` is never run again (see `DENY`).
fn denied_program(program: &str, args: &[&str]) -> bool {
    let program = program_name(program);
    let Some((_, when)) = DENY.iter().find(|(names, _)| names.contains(&program)) else {
        return false;
    };
    match when {
        Deny::Always => true,
        Deny::FirstArg(changes) => args
            .iter()
            .find(|a| !a.starts_with('-'))
            .is_some_and(|a| changes.contains(a)),
        Deny::NoScript => args.iter().all(|a| a.starts_with('-')),
    }
}

/// Whether the command line `argv` (of a process called `name`) is never
/// run again: by its program, or the script or module an interpreter runs.
fn denied(name: &str, argv: &[&str]) -> bool {
    // The process name can't tell a script from an interactive prompt.
    let always = |name: &str| {
        DENY.iter()
            .any(|(names, when)| matches!(when, Deny::Always) && names.contains(&name))
    };
    if always(program_name(name.trim_start_matches('-'))) {
        return true;
    }
    let Some((program, args)) = argv.split_first() else {
        return false;
    };
    if denied_program(program, args) {
        return true;
    }
    if !INTERPRETERS.contains(&program_name(program)) {
        return false;
    }
    match args {
        ["-m", module, rest @ ..] => denied_program(module, rest),
        [script, rest @ ..] if !script.starts_with('-') => denied_program(script, rest),
        _ => false,
    }
}

/// Whether `argv0` reads like a program, not a process title rewritten by
/// the program itself (`gunicorn: master [app]`, `[celeryd: …]`), which
/// wouldn't run.
fn usable_argv0(argv0: &str) -> bool {
    !argv0.is_empty()
        && !argv0.contains(':')
        && !argv0.starts_with('[')
        && !argv0.contains(char::is_whitespace)
}

/// What npm was run with, from the title it gives its process in place of
/// its command line (`npm exec nx run app:serve` for `npx nx run
/// app:serve`). The title holds only npm's positional arguments, unquoted,
/// so it is read back only where little is lost: `npm exec` (or `npm x`)
/// comes back as `npx`, which hands the rest to the command as it is;
/// another npm command only if no word is an option, which the title would
/// have taken out from behind its `--`. Never with secrets npm blanked out.
fn npm_title_argv(title: &str) -> Option<Vec<&str>> {
    let words: Vec<&str> = title.split_whitespace().collect();
    let ["npm", command, args @ ..] = words.as_slice() else {
        return None;
    };
    if words.iter().any(|word| word.contains("***")) {
        return None;
    }
    match (*command, args) {
        ("exec" | "x", [program, ..]) if !program.starts_with('-') => {
            Some(std::iter::once("npx").chain(args.iter().copied()).collect())
        }
        ("exec" | "x", _) => None,
        _ if args.iter().any(|arg| arg.starts_with('-')) => None,
        _ => Some(words),
    }
}

/// The words of `command`, as `shell_quote` quoted them: single quotes and
/// backslashes undone.
pub(crate) fn split_command(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                let word = word.get_or_insert_default();
                word.extend(chars.by_ref().take_while(|&c| c != '\''));
            }
            '\\' => word.get_or_insert_default().extend(chars.next()),
            c if c.is_whitespace() => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// Whether the saved `command` is never to be run again, as `DENY` says:
/// for records made before it did.
fn denied_command(command: &str) -> bool {
    let words = split_command(command);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    words.first().is_some_and(|program| denied(program, &words))
}

/// The name of the program the saved `command` comes down to: past `env`,
/// `exec` and the variables it sets, and the script or module a shell or an
/// interpreter runs (`python3 /venv/bin/aider` is `aider`); `None` for a
/// bare shell or interpreter.
pub(crate) fn command_program(command: &str) -> Option<String> {
    let words = split_command(command);
    let mut words = words
        .iter()
        .map(String::as_str)
        .skip_while(|w| matches!(*w, "env" | "exec") || w.contains('='));
    let program = program_name(words.next()?);
    if !INTERPRETERS.contains(&program) && !SHELLS.contains(&program) {
        return Some(program.to_owned());
    }
    let script = words.find(|w| !w.starts_with('-'))?;
    Some(program_name(script).to_owned())
}

/// What runs in the foreground of a pane: its idle shell, or the process
/// group leader's command line, where it runs (if not in `pane_cwd`), and
/// its environment worth restoring (from `/proc`). `None` if herdr can't
/// tell.
pub fn foreground_command(
    info: &herdr::ProcessInfo,
    pane_cwd: Option<&Path>,
) -> Option<Foreground> {
    let shell = info.shell_pid?;
    let group = info.foreground_process_group_id?;
    if group == shell {
        return Some(Foreground::Idle);
    }
    // In a pipeline the group is named after its first command.
    let leader = info
        .foreground_processes
        .iter()
        .find(|p| p.pid == group)
        .or(info.foreground_processes.first())?;
    // Login shells show up as `-zsh`; one running a script isn't idle.
    let name = leader.name.trim_start_matches('-');
    if SHELLS.contains(&name)
        && (name == "herdr" || !crate::panes::prepare::runs_script(&leader.argv))
    {
        return Some(Foreground::Idle);
    }
    let pid = leader.pid;
    let untracked = |denied| Some(Foreground::Untracked { pid, denied });
    // Without argv, the command line is trusted only as a single word: its
    // spaces can't be told from those inside an argument.
    let cmdline = leader.cmdline.trim();
    let title = match leader.argv.as_slice() {
        [title] => title.as_str(),
        [] => cmdline,
        _ => "",
    };
    let argv: Vec<&str> = if let Some(argv) = npm_title_argv(title) {
        argv
    } else if leader.argv.is_empty() {
        if cmdline.contains(char::is_whitespace) {
            let rough: Vec<&str> = cmdline.split_whitespace().collect();
            return untracked(denied(&leader.name, &rough));
        }
        Some(cmdline)
            .filter(|c| !c.is_empty())
            .into_iter()
            .collect()
    } else {
        leader.argv.iter().map(String::as_str).collect()
    };
    // A check of a Verify run belongs to that run: gerdr runs it, when asked.
    let check = argv
        .iter()
        .any(|arg| crate::feature::verify::runs_check(arg));
    if check || denied(&leader.name, &argv) {
        return untracked(true);
    }
    if !argv.first().is_some_and(|argv0| usable_argv0(argv0)) {
        return untracked(false);
    }
    let argv = crate::feature::agents::rerun_argv(&argv);
    let words: Vec<_> = argv.iter().map(|arg| shell_quote(arg)).collect();
    let cwd = leader
        .cwd
        .clone()
        .filter(|cwd| Some(cwd.as_path()) != pane_cwd);
    let environ = (u32::try_from(pid).ok())
        .and_then(|pid| crate::sys::process::environ(crate::sys::process::Pid(pid)))
        .unwrap_or_default();
    Some(Foreground::Busy {
        pid,
        captured: Captured {
            command: words.join(" "),
            cwd,
            env: environ_whitelist(&environ),
        },
    })
}

impl Store {
    /// The project whose herdr session a process runs in, from its raw
    /// `/proc/<pid>/environ`: herdr gives the processes in its panes
    /// `HERDR_SOCKET_PATH` and `HERDR_SESSION`. `None` if it has neither;
    /// `Some(None)` if they name no project of gerdr's.
    pub fn project_of_environ(&self, raw: &[u8]) -> Option<Option<&str>> {
        let mut socket = None;
        let mut session = None;
        for var in raw.split(|&b| b == 0) {
            let Some((key, value)) = std::str::from_utf8(var)
                .ok()
                .and_then(|v| v.split_once('='))
            else {
                continue;
            };
            match key {
                "HERDR_SOCKET_PATH" => socket = Some(PathBuf::from(value)),
                "HERDR_SESSION" => session = Some(value),
                _ => {}
            }
        }
        if socket.is_none() && session.is_none() {
            return None;
        }
        // The socket says which server; the session name only without one.
        let found = self.projects.iter().find(|p| match &socket {
            Some(socket) => *socket == herdr::socket_path(&p.session),
            None => session == Some(p.session.as_str()),
        });
        Some(found.map(|p| p.id.as_str()))
    }
}

/// The variables of a raw `/proc/<pid>/environ` worth restoring.
pub fn environ_whitelist(raw: &[u8]) -> Vec<(String, String)> {
    let keep = |key: &str| {
        key == "VIRTUAL_ENV"
            || key == "MISE_ENV"
            || key == crate::feature::sandbox_run::SANDBOX_VAR
            || key
                .strip_prefix("MISE_")
                .and_then(|tool| tool.strip_suffix("_VERSION"))
                .is_some_and(|tool| !tool.is_empty())
    };
    let mut vars: Vec<_> = raw
        .split(|&b| b == 0)
        .filter_map(|var| {
            let (key, value) = std::str::from_utf8(var).ok()?.split_once('=')?;
            keep(key).then(|| (key.to_owned(), value.to_owned()))
        })
        .collect();
    vars.sort();
    vars
}

/// The notice on switching to project `new` (just made, if `created`)
/// from project `old`, which keeps running.
pub fn switch_notice(new: &str, old: &str, created: bool) -> String {
    format!("{} {new} · {old} keeps running", switched(created))
}

/// The notice after switching to project `new` (just made, if `created`)
/// from `old`, which stops.
pub fn stop_notice(new: &str, old: &str, created: bool) -> String {
    format!("{} {new} · stopping {old}", switched(created))
}

/// How a switch notice starts: one notice says both that the project was
/// made and shown.
fn switched(created: bool) -> &'static str {
    if created {
        "Created and switched to"
    } else {
        "Switched to"
    }
}

/// The greeting for the local `hour` (0–23).
pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Burning the midnight oil",
    }
}

/// The local hour (0–23).
pub fn local_hour() -> u32 {
    crate::sys::clock::Local::now().map_or(12, |at| u32::try_from(at.hour).unwrap_or(12))
}

/// The project made of the session gerdr used before it had projects
/// (`gerdr`): its workspaces from the running server's metadata (`live`),
/// else from its saved `session.json`. `None` if neither has any.
pub fn migrate(
    live: Option<&[herdr::WorkspaceInfo]>,
    session_json: Option<&str>,
) -> Option<Project> {
    let from_live = live
        .map(|list| list.iter().filter_map(live_record).collect::<Vec<_>>())
        .filter(|records| !records.is_empty());
    let workspaces = from_live
        .or_else(|| session_json.map(saved_records))
        .filter(|records| !records.is_empty())?;
    let now = crate::sys::clock::now_secs();
    Some(Project {
        id: LEGACY.to_owned(),
        name: LEGACY.to_owned(),
        session: LEGACY.to_owned(),
        created: now,
        last_used: now,
        state: RunState::Kept,
        workspaces,
        before_start: String::new(),
        after_stop: String::new(),
        tickets: Vec::new(),
        workflow: Workflow::default(),
        shared_base: None,
    })
}

fn record(herdr_id: String, label: String, kind: Kind, dir: PathBuf) -> WorkspaceRecord {
    WorkspaceRecord {
        id: herdr_id.clone(),
        herdr_id: Some(herdr_id),
        label,
        kind,
        dir,
        venv: VenvSetting::Auto,
        tabs: Vec::new(),
        panes: Vec::new(),
        folded: None,
        side: None,
        restart_choices: Vec::new(),
        unopened: false,
        checks_open: false,
    }
}

/// A workspace gerdr opened, from the metadata it gave the server.
fn live_record(info: &herdr::WorkspaceInfo) -> Option<WorkspaceRecord> {
    if !info.is_gerdr() {
        return None;
    }
    let kind = if info.is_project() {
        Kind::Project
    } else {
        Kind::Terminal
    };
    Some(record(
        info.workspace_id.clone(),
        info.label.clone(),
        kind,
        info.dir()?,
    ))
}

/// The workspaces herdr saved in `session.json`. It keeps no gerdr metadata,
/// so each counts as a project.
fn saved_records(session_json: &str) -> Vec<WorkspaceRecord> {
    let saved: Value = match serde_json::from_str(session_json) {
        Ok(saved) => saved,
        Err(err) => {
            tracing::warn!("reading the gerdr session's session.json: {err}");
            return Vec::new();
        }
    };
    let workspaces = saved["workspaces"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    workspaces
        .iter()
        .filter_map(|ws| {
            let id = ws["id"].as_str()?;
            let dir = PathBuf::from(ws["identity_cwd"].as_str().filter(|d| !d.is_empty())?);
            let label = ws["custom_name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .or_else(|| Some(dir.file_name()?.to_string_lossy().into_owned()))
                .unwrap_or_else(|| dir.display().to_string());
            Some(record(id.to_owned(), label, Kind::Project, dir))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panes::layout::{Dir, SavedLeaf};
    use serde_json::json;

    // Above the kernel's pid limit, so `/proc` has nothing for them.
    const NO_PID: i32 = 2_000_000_000;

    #[test]
    fn a_workflows_retro_is_offered_unless_it_says_otherwise() {
        let workflow: Workflow = serde_json::from_str("{}").unwrap();
        assert_eq!(workflow.retro, Retro::Offer);
        assert_eq!(serde_json::to_string(&workflow).unwrap(), "{}");
        let auto: Workflow = serde_json::from_str(r#"{"retro":"auto"}"#).unwrap();
        assert_eq!(auto.retro, Retro::Auto);
        assert!(!auto.is_empty());
    }

    #[test]
    fn a_workflow_keeps_its_skills_and_any_one_setting_counts() {
        use crate::feature::Stage;
        let json = r#"{"skills":{"discover":["grilling"],"build":[]}}"#;
        let workflow: Workflow = serde_json::from_str(json).unwrap();
        assert_eq!(workflow.skills[&Stage::Discover], ["grilling"]);
        assert!(workflow.skills[&Stage::Build].is_empty());
        assert_eq!(serde_json::to_string(&workflow).unwrap(), json);
        assert!(!workflow.is_empty());
        // Machines alone were dropped on save once.
        let machines = Workflow {
            machines: [(Stage::Build, "box".to_owned())].into(),
            ..Workflow::default()
        };
        assert!(!machines.is_empty() && Workflow::default().is_empty());
    }

    #[test]
    fn a_machine_renamed_is_renamed_in_the_workflow() {
        use crate::feature::Stage;
        let mut workflow = Workflow::default();
        workflow.machines.insert(Stage::Build, "box".into());
        workflow.machines.insert(Stage::Verify, "box".into());
        workflow.machines.insert(Stage::Plan, "other".into());
        let folders = BTreeMap::from([("/here/app".to_owned(), "/there/app".to_owned())]);
        workflow
            .machine_folders
            .insert("box".into(), folders.clone());
        workflow
            .machine_folders
            .insert("other".into(), BTreeMap::new());
        assert!(workflow.rename_machine("box", "crate"));
        assert_eq!(workflow.machines[&Stage::Build], "crate");
        assert_eq!(workflow.machines[&Stage::Verify], "crate");
        assert_eq!(workflow.machines[&Stage::Plan], "other");
        assert_eq!(workflow.machine_folders.get("crate"), Some(&folders));
        assert!(!workflow.machine_folders.contains_key("box"));
        assert!(workflow.machine_folders.contains_key("other"));
        // A project that never named it is left be.
        assert!(!workflow.rename_machine("box", "crate"));
        assert!(!Workflow::default().rename_machine("box", "crate"));
    }

    #[test]
    fn a_saved_github_workspace_opens_as_a_project() {
        assert_eq!(
            serde_json::from_value::<Kind>(json!("github")).unwrap(),
            Kind::Project
        );
        assert_eq!(
            serde_json::to_value(Kind::Project).unwrap(),
            json!("project")
        );
    }

    fn process(pid: i32, name: &str, argv: &[&str], cmdline: &str, cwd: &str) -> herdr::Process {
        herdr::Process {
            pid,
            name: name.into(),
            argv: argv.iter().map(|&a| a.into()).collect(),
            cmdline: cmdline.into(),
            cwd: Some(PathBuf::from(cwd)),
        }
    }

    fn info(shell: i32, group: i32, processes: Vec<herdr::Process>) -> herdr::ProcessInfo {
        herdr::ProcessInfo {
            shell_pid: Some(shell),
            foreground_process_group_id: Some(group),
            foreground_processes: processes,
        }
    }

    /// A state.json from before the open features were kept by project
    /// still loads: their old list is let go.
    #[test]
    fn the_old_open_features_list_is_let_go() {
        let json = r#"{"version": 1, "repo_open_groups": ["login"]}"#;
        let state: State = serde_json::from_str(json).unwrap();
        assert!(state.open_feature_groups.is_empty());
        let json = r#"{"version": 1, "open_feature_groups": {"api": ["login"]}}"#;
        let state: State = serde_json::from_str(json).unwrap();
        assert!(state.open_feature_groups["api"].contains("login"));
    }

    #[test]
    fn a_features_own_shared_file_gives_what_it_runs_over_the_projects() {
        use crate::features::fixtures::{feature, repo};
        let tmp = fixtures::TempDir::new();
        let (root, dir) = (tmp.0.join("app"), tmp.0.join("app/.features/f"));
        let file = |folder: &Path, text: &str| {
            std::fs::create_dir_all(folder.join(".gerdr")).unwrap();
            std::fs::write(folder.join(shared::FILE), format!("name = \"app\"\n{text}")).unwrap();
        };
        let mut store = sample();
        let w = &mut store.projects[0].workflow;
        w.verify.insert("api".into(), vec!["old test".into()]);
        w.verify.insert("web".into(), vec!["npm test".into()]);
        w.run.insert("api".into(), vec!["make run".into()]);
        let mut api = repo("api", true);
        api.worktree = dir.clone();
        let mut f = feature("f", vec![api], 0);
        (f.project, f.root, f.dir) = ("api".into(), root.clone(), dir.clone());
        let verify = |store: &Store, f: &crate::feature::Feature| {
            store
                .workflows(f, |w| (w.verify.clone(), w.verify_timeout))
                .home
        };
        // No file: the project's.
        assert_eq!(verify(&store, &f).0["api"], ["old test"]);
        // The branch's file, per repository, over the project's.
        file(&root, "[workflow.verify]\napi = [\"main test\"]\n");
        file(
            &dir,
            "[workflow]\nverify_timeout = 600\n\n[workflow.verify]\napi = [\"branch test\"]\n",
        );
        let (checks, timeout) = verify(&store, &f);
        assert_eq!(checks["api"], ["branch test"]);
        assert_eq!(checks["web"], ["npm test"]);
        assert_eq!(timeout, Some(600));
        assert_eq!(
            store.workflows(&f, |w| w.run.clone()).home["api"],
            ["make run"]
        );
        assert!(store.checks_from_file(&f).home.contains("api"));
        assert_eq!(store.shared_error(&f), None);
        // Changed again, it is read again.
        file(
            &dir,
            "[workflow.verify]\napi = [\"branch test\", \"lint\"]\n",
        );
        assert_eq!(verify(&store, &f).0["api"], ["branch test", "lint"]);
        // One that doesn't read: the project's lists, and why.
        file(&dir, "[workflow.verify\n");
        assert_eq!(verify(&store, &f).0["api"], ["old test"]);
        assert!(store.shared_error(&f).is_some());
        // A home folder that isn't a repository: the home's file.
        f.repos[0].worktree = dir.join("api");
        assert_eq!(verify(&store, &f).0["api"], ["main test"]);
    }

    fn sample() -> Store {
        let layout = SavedNode::Split {
            dir: Dir::Right,
            ratio: 0.6,
            first: Box::new(SavedNode::Leaf(SavedLeaf::Zed)),
            second: Box::new(SavedNode::Split {
                dir: Dir::Down,
                ratio: 0.5,
                first: Box::new(SavedNode::Leaf(SavedLeaf::Herdr {
                    pane_id: "w1:p1".into(),
                    chat: false,
                })),
                second: Box::new(SavedNode::Leaf(SavedLeaf::App {
                    command: "firefox https://a.b".into(),
                })),
            }),
        };
        Store {
            version: VERSION,
            last_active: Some("api".into()),
            quit_choice: Some(QuitChoice::Stops(Stops {
                session: false,
                apps: true,
                flow: false,
            })),
            stop_picks: Some(Stops {
                session: true,
                apps: false,
                flow: false,
            }),
            cursor_history: History::default(),
            ci_watched: Default::default(),
            repo_grouping: Grouping::Folders,
            open_feature_groups: BTreeMap::from([(
                "api".to_string(),
                BTreeSet::from(["login".to_string()]),
            )]),
            criteria_folded: true,
            criteria_passed: true,
            paused_agents: Vec::new(),
            sidebar_width: Some(280),
            dock_share: Some(0.6),
            window_size: Some((1600, 1000)),
            service_anchors: BTreeMap::new(),
            service_errors: Vec::new(),
            ignored_errors: Vec::new(),
            criteria_folds: BTreeMap::new(),
            machine_last: BTreeMap::from([("ZenBook".into(), "lga@zenbook-home".into())]),
            machine_ids: BTreeMap::from([("ZenBook".into(), vec!["18e5".into()])]),
            nav: {
                let mut nav = NavHistory::default();
                nav.visit(
                    Some(Visit::Parked {
                        project: "api".into(),
                        workspace: "w1".into(),
                        herdr_tab: Some("w1:t1".into()),
                        index: 0,
                        label: "api › 1 zsh".into(),
                    }),
                    |_| true,
                );
                nav
            },
            books: Books::default(),
            projects: vec![Project {
                id: "api".into(),
                name: "API".into(),
                session: session_name("api"),
                created: 100,
                last_used: 200,
                state: RunState::Stopped,
                workspaces: vec![WorkspaceRecord {
                    id: "w1".into(),
                    herdr_id: Some("w1".into()),
                    label: "services-api".into(),
                    kind: Kind::Project,
                    dir: "/work/services-api".into(),
                    venv: VenvSetting::Path("/work/services-api/.venv".into()),
                    tabs: vec![TabRecord {
                        doc: None,
                        herdr_tab: Some("w1:t1".into()),
                        layout,
                        label: None,
                    }],
                    panes: vec![PaneRecord {
                        pane_id: "w1:p1".into(),
                        tab: 0,
                        index: 1,
                        command: Some("npm run dev".into()),
                        cwd: Some("/work/services-api/web".into()),
                        env: vec![("VIRTUAL_ENV".into(), "/v".into())],
                        skip: vec!["rm -rf build".into()],
                        shared: None,
                        last: None,
                    }],
                    folded: None,
                    side: None,
                    restart_choices: Vec::new(),
                    unopened: false,
                    checks_open: false,
                }],
                before_start: "docker compose up -d".into(),
                after_stop: "docker compose down".into(),
                tickets: Vec::new(),
                workflow: Default::default(),
                shared_base: None,
            }],
        }
    }

    #[test]
    fn workspaces_take_the_order_given() {
        let mut store = sample();
        let workspaces = &mut store.projects[0].workspaces;
        for id in ["w2", "w3"] {
            workspaces.push(record(id.into(), id.into(), Kind::Project, "/w".into()));
        }
        assert!(!store.order_workspaces("api", &["w1", "w2", "w3"]));
        assert!(store.order_workspaces("api", &["w3", "w1"]));
        let ids: Vec<&str> = store.projects[0]
            .workspaces
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        // w2, not open, keeps its place between them.
        assert_eq!(ids, ["w3", "w2", "w1"]);
        assert!(!store.order_workspaces("api", &["w3", "w1"]));
    }

    #[test]
    fn only_the_cursor_workspace_keeps_its_place() {
        let mut cursor = record("g1".into(), "Cursor".into(), Kind::Cursor, "/w".into());
        // In herdr: herdr keeps it.
        assert!(!cursor.keeps_place());
        cursor.herdr_id = None;
        assert!(cursor.keeps_place() && cursor.is_place_only());
        cursor.tabs = sample().projects[0].workspaces[0].tabs.clone();
        assert!(cursor.keeps_place() && !cursor.is_place_only());
        let project = record("g2".into(), "api".into(), Kind::Project, "/w".into());
        assert!(!project.keeps_place() && !project.is_place_only());
    }

    #[test]
    fn store_round_trips() {
        let store = sample();
        let json = serde_json::to_string(&store).unwrap();
        assert_eq!(serde_json::from_str::<Store>(&json).unwrap(), store);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let old = json!({
            "version": 1,
            "projects": [{
                "id": "a",
                "name": "A",
                "session": "gerdr-a",
                "created": 1,
                "last_used": 2,
                "workspaces": [{
                    "herdr_id": "w1",
                    "label": "a",
                    "kind": "terminal",
                    "dir": "/a",
                    "panes": [{"pane_id": "w1:p1"}],
                }],
            }],
        });
        let store: Store = serde_json::from_value(old).unwrap();
        assert_eq!(store.last_active, None);
        assert_eq!(store.quit_choice, None);
        let project = store.project("a").unwrap();
        assert_eq!(project.state, RunState::Kept);
        assert_eq!(project.before_start, "");
        assert_eq!(project.after_stop, "");
        let ws = &project.workspaces[0];
        assert_eq!(ws.venv, VenvSetting::Auto);
        assert!(ws.tabs.is_empty());
        assert_eq!(
            ws.panes[0],
            PaneRecord {
                pane_id: "w1:p1".into(),
                ..PaneRecord::default()
            }
        );
    }

    #[test]
    fn records_get_ids_of_their_own() {
        let old = json!({
            "version": 1,
            "projects": [{
                "id": "a",
                "name": "A",
                "session": "gerdr-a",
                "created": 1,
                "last_used": 2,
                "workspaces": [
                    {"herdr_id": "w1", "label": "a", "kind": "terminal", "dir": "/a"},
                    {"label": "b", "kind": "project", "dir": "/b"},
                    {"id": "g7", "label": "c", "kind": "project", "dir": "/c"},
                ],
            }],
        });
        let mut store: Store = serde_json::from_value(old).unwrap();
        store
            .projects
            .iter_mut()
            .for_each(Project::fill_workspace_ids);
        let records = &store.project("a").unwrap().workspaces;
        let ids: Vec<_> = records
            .iter()
            .map(|r| (r.id.as_str(), r.herdr_id.as_deref()))
            .collect();
        assert_eq!(ids, [("w1", Some("w1")), ("g1", None), ("g7", None)]);
        assert_eq!(serde_json::to_value(Kind::Cursor).unwrap(), json!("cursor"));
        // Without a herdr workspace, it saves without one.
        let json = serde_json::to_value(&records[1]).unwrap();
        assert!(json.get("herdr_id").is_none());
        let back: WorkspaceRecord = serde_json::from_value(json).unwrap();
        assert_eq!(back, records[1]);
        assert_eq!(
            store
                .project("a")
                .unwrap()
                .herdr_record("w1")
                .map(|r| &r.id),
            Some(&"w1".to_owned())
        );
    }

    #[test]
    fn finds_records() {
        let mut store = sample();
        assert!(store.project("nope").is_none());
        store.project_mut("api").unwrap().name = "Api".into();
        assert_eq!(store.project("api").unwrap().name, "Api");
        store.record_mut("api", "w1").unwrap().venv = VenvSetting::Off;
        assert_eq!(store.projects[0].workspaces[0].venv, VenvSetting::Off);
        assert!(store.record_mut("api", "w2").is_none());
        assert!(store.record_mut("nope", "w1").is_none());
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("My Project", &[]), "my-project");
        assert_eq!(slugify("  --Services  API__v2!! ", &[]), "services-api-v2");
        assert_eq!(slugify("Café Ünïcode", &[]), "caf-n-code");
        assert_eq!(slugify("日本語", &[]), "project");
        assert_eq!(slugify("", &["project"]), "project-2");
        assert_eq!(slugify("api", &["api", "api-2"]), "api-3");
        assert_eq!(slugify("api", &["api-2"]), "api");
        assert_eq!(session_name("api"), "gerdr-api");
    }

    #[test]
    fn a_command_comes_down_to_its_program() {
        let program = |command| command_program(command);
        assert_eq!(program("claude --resume x").as_deref(), Some("claude"));
        assert_eq!(program("/usr/bin/claude").as_deref(), Some("claude"));
        assert_eq!(program("FOO=1 env exec codex").as_deref(), Some("codex"));
        assert_eq!(
            program("python3.12 /venv/bin/aider --yes").as_deref(),
            Some("aider")
        );
        assert_eq!(program("python -m aider").as_deref(), Some("aider"));
        assert_eq!(
            program("bash ./runlocal.sh").as_deref(),
            Some("runlocal.sh")
        );
        assert_eq!(program("python3"), None);
        assert_eq!(program(""), None);
    }

    #[test]
    fn a_saved_cursor_command_loads_without_its_launchers_words() {
        let dir = scratch("launcher-words");
        std::fs::create_dir_all(&dir).unwrap();
        let line = "/b/cursor-agent --use-system-ca /v/index.js --trust --resume id";
        let mut project = sample().projects[0].clone();
        project.id = "web".into();
        project.workspaces.truncate(1);
        project.workspaces[0].panes = vec![PaneRecord {
            command: Some(line.into()),
            skip: vec![line.into()],
            ..PaneRecord::default()
        }];
        project.workspaces[0].restart_choices = vec![RestartChoice {
            command: line.into(),
            restart: true,
        }];
        let path = dir.join("web.json");
        std::fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let record = read_project("web", &path).unwrap().0.workspaces.remove(0);
        let clean = "/b/cursor-agent --trust --resume id";
        assert_eq!(record.panes[0].command.as_deref(), Some(clean));
        assert_eq!(record.panes[0].skip, [clean]);
        assert_eq!(record.restart_choices[0].command, clean);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restart_command_honours_skip() {
        let mut pane = PaneRecord {
            command: Some("npm run dev".into()),
            ..PaneRecord::default()
        };
        assert_eq!(pane.restart_command(), Some("npm run dev"));
        pane.skip.push("cargo watch".into());
        assert_eq!(pane.restart_command(), Some("npm run dev"));
        pane.skip.push("npm run dev".into());
        assert_eq!(pane.restart_command(), None);
        pane.command = None;
        assert_eq!(pane.restart_command(), None);
        // Saved before such commands were left out.
        pane.command = Some("'/usr/bin/less' app.log".into());
        assert_eq!(pane.restart_command(), None);
        pane.command = Some("sudo dnf upgrade".into());
        assert_eq!(pane.restart_command(), None);
    }

    /// The command `fg` would run again.
    fn busy(fg: Option<Foreground>) -> Captured {
        match fg {
            Some(Foreground::Busy { captured, .. }) => captured,
            other => panic!("not busy: {other:?}"),
        }
    }

    #[test]
    fn idle_shell_runs_nothing() {
        let idle = info(
            NO_PID,
            NO_PID,
            vec![process(
                NO_PID,
                "zsh",
                &["/usr/bin/zsh"],
                "/usr/bin/zsh",
                "/w",
            )],
        );
        assert_eq!(foreground_command(&idle, None), Some(Foreground::Idle));
        // herdr can't tell: neither idle nor busy.
        assert_eq!(
            foreground_command(&herdr::ProcessInfo::default(), None),
            None
        );
        let unknown = herdr::ProcessInfo {
            foreground_process_group_id: None,
            ..info(NO_PID, NO_PID + 1, Vec::new())
        };
        assert_eq!(foreground_command(&unknown, None), None);
        assert_eq!(
            foreground_command(&info(NO_PID, NO_PID + 1, Vec::new()), None),
            None
        );
        // A shell started from the shell is no command to run again.
        let nested = info(
            NO_PID,
            NO_PID + 1,
            vec![process(NO_PID + 1, "-bash", &["-bash"], "-bash", "/w")],
        );
        assert_eq!(foreground_command(&nested, None), Some(Foreground::Idle));
        let herdr = info(
            NO_PID,
            NO_PID + 1,
            vec![process(NO_PID + 1, "herdr", &["herdr"], "herdr", "/w")],
        );
        assert_eq!(foreground_command(&herdr, None), Some(Foreground::Idle));
    }

    #[test]
    fn shell_running_a_script_is_busy() {
        let script = info(
            NO_PID,
            NO_PID + 1,
            vec![process(
                NO_PID + 1,
                "sh",
                &["sh", "runlocal.sh"],
                "sh runlocal.sh",
                "/w",
            )],
        );
        assert!(matches!(
            foreground_command(&script, None),
            Some(Foreground::Busy { captured, .. }) if captured.command == "sh runlocal.sh"
        ));
    }

    #[test]
    fn busy_pane_runs_its_leader() {
        let dir = "/home/me/services-api";
        let busy_info = info(
            NO_PID,
            NO_PID + 1,
            vec![process(
                NO_PID + 1,
                "sleep",
                &["sleep", "999"],
                "sleep 999",
                dir,
            )],
        );
        assert_eq!(
            foreground_command(&busy_info, Some(Path::new(dir))),
            Some(Foreground::Busy {
                pid: NO_PID + 1,
                captured: Captured {
                    command: "sleep 999".into(),
                    cwd: None,
                    env: Vec::new(),
                }
            })
        );
        // Elsewhere than the pane's folder, it runs there again.
        let moved = busy(foreground_command(&busy_info, Some(Path::new("/home/me"))));
        assert_eq!(moved.cwd, Some(PathBuf::from(dir)));
        assert_eq!(
            busy(foreground_command(&busy_info, None)).cwd,
            Some(dir.into())
        );

        let quoted = info(
            NO_PID,
            NO_PID + 1,
            vec![process(
                NO_PID + 1,
                "python",
                &["python", "-c", "print('hi there')", "a b"],
                "",
                dir,
            )],
        );
        assert_eq!(
            busy(foreground_command(&quoted, None)).command,
            r"python -c 'print('\''hi there'\'')' 'a b'"
        );
    }

    #[test]
    fn pipeline_runs_its_group_leader() {
        let pipeline = info(
            NO_PID,
            NO_PID + 2,
            vec![
                process(NO_PID + 3, "grep", &["grep", "x"], "grep x", "/w"),
                process(
                    NO_PID + 2,
                    "tail",
                    &["tail", "-f", "log"],
                    "tail -f log",
                    "/w",
                ),
            ],
        );
        assert_eq!(
            busy(foreground_command(&pipeline, None)).command,
            "tail -f log"
        );
        // No leader among them: the first one stands for the group.
        let leaderless = info(NO_PID, NO_PID + 9, pipeline.foreground_processes.clone());
        assert_eq!(
            busy(foreground_command(&leaderless, None)).command,
            "grep x"
        );
    }

    #[test]
    fn falls_back_to_a_one_word_cmdline() {
        let one = |cmdline: &str| {
            let fg = info(
                NO_PID,
                NO_PID + 1,
                vec![process(NO_PID + 1, "server", &[], cmdline, "/w")],
            );
            foreground_command(&fg, None)
        };
        assert_eq!(busy(one(" ./server ")).command, "./server");
        // Its spaces can't be told from those in an argument.
        let untracked = Some(Foreground::Untracked {
            pid: NO_PID + 1,
            denied: false,
        });
        assert_eq!(one("node server.js --port 3000"), untracked);
        assert_eq!(one(""), untracked);
        assert_eq!(one("gunicorn:"), untracked);
        assert_eq!(
            one("less notes.md"),
            Some(Foreground::Untracked {
                pid: NO_PID + 1,
                denied: true,
            })
        );
    }

    #[test]
    fn rewritten_process_titles_are_untracked() {
        let titled = |name: &str, argv: &[&str]| {
            let fg = info(
                NO_PID,
                NO_PID + 1,
                vec![process(NO_PID + 1, name, argv, "", "/w")],
            );
            foreground_command(&fg, None)
        };
        let untracked = Some(Foreground::Untracked {
            pid: NO_PID + 1,
            denied: false,
        });
        assert_eq!(
            titled("gunicorn", &["gunicorn: master [app.wsgi]"]),
            untracked
        );
        assert_eq!(
            titled(
                "celery",
                &["[celeryd: w1@host:MainProcess] -active- (worker)"]
            ),
            untracked
        );
        assert_eq!(titled("postgres", &["postgres: writer"]), untracked);
        assert!(usable_argv0("/usr/bin/gunicorn"));
        assert!(usable_argv0("./manage.py"));
        assert!(!usable_argv0(""));
        assert!(!usable_argv0("[kworker]"));
        assert!(!usable_argv0("nginx: master"));
        assert!(!usable_argv0("my app"));
    }

    #[test]
    fn npm_titles_are_read_back() {
        let titled = |argv: &[&str], cmdline: &str| {
            let fg = info(
                NO_PID,
                NO_PID + 1,
                vec![process(NO_PID + 1, "npm exec nx run", argv, cmdline, "/w")],
            );
            match foreground_command(&fg, None) {
                Some(Foreground::Busy { captured, .. }) => Some(captured.command),
                _ => None,
            }
        };
        let title = "npm exec nx run ao-app:serve:local";
        assert_eq!(
            titled(&[title], title).as_deref(),
            Some("npx nx run ao-app:serve:local")
        );
        // Known by the command line alone too.
        assert_eq!(
            titled(&[], title).as_deref(),
            Some("npx nx run ao-app:serve:local")
        );
        assert_eq!(
            titled(&["npm exec vite --port 3000"], "").as_deref(),
            Some("npx vite --port 3000")
        );
        assert_eq!(titled(&["npm run dev"], "").as_deref(), Some("npm run dev"));
        // `npm run dev -- --port 3000`: without its `--`, npm takes the flag.
        assert_eq!(titled(&["npm run dev --port 3000"], ""), None);
        assert_eq!(titled(&["npm exec"], ""), None);
        assert_eq!(titled(&["npm install"], ""), None);
        assert_eq!(titled(&["npm exec x https://***@host"], ""), None);
    }

    #[test]
    fn denies_what_must_not_run_again() {
        let no = |argv: &[&str]| denied(argv[0], argv);
        for argv in [
            &["less", "+F", "log"][..],
            &["/usr/bin/less", "log"],
            &["bat", "README.md"],
            &["ssh", "host"],
            &["git", "rebase", "-i"],
            &["rm", "-rf", "build"],
            &["sudo", "make", "install"],
            &["npm", "install"],
            &["npm", "i", "left-pad"],
            &["pnpm", "--silent", "add", "x"],
            &["bun", "publish"],
            &["cargo", "install", "ripgrep"],
            &["uv", "sync"],
            &["pip3", "install", "-r", "requirements.txt"],
            &["apt-get", "upgrade"],
            &["mise", "install"],
            &["python3"],
            &["python3.12", "-q"],
            &["node", "--inspect"],
            &["ipython"],
            // Scripts and modules run by an interpreter.
            &["python3", "/home/me/.local/bin/pip", "install", "x"],
            &["node", "/usr/lib/node_modules/.bin/npm", "install"],
            &["python", "-m", "pip", "install", "x"],
        ] {
            assert!(no(argv), "{argv:?}");
        }
        for argv in [
            &["npm", "run", "dev"][..],
            &["pnpm", "dev"],
            &["cargo", "run", "--release"],
            &["cargo", "watch", "-x", "test"],
            &["uv", "run", "manage.py", "runserver"],
            &["mise", "run", "dev"],
            &["python", "manage.py", "runserver"],
            &["python3", "-m", "http.server"],
            &["python", "-c", "print(1)"],
            &["node", "server.js"],
            &["watch", "-n1", "date"],
            &["celery", "-A", "app", "worker"],
            &["tail", "-f", "log"],
            &["gitk"],
            &["npm"],
            // Editors, full-screen tools and coding agents come back.
            &["nvim", "src/main.rs"],
            &["htop"],
            &["tmux", "attach"],
            &["claude", "--resume"],
            &["cursor-agent"],
            &["python3", "/home/me/.local/bin/aider", "--model", "x"],
            &["node", "/usr/lib/node_modules/.bin/codex"],
        ] {
            assert!(!no(argv), "{argv:?}");
        }
        // By the process name alone, too.
        assert!(denied("less", &["/opt/pager-wrapper"]));
        // But a name can't tell a script from a prompt.
        assert!(!denied("python3", &["[celeryd: x]"]));

        let denied_fg = info(
            NO_PID,
            NO_PID + 1,
            vec![process(NO_PID + 1, "less", &["less", "x.log"], "", "/w")],
        );
        assert_eq!(
            foreground_command(&denied_fg, None),
            Some(Foreground::Untracked {
                pid: NO_PID + 1,
                denied: true,
            })
        );
    }

    #[test]
    fn splits_quoted_commands() {
        assert_eq!(
            split_command(r"python -c 'print('\''hi there'\'')' 'a b'  c\ d"),
            ["python", "-c", "print('hi there')", "a b", "c d"]
        );
        assert!(split_command("  ").is_empty());
        assert_eq!(split_command("''"), [""]);
        assert!(denied_command("'less' x"));
        assert!(!denied_command("'npm' run dev"));
        assert!(!denied_command(""));
    }

    #[test]
    fn finds_the_project_of_a_process() {
        let mut store = sample();
        store.projects.push(Project {
            id: "old".into(),
            session: LEGACY.into(),
            ..store.projects[0].clone()
        });
        let socket = herdr::socket_path(&session_name("api"));
        let environ = |vars: &[&str]| {
            let mut raw = b"PATH=/usr/bin\0HOME=/home/me\0".to_vec();
            for var in vars {
                raw.extend_from_slice(var.as_bytes());
                raw.push(0);
            }
            raw
        };
        let api = format!("HERDR_SOCKET_PATH={}", socket.display());
        assert_eq!(
            store.project_of_environ(&environ(&[&api, "HERDR_SESSION=x"])),
            Some(Some("api"))
        );
        assert_eq!(
            store.project_of_environ(&environ(&["HERDR_SESSION=gerdr"])),
            Some(Some("old"))
        );
        // Another herdr session's: not one of gerdr's projects.
        assert_eq!(
            store.project_of_environ(&environ(&["HERDR_SOCKET_PATH=/tmp/herdr.sock"])),
            Some(None)
        );
        assert_eq!(store.project_of_environ(&environ(&[])), None);
        assert_eq!(store.project_of_environ(b""), None);
    }

    /// A folder of its own for a test, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `store`, kept under `root`.
    fn at(root: &Path, store: Store) -> Store {
        Store {
            books: Books {
                root: Some(root.to_owned()),
                ..Books::default()
            },
            ..store
        }
    }

    #[test]
    fn a_broken_settings_file_is_logged_once_until_it_reads() {
        let path = scratch("broken-settings").join("web.settings.json");
        assert!(first_unreadable(&path, Some("EOF")));
        // Read again, by a store read anew: still the one error.
        assert!(!first_unreadable(&path, Some("EOF")));
        assert!(first_unreadable(&path, Some("other")));
        assert!(!first_unreadable(&path, None));
        assert!(first_unreadable(&path, Some("other")));
    }

    #[test]
    fn settings_come_from_their_file_and_only_a_hand_edit_is_to_send() {
        let root = scratch("settings");
        at(&root, two()).save();
        let mut own = settings::ProjectSettings::of(&two().projects[1]);
        own.before_start = "make up".into();
        settings::write(&root, "web", &own).unwrap();
        let (mut store, _) = Store::load_from(&root, || None);
        assert_eq!(store.project("web").unwrap().before_start, "make up");
        // Settings files aren't projects.
        assert_eq!(store.projects.len(), 2);
        store.save();
        assert!(store.hand_edits().is_empty());
        assert_eq!(store.settings_stamp("web"), Some(own.stamp().as_str()));

        // Saved by the daemon: heard here.
        let mut now = own.clone();
        now.workflow.allow_same_reviewer = true;
        assert!(store.settings_came("web", now.clone()));
        assert!(store.project("web").unwrap().workflow.allow_same_reviewer);
        store.save();
        assert!(store.hand_edits().is_empty());

        // Changed on the web since: not worth a write, and no hand edit.
        let before = std::fs::read(root.join("projects/web.json")).unwrap();
        let mut web = now.clone();
        web.before_start = "make web".into();
        settings::write(&root, "web", &web).unwrap();
        assert!(store.settings_came("web", web.clone()));
        assert!(store.save_projects(&["web".into()]));
        assert_eq!(
            std::fs::read(root.join("projects/web.json")).unwrap(),
            before
        );
        let mut reread = store.reread().store;
        assert_eq!(reread.project("web").unwrap().before_start, "make web");
        assert!(reread.hand_edits().is_empty());
        let own = web;

        // An edit of the project file by hand stays, to be sent on a reload.
        let path = root.join("projects/web.json");
        let mut file: Project = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file.after_stop = "make down".into();
        std::fs::write(&path, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
        let Reread {
            store: mut reread, ..
        } = store.reread();
        assert_eq!(reread.project("web").unwrap().after_stop, "make down");
        let out = reread.hand_edits();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.after_stop, "make down");
        assert_eq!(reread.settings_stamp("web"), Some(own.stamp().as_str()));

        // A project gone takes its settings file along.
        reread.projects.retain(|p| p.id != "web");
        reread.save();
        assert!(!settings::path(&root, "web").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `sample` with a second project.
    fn two() -> Store {
        let mut store = sample();
        let web = Project {
            id: "web".into(),
            name: "Web".into(),
            session: session_name("web"),
            ..store.projects[0].clone()
        };
        store.projects.push(web);
        store
    }

    /// The names in folder `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    fn inode(path: &Path) -> u64 {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).unwrap().ino()
    }

    #[test]
    fn what_another_client_saves_comes_in_beside_what_changed_here() {
        let root = scratch("file-read");
        let mut store = two();
        store.books.root = Some(root.clone());
        store.save();
        assert_eq!(store.file_read("web"), FileRead::Same);
        // Another client's rename, over what this store saw.
        let path = root.join("projects/web.json");
        let mut theirs = store.project("web").unwrap().clone();
        theirs.name = "Site".into();
        let seen = Some(digest(&std::fs::read(&path).unwrap()));
        let save = keeper::Save {
            project: Box::new(theirs),
            changed: vec!["name".into()],
            seen,
        };
        let mut daemon = keeper::Keeper::default();
        assert_eq!(daemon.save(&root, &save), Ok(Kept::Saved));
        store.project_mut("web").unwrap().last_used = 99;
        assert_eq!(store.file_read("web"), FileRead::Changed);
        let web = store.project("web").unwrap();
        assert_eq!((web.name.as_str(), web.last_used), ("Site", 99));
        // What changed here still saves.
        assert!(store.save_projects(&["web".into()]));
        assert!(std::fs::read_to_string(&path).unwrap().contains("99"));

        // One added elsewhere, one removed, and one here not saved yet.
        let mut added = store.project("web").unwrap().clone();
        added.id = "new".into();
        let save = keeper::Save {
            project: Box::new(added),
            changed: Vec::new(),
            seen: None,
        };
        assert_eq!(daemon.save(&root, &save), Ok(Kept::Saved));
        assert_eq!(store.file_read("new"), FileRead::Added);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(store.file_read("web"), FileRead::Gone);
        store.file_gone("web");
        let mut unsaved = store.project("new").unwrap().clone();
        unsaved.id = "unsaved".into();
        store.projects.push(unsaved);
        assert_eq!(store.file_read("unsaved"), FileRead::Same);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loading_says_what_it_found() {
        let root = scratch("load");
        let dir = root.join("projects");
        let none = || None;

        assert_eq!(
            Store::load_from(&root, none),
            (Store::empty(), Loaded::Empty)
        );
        let (migrated, loaded) = Store::load_from(&root, || Some(sample()));
        assert_eq!((migrated, loaded), (sample(), Loaded::Migrated));
        // On disk only once saved.
        assert!(!dir.exists());

        at(&root, two()).save();
        assert_eq!(names(&dir), ["api.json", "web.json"]);
        assert_eq!(
            std::fs::read(dir.join("api.json")).unwrap(),
            serde_json::to_vec_pretty(&two().projects[0]).unwrap()
        );
        assert_eq!(Store::load_from(&root, none), (two(), Loaded::File));

        // Leftovers and hidden files aren't projects.
        for name in ["x.json.tmp", "x.json.bad-1", ".x.json", "x.txt"] {
            std::fs::write(dir.join(name), b"{ not json").unwrap();
        }
        assert_eq!(Store::load_from(&root, none), (two(), Loaded::File));
        assert_eq!(names(&dir).len(), 6);

        // Unreadable: set aside, the rest loaded.
        std::fs::write(dir.join("web.json"), b"{ not json").unwrap();
        let (store, loaded) = Store::load_from(&root, none);
        assert_eq!((store, loaded), (sample(), Loaded::File));
        let set_aside: Vec<_> = names(&dir)
            .into_iter()
            .filter(|name| name.starts_with("web.json.bad-"))
            .collect();
        assert_eq!(set_aside.len(), 1);
        assert!(!dir.join("web.json").exists());
        assert_eq!(
            std::fs::read(dir.join(&set_aside[0])).unwrap(),
            b"{ not json"
        );

        // So is `state.json`, and the rest comes back as it was.
        std::fs::write(root.join("state.json"), b"[]").unwrap();
        let (store, loaded) = Store::load_from(&root, none);
        assert_eq!(loaded, Loaded::File);
        assert_eq!((store.last_active, store.quit_choice), (None, None));
        assert_eq!(store.projects, sample().projects);
        assert!(!root.join("state.json").exists());
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(
            bad_name(Path::new("/d/projects/api.json"), 42),
            Path::new("/d/projects/api.json.bad-42")
        );
    }

    #[cfg(unix)]
    #[test]
    fn migrates_the_old_single_file() {
        let root = scratch("migrate");
        let dir = root.join("projects");
        let legacy = root.join("projects.json");
        let old = serde_json::to_vec_pretty(&two()).unwrap();
        std::fs::write(&legacy, &old).unwrap();

        let (mut store, loaded) = Store::load_from(&root, || None);
        assert_eq!((&store, loaded), (&two(), Loaded::Migrated));
        assert_eq!(names(&dir), ["api.json", "web.json"]);
        assert!(!legacy.exists());
        assert_eq!(
            std::fs::read(root.join("projects.json.migrated")).unwrap(),
            old
        );
        // Saving it again, as a migrated store is, changes nothing.
        let files = ["projects/api.json", "projects/web.json", "state.json"];
        let before: Vec<_> = files.iter().map(|f| inode(&root.join(f))).collect();
        store.save();
        let after: Vec<_> = files.iter().map(|f| inode(&root.join(f))).collect();
        assert_eq!(before, after);
        assert_eq!(Store::load_from(&root, || None), (two(), Loaded::File));
        let _ = std::fs::remove_dir_all(&root);

        // A project that can't have a file: the old file stays.
        let root = scratch("migrate-bad-id");
        let mut bad = sample();
        bad.projects[0].id = "../x".into();
        let old = serde_json::to_vec(&bad).unwrap();
        std::fs::write(root.join("projects.json"), &old).unwrap();
        let (store, loaded) = Store::load_from(&root, || None);
        assert_eq!((store, loaded), (bad, Loaded::Migrated));
        assert_eq!(std::fs::read(root.join("projects.json")).unwrap(), old);
        assert!(!root.join("projects").exists());
        assert!(!root.join("x.json").exists());
        let _ = std::fs::remove_dir_all(&root);

        // Unreadable: set aside, nothing migrated.
        let root = scratch("migrate-broken");
        std::fs::write(root.join("projects.json"), b"{ not json").unwrap();
        let (store, loaded) = Store::load_from(&root, || Some(sample()));
        assert_eq!((store, loaded), (Store::empty(), Loaded::Failed));
        assert!(!root.join("projects").exists());
        let left = names(&root);
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with("projects.json.bad-"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_must_be_its_projects() {
        for id in ["api", "gerdr", "project-2", "2fa"] {
            assert!(valid_id(id), "{id}");
        }
        for id in [
            "", "-api", "Api", "../x", "a/b", "a b", "a_b", "café", "a.json",
        ] {
            assert!(!valid_id(id), "{id}");
        }

        let root = scratch("ids");
        let dir = root.join("projects");
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, id: &str| {
            let project = Project {
                id: id.into(),
                ..sample().projects[0].clone()
            };
            let path = dir.join(name);
            std::fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
            path
        };
        let web = write("web.json", "api");
        assert_eq!(
            read_project("web", &web).unwrap_err(),
            "id \"api\" doesn't match the file name"
        );
        let up = write("up.json", "../up");
        assert_eq!(
            read_project("up", &up).unwrap_err(),
            "\"../up\" isn't a valid id"
        );
        let caps = write("Api.json", "Api");
        assert_eq!(
            read_project("Api", &caps).unwrap_err(),
            "\"Api\" isn't a valid id"
        );
        let (store, loaded) = Store::load_from(&root, || None);
        assert_eq!(loaded, Loaded::File);
        assert!(store.projects.is_empty());
        assert!(names(&dir).iter().all(|name| name.contains(".json.bad-")));

        // Never written out, wherever it would land.
        let mut store = at(&root, sample());
        store.projects[0].id = "../escaped".into();
        assert!(!store.write());
        assert!(!root.join("escaped.json").exists());
        assert_eq!(names(&dir).len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_id_moves_the_file_and_what_names_it() {
        let root = scratch("change-id");
        let mut store = at(&root, sample());
        store.save();
        let dir = root.join("projects");
        assert!(dir.join("api.json").exists());
        let rewrite = crate::projects::rename::Rewrite::new("api", "api2", &root);
        store.change_id(&rewrite).unwrap();
        assert!(store.save_projects(&["api2".to_owned()]));
        assert!(!dir.join("api.json").exists());
        let (loaded, how) = Store::load_from(&root, || None);
        assert_eq!(how, Loaded::File);
        assert!(loaded.project("api").is_none());
        assert_eq!(loaded.project("api2").map(|p| p.id.as_str()), Some("api2"));
        assert_eq!(loaded.last_active.as_deref(), Some("api2"));
        let parked = serde_json::to_string(&loaded.nav).unwrap();
        assert!(
            parked.contains("\"api2\"") && !parked.contains("\"api\""),
            "{parked}"
        );
        // Not over another project.
        let back = crate::projects::rename::Rewrite::new("api2", "api2", &root);
        assert!(store.change_id(&back).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_store_that_cant_be_set_aside_is_never_saved_over() {
        // Root moves it anyway.
        let root_user = unsafe { libc::geteuid() } == 0;
        let mode = |dir: &Path, mode| {
            #[cfg(unix)]
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        };

        // A project file that can't be read (a folder), nor moved: frozen.
        let root = scratch("frozen");
        let dir = root.join("projects");
        let api = dir.join("api.json");
        std::fs::create_dir_all(api.join("x")).unwrap();
        mode(&dir, 0o500);
        let (mut store, loaded) = Store::load_from(&root, || None);
        mode(&dir, 0o700);
        assert_eq!(loaded, Loaded::File);
        assert_eq!(store.books.frozen.contains("api"), !root_user);
        store.projects = sample().projects;
        store.save();
        assert_eq!(api.is_dir(), !root_user);
        store.projects.clear();
        store.save();
        assert_eq!(api.is_dir(), !root_user);
        let _ = std::fs::remove_dir_all(&root);

        // The old single file, likewise: nothing saved, not even beside it.
        let root = scratch("frozen-legacy");
        std::fs::create_dir_all(root.join("projects.json/x")).unwrap();
        mode(&root, 0o500);
        let (mut store, loaded) = Store::load_from(&root, || None);
        mode(&root, 0o700);
        assert_eq!(loaded, Loaded::Failed);
        assert_eq!(store.books.legacy_frozen, !root_user);
        store.projects = sample().projects;
        store.save();
        assert_eq!(root.join("projects").exists(), root_user);
        assert!(!set_aside(&root.join("nowhere/api.json")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_says_whether_those_projects_files_took_it() {
        let root = scratch("saved-projects");
        let api = root.join("projects/api.json");
        let web = root.join("projects/web.json");
        let mut store = at(&root, two());
        store.save();
        let ids = |id: &str| vec![id.to_owned()];
        assert!(!store.file_changed("api"));

        store.project_mut("api").unwrap().last_used = 300;
        assert!(store.save_projects(&ids("api")));
        assert!(std::fs::read_to_string(&api).unwrap().contains("300"));

        // Edited outside gerdr: that file says so before any save, and
        // stays as it was through one.
        let edited = std::fs::read_to_string(&web)
            .unwrap()
            .replace("\"last_used\"", "\"last_used\" ");
        std::fs::write(&web, &edited).unwrap();
        assert!(store.file_changed("web"));
        assert!(!store.file_changed("api"));
        store.project_mut("web").unwrap().last_used = 400;
        assert!(!store.save_projects(&ids("web")));
        assert_eq!(std::fs::read_to_string(&web).unwrap(), edited);

        // The other project's save is no worse for it.
        store.project_mut("api").unwrap().last_used = 500;
        assert!(store.save_projects(&ids("api")));
        assert!(!store.save_projects(&ids("nowhere")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_edit_made_outside_gerdr_isnt_saved_over() {
        let root = scratch("edited");
        let api = root.join("projects/api.json");
        let web = root.join("projects/web.json");
        let mut store = at(&root, two());
        store.save();
        assert!(store.take_conflicts().is_empty());

        let edited = std::fs::read_to_string(&api)
            .unwrap()
            .replace("\"API\"", "\"Site\"");
        std::fs::write(&api, &edited).unwrap();
        for project in &mut store.projects {
            project.last_used = 300;
        }
        store.save();
        // Only that project's saves wait.
        assert_eq!(std::fs::read_to_string(&api).unwrap(), edited);
        assert_eq!(read_project("web", &web).unwrap().0.last_used, 300);
        assert_eq!(store.take_conflicts(), ["api"]);
        // Said once.
        store.save();
        assert!(store.take_conflicts().is_empty());

        // Reloaded: saved again, from what was read.
        let Reread {
            store: mut reloaded,
            errors,
        } = store.reread();
        assert!(errors.is_empty());
        assert_eq!(reloaded.projects[0].name, "Site");
        assert_eq!(reloaded.projects[0].last_used, 200);
        reloaded.projects[0].last_used = 400;
        reloaded.save();
        assert!(reloaded.take_conflicts().is_empty());
        assert_eq!(read_project("api", &api).unwrap().0.last_used, 400);

        // Put back as gerdr wrote it: saves go on.
        let ours = std::fs::read(&api).unwrap();
        std::fs::write(&api, b"{}").unwrap();
        reloaded.projects[0].last_used = 500;
        reloaded.save();
        assert_eq!(reloaded.take_conflicts(), ["api"]);
        std::fs::write(&api, &ours).unwrap();
        reloaded.save();
        assert!(reloaded.take_conflicts().is_empty());
        assert_eq!(read_project("api", &api).unwrap().0.last_used, 500);

        // Deleted: nothing to lose.
        std::fs::remove_file(&api).unwrap();
        reloaded.projects[0].last_used = 600;
        reloaded.save();
        assert_eq!(read_project("api", &api).unwrap().0.last_used, 600);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_gerdrs_saving_state_keep_each_others_changes() {
        let root = scratch("state-merge");
        let error = |pane: &str, count: u32, last: u64| {
            serde_json::from_value::<crate::projects::services::ErrorGroup>(json!({
                "project": "api", "pane_id": pane, "fingerprint": "f", "title": "t",
                "lines": [], "count": count, "first_secs": 1, "last_secs": last,
            }))
            .unwrap()
        };
        let mut first = at(&root, two());
        first.machine_last.insert("old".into(), "1".into());
        first
            .machine_ids
            .insert("m".into(), vec!["x".into(), "y".into()]);
        first.window_size = Some((800, 600));
        first.service_errors = vec![error("p1", 1, 10), error("p2", 1, 5)];
        first.save();
        let (mut a, _) = Store::load_from(&root, || None);
        let (mut b, _) = Store::load_from(&root, || None);
        a.machine_last.remove("old");
        a.machine_last.insert("a".into(), "2".into());
        a.machine_ids
            .insert("m".into(), vec!["y".into(), "a".into()]);
        a.window_size = Some((1000, 600));
        a.service_errors = vec![error("p2", 2, 20), error("p1", 1, 10)];
        a.save();
        b.machine_last.insert("b".into(), "3".into());
        b.sidebar_width = Some(300);
        b.machine_ids.get_mut("m").unwrap().push("b".into());
        b.window_size = Some((800, 700));
        b.service_errors = vec![error("p3", 1, 30), error("p2", 3, 15)];
        b.save();
        let (reread, _) = Store::load_from(&root, || None);
        // A's removal stays removed; both adds and B's width are kept.
        assert_eq!(
            reread.machine_last.keys().collect::<Vec<_>>(),
            ["ZenBook", "a", "b"]
        );
        assert_eq!(reread.sidebar_width, Some(300));
        assert_eq!(b.machine_last, reread.machine_last);
        // Lists both changed merge item by item, theirs first.
        assert_eq!(reread.machine_ids["m"], ["y", "a", "b"]);
        // A size is a pair, not a list: B's whole.
        assert_eq!(reread.window_size, Some((800, 700)));
        // B dropped p1; p2 changed on both is kept once, the newest.
        let errors: Vec<_> = (reread.service_errors.iter())
            .map(|g| (g.pane_id.as_str(), g.count))
            .collect();
        assert_eq!(errors, [("p3", 1), ("p2", 2)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_state_file_that_cant_be_read_is_kept_and_merged_later() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("state-unreadable");
        let mut first = at(&root, two());
        first.machine_last.insert("old".into(), "1".into());
        first.save();
        let path = root.join("state.json");
        let mode = |m| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o000);
        let (mut b, _) = Store::load_from(&root, || None);
        if std::fs::read(&path).is_ok() {
            // Root reads it anyway: nothing to test.
            mode(0o600);
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        b.sidebar_width = Some(300);
        b.save();
        mode(0o600);
        assert!(path.is_file(), "not set aside");
        let (kept, _) = Store::load_from(&root, || None);
        assert_eq!(
            kept.machine_last.keys().collect::<Vec<_>>(),
            ["ZenBook", "old"]
        );
        assert_eq!(kept.sidebar_width, Some(280), "nothing written over it");
        b.save();
        let (merged, _) = Store::load_from(&root, || None);
        assert_eq!(
            merged.machine_last.keys().collect::<Vec<_>>(),
            ["ZenBook", "old"]
        );
        assert_eq!(merged.sidebar_width, Some(300));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn saves_at_once_dont_share_a_temporary_file() {
        let root = scratch("atomic-race");
        let path = root.join("state.json");
        let writers: Vec<_> = (0..8u8)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || (0..50).all(|_| write_atomic(&path, &[n; 4096]).is_ok()))
            })
            .collect();
        assert!(writers.into_iter().all(|w| w.join().unwrap()));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() == 4096 && bytes.iter().all(|b| *b == bytes[0]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_project_file_isnt_rewritten() {
        let root = scratch("unchanged");
        let api = root.join("projects/api.json");
        let web = root.join("projects/web.json");
        let state = root.join("state.json");
        let mut store = at(&root, two());
        store.save();
        let (api_was, web_was, state_was) = (inode(&api), inode(&web), inode(&state));

        store.projects[1].last_used = 300;
        store.save();
        assert_eq!(inode(&api), api_was);
        assert_ne!(inode(&web), web_was);
        assert_eq!(inode(&state), state_was);

        let web_was = inode(&web);
        store.last_active = Some("web".into());
        store.save();
        assert_eq!((inode(&api), inode(&web)), (api_was, web_was));
        assert_ne!(inode(&state), state_was);
        let (store, _) = Store::load_from(&root, || None);
        assert_eq!(store.last_active.as_deref(), Some("web"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_forgotten_projects_file_is_removed() {
        let root = scratch("forgotten");
        let web = root.join("projects/web.json");
        let mut store = at(&root, two());
        store.save();
        let gone = store.projects.pop().unwrap();
        store.save();
        assert!(!web.exists());
        assert_eq!(names(&root.join("projects")), ["api.json"]);

        // Unless edited outside gerdr.
        store.projects.push(gone.clone());
        store.save();
        std::fs::write(&web, b"{ edited").unwrap();
        store.projects.pop();
        store.save();
        assert_eq!(std::fs::read(&web).unwrap(), b"{ edited");
        // Nor saved over when it comes back.
        store.projects.push(gone);
        store.save();
        assert_eq!(std::fs::read(&web).unwrap(), b"{ edited");
        assert_eq!(store.take_conflicts(), ["web"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rereading_a_broken_file_leaves_it_alone() {
        let root = scratch("broken");
        let dir = root.join("projects");
        let api = dir.join("api.json");
        let mut store = at(&root, two());
        store.save();
        std::fs::write(&api, b"{ not json").unwrap();

        let Reread {
            store: mut reread,
            errors,
        } = store.reread();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("api.json: "), "{errors:?}");
        assert!(errors[0].contains("line 1"), "{errors:?}");
        // Its project as it was, its saves paused; the rest saves on.
        assert_eq!(reread, two());
        assert_eq!(std::fs::read(&api).unwrap(), b"{ not json");
        reread.projects[0].last_used = 300;
        reread.projects[1].last_used = 300;
        reread.save();
        assert_eq!(std::fs::read(&api).unwrap(), b"{ not json");
        assert_eq!(
            read_project("web", &dir.join("web.json"))
                .unwrap()
                .0
                .last_used,
            300
        );
        // Already told.
        assert!(reread.take_conflicts().is_empty());

        // A file deleted: its project is gone.
        std::fs::remove_file(dir.join("web.json")).unwrap();
        let Reread { store: gone, .. } = store.reread();
        assert_eq!(gone.projects.len(), 1);
        assert_eq!(gone.last_active, store.last_active);

        // The whole folder gone: nothing changes.
        std::fs::remove_dir_all(&dir).unwrap();
        let Reread {
            store: kept,
            errors,
        } = store.reread();
        assert_eq!(kept, store);
        assert_eq!(errors.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn keeps_worthwhile_environment() {
        let raw = b"PATH=/usr/bin\0VIRTUAL_ENV=/w/.venv\0MISE_NODE_VERSION=20\0MISE_ENV=dev\0\
MISE_VERSION=x\0MISE_PYTHON_VERSION=3.12=rc\0HOME=/home/me\0garbage\0";
        assert_eq!(
            environ_whitelist(raw),
            [
                ("MISE_ENV".to_owned(), "dev".to_owned()),
                ("MISE_NODE_VERSION".to_owned(), "20".to_owned()),
                ("MISE_PYTHON_VERSION".to_owned(), "3.12=rc".to_owned()),
                ("VIRTUAL_ENV".to_owned(), "/w/.venv".to_owned()),
            ]
        );
        assert!(environ_whitelist(b"").is_empty());
    }

    #[test]
    fn ago_buckets() {
        let now = 10_000_000;
        let cases = [
            (0, "just now"),
            (59, "just now"),
            (60, "1m ago"),
            (59 * 60, "59m ago"),
            (3600, "1h ago"),
            (23 * 3600, "23h ago"),
            (24 * 3600, "yesterday"),
            (47 * 3600, "yesterday"),
            (2 * 86400, "2d ago"),
            (6 * 86400, "6d ago"),
            (7 * 86400, "7d ago"),
            (13 * 86400, "13d ago"),
            (14 * 86400, "2w ago"),
            (34 * 86400, "4w ago"),
            (35 * 86400, "1mo ago"),
            (90 * 86400, "3mo ago"),
        ];
        for (secs, text) in cases {
            assert_eq!(crate::sys::clock::ago(now, now - secs), text, "{secs}s");
        }
        assert_eq!(crate::sys::clock::ago(now, now + 500), "just now");
    }

    #[test]
    fn greetings() {
        assert_eq!(greeting(4), "Burning the midnight oil");
        assert_eq!(greeting(5), "Good morning");
        assert_eq!(greeting(11), "Good morning");
        assert_eq!(greeting(12), "Good afternoon");
        assert_eq!(greeting(17), "Good afternoon");
        assert_eq!(greeting(18), "Good evening");
        assert_eq!(greeting(22), "Good evening");
        assert_eq!(greeting(23), "Burning the midnight oil");
        assert_eq!(greeting(0), "Burning the midnight oil");
        assert!(local_hour() < 24);
    }

    #[test]
    fn a_home_no_window_opened_yet_is_kept_once_and_runs_its_commands() {
        let tmp = fixtures::TempDir::new();
        let mut p = Project::new("shop".into(), "Shop".into());
        p.add_unopened(&tmp.0, Kind::Terminal);
        p.add_unopened(&tmp.0, Kind::Terminal);
        assert_eq!(p.workspaces.len(), 1);
        // Saved and read again: another gerdr opens it.
        let p: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(p.workspaces[0].unopened);
        assert_eq!(
            (p.workspaces[0].id.as_str(), p.workspaces[0].kind),
            ("g1", Kind::Terminal)
        );
        assert_eq!(home::dir(&p), tmp.0);
    }

    #[test]
    fn switching_says_the_old_project_keeps_running() {
        assert_eq!(
            switch_notice("gerdr", "aft", false),
            "Switched to gerdr · aft keeps running"
        );
    }

    #[test]
    fn migrates_saved_session() {
        let saved = json!({
            "version": 3,
            "workspaces": [
                {"id": "w1", "custom_name": "aft", "identity_cwd": "/home/me/ao-app/aft-backend"},
                {"id": "w2", "custom_name": null, "identity_cwd": "/home/me/gerdr"},
                {"id": "w3", "custom_name": "no folder"},
            ],
        })
        .to_string();
        let project = migrate(None, Some(&saved)).unwrap();
        assert_eq!(
            (
                project.id.as_str(),
                project.name.as_str(),
                project.session.as_str()
            ),
            ("gerdr", "gerdr", "gerdr")
        );
        assert_eq!(project.state, RunState::Kept);
        assert_eq!(project.created, project.last_used);
        assert_eq!(
            project.workspaces,
            [
                record(
                    "w1".into(),
                    "aft".into(),
                    Kind::Project,
                    "/home/me/ao-app/aft-backend".into()
                ),
                record(
                    "w2".into(),
                    "gerdr".into(),
                    Kind::Project,
                    "/home/me/gerdr".into()
                ),
            ]
        );
        assert_eq!(
            migrate(None, Some(r#"{"version":3,"workspaces":[]}"#)),
            None
        );
        assert_eq!(migrate(None, Some("not json")), None);
        assert_eq!(migrate(None, None), None);
    }

    #[test]
    fn migrates_live_session() {
        let live: Vec<herdr::WorkspaceInfo> = serde_json::from_value(json!([
            {"workspace_id": "w1", "label": "api", "tokens": {
                "gerdr_kind": "project", "gerdr_dir_0": "/work/serv", "gerdr_dir_1": "ices-api",
            }},
            {"workspace_id": "w2", "label": "shell", "tokens": {
                "gerdr_kind": "terminal", "gerdr_dir_0": "/home/me",
            }},
            {"workspace_id": "w3", "label": "someone else's"},
            {"workspace_id": "w4", "label": "no folder", "tokens": {"gerdr_kind": "project"}},
        ]))
        .unwrap();
        let saved = r#"{"workspaces":[{"id":"w9","identity_cwd":"/x"}]}"#;
        let project = migrate(Some(&live), Some(saved)).unwrap();
        assert_eq!(
            project.workspaces,
            [
                record(
                    "w1".into(),
                    "api".into(),
                    Kind::Project,
                    "/work/services-api".into()
                ),
                record(
                    "w2".into(),
                    "shell".into(),
                    Kind::Terminal,
                    "/home/me".into()
                ),
            ]
        );
        // Nothing of gerdr's running: what was saved.
        let project = migrate(Some(&live[2..]), Some(saved)).unwrap();
        assert_eq!(project.workspaces[0].herdr_id.as_deref(), Some("w9"));
        assert_eq!(migrate(Some(&[]), None), None);
    }

    #[test]
    fn quit_choices_before_picks_still_read() {
        let read = |text: &str| serde_json::from_str::<QuitChoice>(text).unwrap().stops();
        assert_eq!(read(r#""keep""#), Stops::default());
        assert_eq!(read(r#""stop""#), Stops::ALL);
        assert_eq!(
            read(r#"{"stops":{"apps":true}}"#),
            Stops {
                session: false,
                apps: true,
                flow: false,
            }
        );
    }

    #[test]
    fn a_tab_keeps_its_file_and_old_tabs_read_without_one() {
        let plain = TabRecord {
            herdr_tab: None,
            layout: SavedNode::Leaf(SavedLeaf::Zed),
            label: None,
            doc: None,
        };
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("doc"), "{json}");
        assert_eq!(serde_json::from_str::<TabRecord>(&json).unwrap(), plain);
        let file = TabRecord {
            doc: Some(crate::features::doc_tab::DocRecord {
                file: crate::features::stages::doc_review::DocFile::Evidence,
                mode: crate::features::doc_tab::DocMode::Preview,
            }),
            ..plain
        };
        let json = serde_json::to_string(&file).unwrap();
        assert_eq!(serde_json::from_str::<TabRecord>(&json).unwrap(), file);
    }
}
