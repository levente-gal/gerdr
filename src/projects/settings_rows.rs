//! What the project settings panel lists (see `settings_panel`): each
//! section's rows, what the menu of a row offers, what a row's field holds
//! and what is typed there comes to, and how one setting is changed and
//! put back. Plain data in and out; the panel carries it out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{
    agents::icons::AgentIcon,
    feature::{
        ShipMode, Stage, layout,
        sandbox_pages::{self, Page, Ran},
        skills,
        suggest::{self, Suggested},
        verify::{self, FEATURE_KEY},
    },
    features::stages::{
        agents::{agent_stages, project_agent, unset_agent},
        sandbox_change::SandboxChange,
    },
    flow::view::View,
    inbox::issues::TicketRepo,
    machines::load::LEAST_BUSY,
    projects::shared_sync::{Mark, SharedMark},
    sys::paths::tilde,
    ui::menu::{MenuAction, MenuItem},
};

use super::{Project, Retro, Workflow};

/// The panel's sections, a tab each, with the titles of their columns.
pub(crate) const SECTIONS: [&str; 5] = [
    "Features",
    "Repositories",
    "Sandbox",
    "Project",
    "Shared file",
];
/// The stages, then how features end.
pub(crate) const FEATURES: usize = 0;
pub(crate) const REPOS: usize = 1;
pub(super) const SANDBOX: usize = 2;
/// What differs from the shared file, to take or to share.
pub(crate) const SHARED: usize = 4;

/// What heads the rows of how features end, under the stages.
pub(crate) const HOW_FEATURES_END: &str = "How features end";

/// The titles of the columns of what a search found, in every section.
pub(super) const FOUND: [&str; 4] = ["Section", "Setting", "Value", "Shared file"];

/// A page of the panel: a section, or a repository, by its folder's name
/// (`FEATURE_KEY` for the feature as a whole).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sheet {
    Section(usize),
    Repo(String),
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet::Section(FEATURES)
    }
}

/// The titles of the columns of the repositories' own page.
pub(super) const REPO_COLUMNS: [&str; 4] = [
    "Repository",
    "Features start from",
    "Features change it",
    "Shared file",
];

/// The titles of section `tab`'s columns.
pub(crate) fn columns(tab: usize) -> &'static [&'static str] {
    match tab {
        FEATURES => &["Stage", "Agent", "Skills", "Machine"],
        REPOS => &[
            "Repository",
            "Base branch, or command",
            "Features change it",
            "Shared file",
        ],
        _ => &["Setting", "Value", "Shared file"],
    }
}

/// The ports something listens on in a running sandbox of `project`, if one
/// runs.
pub(crate) fn listening(view: &View, project: &str) -> Option<Vec<u16>> {
    let mut features = view.features.all.get(project).into_iter().flatten();
    let run = features.find_map(|f| f.sandbox.as_ref().filter(|run| run.alive()))?;
    Some(run.listening())
}

/// What a client says of a running sandbox that didn't take the pages set,
/// for `why`.
pub(crate) fn pages_kept(why: &str) -> String {
    format!("A running sandbox keeps its pages: {why}")
}

/// The sandboxes of `project` that show other pages than its workflow `w`
/// now says, each its feature's slug with what changes it: they open them
/// with no restart. With none set, they open what their commands told of as
/// they started.
pub(crate) fn pages_changed(
    view: &View,
    project: &str,
    w: &Workflow,
) -> Vec<(String, SandboxChange)> {
    let features = view.features.all.get(project).into_iter().flatten();
    features
        .filter_map(|f| {
            let run = f.sandbox.as_ref()?;
            let pages =
                sandbox_pages::settled(&w.sandbox_pages, w.sandbox_url.as_deref(), &run.guessed);
            (run.pages != pages).then(|| (f.slug.clone(), SandboxChange::Pages { pages }))
        })
        .collect()
}

/// What a repository that features leave alone says.
const LEFT_OUT: &str = "Left out";

/// The most branches a repository's menu lists.
const BRANCHES: usize = 10;

type Folders = BTreeMap<String, BTreeMap<String, String>>;

/// What a repository's lines are for: a command each, or for `Copy` a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum List {
    Checks,
    Setup,
    Run,
    Prepare,
    Cleanup,
    Copy,
}

impl List {
    const ALL: [List; 6] = [
        List::Checks,
        List::Setup,
        List::Run,
        List::Prepare,
        List::Cleanup,
        List::Copy,
    ];

    fn word(self) -> &'static str {
        match self {
            List::Checks => "check",
            List::Setup => "setup command",
            List::Run => "sandbox command",
            List::Prepare => "sandbox preparation",
            List::Cleanup => "cleanup command",
            List::Copy => "file to copy",
        }
    }

    /// What its lines are called together.
    fn title(self) -> &'static str {
        match self {
            List::Checks => "Checks",
            List::Setup => "Setup commands",
            List::Run => "Sandbox commands",
            List::Prepare => "Sandbox preparation",
            List::Cleanup => "Cleanup commands",
            List::Copy => "Files to copy",
        }
    }

    /// What its lines do, as an empty list says.
    fn purpose(self) -> &'static str {
        match self {
            List::Checks => "Verify runs these to check a feature",
            List::Setup => "these run in each new worktree",
            List::Run => "these start the app in a sandbox",
            List::Prepare => "these run before the sandbox commands",
            List::Cleanup => "these run before a worktree is removed",
            List::Copy => "ignored files a new worktree gets",
        }
    }

    /// Its `workflow` key, as the shared file names it.
    fn shared(self) -> &'static [&'static str] {
        match self {
            List::Checks => &["workflow.verify"],
            List::Setup => &["workflow.setup"],
            List::Run => &["workflow.run"],
            List::Prepare => &["workflow.prepare"],
            List::Cleanup => &["workflow.cleanup"],
            List::Copy => &["workflow.copy"],
        }
    }

    /// Whether a line can be tried in the repository's own folder. What
    /// prepares a sandbox or cleans up after a feature works on copied data
    /// there, and would do it to the real data here.
    fn runs(self) -> bool {
        matches!(self, List::Checks | List::Setup | List::Run)
    }

    fn of(self, w: &Workflow) -> &BTreeMap<String, Vec<String>> {
        match self {
            List::Checks => &w.verify,
            List::Setup => &w.setup,
            List::Run => &w.run,
            List::Prepare => &w.prepare,
            List::Cleanup => &w.cleanup,
            List::Copy => &w.copy,
        }
    }

    fn of_mut(self, w: &mut Workflow) -> &mut BTreeMap<String, Vec<String>> {
        match self {
            List::Checks => &mut w.verify,
            List::Setup => &mut w.setup,
            List::Run => &mut w.run,
            List::Prepare => &mut w.prepare,
            List::Cleanup => &mut w.cleanup,
            List::Copy => &mut w.copy,
        }
    }

    /// What `found` suggests for it.
    fn suggested(self, found: &Suggested) -> &[String] {
        match self {
            List::Checks => &found.checks,
            List::Setup => &found.setup,
            List::Run => &found.run,
            List::Prepare => &found.prepare,
            List::Cleanup | List::Copy => &[],
        }
    }
}

/// The lines of `list` for `repo`.
fn lines(w: &Workflow, list: List, repo: &str) -> Vec<String> {
    list.of(w).get(repo).cloned().unwrap_or_default()
}

/// The pages `w` sets for its sandbox's app: its list, else the one address
/// an older file names.
fn pages(w: &Workflow) -> Vec<Page> {
    sandbox_pages::pages(&w.sandbox_pages, w.sandbox_url.as_deref(), &[])
}

/// Where the panel is opened at: a list's lines, or the sandbox's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Lines(List),
    Pages,
}

/// One of a project's settings, with what it is set to: none puts it back
/// to what it is with nothing set.
// shortcut: the lists (commands, pages, ports, variables, tickets, folders) are set whole, so an old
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
    /// All three of a stage, in that order.
    Stage(Stage, Option<String>, Option<Vec<String>>, Option<String>),
    /// The branch features start from in a repository.
    Base(String, Option<String>),
    /// Whether features leave a repository out.
    Ignored(String, bool),
    Ship(Option<ShipMode>),
    Retro(Retro),
    SameReviewer(bool),
    Timeout(Option<u64>),
    /// The lines of a list for a repository, by its folder's name.
    Lines(List, String, Vec<String>),
    /// The pages of the sandbox's app, and the one address an older file
    /// names in their place.
    Pages(Vec<Page>, Option<String>),
    /// The ports sandboxes reach outside themselves.
    Ports(Vec<u16>),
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Item {
    Stage(Stage),
    /// One of a stage's three settings, picked on its own.
    Agent(Stage),
    Skills(Stage),
    Machine(Stage),
    /// A repository, by its folder's name.
    Repo(String),
    /// The branch features start from in a repository, on its page.
    Base(String),
    /// Whether features can change a repository, on its page.
    InFeatures(String),
    Ship,
    Retro,
    SameReviewer,
    Timeout,
    /// A line of a list for a repository; none for one being added.
    Line(List, String, Option<usize>),
    /// The row adding a line to one of a repository's lists.
    AddLine(String),
    /// A page of the sandbox's app; none for the row adding one.
    Page(Option<usize>),
    /// A port sandboxes reach outside themselves; none for the row adding
    /// one.
    Port(Option<u16>),
    /// A variable of the sandbox; none for the row adding one.
    Env(Option<String>),
    Before,
    After,
    /// A ticket repository, as written; none for the row adding one.
    Ticket(Option<String>),
    /// A folder of this machine's on machine `.0`; none for the row adding
    /// one there.
    Folder(String, Option<String>),
    /// A title over the rows after it, which nothing changes.
    Heading,
    /// A line said of the rows around it, which nothing changes.
    Note,
    /// An item of the shared file that differs, by its key (see
    /// `shared_sync`), on the Shared file page.
    Shared(String),
    /// Write a shared file from the project, which has none.
    Share,
}

impl Item {
    /// The keys of the shared file's items it shows (see `shared_sync`);
    /// none for what is the user's own.
    fn shared(&self) -> &'static [&'static str] {
        match self {
            Item::Repo(_) => &["workflow.base", "workflow.ignore"],
            Item::Base(_) => &["workflow.base"],
            Item::InFeatures(_) => &["workflow.ignore"],
            Item::Ship => &["workflow.ship"],
            Item::Retro => &["workflow.retro"],
            Item::Timeout => &["workflow.verify_timeout"],
            Item::Line(list, ..) => list.shared(),
            Item::AddLine(_) => &[
                "workflow.verify",
                "workflow.setup",
                "workflow.run",
                "workflow.prepare",
                "workflow.cleanup",
                "workflow.copy",
            ],
            Item::Page(_) => &["workflow.sandbox_pages", "workflow.sandbox_url"],
            Item::Port(_) => &["workflow.sandbox_outside"],
            Item::Before => &["before_start"],
            Item::After => &["after_stop"],
            Item::Ticket(_) => &["tickets"],
            Item::Stage(_)
            | Item::Agent(_)
            | Item::Skills(_)
            | Item::Machine(_)
            | Item::SameReviewer
            | Item::Env(_)
            | Item::Folder(..)
            | Item::Heading
            | Item::Note
            | Item::Shared(_)
            | Item::Share => &[],
        }
    }

    /// The repository whose part of those items it shows; none for one
    /// showing them whole.
    fn repo(&self) -> Option<&str> {
        match self {
            Item::Repo(repo)
            | Item::Base(repo)
            | Item::InFeatures(repo)
            | Item::Line(_, repo, _)
            | Item::AddLine(repo) => Some(repo),
            _ => None,
        }
    }

    /// Whether Del puts it back to its default, rather than taking it out
    /// of a list.
    pub(super) fn resets(&self) -> bool {
        matches!(
            self,
            Item::Stage(_)
                | Item::Repo(_)
                | Item::Base(_)
                | Item::InFeatures(_)
                | Item::Ship
                | Item::Retro
                | Item::SameReviewer
                | Item::Timeout
        )
    }

    /// Whether it is only said, a heading or a note: nothing changes it,
    /// and the selection steps over it.
    pub(crate) fn said(&self) -> bool {
        matches!(self, Item::Heading | Item::Note)
    }

    /// Whether it is a row adding to a list, so nothing of it is set.
    pub(crate) fn adds(&self) -> bool {
        matches!(
            self,
            Item::Env(None)
                | Item::Ticket(None)
                | Item::Folder(_, None)
                | Item::Line(_, _, None)
                | Item::Page(None)
                | Item::Port(None)
        )
    }

    /// Whether it is one of a list, which a row adds to.
    pub(crate) fn listed(&self) -> bool {
        matches!(
            self,
            Item::Env(Some(_))
                | Item::Ticket(Some(_))
                | Item::Folder(_, Some(_))
                | Item::Line(_, _, Some(_))
                | Item::Page(Some(_))
                | Item::Port(Some(_))
        )
    }

    /// Whether it is of the list that the row of `head` adds to.
    fn under(&self, head: &Item) -> bool {
        match (head, self) {
            (Item::Folder(on, None), Item::Folder(at, Some(_))) => on == at,
            (Item::Page(None), Item::Page(Some(_)))
            | (Item::Port(None), Item::Port(Some(_)))
            | (Item::Env(None), Item::Env(Some(_)))
            | (Item::Ticket(None), Item::Ticket(Some(_))) => true,
            _ => false,
        }
    }

    /// Which of a stage's settings it is: its stage, and the cell of the
    /// stage's row that shows it.
    pub(super) fn of_stage(&self) -> Option<(Stage, usize)> {
        match self {
            Item::Agent(stage) => Some((*stage, 1)),
            Item::Skills(stage) => Some((*stage, 2)),
            Item::Machine(stage) => Some((*stage, 3)),
            _ => None,
        }
    }

    /// The settings of `stage`, in the order of its row's cells.
    pub(crate) fn stage_parts(stage: Stage) -> [Item; 3] {
        [
            Item::Agent(stage),
            Item::Skills(stage),
            Item::Machine(stage),
        ]
    }

    /// What it is picked from where each shows at once, with what that
    /// sets; none for one typed, or picked from a menu.
    pub(crate) fn choices(&self) -> Vec<(&'static str, Setting)> {
        match self {
            Item::InFeatures(repo) => [("Yes", false), ("Left out", true)]
                .map(|(label, out)| (label, Setting::Ignored(repo.clone(), out)))
                .to_vec(),
            Item::SameReviewer => [("No", false), ("Yes", true)]
                .map(|(label, on)| (label, Setting::SameReviewer(on)))
                .to_vec(),
            Item::Ship => [
                ("Automatic", None),
                ("Pull request", Some(ShipMode::Pr)),
                ("Squash", Some(ShipMode::Squash)),
            ]
            .map(|(label, mode)| (label, Setting::Ship(mode)))
            .to_vec(),
            Item::Retro => [
                ("Never", Retro::Off),
                ("When you press Retro", Retro::Offer),
                ("Once a feature ships", Retro::Auto),
            ]
            .map(|(label, retro)| (label, Setting::Retro(retro)))
            .to_vec(),
            _ => Vec::new(),
        }
    }

    /// Whether the row of `row` is where it is edited.
    pub(super) fn edits_at(&self, row: &Item) -> bool {
        match (self, row) {
            (Item::Line(_, repo, None), Item::AddLine(at)) => repo == at,
            (part, Item::Stage(stage)) if part.of_stage().is_some_and(|(s, _)| s == *stage) => true,
            _ => self == row,
        }
    }

    /// What its row is called while its field is open, if that isn't what
    /// the row says.
    pub(super) fn editing(&self) -> Option<String> {
        match self {
            Item::Line(list, repo, None) => Some(format!("{}: {}", place(repo), list.word())),
            _ => None,
        }
    }

    /// What its empty field says.
    pub(crate) fn placeholder(&self) -> &'static str {
        match self {
            Item::Repo(_) | Item::Base(_) => "a branch; empty for its default one",
            Item::Timeout => "e.g. 15 minutes, or 90 seconds",
            Item::Line(List::Checks, ..) => "e.g. cargo test; changing the code fails Verify",
            Item::Line(List::Setup, ..) => "e.g. npm ci; it runs in a new worktree",
            Item::Line(List::Run, ..) => "e.g. npm run dev; with a # in front it starts unticked",
            Item::Line(List::Prepare, ..) => {
                "e.g. ./manage.py migrate; before the sandbox's commands"
            }
            Item::Line(List::Cleanup, ..) => "e.g. dropdb app_test; before a worktree is removed",
            Item::Line(List::Copy, ..) => "e.g. .env.local; an ignored path a new worktree gets",
            Item::Page(_) => "a name, then http://localhost:3000",
            Item::Port(_) => "e.g. 5432, reached on the sandbox's machine",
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
pub(crate) fn current(project: &Project, setting: &Setting) -> Setting {
    let w = &project.workflow;
    match setting {
        Setting::Agent(s, _) => Setting::Agent(*s, w.agents.get(s).cloned()),
        Setting::Skills(s, _) => Setting::Skills(*s, w.skills.get(s).cloned()),
        Setting::Machine(s, _) => Setting::Machine(*s, w.machines.get(s).cloned()),
        Setting::Stage(s, ..) => Setting::Stage(
            *s,
            w.agents.get(s).cloned(),
            w.skills.get(s).cloned(),
            w.machines.get(s).cloned(),
        ),
        Setting::Base(r, _) => Setting::Base(r.clone(), w.base.get(r).cloned()),
        Setting::Ignored(r, _) => Setting::Ignored(r.clone(), w.ignore.contains(r)),
        Setting::Ship(_) => Setting::Ship(w.ship),
        Setting::Retro(_) => Setting::Retro(w.retro),
        Setting::SameReviewer(_) => Setting::SameReviewer(w.allow_same_reviewer),
        Setting::Timeout(_) => Setting::Timeout(w.verify_timeout),
        Setting::Lines(l, r, _) => Setting::Lines(*l, r.clone(), lines(w, *l, r)),
        Setting::Pages(..) => Setting::Pages(w.sandbox_pages.clone(), w.sandbox_url.clone()),
        Setting::Ports(_) => Setting::Ports(w.sandbox_outside.clone()),
        Setting::Env(_) => Setting::Env(w.sandbox_env.clone()),
        Setting::Before(_) => Setting::Before(project.before_start.clone()),
        Setting::After(_) => Setting::After(project.after_stop.clone()),
        Setting::Tickets(_) => Setting::Tickets(project.tickets.clone()),
        Setting::Folders(_) => Setting::Folders(w.machine_folders.clone()),
    }
}

/// Put `to` in `project`.
pub(crate) fn put(project: &mut Project, to: Setting) {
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
        Setting::Stage(s, agent, skills, machine) => {
            set(&mut w.agents, s, agent);
            set(&mut w.skills, s, skills);
            set(&mut w.machines, s, machine);
        }
        Setting::Base(r, v) => set(&mut w.base, r, v),
        Setting::Ignored(r, true) => w.ignore.push(r),
        Setting::Ignored(r, false) => w.ignore.retain(|name| *name != r),
        Setting::Ship(v) => w.ship = v,
        Setting::Retro(v) => w.retro = v,
        Setting::SameReviewer(v) => w.allow_same_reviewer = v,
        Setting::Timeout(v) => w.verify_timeout = v,
        Setting::Lines(l, r, v) => set(l.of_mut(w), r, Some(v).filter(|v| !v.is_empty())),
        Setting::Pages(list, url) => (w.sandbox_pages, w.sandbox_url) = (list, url),
        Setting::Ports(v) => w.sandbox_outside = v,
        Setting::Env(v) => w.sandbox_env = v,
        Setting::Before(v) => project.before_start = v,
        Setting::After(v) => project.after_stop = v,
        Setting::Tickets(v) => project.tickets = v,
        Setting::Folders(v) => w.machine_folders = v,
    }
}

/// What the toast says a change came to.
pub(crate) fn told(to: &Setting) -> String {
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
        Setting::Stage(s, None, None, None) => format!("{} uses its defaults", s.label()),
        Setting::Stage(s, ..) => format!("{} is set as it was", s.label()),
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
        Setting::Timeout(Some(s)) => format!("A check can run {}", time_word(*s)),
        Setting::Timeout(None) => "A check can run the default time".into(),
        Setting::Lines(list, repo, _) => {
            let of = match list {
                List::Checks => "checks apply from the next run",
                List::Setup => "setup applies from the next one",
                List::Run | List::Prepare => "sandbox commands apply from its next start",
                List::Cleanup => "cleanup applies from now on",
                List::Copy => "files to copy apply to new worktrees",
            };
            format!("{}: {of}", place(repo))
        }
        Setting::Pages(list, url) if list.is_empty() && url.is_none() => {
            "Open app finds the page itself".into()
        }
        Setting::Pages(..) => "Saved the sandbox's pages; Open app opens them now".into(),
        Setting::Ports(_) => "Outside ports apply from a sandbox's next start".into(),
        Setting::Env(_) => "Saved the sandbox's variables".into(),
        Setting::Before(line) if line.is_empty() => "Removed the start commands".into(),
        Setting::Before(_) => "Saved the start commands".into(),
        Setting::After(line) if line.is_empty() => "Removed the stop commands".into(),
        Setting::After(_) => "Saved the stop commands".into(),
        Setting::Tickets(_) => "Saved the ticket repositories".into(),
        Setting::Folders(_) => "Saved the machines' folders".into(),
    }
}

/// `repo` as the panel calls it: the feature as a whole has checks too.
fn place(repo: &str) -> &str {
    match repo {
        FEATURE_KEY => "Whole feature",
        repo => repo,
    }
}

/// A repository of the project, as it was looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoLook {
    /// Its folder's name.
    pub name: String,
    /// Its main worktree.
    pub main: PathBuf,
    /// The commands its files suggest.
    pub suggested: Suggested,
    /// The branch features start from, as set or its default.
    pub base: String,
    /// The branches they can start from, or why git didn't say.
    pub branches: Result<Vec<String>, String>,
    /// Whether features can leave it out: not the home repository, nor the
    /// only one.
    pub optional: bool,
}

/// What was found of a project: its repositories, and the pages its
/// sandbox commands tell of, as lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub repos: Vec<RepoLook>,
    pub pages: Vec<String>,
}

/// Where a project's repositories are looked for.
#[derive(Clone, PartialEq)]
pub(crate) struct Search {
    pub dirs: Vec<PathBuf>,
    /// The other projects' workspaces.
    pub others: Vec<PathBuf>,
    pub ignore: Vec<String>,
    pub bases: Vec<(String, String)>,
    /// The commands seen running in its terminals, with their folders.
    pub seen: Vec<(PathBuf, String)>,
    /// Its sandbox commands.
    pub run: BTreeMap<String, Vec<String>>,
}

impl Search {
    /// The project's repositories, those features leave out too. Runs git
    /// and reads their files: off the event loop.
    pub(crate) fn look(&self) -> Result<Look, String> {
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
        let repos: Vec<RepoLook> = repos
            .map(|(r, optional)| {
                let mut suggested = suggest::suggest(&r.main);
                suggest::with_seen(&mut suggested, &r.main, &self.seen);
                RepoLook {
                    branches: layout::branches_of(&r.main),
                    name: r.name,
                    main: r.main,
                    suggested,
                    base: r.base,
                    optional,
                }
            })
            .collect();
        let pages = self.pages(&repos);
        Ok(Look { repos, pages })
    }

    /// The pages the sandbox commands of `repos` tell of, as lines.
    fn pages(&self, repos: &[RepoLook]) -> Vec<String> {
        let ran: Vec<Ran> = (repos.iter())
            .flat_map(|r| {
                let commands = self.run.get(&r.name).into_iter().flatten();
                commands.map(|command| Ran {
                    dir: &r.main,
                    command,
                })
            })
            // A line starting with # doesn't run.
            .filter(|r| !r.command.trim_start().starts_with('#'))
            .collect();
        sandbox_pages::to_lines(&sandbox_pages::pages(&[], None, &ran))
    }
}

/// What the panel knows past the project: the agents that run stages, the
/// skills of the config file, the machines saved, the repositories found
/// (none while they are looked for) and what differs from the shared file.
#[derive(Clone)]
pub struct Known<'a> {
    pub agents: &'a [crate::agents::cli::CliAgent],
    pub skills: &'a skills::Settings,
    pub machines: Vec<String>,
    pub repos: &'a [RepoLook],
    pub marks: &'a [SharedMark],
    /// The pages the sandbox commands tell of, as lines.
    pub pages: &'a [String],
    /// The ports something listens on in a running sandbox of the project,
    /// if one runs.
    pub listening: Option<Vec<u16>>,
    /// Whether it is the shown project: a command can run in a tab of it.
    pub shown: bool,
    /// Whether `marks` are of a shared file: without one, nothing is in it.
    pub shared_file: bool,
    /// The user's home, for a folder written from `~`.
    pub home: Option<PathBuf>,
    /// The workflow of the shared file in the project's home, if it has one
    /// that reads: features read its `shared::LIVE` keys over the
    /// project's (ADR 0030), so those show here, and only the file changes
    /// them.
    pub file: Option<crate::projects::shared::SharedWorkflow>,
}

/// The lines of `list` for `repo` the shared file gives (`Known::file`),
/// which features run in place of the project's: none where it gives none.
fn file_lines(known: &Known, list: List, repo: &str) -> Option<Vec<String>> {
    let file = known.file.as_ref()?;
    let of = match list {
        List::Checks => &file.verify,
        List::Setup => &file.setup,
        List::Prepare => &file.prepare,
        List::Cleanup => &file.cleanup,
        List::Run | List::Copy => return None,
    };
    of.get(repo).cloned()
}

/// The Shared file column of what the shared file gives (`file_lines`).
const FROM_FILE: &str = "shared file";

/// The time limit of a check the shared file sets (`Known::file`).
fn file_timeout(known: &Known) -> Option<u64> {
    known.file.as_ref()?.verify_timeout
}

/// The menu of an item the shared file sets (`file_lines`, `file_timeout`).
fn file_menu(item: &Item, known: &Known) -> Option<Vec<MenuItem>> {
    let from_file = match item {
        Item::Line(list, repo, _) => file_lines(known, *list, repo).is_some(),
        Item::Timeout => file_timeout(known).is_some(),
        _ => false,
    };
    from_file.then(|| {
        vec![MenuItem::note(
            "From the shared file: edit .gerdr/project.toml",
        )]
    })
}

/// A row of what the shared file gives, `text`, marked `mark`: said, as
/// nothing here changes it.
fn file_row(item: Item, text: &str, mark: &str) -> Row {
    Row {
        item,
        cells: vec![text.replace('\n', " "), String::new(), mark.into()],
        removable: false,
        runs: false,
        on: 0,
        icon: None,
    }
}

/// A row of the panel: what it is, its cells, and whether Del takes what it
/// is set to away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub item: Item,
    pub cells: Vec<String>,
    pub removable: bool,
    /// Its command can run now, in a tab.
    pub runs: bool,
    /// Which of its `Item::choices` is picked.
    pub on: usize,
    /// A stage's agent's icon.
    pub icon: Option<AgentIcon>,
}

/// A stage's `cell` where room is short and a default shows as one.
pub(crate) fn short(cell: &str) -> String {
    cell.replace(" (default)", "")
        .replace(" (first installed, default)", "")
        .replace("(first installed but ", "(not ")
        .replace(", default)", ")")
}

/// Whether `cell` says what its setting comes to, not what it is set to.
pub(crate) fn is_default(cell: &str) -> bool {
    cell.ends_with("default)") || cell == "\u{2014}"
}

/// Which of `item`'s choices `project` has.
fn chosen(project: &Project, item: &Item) -> usize {
    let mut choices = item.choices().into_iter();
    (choices.position(|(_, to)| current(project, &to) == to)).unwrap_or(0)
}

/// The rows of section `tab` for `project`.
pub(crate) fn rows(tab: usize, project: &Project, known: &Known) -> Vec<Row> {
    let w = &project.workflow;
    let row = |item: Item, mut cells: Vec<String>| {
        // A line of the shared file's says so itself.
        let shared = match item {
            Item::Note => cells.pop().unwrap_or_default(),
            _ => shared_cell(w, known, &item),
        };
        cells.push(shared);
        Row {
            removable: removed(project, &item).is_some(),
            runs: false,
            on: chosen(project, &item),
            icon: None,
            item,
            cells,
        }
    };
    match tab {
        REPOS => {
            let mut rows = Vec::new();
            for name in repo_names(w, known.repos) {
                let found = known.repos.iter().find(|r| r.name == name);
                let base = match (w.base.get(&name), found) {
                    (Some(set), _) => set.clone(),
                    (None, Some(found)) => format!("{} (default)", found.base),
                    (None, None) => "Its default branch".into(),
                };
                let changes = match (w.ignore.contains(&name), found) {
                    (true, _) => LEFT_OUT,
                    (false, Some(found)) if !found.optional => "Always",
                    _ => "Yes",
                };
                let label = match found {
                    Some(_) => name.clone(),
                    None => format!("{name} (not found)"),
                };
                let cells = vec![label, base, changes.into()];
                rows.push(row(Item::Repo(name.clone()), cells));
                rows.extend(
                    line_items(w, known, &name)
                        .into_iter()
                        .map(|(i, c)| row(i, c)),
                );
            }
            if !rows.is_empty() || w.verify.contains_key(FEATURE_KEY) {
                rows.extend(
                    line_items(w, known, FEATURE_KEY)
                        .into_iter()
                        .map(|(i, c)| row(i, c)),
                );
            }
            rows
        }
        FEATURES => {
            let ship = match w.ship {
                Some(mode) => ship_word(mode).to_owned(),
                None => "Pull request on GitHub, else a squash (default)".to_owned(),
            };
            let timeout = match (file_timeout(known), w.verify_timeout) {
                (Some(s), _) => format!("{} (shared file)", time_word(s)),
                (None, Some(s)) => time_word(s),
                (None, None) => format!("{} (default)", time_word(verify::TIMEOUT.as_secs())),
            };
            let same = match w.allow_same_reviewer {
                true => "Yes",
                false => "No (default)",
            };
            let heading = Row {
                item: Item::Heading,
                cells: vec![HOW_FEATURES_END.into(), String::new(), String::new()],
                removable: false,
                runs: false,
                on: 0,
                icon: None,
            };
            let mut rows = agent_rows(w, known);
            rows.extend([
                heading,
                row(Item::Ship, vec!["How features ship".into(), ship]),
                row(Item::Retro, vec!["Retro".into(), retro_word(w.retro)]),
                row(Item::Timeout, vec!["A check runs at most".into(), timeout]),
                row(
                    Item::SameReviewer,
                    vec!["Build's agent reviews its own code".into(), same.into()],
                ),
            ]);
            rows
        }
        SHARED => shared_rows(known),
        SANDBOX => {
            let mut rows: Vec<Row> = (pages(w).iter().enumerate())
                .map(|(i, page)| {
                    let label = match i {
                        0 => "Open app's page",
                        _ => "Page",
                    };
                    let line = format!("{} {}", page.name, page.url);
                    row(Item::Page(Some(i)), vec![label.into(), line])
                })
                .collect();
            let found = match (rows.is_empty(), known.pages.is_empty()) {
                (true, false) => format!("None set; found: {}", known.pages.join(", ")),
                (true, true) => "None set: Open app opens what its commands tell of".into(),
                (false, _) => String::new(),
            };
            let listening = match known.listening.as_deref() {
                None => String::new(),
                Some([]) => "nothing listens in its sandbox yet".into(),
                Some(ports) => format!("listening now: {}", join_ports(ports)),
            };
            let said = [found, listening];
            let said: Vec<String> = said.into_iter().filter(|s| !s.is_empty()).collect();
            rows.push(row(
                Item::Page(None),
                vec!["Add a page\u{2026}".into(), said.join("; ")],
            ));
            rows.extend((w.sandbox_outside.iter()).map(|port| {
                let cells = vec!["Port reached outside".into(), port.to_string()];
                row(Item::Port(Some(*port)), cells)
            }));
            rows.push(row(
                Item::Port(None),
                vec!["Add an outside port\u{2026}".into(), String::new()],
            ));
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

/// What the shared file's keys of what is never shared say, as one line.
const NEVER_SHARED: &str =
    "Never shared: agents, skills, machines, sandbox variables, folders. They hold only for you.";

/// The Shared file page: what the team changed, what you changed, what only
/// you have, a line for what is never shared, and who commits the file.
fn shared_rows(known: &Known) -> Vec<Row> {
    let row = |item: Item, cells: [String; 3], removable: bool| Row {
        item,
        cells: cells.to_vec(),
        removable,
        runs: false,
        on: 0,
        icon: None,
    };
    let heading = |text: &str| {
        row(
            Item::Heading,
            [text.into(), String::new(), String::new()],
            false,
        )
    };
    let note = |text: &str| {
        row(
            Item::Note,
            [text.into(), String::new(), String::new()],
            false,
        )
    };
    if !known.shared_file {
        let share = [
            "Share".into(),
            "writes .gerdr/project.toml from this project".into(),
            String::new(),
        ];
        return vec![
            note("No shared file. Share writes one from this project."),
            row(Item::Share, share, false),
            note(NEVER_SHARED),
        ];
    }
    let mut out = Vec::new();
    let groups = [
        (Mark::SharedChanged, "Team changed this: take it?"),
        (Mark::Changed, "You changed this: share it?"),
        (Mark::OnlyYours, "Only you have this"),
    ];
    for (mark, title) in groups {
        let of: Vec<&SharedMark> = known.marks.iter().filter(|m| m.mark == mark).collect();
        if of.is_empty() {
            continue;
        }
        out.push(heading(title));
        for m in of {
            let item = Item::Shared(m.key.clone());
            let text = |v: &Option<Value>| cut(&shared_text(v.as_ref(), &item));
            let value = match mark {
                Mark::SharedChanged => {
                    format!("shared now: {}; yours: {}", text(&m.shared), text(&m.mine))
                }
                Mark::Changed => format!("yours: {}; shared: {}", text(&m.mine), text(&m.shared)),
                Mark::OnlyYours => format!("yours: {}", text(&m.mine)),
            };
            let advice = advice(m, &known.machines).to_owned();
            let label = (m.label.chars().next())
                .map(|c| c.to_uppercase().chain(m.label.chars().skip(1)).collect())
                .unwrap_or_default();
            let removable = mark == Mark::OnlyYours && m.record.is_none();
            out.push(row(item, [label, value, advice], removable));
        }
    }
    if out.is_empty() {
        out.push(note("Your project is as its shared file says."));
    }
    out.push(note(NEVER_SHARED));
    out.push(note("Port writes .gerdr/project.toml; you commit it."));
    out
}

/// The menu of item `key` on the Shared file page: what porting it changes
/// in the file, then taking the team's or sharing yours.
fn shared_menu(project: &str, key: &str, known: &Known) -> Vec<MenuItem> {
    let taking = |key: Option<&str>| MenuAction::TakeShared {
        project: project.to_owned(),
        key: key.map(str::to_owned),
    };
    let Some(m) = known.marks.iter().find(|m| m.key == key) else {
        return Vec::new();
    };
    let diff = crate::projects::shared_sync::preview(key, m.shared.as_ref(), m.mine.as_ref());
    let mut items: Vec<MenuItem> = diff.lines().map(MenuItem::note).collect();
    let take = MenuItem::new(
        &format!("Take shared {}", m.label),
        taking(Some(key)),
    );
    let port = MenuItem::new(
        &format!("Port {} to shared", m.label),
        MenuAction::PortShared {
            project: project.to_owned(),
            key: key.to_owned(),
        },
    );
    // Of several the team changed, all at once too.
    let all = (known.marks.iter().filter(|m| m.mark == Mark::SharedChanged).count() > 1)
        .then(|| MenuItem::new("Take all shared", taking(None)));
    match m.mark {
        Mark::SharedChanged => items.extend([take, port].into_iter().chain(all)),
        Mark::Changed => items.extend([port, take]),
        Mark::OnlyYours => {
            items.push(port);
            // Taking none of a workspace would close it: that is the sidebar's.
            if m.record.is_none() {
                items.push(MenuItem::new("Remove yours", taking(Some(key))));
            }
        }
    }
    items
}

/// A word on item `m` of the Shared file page, from its text alone: what
/// to look at before sharing yours, or before taking the team's commands.
/// It only advises.
pub(crate) fn advice(m: &SharedMark, machines: &[String]) -> &'static str {
    if m.mark == Mark::SharedChanged {
        return "";
    }
    let text = m.mine.as_ref().map_or_else(String::new, Value::to_string);
    let lower = text.to_lowercase();
    let words = || lower.split(|c: char| !c.is_alphanumeric() && c != '.' && c != '_');
    let secret = ["key", "token", "secret", "password"];
    if words().any(|w| w.starts_with(".env")) || secret.iter().any(|s| lower.contains(s)) {
        "check before sharing: it may hold a secret"
    } else if lower.contains("/home/") || lower.contains("\"/") || lower.contains("\"~/") {
        "only works on this machine"
    } else if (machines.iter()).any(|n| words().any(|w| w == n.to_lowercase())) {
        "names a machine: a teammate's differ"
    } else {
        "safe to share"
    }
}

/// The panel's pages in order, each with its name and, for a repository,
/// what there is to know of it: the repositories under their section.
pub(crate) fn sheets(project: &Project, known: &Known) -> Vec<(Sheet, String, &'static str)> {
    let w = &project.workflow;
    let mut out = Vec::new();
    for (tab, title) in SECTIONS.into_iter().enumerate() {
        let title = match known.marks.len() {
            n if tab == SHARED && known.shared_file && n > 0 => format!("{title} ({n})"),
            _ => title.to_owned(),
        };
        out.push((Sheet::Section(tab), title, ""));
        if tab != REPOS {
            continue;
        }
        let names = repo_names(w, known.repos);
        let whole = !names.is_empty() || w.verify.contains_key(FEATURE_KEY);
        for name in names {
            let found = known.repos.iter().any(|r| r.name == name);
            let tag = match (w.ignore.contains(&name), found) {
                (true, _) => "left out",
                // None is found while they are looked for.
                (false, false) if !known.repos.is_empty() => "not found",
                _ => "",
            };
            out.push((Sheet::Repo(name.clone()), name, tag));
        }
        if whole {
            let name = place(FEATURE_KEY).to_owned();
            out.push((Sheet::Repo(FEATURE_KEY.to_owned()), name, ""));
        }
    }
    out
}

/// The rows of page `sheet`, the last cell of each how it stands beside the
/// shared file.
pub(crate) fn sheet_rows(sheet: &Sheet, project: &Project, known: &Known) -> Vec<Row> {
    match sheet {
        Sheet::Section(REPOS) => {
            let all = rows(REPOS, project, known);
            let mut repos: Vec<Row> = (all.iter())
                .filter(|r| matches!(r.item, Item::Repo(_)))
                .cloned()
                .collect();
            // Its row stands for all of it: its values are on its page.
            for row in repos.iter_mut().filter(|_| known.shared_file) {
                let Some(repo) = row.item.repo() else {
                    continue;
                };
                let parts: Vec<Mark> = (known.marks.iter())
                    .filter_map(|m| m.parts.get(repo).copied())
                    .collect();
                row.cells[3] = match parts.iter().all(|m| *m == Mark::OnlyYours) {
                    _ if parts.is_empty() => "same",
                    true => "not in file",
                    false => "differs",
                }
                .into();
            }
            repos
        }
        Sheet::Section(FEATURES) => {
            let mut all = rows(FEATURES, project, known);
            for row in &mut all {
                // What is picked shows in its choice: left is what the
                // default comes to.
                if !row.item.choices().is_empty() {
                    row.cells[1] = match row.item == Item::Ship && row.on == 0 {
                        true => "PR on GitHub, else squash".into(),
                        false => String::new(),
                    };
                }
            }
            all
        }
        Sheet::Section(tab) => listed(rows(*tab, project, known)),
        Sheet::Repo(name) => repo_rows(name, project, known),
    }
}

/// `rows` of a section with the row adding to a list ahead of what the list
/// has, as its title.
fn listed(rows: Vec<Row>) -> Vec<Row> {
    let (heads, rows): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| r.item.adds());
    let (mut of_lists, mut out): (Vec<Row>, Vec<Row>) =
        rows.into_iter().partition(|r| r.item.listed());
    for mut head in heads {
        let under: Vec<Row> = (of_lists.extract_if(.., |r| r.item.under(&head.item)))
            .map(|mut row| {
                let label = std::mem::take(&mut row.cells[0]);
                if matches!(row.item, Item::Env(_)) {
                    row.cells[1] = format!("{label}={}", row.cells[1]);
                }
                // The list's mark is on its title.
                row.cells[2].clear();
                row
            })
            .collect();
        head.cells[0] = match &head.item {
            Item::Page(_) => "Pages".into(),
            Item::Port(_) => "Outside ports".into(),
            Item::Env(_) => "Variables".into(),
            Item::Ticket(_) => "Ticket repositories".into(),
            Item::Folder(machine, _) => format!("Folders on {machine}"),
            _ => std::mem::take(&mut head.cells[0]),
        };
        if head.cells[1].is_empty() {
            head.cells[1] = match (&head.item, under.len()) {
                (Item::Port(_), 0) => "none, sandboxes reach nothing outside".into(),
                (Item::Env(_), 0) => "none, sandbox commands get no added variables".into(),
                (Item::Ticket(_), 0) => "none, the inbox reads no other repository".into(),
                (Item::Folder(..), 0) => "none, folders have the same path there".into(),
                (_, 0) => "none".into(),
                (Item::Page(_), 2..) => "Open app opens the first".into(),
                _ => String::new(),
            };
        }
        out.push(head);
        out.extend(under);
    }
    // Those of a machine no longer saved: nothing adds to them.
    out.extend(of_lists);
    out
}

/// The rows of repository `name`'s page: how features use it, then each of
/// its lists, the first row of one adding to it and saying what it is for
/// while it has no lines.
fn repo_rows(name: &str, project: &Project, known: &Known) -> Vec<Row> {
    let w = &project.workflow;
    let found = known.repos.iter().find(|r| r.name == name);
    let row = |item: Item, label: &str, value: String| {
        // A list's is on its first row.
        let shared = match item {
            Item::Line(_, _, Some(_)) => String::new(),
            _ => shared_cell(w, known, &item),
        };
        Row {
            removable: removed(project, &item).is_some(),
            runs: matches!(item, Item::Line(list, ..) if list.runs())
                && known.shown
                && found.is_some(),
            on: chosen(project, &item),
            icon: None,
            item,
            cells: vec![label.to_owned(), value, shared],
        }
    };
    let mut out = Vec::new();
    if name != FEATURE_KEY {
        let base = match (w.base.get(name), found) {
            (Some(set), _) => set.clone(),
            (None, Some(found)) => format!("{} (default)", found.base),
            (None, None) => "Its default branch".into(),
        };
        out.push(row(Item::Base(name.into()), "Features start from", base));
        if w.ignore.iter().any(|n| n == name) || found.is_some_and(|r| r.optional) {
            let item = Item::InFeatures(name.into());
            out.push(row(item, "Features can change it", String::new()));
        }
    }
    for list in lists(name) {
        if let Some(lines) = file_lines(known, *list, name) {
            out.push(file_row(Item::Heading, list.title(), FROM_FILE));
            out.extend(lines.iter().map(|line| file_row(Item::Note, line, "")));
            continue;
        }
        let lines = lines(w, *list, name);
        let none = match lines.is_empty() {
            true => format!("none, {}", list.purpose()),
            false => String::new(),
        };
        let item = Item::Line(*list, name.into(), None);
        out.push(row(item, list.title(), none));
        out.extend(lines.into_iter().enumerate().map(|(i, line)| {
            let item = Item::Line(*list, name.into(), Some(i));
            row(item, "", line.replace('\n', " "))
        }));
    }
    out
}

/// Every section's rows, for a search, in the columns of `FOUND`.
pub(super) fn all_rows(project: &Project, known: &Known) -> Vec<Row> {
    let of = |tab: usize| {
        let rows = rows(tab, project, known).into_iter();
        rows.filter(|r| !r.item.said()).map(move |mut row| {
            let mut cells = std::mem::take(&mut row.cells).into_iter();
            let mut next = || cells.next().unwrap_or_default();
            let (name, mut value) = (next(), next());
            let shared = match tab {
                FEATURES if matches!(row.item, Item::Stage(_)) => {
                    let (skills, machine) = (format!("skills: {}", next()), next());
                    // A dash stands for what the stage doesn't have.
                    let parts = match value.as_str() {
                        "\u{2014}" => vec![machine],
                        _ => vec![value, skills, machine],
                    };
                    let parts: Vec<_> = (parts.into_iter()).filter(|p| p != "\u{2014}").collect();
                    value = parts.join("; ");
                    "never shared".to_owned()
                }
                REPOS => {
                    if next() == LEFT_OUT {
                        value.push_str(", left out");
                    }
                    next()
                }
                _ => next(),
            };
            row.cells = vec![SECTIONS[tab].to_owned(), name, value, shared];
            row
        })
    };
    // The Shared file page has the others' again.
    (0..SECTIONS.len())
        .filter(|t| *t != SHARED)
        .flat_map(of)
        .collect()
}

/// The repositories the Repos section lists: those found, and those a
/// setting names.
fn repo_names(w: &Workflow, found: &[RepoLook]) -> Vec<String> {
    let mut names: Vec<String> = found.iter().map(|r| r.name.clone()).collect();
    let listed = List::ALL.into_iter().flat_map(|list| list.of(w).keys());
    for name in w.base.keys().chain(&w.ignore).chain(listed) {
        if !names.contains(name) && name != FEATURE_KEY {
            names.push(name.clone());
        }
    }
    names
}

/// The lists `repo` has lines of.
fn lists(repo: &str) -> &'static [List] {
    match repo {
        // Only checks run in the feature's folder.
        FEATURE_KEY => &[List::Checks],
        _ => &List::ALL,
    }
}

/// The rows of `repo`'s lines, then the one adding a line. Those the
/// shared file gives are said, as only the file changes them.
fn line_items(w: &Workflow, known: &Known, repo: &str) -> Vec<(Item, Vec<String>)> {
    let mut out = Vec::new();
    for list in lists(repo) {
        let label = format!("{}: {}", place(repo), list.word());
        if let Some(lines) = file_lines(known, *list, repo) {
            out.extend(lines.iter().map(|line| {
                let text = format!("{label} \u{2014} {}", line.replace('\n', " "));
                (
                    Item::Note,
                    vec![text, String::new(), String::new(), FROM_FILE.into()],
                )
            }));
            continue;
        }
        for (i, line) in lines(w, *list, repo).into_iter().enumerate() {
            out.push((
                Item::Line(*list, repo.to_owned(), Some(i)),
                vec![label.clone(), line.replace('\n', " "), String::new()],
            ));
        }
    }
    let adds = match repo {
        FEATURE_KEY => "a check in the feature folder",
        _ => "a check, a command, a file to copy",
    };
    out.push((
        Item::AddLine(repo.to_owned()),
        vec![
            format!("{}: add\u{2026}", place(repo)),
            adds.to_owned(),
            String::new(),
        ],
    ));
    out
}

/// `seconds` as the panel says them, and `time_of` reads them.
fn time_word(seconds: u64) -> String {
    let (count, unit) = match seconds % 60 {
        0 => (seconds / 60, "minute"),
        _ => (seconds, "second"),
    };
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{s}")
}

/// The seconds `text` says: a number of them, or of the unit after it.
fn time_of(text: &str) -> Option<u64> {
    let unit = text.find(|c: char| !c.is_ascii_digit());
    let (count, unit) = text.split_at(unit.unwrap_or(text.len()));
    let each = match unit.trim().to_lowercase().as_str() {
        "" | "s" | "sec" | "second" | "seconds" => 1,
        "m" | "min" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 60 * 60,
        _ => return None,
    };
    let seconds = count.parse::<u64>().ok()?.checked_mul(each)?;
    (seconds > 0).then_some(seconds)
}

fn join_ports(ports: &[u16]) -> String {
    let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
    ports.join(", ")
}

/// The page the panel opened at `to` goes to, and the row there: the first
/// of `repos` with a line of the list, else the row adding one.
pub(super) fn placed(
    to: Place,
    project: &Project,
    known: &Known,
    repos: &[String],
) -> (Sheet, usize) {
    let section = Sheet::Section(place_tab(to));
    let all = rows(place_tab(to), project, known);
    let Some(item) = all.get(place_row(to, &all, repos)).map(|r| &r.item) else {
        return (section, 0);
    };
    let sheet = match (item, item.repo()) {
        (Item::Line(..) | Item::AddLine(_), Some(repo)) => Sheet::Repo(repo.to_owned()),
        _ => return (section, 0),
    };
    // A repository's page has no row adding a line: each list has its own.
    let item = match (item, to) {
        (Item::AddLine(repo), Place::Lines(list)) => &Item::Line(list, repo.clone(), None),
        _ => item,
    };
    let there = sheet_rows(&sheet, project, known);
    let at = there.iter().position(|r| r.item == *item).unwrap_or(0);
    (sheet, at)
}

/// Where in section rows `items` the panel opened at `to` goes: the section,
/// and the first of `repos` with a line of the list, else the row adding one.
fn place_row(to: Place, rows: &[Row], repos: &[String]) -> usize {
    let at = |test: &dyn Fn(&Item) -> bool| rows.iter().position(|r| test(&r.item));
    let found = match to {
        Place::Pages => return 0,
        Place::Lines(list) => {
            let line = |of: &String| {
                at(&|item| matches!(item, Item::Line(l, r, Some(0)) if *l == list && r == of))
            };
            let add = |of: &String| at(&|item| matches!(item, Item::AddLine(r) if r == of));
            let any = || {
                let a_line = |item: &Item| matches!(item, Item::Line(l, _, Some(0)) if *l == list);
                at(&a_line).or_else(|| at(&|item| matches!(item, Item::AddLine(_))))
            };
            (repos.iter().find_map(line))
                .or_else(|| repos.iter().find_map(add))
                .or_else(any)
        }
    };
    found.unwrap_or(0)
}

/// The section `to` is in.
pub(super) fn place_tab(to: Place) -> usize {
    match to {
        Place::Lines(_) => REPOS,
        Place::Pages => SANDBOX,
    }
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

/// The marks that `item` shows, each with how its own part stands: a
/// repository's row shows only what differs of that repository.
fn marks_of<'a>(w: &Workflow, marks: &'a [SharedMark], item: &Item) -> Vec<(&'a SharedMark, Mark)> {
    // A list with lines shows its mark on them, not on the row adding one.
    let on_lines = |key: &str, repo: &str| {
        matches!(item, Item::AddLine(_))
            && (List::ALL.into_iter())
                .any(|l| l.shared().contains(&key) && !lines(w, l, repo).is_empty())
    };
    (marks.iter())
        .filter(|m| item.shared().contains(&m.key.as_str()))
        .filter_map(|m| match item.repo() {
            None => Some((m, m.mark)),
            Some(repo) if on_lines(&m.key, repo) => None,
            Some(repo) => Some((m, *m.parts.get(repo)?)),
        })
        .collect()
}

/// What the shared file has of `item`, where it differs, the team's change
/// first: its value, cut short, or `same`, `not in file`, `never shared`.
/// Nothing without a file.
fn shared_cell(w: &Workflow, known: &Known, item: &Item) -> String {
    if item.shared().is_empty() {
        return "never shared".into();
    }
    if !known.shared_file {
        return String::new();
    }
    let of = marks_of(w, known.marks, item);
    let first = (of.iter().find(|(_, mark)| *mark == Mark::SharedChanged)).or_else(|| of.first());
    let Some((m, mark)) = first else {
        return "same".into();
    };
    const MOST: usize = 28;
    let value = shared_text(m.shared.as_ref(), item);
    let value = match value.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}\u{2026}", &value[..at]),
        None => value,
    };
    match mark {
        Mark::OnlyYours => "not in file".into(),
        Mark::SharedChanged => format!("shared now: {value}"),
        Mark::Changed => value,
    }
}

/// A Shared file column's `cell` where no column title says what it is of.
pub(crate) fn shared_said(cell: &str) -> String {
    match cell {
        FROM_FILE => "from shared file".into(),
        "" | "never shared" => cell.to_owned(),
        "same" => "same as shared".into(),
        "not in file" => "not in shared file".into(),
        "differs" => "differs from shared".into(),
        _ if cell.starts_with("shared now: ") => cell.to_owned(),
        _ => format!("shared: {cell}"),
    }
}

/// What a shared file's `value` says of `item`, whole: a repository's part
/// for a row of one. `none` where it has nothing.
pub(crate) fn shared_text(value: Option<&Value>, item: &Item) -> String {
    fn text(value: &Value) -> String {
        match value {
            Value::Null => String::new(),
            Value::String(s) => s.replace('\n', " "),
            Value::Array(all) => {
                let all: Vec<String> = all.iter().map(text).filter(|t| !t.is_empty()).collect();
                all.join(", ")
            }
            Value::Object(map) => {
                let all: Vec<String> = map.values().map(text).collect();
                all.join(" ")
            }
            other => other.to_string(),
        }
    }
    // Ship and retro read as on the Features page, not as the file has them.
    let key = match item {
        Item::Shared(key) => key.as_str(),
        _ => item.shared().first().copied().unwrap_or_default(),
    };
    let word = match (key, value.cloned()) {
        ("workflow.ship", Some(v)) => serde_json::from_value(v).ok().map(|m| ship_word(m).into()),
        ("workflow.retro", Some(v)) => serde_json::from_value(v).ok().map(retro_word),
        _ => None,
    };
    if let Some(word) = word {
        return word;
    }
    let value = match (value, item) {
        // A whole item kept by repository names them.
        (Some(Value::Object(map)), Item::Shared(_)) => {
            let all: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{k}: {}", text(v)))
                .collect();
            Some(all.join("; "))
        }
        (Some(Value::Array(names)), Item::InFeatures(repo)) => {
            let out = names.iter().any(|n| n.as_str() == Some(repo));
            return if out { LEFT_OUT } else { "Yes" }.into();
        }
        (Some(Value::Number(n)), Item::Timeout) => n.as_u64().map(time_word),
        (Some(v), _) => match item.repo() {
            Some(repo) => v.get(repo).map(text),
            None => Some(text(v)),
        },
        (None, _) => None,
    };
    value
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "none".into())
}

/// What takes `item` of `project` away: its list without it, or nothing
/// set. None where nothing is.
pub(super) fn removed(project: &Project, item: &Item) -> Option<Setting> {
    let w = &project.workflow;
    let to = match item {
        Item::Stage(stage) => Setting::Stage(*stage, None, None, None),
        Item::Repo(name) | Item::Base(name) => Setting::Base(name.clone(), None),
        Item::InFeatures(name) => Setting::Ignored(name.clone(), false),
        Item::Ship => Setting::Ship(None),
        Item::Retro => Setting::Retro(Retro::Offer),
        Item::SameReviewer => Setting::SameReviewer(false),
        Item::Timeout => Setting::Timeout(None),
        Item::Line(list, repo, Some(i)) => {
            let mut lines = lines(w, *list, repo);
            if *i < lines.len() {
                lines.remove(*i);
            }
            Setting::Lines(*list, repo.clone(), lines)
        }
        Item::Page(Some(i)) => {
            let mut pages = pages(w);
            if *i < pages.len() {
                pages.remove(*i);
            }
            Setting::Pages(pages, None)
        }
        Item::Port(Some(port)) => {
            let mut ports = w.sandbox_outside.clone();
            ports.retain(|p| p != port);
            Setting::Ports(ports)
        }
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
pub(crate) fn field_text(project: &Project, item: &Item) -> Option<String> {
    let w = &project.workflow;
    Some(match item {
        item if item.adds() => String::new(),
        Item::Repo(name) | Item::Base(name) => w.base.get(name).cloned().unwrap_or_default(),
        Item::Timeout => w.verify_timeout.map_or_else(String::new, time_word),
        // One a hand wrote over several lines doesn't fit a field.
        Item::Line(list, repo, Some(i)) => {
            let line = list.of(w).get(repo)?.get(*i)?.clone();
            return Some(line).filter(|l| !l.contains('\n'));
        }
        Item::Page(Some(i)) => {
            let page = pages(w).into_iter().nth(*i)?;
            format!("{} {}", page.name, page.url)
        }
        Item::Port(Some(port)) => port.to_string(),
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
pub(crate) fn typed(
    project: &Project,
    item: &Item,
    text: &str,
    known: &Known,
) -> Result<Option<Setting>, String> {
    let text = text.trim();
    let w = &project.workflow;
    if file_menu(item, known).is_some() {
        return Err(format!(
            "Only the shared file changes it: edit {}",
            super::shared::FILE
        ));
    }
    if text.is_empty() {
        return Ok(removed(project, item));
    }
    Ok(Some(match item {
        Item::Repo(name) | Item::Base(name) => {
            let found = known.repos.iter().find(|r| r.name == *name);
            if let Some(Ok(branches)) = found.map(|r| &r.branches)
                && !branches.iter().any(|b| b == text)
            {
                return Err(format!("{name} has no branch {text}"));
            }
            Setting::Base(name.clone(), Some(text.to_owned()))
        }
        Item::Timeout => match time_of(text) {
            Some(s) => Setting::Timeout(Some(s)),
            None => return Err("A time is written as 15 minutes, or 90 seconds".into()),
        },
        Item::Line(list, repo, at) => {
            let mut lines = lines(w, *list, repo);
            match at.and_then(|i| lines.get_mut(i)) {
                Some(line) => *line = text.to_owned(),
                None => lines.push(text.to_owned()),
            }
            Setting::Lines(*list, repo.clone(), lines)
        }
        Item::AddLine(_) | Item::Heading | Item::Note | Item::Shared(_) | Item::Share => {
            return Ok(None);
        }
        Item::Page(at) => {
            let mut lines = sandbox_pages::to_lines(&pages(w));
            match at.and_then(|i| lines.get_mut(i)) {
                Some(line) => *line = text.to_owned(),
                None => lines.push(text.to_owned()),
            }
            let pages = sandbox_pages::from_lines(&lines.join("\n"));
            Setting::Pages(
                pages.map_err(|why| why.trim_end_matches('.').to_owned())?,
                None,
            )
        }
        Item::Port(was) => {
            let port = match text.parse::<u16>() {
                Ok(port) if port > 0 => port,
                _ => return Err("A port is a number from 1 to 65535".into()),
            };
            let mut ports = w.sandbox_outside.clone();
            if *was != Some(port) && ports.contains(&port) {
                return Err(format!("{port} is there already"));
            }
            match was.and_then(|was| ports.iter().position(|p| *p == was)) {
                Some(i) => ports[i] = port,
                None => ports.push(port),
            }
            Setting::Ports(ports)
        }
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
        Item::Stage(_)
        | Item::Agent(_)
        | Item::Skills(_)
        | Item::Machine(_)
        | Item::InFeatures(_)
        | Item::Ship
        | Item::Retro
        | Item::SameReviewer => return Ok(None),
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
pub(crate) fn menu(project: &Project, item: &Item, known: &Known) -> Vec<MenuItem> {
    let w = &project.workflow;
    if let Some(items) = file_menu(item, known) {
        return items;
    }
    match item {
        Item::Shared(key) => return shared_menu(&project.id, key, known),
        Item::Share => {
            let share = MenuAction::ShareProject(project.id.clone());
            return vec![MenuItem::new("Share: write .gerdr/project.toml", share)];
        }
        _ => {}
    }
    let edit = |label: &str| MenuItem::new(label, MenuAction::EditSetting(item.clone()));
    let mut items = match item {
        Item::Stage(stage) => {
            let mut items = stage_menu(project, *stage, known);
            if let Some(to) = removed(project, item) {
                items.push(MenuItem::note("All of them"));
                items.push(tick(project, "Reset to the defaults", false, to, false));
            }
            items
        }
        Item::Agent(stage) => agent_menu(project, *stage, known),
        Item::Skills(stage) => skills_menu(project, *stage, known),
        Item::Machine(stage) => machine_menu(project, *stage, known),
        Item::Repo(name) | Item::Base(name) => {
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
            let whole = matches!(item, Item::Repo(_));
            if whole && (w.ignore.contains(name) || found.is_some_and(|r| r.optional)) {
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
        Item::InFeatures(name) => [("Yes", false), ("Leave it out", true)]
            .map(|(label, out)| pick(project, label, Setting::Ignored(name.clone(), out), false))
            .to_vec(),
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
        Item::AddLine(repo) => {
            let mut items = Vec::new();
            let found = known.repos.iter().find(|r| r.name == *repo);
            for list in lists(repo) {
                if file_lines(known, *list, repo).is_some() {
                    continue;
                }
                let add = format!("Add a {}\u{2026}", list.word());
                let item = Item::Line(*list, repo.clone(), None);
                items.push(MenuItem::new(&add, MenuAction::EditSetting(item)));
                let suggested = found.map_or(&[][..], |r| list.suggested(&r.suggested));
                if !suggested.is_empty() && lines(w, *list, repo).is_empty() {
                    let label = format!("Add {}", cut(&suggested.join(", ")));
                    let to = Setting::Lines(*list, repo.clone(), suggested.to_vec());
                    items.push(tick(project, &label, false, to, false));
                }
            }
            items
        }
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
            if let Item::Line(list, repo, Some(at)) = item {
                let lines = lines(w, *list, repo);
                let found = known.repos.iter().any(|r| r.name == *repo);
                if list.runs() && known.shown && found {
                    let run = MenuAction::RunSetting(item.clone());
                    items.push(MenuItem::new("Run now", run));
                }
                for (label, to) in [("Move up", at.wrapping_sub(1)), ("Move down", at + 1)] {
                    if to < lines.len() && *at < lines.len() {
                        let mut moved = lines.clone();
                        moved.swap(*at, to);
                        let to = Setting::Lines(*list, repo.clone(), moved);
                        items.push(tick(project, label, false, to, false));
                    }
                }
            }
            if *item == Item::Page(None) {
                let now = pages(w);
                for line in known.pages {
                    let Ok(mut page) = sandbox_pages::from_lines(line) else {
                        continue;
                    };
                    if now.iter().any(|p| page.iter().any(|q| p.url == q.url)) {
                        continue;
                    }
                    let mut all = now.clone();
                    all.append(&mut page);
                    let label = format!("Add {}", cut(line));
                    let to = Setting::Pages(all, None);
                    items.push(tick(project, &label, false, to, false));
                }
            }
            if let Some(to) = removed(project, item) {
                let label = match item.resets() {
                    true => "Reset to the default",
                    false => "Remove",
                };
                items.push(tick(project, label, false, to, false));
            }
            items
        }
    };
    let shared: Vec<MenuItem> = (marks_of(w, known.marks, item).into_iter())
        .map(|(m, _)| match m.mark {
            Mark::SharedChanged => MenuItem::new(
                &format!("Take shared {}", m.label),
                MenuAction::TakeShared {
                    project: project.id.clone(),
                    key: Some(m.key.clone()),
                },
            ),
            mark => MenuItem::new(
                &format!("Port {} to shared ({})", m.label, mark.word()),
                MenuAction::PortShared {
                    project: project.id.clone(),
                    key: m.key.clone(),
                },
            ),
        })
        .collect();
    if let Some((m, mark)) = marks_of(w, known.marks, item).first() {
        let text = |v: &Option<Value>| shared_text(v.as_ref(), item);
        items.push(MenuItem::note(&match mark {
            Mark::OnlyYours => "Not in the shared file".to_owned(),
            Mark::Changed => format!("Shared file: {}", text(&m.shared)),
            Mark::SharedChanged => format!(
                "Shared file was: {}; shared now: {}; yours: {}",
                text(&m.base),
                text(&m.shared),
                text(&m.mine)
            ),
        }));
        items.extend(shared);
    }
    items
}

/// `text`, cut to what a menu's row has room for.
fn cut(text: &str) -> String {
    const MOST: usize = 60;
    match text.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}\u{2026}", &text[..at]),
        None => text.to_owned(),
    }
}

/// The command of the row `item`, and the folder of the repository it runs
/// in, for trying it there. A `#` in front only unticks it.
pub(super) fn run_of(
    project: &Project,
    item: &Item,
    repos: &[RepoLook],
) -> Option<(PathBuf, String)> {
    let Item::Line(list, repo, Some(i)) = item else {
        return None;
    };
    let line = list.of(&project.workflow).get(repo)?.get(*i)?;
    let dir = repos.iter().find(|r| r.name == *repo)?.main.clone();
    let line = line.trim_start_matches('#').trim().to_owned();
    list.runs().then_some((dir, line))
}

/// The id the flow daemon knows the run command of row `item` by, if it is
/// one (ADR 0025).
pub(super) fn run_command_of(project: &Project, item: &Item) -> Option<String> {
    let Item::Line(List::Run, repo, Some(i)) = item else {
        return None;
    };
    let line = project.workflow.run.get(repo)?.get(*i)?;
    let line = line.trim_start_matches('#').trim();
    Some(crate::projects::run_commands::id_of(repo, line))
}

/// The stages the Features section has a row for: those a new feature starts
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

/// The stages' rows for `workflow`, first in the Features section.
fn agent_rows(workflow: &Workflow, known: &Known) -> Vec<Row> {
    let agents = agent_stages();
    agent_rows_stages()
        .into_iter()
        .map(|stage| {
            let starts = match (agents.contains(&stage), workflow.agents.get(&stage)) {
                (false, _) => None,
                (true, Some(name)) => Some(name.clone()),
                (true, None) => unset_agent(stage, workflow, known.agents).ok(),
            };
            let icon = starts.and_then(|name| {
                let mut all = known.agents.iter();
                Some(all.find(|a| a.name.eq_ignore_ascii_case(&name))?.icon)
            });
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
                _ if !agents.contains(&stage) => "\u{2014}".to_owned(),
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
                removable: workflow.agents.contains_key(&stage)
                    || workflow.skills.contains_key(&stage)
                    || workflow.machines.contains_key(&stage),
                runs: false,
                on: 0,
                icon,
                cells: vec![stage.label().to_owned(), agent, skills, machine],
            }
        })
        .collect()
}

/// The menu choosing `stage`'s settings in `project`: the agent, the
/// skills, the machine, the one in use ticked.
fn stage_menu(project: &Project, stage: Stage, known: &Known) -> Vec<MenuItem> {
    let mut items = Vec::new();
    if agent_stages().contains(&stage) {
        items.push(MenuItem::note("Agent"));
        items.extend(agent_menu(project, stage, known));
        items.push(MenuItem::note("Skills"));
        items.extend(skills_menu(project, stage, known));
    }
    if stage.facts().placed {
        items.push(MenuItem::note("Machine"));
        items.extend(machine_menu(project, stage, known));
    }
    items
}

/// The agents `stage` can start.
fn agent_menu(project: &Project, stage: Stage, known: &Known) -> Vec<MenuItem> {
    let workflow = &project.workflow;
    let pick =
        |label: String, on: bool, to: Setting, reopen: bool| tick(project, &label, on, to, reopen);
    let mut items = Vec::new();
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
    items
}

/// The skills `stage`'s agent can be told to use.
fn skills_menu(project: &Project, stage: Stage, known: &Known) -> Vec<MenuItem> {
    let workflow = &project.workflow;
    let pick =
        |label: String, on: bool, to: Setting, reopen: bool| tick(project, &label, on, to, reopen);
    let mut items = Vec::new();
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
    items
}

/// The machines `stage` can run on.
fn machine_menu(project: &Project, stage: Stage, known: &Known) -> Vec<MenuItem> {
    let workflow = &project.workflow;
    let pick =
        |label: String, on: bool, to: Setting, reopen: bool| tick(project, &label, on, to, reopen);
    let mut items = Vec::new();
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
            pages: &[],
            listening: None,
            shown: true,
            shared_file: true,
            home: Some("/home/me".into()),
            file: None,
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
    fn a_list_the_shared_file_gives_shows_and_only_the_file_changes_it() {
        let skills = nothing();
        let mut file = crate::projects::shared::SharedWorkflow::default();
        file.verify.insert("api".into(), vec!["make test".into()]);
        file.verify_timeout = Some(600);
        let known = Known {
            file: Some(file),
            ..known(&[], &skills)
        };
        let mut p = project();
        p.workflow.verify.insert("api".into(), vec!["old".into()]);
        p.workflow.setup.insert("api".into(), vec!["npm ci".into()]);
        let page = sheet_rows(&Sheet::Repo("api".into()), &p, &known);
        let at = |text: &str| {
            page.iter()
                .position(|r| r.cells[0] == text || r.cells[1] == text)
        };
        let checks = at("Checks").unwrap();
        assert_eq!(
            (&page[checks].item, page[checks].cells[2].as_str()),
            (&Item::Heading, FROM_FILE)
        );
        assert_eq!(page[checks + 1].item, Item::Note);
        assert_eq!(at("make test"), Some(checks + 1));
        assert_eq!(shared_said(FROM_FILE), "from shared file");
        assert!(at("old").is_none());
        // Setup isn't in the file: the project's, changed here.
        let setup = &page[at("npm ci").unwrap()];
        assert_eq!(setup.item, Item::Line(List::Setup, "api".into(), Some(0)));
        let checks = Item::Line(List::Checks, "api".into(), None);
        assert!(typed(&p, &checks, "x", &known).is_err());
        assert!(typed(&p, &Item::Timeout, "5 minutes", &known).is_err());
        assert_eq!(menu(&p, &checks, &known).len(), 1);
        let overview = rows(REPOS, &p, &known);
        assert!(
            overview
                .iter()
                .any(|r| r.cells[0] == "api: check \u{2014} make test")
        );
        let timeout = rows(FEATURES, &p, &known);
        let timeout = timeout.iter().find(|r| r.item == Item::Timeout).unwrap();
        assert_eq!(timeout.cells[1], "10 minutes (shared file)");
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
            Setting::Lines(List::Setup, "api".into(), vec!["npm ci".into()]),
            Setting::Pages(
                sandbox_pages::from_lines("App http://localhost:3000").unwrap(),
                None,
            ),
            Setting::Ports(vec![5432]),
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
            main: "/src/api".into(),
            suggested: Suggested {
                checks: vec!["cargo test".into()],
                ..Suggested::default()
            },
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
        assert_eq!(cells(&p), ["api", "main (default)", "Yes", "same"]);
        // One only a setting names is listed too, to be taken back.
        assert_eq!(rows(REPOS, &p, &known)[2].cells[0], "gone (not found)");
        // What its files suggest is offered, until it has some.
        let add = Item::AddLine("api".into());
        let offered =
            |p: &Project| (menu(p, &add, &known).iter()).any(|i| i.label == "Add cargo test");
        assert!(offered(&p));
        put(
            &mut p,
            Setting::Lines(List::Checks, "api".into(), vec!["true".into()]),
        );
        assert!(!offered(&p));
        let api = Item::Repo("api".into());
        assert!(typed(&p, &api, "nope", &known).is_err());
        let to = typed(&p, &api, "develop", &known).unwrap().unwrap();
        put(&mut p, to);
        put(&mut p, Setting::Ignored("api".into(), true));
        assert_eq!(cells(&p), ["api", "develop", "Left out", "same"]);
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
            parts: BTreeMap::new(),
            record: None,
            shared: Some("make start".into()),
            base: Some("make start".into()),
            mine: None,
        }];
        let known = Known {
            marks: &marks,
            ..known(&[], &skills)
        };
        let mut p = project();
        p.before_start = "make up".into();
        let all = rows(3, &p, &known);
        // The column has the file's value where it differs.
        assert_eq!(all[0].cells, ["Start commands", "make up", "make start"]);
        assert_eq!(all[1].cells[2], "same");
        assert_eq!(shared_said(&all[0].cells[2]), "shared: make start");
        // Without a file, nothing is in it.
        let none = Known {
            shared_file: false,
            ..self::known(&[], &skills)
        };
        assert_eq!(rows(3, &p, &none)[1].cells[2], "");
        // A repository's checks, none of its own, mark it in the overview.
        let checks = [SharedMark {
            key: "workflow.verify".into(),
            label: "checks".into(),
            mark: Mark::Changed,
            parts: [("api".to_owned(), Mark::Changed)].into(),
            record: None,
            shared: None,
            base: None,
            mine: None,
        }];
        let mut q = project();
        q.workflow.base.insert("api".into(), "main".into());
        let known_checks = Known {
            marks: &checks,
            ..self::known(&[], &skills)
        };
        let overview = sheet_rows(&Sheet::Section(REPOS), &q, &known_checks);
        assert_eq!(overview[0].cells[..1], ["api (not found)"]);
        assert_eq!(overview[0].cells[3], "differs");
        let folder = all.iter().find(|r| r.item.shared().is_empty()).unwrap();
        assert_eq!(folder.cells[2], "never shared");
        let actions: Vec<MenuAction> = (menu(&p, &Item::Before, &known).into_iter())
            .map(|i| i.action)
            .collect();
        assert!(actions.contains(&MenuAction::RunStartCommands("p".into())));
        assert!(actions.contains(&MenuAction::PortShared {
            project: p.id.clone(),
            key: "before_start".into()
        }));
    }

    #[test]
    fn a_repository_is_marked_only_for_what_differs_of_it() {
        let skills = nothing();
        let mark = |key: &str, repo: &str| SharedMark {
            key: key.into(),
            label: key.into(),
            mark: Mark::SharedChanged,
            parts: [(repo.to_owned(), Mark::OnlyYours)].into(),
            record: None,
            shared: Some(serde_json::json!({ "web": ["make"] })),
            base: None,
            mine: None,
        };
        let marks = [
            mark("workflow.base", "api"),
            mark("workflow.verify", "api"),
            mark("workflow.setup", "web"),
        ];
        let known = Known {
            marks: &marks,
            ..known(&[], &skills)
        };
        let mut p = project();
        for repo in ["api", "web"] {
            put(&mut p, Setting::Base(repo.into(), Some("dev".into())));
            let check = vec!["true".into()];
            put(&mut p, Setting::Lines(List::Checks, repo.into(), check));
        }
        let said: Vec<Vec<String>> = (rows(REPOS, &p, &known).into_iter())
            .filter(|r| r.cells[3] != "same")
            .map(|r| vec![r.cells[0].clone(), r.cells[3].clone()])
            .collect();
        // web's setup is only in the shared file: the row adding one says so.
        let not = "not in file".to_owned();
        assert_eq!(
            said,
            [
                ["api (not found)".to_owned(), not.clone()],
                ["api: check".to_owned(), not.clone()],
                ["web: add\u{2026}".to_owned(), not],
            ]
        );
        // Ship and retro read as on the Features page.
        let ship = Item::Shared("workflow.ship".into());
        assert_eq!(shared_text(Some(&"pr".into()), &ship), "Pull request");
        let auto = Some(&"auto".into());
        assert_eq!(shared_text(auto, &Item::Retro), "Once a feature ships");
        // Of what the team changed, the file's value.
        assert_eq!(
            shared_text(
                marks[2].shared.as_ref(),
                &Item::Line(List::Setup, "web".into(), None)
            ),
            "make"
        );
        let offers = |repo: &str| {
            (menu(&p, &Item::Repo(repo.into()), &known).iter())
                .any(|i| matches!(i.action, MenuAction::TakeShared { .. }))
        };
        assert!(offers("api") && !offers("web"));
    }

    #[test]
    fn a_stage_resets_to_its_defaults_and_back() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        let item = Item::Stage(Stage::Build);
        let removable = |p: &Project| {
            let rows = rows(FEATURES, p, &known);
            rows.iter().find(|r| r.item == item).unwrap().removable
        };
        assert!(!removable(&p));
        put(&mut p, Setting::Agent(Stage::Build, Some("Codex".into())));
        put(&mut p, Setting::Machine(Stage::Build, Some("box".into())));
        assert!(removable(&p));
        let to = removed(&p, &item).unwrap();
        let (set, was) = (p.clone(), current(&p, &to));
        put(&mut p, to);
        assert_eq!(p, project());
        put(&mut p, was);
        assert_eq!(p, set);
    }

    #[test]
    fn a_repositorys_page_heads_each_list() {
        let mut project = project();
        let w = &mut project.workflow;
        w.verify
            .insert("api".into(), vec!["cargo test".into(), "x".into()]);
        w.ignore.push("api".into());
        let skills = nothing();
        let known = known(&[], &skills);
        let api = Sheet::Repo("api".into());
        let line = |at| Item::Line(List::Checks, "api".into(), at);
        let items: Vec<Item> = (sheet_rows(&api, &project, &known).into_iter())
            .map(|r| r.item)
            .collect();
        assert_eq!(
            items,
            [
                Item::Base("api".into()),
                Item::InFeatures("api".into()),
                line(None),
                line(Some(0)),
                line(Some(1)),
                Item::Line(List::Setup, "api".into(), None),
                Item::Line(List::Run, "api".into(), None),
                Item::Line(List::Prepare, "api".into(), None),
                Item::Line(List::Cleanup, "api".into(), None),
                Item::Line(List::Copy, "api".into(), None),
            ]
        );
        // An empty list says what it is for, dim: nothing to take away.
        let rows = sheet_rows(&api, &project, &known);
        assert_eq!(rows[5].cells[1], "none, these run in each new worktree");
        assert!(!rows[5].removable);
        // Opened at its checks, it is on the first; at the rest, on the
        // list's own row.
        let place = |list| placed(Place::Lines(list), &project, &known, &["api".into()]);
        assert_eq!(place(List::Checks), (api.clone(), 3));
        assert_eq!(place(List::Setup), (api.clone(), 5));
        assert_eq!(place(List::Copy), (api.clone(), 9));
        let named = sheets(&project, &known);
        assert!(named.contains(&(api, "api".into(), "left out")));
        assert_eq!(
            removed(&project, &Item::InFeatures("api".into())),
            Some(Setting::Ignored("api".into(), false))
        );
    }

    #[test]
    fn a_list_is_under_its_title_on_a_page() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        p.workflow.sandbox_env.insert("A".into(), "1".into());
        let gone = BTreeMap::from([("/a".to_owned(), "/b".to_owned())]);
        p.workflow.machine_folders.insert("gone".into(), gone);
        let page = |tab| sheet_rows(&Sheet::Section(tab), &p, &known);
        let sandbox = page(SANDBOX);
        let items: Vec<&Item> = sandbox.iter().map(|r| &r.item).collect();
        let a = Item::Env(Some("A".into()));
        assert_eq!(
            items,
            [&Item::Page(None), &Item::Port(None), &Item::Env(None), &a]
        );
        assert_eq!(sandbox[3].cells[..2], ["", "A=1"]);
        // What a section lists, its page does: a machine's no longer saved too.
        assert_eq!(page(3).len(), rows(3, &p, &known).len());
        assert_eq!(page(3).last().unwrap().cells[0], "Folder on gone");
    }

    #[test]
    fn a_time_said_is_read_again() {
        for seconds in [1, 59, 60, 90, 900, 3600] {
            assert_eq!(time_of(&time_word(seconds)), Some(seconds));
        }
        assert_eq!(time_of("900"), Some(900));
        assert_eq!(time_of("1h"), Some(3600));
        for bad in ["", "0", "-5", "soon", "5 days", "99999999999999999999"] {
            assert_eq!(time_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_stages_settings_are_its_menu_in_parts() {
        let skills = nothing();
        let known = known(&[], &skills);
        let p = project();
        let of = |item: Item| {
            menu(&p, &item, &known)
                .into_iter()
                .filter(|i| !i.note)
                .count()
        };
        let stage = Stage::Build;
        let parts = of(Item::Agent(stage)) + of(Item::Skills(stage));
        let placed = usize::from(stage.facts().placed) * of(Item::Machine(stage));
        assert_eq!(of(Item::Stage(stage)), parts + placed);
    }

    #[test]
    fn a_search_has_every_sections_rows() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        p.workflow.ignore = vec!["docs".into()];
        let all = all_rows(&p, &known);
        assert!(all.iter().all(|r| r.cells.len() == FOUND.len()));
        // The Shared file page has the others' again.
        for section in &SECTIONS[..SHARED] {
            assert!(all.iter().any(|r| r.cells[0] == *section), "{section}");
        }
        let verify = Item::Stage(Stage::Verify);
        let verify = all.iter().find(|r| r.item == verify).unwrap();
        assert_eq!(verify.cells[2], "This machine (default)");
        let docs = Item::Repo("docs".into());
        let docs = all.iter().find(|r| r.item == docs).unwrap();
        assert!(docs.cells[2].ends_with(", left out"));
    }

    #[test]
    fn the_shared_file_page_groups_what_differs_and_advises() {
        let skills = nothing();
        let fresh = || known(&[], &skills);
        let mark = |key: &str, mark, mine: Value| SharedMark {
            key: key.into(),
            label: crate::projects::shared_sync::label(key, &[]),
            mark,
            parts: BTreeMap::new(),
            record: None,
            shared: Some(Value::from("make db")),
            base: Some(Value::from("make db")),
            mine: Some(mine),
        };
        let marks = [
            mark("workflow.verify", Mark::SharedChanged, Value::from("x")),
            mark("before_start", Mark::Changed, Value::from("make up")),
            mark(
                "workflow.copy",
                Mark::OnlyYours,
                serde_json::json!({ "api": [".env"] }),
            ),
        ];
        let known = Known {
            marks: &marks,
            machines: vec!["box".into()],
            ..known(&[], &skills)
        };
        let p = project();
        let all = rows(SHARED, &p, &known);
        let said: Vec<(&str, &str)> = (all.iter())
            .map(|r| (r.cells[0].as_str(), r.cells[2].as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("Team changed this: take it?", ""),
                ("Checks", ""),
                ("You changed this: share it?", ""),
                ("Start commands", "safe to share"),
                ("Only you have this", ""),
                (
                    "Files to copy",
                    "check before sharing: it may hold a secret"
                ),
                (NEVER_SHARED, ""),
                ("Port writes .gerdr/project.toml; you commit it.", ""),
            ]
        );
        assert_eq!(all[3].cells[1], "yours: make up; shared: make db");
        assert_eq!(all[5].cells[1], "yours: api: .env");
        // Only what is only yours goes with Del, and its menu says so.
        assert_eq!((all[3].removable, all[5].removable), (false, true));
        let copy = Item::Shared("workflow.copy".into());
        let labels: Vec<String> = menu(&p, &copy, &known)
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert!(labels.contains(&"Remove yours".to_owned()), "{labels:?}");
        let start = Item::Shared("before_start".into());
        let offers = menu(&p, &start, &known);
        assert!(offers[0].note, "the diff comes first");
        let acts: Vec<&MenuAction> = offers
            .iter()
            .filter(|i| !i.note)
            .map(|i| &i.action)
            .collect();
        assert_eq!(
            acts,
            [
                &MenuAction::PortShared {
                    project: p.id.clone(),
                    key: "before_start".into()
                },
                &MenuAction::TakeShared {
                    project: p.id.clone(),
                    key: Some("before_start".into())
                },
            ]
        );
        // Of one the team changed: no Take all; of two, a Take all.
        let take_all = |marks: &[SharedMark]| {
            let known = Known { marks, ..fresh() };
            let verify = Item::Shared("workflow.verify".into());
            let all = MenuAction::TakeShared {
                project: p.id.clone(),
                key: None,
            };
            (menu(&p, &verify, &known).into_iter()).any(|i| i.action == all)
        };
        assert!(!take_all(&marks));
        let two = [
            marks[0].clone(),
            mark("after_stop", Mark::SharedChanged, Value::from("y")),
        ];
        assert!(take_all(&two));
        // Its title counts them.
        let titles = sheets(&p, &known);
        assert!(titles.iter().any(|(_, t, _)| t == "Shared file (3)"));
        // A path of this machine, a machine's name.
        let home = mark(
            "before_start",
            Mark::Changed,
            Value::from("cd /home/me/app"),
        );
        assert_eq!(advice(&home, &[]), "only works on this machine");
        let boxed = mark("before_start", Mark::Changed, Value::from("ssh box make"));
        assert_eq!(
            advice(&boxed, &known.machines),
            "names a machine: a teammate's differ"
        );
        // Without a file: Share.
        let none = Known {
            shared_file: false,
            ..self::known(&[], &skills)
        };
        let items: Vec<Item> = rows(SHARED, &p, &none)
            .into_iter()
            .map(|r| r.item)
            .collect();
        assert_eq!(items, [Item::Note, Item::Share, Item::Note]);
        assert!(matches!(
            menu(&p, &Item::Share, &none)[0].action,
            MenuAction::ShareProject(_)
        ));
    }

    #[test]
    fn a_repositorys_lines_are_added_changed_moved_and_removed() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        let line = |at| Item::Line(List::Checks, "api".into(), at);
        for text in ["cargo test", " cargo clippy "] {
            let to = typed(&p, &line(None), text, &known).unwrap().unwrap();
            put(&mut p, to);
        }
        assert_eq!(p.workflow.verify["api"], ["cargo test", "cargo clippy"]);
        let all = rows(REPOS, &p, &known);
        let labels: Vec<&str> = all.iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(
            labels,
            [
                "api (not found)",
                "api: check",
                "api: check",
                "api: add\u{2026}",
                "Whole feature: add\u{2026}",
            ]
        );
        // The row adding a line is where it is typed.
        assert!(line(None).edits_at(&all[3].item));
        let to = Place::Lines(List::Checks);
        assert_eq!(place_row(to, &all, &["api".into()]), 1);
        let to = Place::Lines(List::Setup);
        assert_eq!(place_row(to, &all, &["api".into()]), 3);
        let up = menu(&p, &line(Some(1)), &known);
        let up = up.iter().find(|i| i.label == "Move up").unwrap();
        let MenuAction::ProjectSetting(change) = &up.action else {
            panic!("not a setting");
        };
        put(&mut p, change.to.clone());
        assert_eq!(p.workflow.verify["api"], ["cargo clippy", "cargo test"]);
        // Emptied, a line goes; the last one takes its key along.
        let to = typed(&p, &line(Some(0)), "", &known).unwrap().unwrap();
        put(&mut p, to);
        let to = removed(&p, &line(Some(0))).unwrap();
        put(&mut p, to);
        assert!(p.workflow.verify.is_empty());
    }

    #[test]
    fn a_command_of_several_lines_is_not_flattened_by_an_edit() {
        let mut p = project();
        p.workflow
            .verify
            .insert("api".into(), vec!["a \\\n  b".into()]);
        let item = Item::Line(List::Checks, "api".into(), Some(0));
        assert_eq!(field_text(&p, &item), None);
    }

    #[test]
    fn only_what_is_safe_on_the_real_data_runs_from_the_panel() {
        let found = [RepoLook {
            name: "api".into(),
            main: "/src/api".into(),
            suggested: Suggested::default(),
            base: "main".into(),
            branches: Ok(Vec::new()),
            optional: true,
        }];
        let mut p = project();
        for list in List::ALL {
            list.of_mut(&mut p.workflow)
                .insert("api".into(), vec!["# go".into()]);
        }
        let run = |list| run_of(&p, &Item::Line(list, "api".into(), Some(0)), &found);
        assert_eq!(run(List::Run), Some(("/src/api".into(), "go".into())));
        assert!(run(List::Checks).is_some() && run(List::Setup).is_some());
        assert!(run(List::Prepare).is_none() && run(List::Cleanup).is_none());
    }

    #[test]
    fn a_page_typed_takes_the_one_addresss_place() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        p.workflow.sandbox_url = Some("http://localhost:3000".into());
        let first = Item::Page(Some(0));
        let text = field_text(&p, &first).unwrap();
        assert_eq!(text, "App http://localhost:3000");
        assert!(typed(&p, &Item::Page(None), "admin", &known).is_err());
        let to = typed(&p, &Item::Page(None), "Admin http://localhost:8000", &known);
        put(&mut p, to.unwrap().unwrap());
        assert_eq!(p.workflow.sandbox_url, None);
        assert_eq!(p.workflow.sandbox_pages.len(), 2);
        let to = removed(&p, &first).unwrap();
        put(&mut p, to);
        assert_eq!(p.workflow.sandbox_pages[0].name, "Admin");
    }

    #[test]
    fn an_outside_port_is_a_port_and_there_once() {
        let skills = nothing();
        let known = known(&[], &skills);
        let mut p = project();
        let to = typed(&p, &Item::Port(None), "5432", &known);
        put(&mut p, to.unwrap().unwrap());
        for bad in ["5432", "0", "70000", "localhost:80"] {
            assert!(typed(&p, &Item::Port(None), bad, &known).is_err(), "{bad}");
        }
        let port = Item::Port(Some(5432));
        assert!(typed(&p, &port, "5432", &known).is_ok());
        let to = typed(&p, &port, "8080", &known).unwrap().unwrap();
        put(&mut p, to);
        assert_eq!(p.workflow.sandbox_outside, [8080]);
    }
}
