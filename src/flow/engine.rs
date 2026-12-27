//! The flow (ADR 0014): the features and the work under way on them, the
//! agents' panes it makes in each project's herdr session, and its watch of
//! them there. The flow daemon runs it for every project in the project
//! list, whether or not a desktop shows it; until its code is all here, a
//! desktop runs it too, on the features it shows.
//!
//! herdr is behind `Herdr`, so the flow is tested without a server.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    time::{Duration, Instant},
};

use super::{Act, Display, Level, Reply, State};
use crate::feature::Feature;
use crate::features::FeatureJobs;
use crate::{
    chrome::Theme,
    panes::{herdr::AgentStatus, layout::Dir, prepare::Prep},
};

/// What a session's poll found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Every pane there.
    pub panes: BTreeSet<String>,
    /// herdr's terminal in each pane, by pane: another machine shows it by it.
    pub terminals: BTreeMap<String, String>,
    /// What herdr says each pane's agent does, by pane.
    pub agents: BTreeMap<String, AgentStatus>,
    /// Its workspaces, in herdr's order.
    pub workspaces: Vec<super::spaces::SeenSpace>,
    /// What each agent is called, by pane.
    pub names: BTreeMap<String, String>,
    /// Each agent's title, as its sidebar card shows it, by pane.
    pub titles: BTreeMap<String, String>,
}

/// Where a new pane goes: the workspace on feature folder `dir` of herdr
/// session `session` (herdr workspace `workspace` if the project's record
/// names one), made and labelled `title` if there is none; the tab is
/// named `tab`, which the gerdrs show it as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place<'a> {
    pub session: &'a str,
    pub workspace: Option<&'a str>,
    pub dir: &'a Path,
    pub title: &'a str,
    pub tab: &'a str,
}

/// The engine's herdr: the project sessions' servers.
pub trait Herdr: Send {
    /// A new tab of `at`, its shell in `cwd` running `command`, with
    /// `display`'s environment: its pane. Starts the session if it isn't
    /// running.
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        display: &Display,
    ) -> Result<String, String>;
    /// What runs in `session` now; `None` if it isn't running.
    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String>;
    /// Close `pane` of `session`.
    fn close(&mut self, session: &str, pane: &str) -> Result<(), String>;
    /// Whether something still runs in `pane` of `session` (its agent, not
    /// its shell at the prompt, which would run a line as a command).
    fn runs(&mut self, session: &str, pane: &str) -> Result<bool, String>;
    /// A new pane of `at` that takes nothing in front, with only its shell
    /// in `cwd`: a tab named `at.tab`, or split off `beside` (the pane, which
    /// way, and the share it keeps). Starts the session if it isn't running.
    fn pane(
        &mut self,
        at: &Place,
        beside: Option<(&str, Dir, f64)>,
        cwd: &Path,
        display: &Display,
    ) -> Result<String, String>;
    /// The tabs of `at`'s workspace, oldest first: each one's name and
    /// panes. None while it has no workspace.
    fn tabs(&mut self, at: &Place) -> Result<Vec<(String, Vec<String>)>, String>;
    /// Whether `pane` of `session` is there with its shell at the prompt.
    fn at_prompt(&mut self, session: &str, pane: &str) -> bool;
    /// Ready the shells of `preps` in `session` and run their lines, off the
    /// thread.
    fn prepare(&mut self, session: &str, preps: Vec<Prep>);
}

/// What the flow wants of the desktops: to tell the user something, or show
/// an agent. A desktop running the flow does it once its event is through
/// (`Gerdr::engine_said`). Each says whom it is for (`Effect::audience`) and
/// what it tells the user (`Effect::words`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Say {
        text: String,
        level: crate::ui::toast::Level,
        button: Option<(String, super::button::Button)>,
    },
    Focus(crate::agents::AgentKey),
    /// Tell the user, outside gerdr if it isn't in sight, that `summary`
    /// happened to feature `slug` (in `pane`, if an agent's).
    Notify {
        project: String,
        slug: String,
        pane: Option<String>,
        summary: String,
    },
    /// Put the feature tab's cursor back on the stage the feature is at.
    CursorToCurrent {
        project: String,
        slug: String,
    },
    /// Do `act` on the agent in herdr pane `pane`, through the agent
    /// driver; `then` says what a line was for.
    Drive {
        pane: String,
        act: crate::chat::drive::Act,
        then: crate::chat::LineFor,
    },
    /// Do `op` to the agent in herdr pane `pane`, as its chat would
    /// (`Act::Chat`; a `Drive` goes as `Drive`).
    Chat {
        pane: String,
        op: super::ChatOp,
    },
    /// Close the pane, and whatever shows it.
    ClosePane(String),
    /// Close feature `slug`'s doc tabs of `stage`, which is done.
    CloseDoneDocs {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// Drop the toasts whose button does `button`.
    DropToasts(super::button::Button),
    /// Make the check cards say what the features' Verify checks are at.
    CheckCards,
    /// Bring feature `slug`'s stage page to the front of its workspace.
    ShowStagePage {
        project: String,
        slug: String,
    },
    /// The open code review of feature `slug` shows its findings as the
    /// record has them.
    FindingsChanged {
        project: String,
        slug: String,
    },
    /// Feature `slug`'s fix plan is done with: its comments and tabs go,
    /// and Code review's page shows its fixes again if the round was
    /// Code review's (`code_review`).
    FixPlanDone {
        project: String,
        slug: String,
        code_review: bool,
    },
    /// Code review's comments `back` of feature `slug` are back from a
    /// dropped fix round, `own` the user's own now.
    CommentsBack {
        project: String,
        slug: String,
        back: Vec<crate::git::repos::review::Comment>,
        own: usize,
    },
    /// Feature `slug`'s Code review comments changed (`Act::CodeComment`):
    /// every desktop's open review of it takes them in.
    CodeComments {
        project: String,
        slug: String,
    },
    /// Feature `slug`'s `file` is done with (`done`: its comments go and
    /// its tab gives way), or is new on disk: its tab, if it shows, reads it.
    Doc {
        project: String,
        slug: String,
        file: crate::features::stages::doc_review::DocFile,
        done: bool,
    },
    /// Show pane `pane` of another machine (`<id>/<pane>`) here.
    ShowMachinePane(String),
    /// Ask the user.
    Ask(Box<AskUser>),
    /// Bring feature `slug`'s Build agent up, if it waits for the user to
    /// send what it was just given.
    ShowBuildAgent {
        project: String,
        slug: String,
    },
    /// Feature `slug`'s AI review findings went to its Build agent: their
    /// diff closes if it is open, and with `comments` the cards of the
    /// comments sent go.
    FindingsSent {
        project: String,
        slug: String,
        comments: bool,
    },
    /// `stage`'s file of feature `slug` went to the archive folder: its doc
    /// tabs close, or say it is gone.
    ForgetDocs {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// The open code review of feature `slug` shows its diff as it is now.
    DiffChanged {
        project: String,
        slug: String,
    },
    /// Feature `slug` shipped: the tabs of its workspace but its own close,
    /// kept to reopen.
    CloseFeatureTabs {
        project: String,
        slug: String,
    },
    /// Feature `slug` shipped with its worktrees ticked to go: removed
    /// with its workspace closed first, or asked, `losses` named.
    RemoveAfterShip {
        project: String,
        slug: String,
        losses: Vec<String>,
    },
    /// Remove feature `slug`'s worktrees as `how` says, asked on the web:
    /// its workspace closes first.
    RemoveFeature {
        project: String,
        slug: String,
        how: crate::features::FeatureRemoval,
    },
    /// Feature `slug`'s worktrees went: `text` says so, with Restore when
    /// they can come back; its problems go.
    FeatureRemoved {
        project: String,
        slug: String,
        title: String,
        text: String,
        abandoned: bool,
    },
    /// Keep `message` of feature `slug`'s failed squash as its draft.
    SquashDraft {
        project: String,
        slug: String,
        message: String,
    },
    /// Ship's git work ended: the repositories' marks are read again.
    RefreshGit,
    /// CI that ran finished, as a GitHub round found (ADR 0033): every
    /// desktop says so in a notification titled `summary`, opening `link`;
    /// the one told to `push` sends the phones a note too.
    CiDone {
        summary: String,
        body: String,
        link: String,
        push: bool,
    },
    /// The feature tab of feature `slug` picks repository `key`.
    SelectRepo {
        project: String,
        slug: String,
        key: String,
    },
    /// Review `slug`'s review went to GitHub (`url`): `text` says so, with
    /// a way to open it.
    ReviewPosted {
        project: String,
        slug: String,
        text: String,
        url: String,
    },
    /// Review `slug` of `project` was made: a desktop showing the project
    /// opens it.
    OpenReview {
        project: String,
        slug: String,
    },
    /// Repositories `keys` of review `slug` lost their pull requests: taken
    /// out, asking first when that would lose work.
    DropRepos {
        project: String,
        slug: String,
        keys: Vec<String>,
    },
    /// Review `slug` was titled `title` from `old`: its workspace follows,
    /// unless the user named it.
    ReviewRetitled {
        slug: String,
        old: String,
        title: String,
    },
    /// Feature `slug`'s worktrees are back (`dirs` its folders): its
    /// workspace opens with the tabs it had, and `text` says so.
    WorktreesBack {
        project: String,
        slug: String,
        dirs: Vec<std::path::PathBuf>,
        text: String,
    },
    /// Say `text`, a success of shipping feature `slug`, with a Reopen
    /// button when it closed its workspace or tabs just now.
    Shipped {
        project: String,
        slug: String,
        text: String,
    },
    /// Say `text`, why shipping feature `slug` stopped, with a way to fix
    /// it; nothing it closed just now is offered back.
    ShipFailed {
        project: String,
        slug: String,
        text: String,
    },
    /// Ask the user to ship feature `slug`, `waited` for its check.
    AskShip {
        project: String,
        slug: String,
        waited: bool,
    },
    /// Feature `slug` began being made: its workspace opens on its
    /// Starting page, shown when `focus`.
    OpenStarting {
        project: String,
        slug: String,
        title: String,
        focus: bool,
    },
    /// Feature `slug`'s start ended: its workspace goes, and the user is
    /// back where they began it if they were on its page.
    EndStarting {
        slug: String,
    },
    /// The start begun as `old` (an issue's, before its dialog) goes on as
    /// feature `new`, titled `title`.
    StartingRekeyed {
        project: String,
        old: String,
        new: String,
        title: String,
    },
    /// Feature `slug` is made and kept: its Starting page turns into its
    /// own, and `text` says so.
    StartingMade {
        project: String,
        slug: String,
        text: String,
    },
    /// Feature `slug`, made from a seeded dialog, goes on to Discover with
    /// what it was seeded with.
    SeededMade {
        project: String,
        slug: String,
        seed: crate::features::Seed,
    },
    /// The issue of feature `slug`'s start was read and taken: the new
    /// feature dialog opens seeded with it, titled `title`.
    IssueRead {
        project: String,
        slug: String,
        from: Option<std::path::PathBuf>,
        title: String,
        seed: crate::features::Seed,
    },
    /// Feature `slug` being made is called `title` now.
    StartingRenamed {
        slug: String,
        title: String,
    },
    /// Making feature `slug` failed: the user hears of it if its page
    /// doesn't show.
    StartFailed {
        project: String,
        slug: String,
    },
    /// Drop the toasts whose text starts with this.
    DropToastsSaying(String),
    /// Save the feature: a desktop saves through the daemon.
    Save {
        project: String,
        slug: String,
    },
    /// The feature is no longer written here: its record left its folder
    /// (the daemon forgets it).
    Gone {
        project: String,
        slug: String,
    },
    /// Feature `slug` is no longer shown here: close its workspace and say
    /// `closed`, unless what the user started runs in it, then say `running`.
    /// To every desktop.
    LeftHere {
        project: String,
        slug: String,
        running: String,
        closed: String,
    },
    /// Taking feature `slug` over ended: to every desktop, for the one whose
    /// press waits on it.
    TakeEnded {
        project: String,
        slug: String,
        end: crate::machines::lease::TakeOutcome,
    },
}

impl Effect {
    /// Who does it (see `Audience`). A match with no catch-all: a new
    /// effect says whom it is for here, and nowhere else.
    pub fn audience(&self) -> Audience {
        use Alone::{Daemon, Dropped, Waits};
        let runner = |eyes, alone| Audience::Runner { eyes, alone };
        match self {
            Self::Save { .. } | Self::Gone { .. } => Audience::Daemon,
            Self::LeftHere { .. }
            | Self::TakeEnded { .. }
            | Self::EndStarting { .. }
            | Self::StartingRekeyed { .. }
            | Self::StartingRenamed { .. }
            | Self::StartingMade { .. }
            | Self::RefreshGit
            | Self::CiDone { .. }
            | Self::ReviewRetitled { .. }
            | Self::Doc { done: false, .. }
            | Self::CodeComments { .. } => Audience::EveryDesktop,
            Self::Say { .. } => runner(true, Waits),
            Self::Ask(_)
            | Self::AskShip { .. }
            | Self::Shipped { .. }
            | Self::ShipFailed { .. }
            | Self::ReviewPosted { .. }
            | Self::StartFailed { .. }
            | Self::Focus(_)
            | Self::CursorToCurrent { .. }
            | Self::ShowStagePage { .. }
            | Self::ShowBuildAgent { .. }
            | Self::ShowMachinePane(_)
            | Self::DropToasts(_)
            | Self::DropToastsSaying(_)
            | Self::SeededMade { .. }
            | Self::IssueRead { .. } => runner(true, Dropped),
            Self::Notify { .. }
            | Self::ClosePane(_)
            | Self::Drive { .. }
            | Self::RemoveAfterShip { .. }
            | Self::RemoveFeature { .. } => runner(false, Daemon),
            Self::FeatureRemoved { .. } | Self::DropRepos { .. } => runner(false, Waits),
            Self::Chat { .. }
            | Self::CloseDoneDocs { .. }
            | Self::CheckCards
            | Self::FindingsChanged { .. }
            | Self::FixPlanDone { .. }
            | Self::CommentsBack { .. }
            | Self::Doc { done: true, .. }
            | Self::FindingsSent { .. }
            | Self::ForgetDocs { .. }
            | Self::DiffChanged { .. }
            | Self::CloseFeatureTabs { .. }
            | Self::SquashDraft { .. }
            | Self::SelectRepo { .. }
            | Self::OpenReview { .. }
            | Self::WorktreesBack { .. }
            | Self::OpenStarting { .. } => runner(false, Dropped),
        }
    }

    /// What it tells the user, as a toast says it: a web page shows it
    /// when no desktop would (`Daemon::tell_web`). None for what shows or
    /// does something.
    pub fn words(&self) -> Option<Words> {
        use crate::ui::toast::Level;
        let told = |text: &String, level| {
            Some(Words {
                text: text.clone(),
                level,
                button: None,
            })
        };
        match self {
            Self::Say {
                text,
                level,
                button,
            } => Some(Words {
                text: text.clone(),
                level: *level,
                button: button.clone(),
            }),
            Self::Shipped { text, .. }
            | Self::ReviewPosted { text, .. }
            | Self::WorktreesBack { text, .. }
            | Self::FeatureRemoved { text, .. } => told(text, Level::Success),
            Self::ShipFailed { text, .. } => told(text, Level::Error),
            Self::Focus(_)
            | Self::Notify { .. }
            | Self::CursorToCurrent { .. }
            | Self::Drive { .. }
            | Self::Chat { .. }
            | Self::ClosePane(_)
            | Self::CloseDoneDocs { .. }
            | Self::DropToasts(_)
            | Self::CheckCards
            | Self::ShowStagePage { .. }
            | Self::FindingsChanged { .. }
            | Self::FixPlanDone { .. }
            | Self::CommentsBack { .. }
            | Self::CodeComments { .. }
            | Self::Doc { .. }
            | Self::ShowMachinePane(_)
            | Self::Ask(_)
            | Self::ShowBuildAgent { .. }
            | Self::FindingsSent { .. }
            | Self::ForgetDocs { .. }
            | Self::DiffChanged { .. }
            | Self::CloseFeatureTabs { .. }
            | Self::RemoveAfterShip { .. }
            | Self::RemoveFeature { .. }
            | Self::SquashDraft { .. }
            | Self::RefreshGit
            | Self::CiDone { .. }
            | Self::SelectRepo { .. }
            | Self::OpenReview { .. }
            | Self::DropRepos { .. }
            | Self::ReviewRetitled { .. }
            | Self::AskShip { .. }
            | Self::OpenStarting { .. }
            | Self::EndStarting { .. }
            | Self::StartingRekeyed { .. }
            | Self::StartingMade { .. }
            | Self::SeededMade { .. }
            | Self::IssueRead { .. }
            | Self::StartingRenamed { .. }
            | Self::StartFailed { .. }
            | Self::DropToastsSaying(_)
            | Self::Save { .. }
            | Self::Gone { .. }
            | Self::LeftHere { .. }
            | Self::TakeEnded { .. } => None,
        }
    }
}

/// Who does an effect (`Effect::audience`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    /// The daemon, as the flow's one writer: a save, a record gone.
    Daemon,
    /// Every desktop, not only the one running the flow.
    EveryDesktop,
    /// The desktop running the flow of its project. With `eyes` it is for
    /// the eyes of the user who asked, and nothing else: it goes back to a
    /// web client's command (`Daemon::command`), as it shows or asks
    /// something and changes nothing. `alone` says what becomes of it with
    /// no such desktop.
    Runner { eyes: bool, alone: Alone },
}

/// What becomes of an effect for the desktop running the flow, with none
/// running it (`Daemon::route`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alone {
    /// The daemon does it itself (`Daemon::alone`).
    Daemon,
    /// It waits for a desktop: the user wasn't there.
    Waits,
    /// It is for eyes on it now, and goes.
    Dropped,
}

/// What an effect tells the user (`Effect::words`).
#[derive(Clone, Debug)]
pub struct Words {
    pub text: String,
    pub level: crate::ui::toast::Level,
    pub button: Option<(String, super::button::Button)>,
}

/// Ask the user `title`: `go` does `then`, `other` its own.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AskUser {
    pub title: String,
    pub body: String,
    pub other: Option<(String, super::button::Button)>,
    pub go: String,
    pub then: super::button::Button,
    /// Unanswered that long, the client presses a button for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<Fallback>,
}

/// What an ask does unanswered (`AskUser::fallback`): after `secs`, it
/// presses `other` (`other`), else `go`, telling the flow `said` first
/// (`Act::Unanswered`): the line the feature's log gets.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fallback {
    pub secs: u64,
    pub other: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// What a desktop knows of the panes, for the flow it runs: told at the end
/// of each event and before each watch tick (`Gerdr::pane_facts`). A pane
/// not in it is gone.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PaneFacts {
    /// The project the desktop shows: its session's panes are these.
    pub shown: Option<String>,
    /// What herdr says each agent of the shown project's session does.
    pub agents: HashMap<String, AgentStatus>,
    /// The herdr panes in the desktop's tabs.
    pub here: BTreeSet<String>,
    /// The machines reached, by id: the panes each listed last (bare, with
    /// its agent's status, one settling as working), if it listed any.
    pub machines: HashMap<String, Option<HashMap<String, Option<AgentStatus>>>>,
    /// The panes whose line typed by the chat isn't seen taken yet.
    pub lines_watched: BTreeSet<String>,
    /// The features whose page the desktop shows, by project and slug: the
    /// daemon's patch watch probes them every `PANEL_EVERY`.
    #[serde(default)]
    pub watching: BTreeSet<(String, String)>,
    /// The features of other machines the desktop shows or has a workspace
    /// of, by project and slug: their code comes here (`views_tick`).
    #[serde(default)]
    pub code_wanted: BTreeSet<(String, String)>,
    /// What the desktop's chat holds of each agent pane, for a web client
    /// (`Request::Chat`): its ask, side questions, a reply held, its tools
    /// running, its chat as found. Only panes with any of it.
    #[serde(default)]
    pub chats: BTreeMap<String, serde_json::Value>,
}

/// How often the engine asks the sessions what runs.
pub const POLL: Duration = Duration::from_secs(1);

/// How often the project list is read again.
const PROJECTS_AGAIN: Duration = Duration::from_secs(10);

/// The flow of every project.
pub struct Engine {
    /// The records, the mirror and the flow settings (ADR 0016).
    pub view: super::view::View,
    /// The work under way on the features.
    pub jobs: FeatureJobs,
    /// The projects gerdr knows, and what it remembers of them.
    pub projects: crate::projects::Store,
    /// The features' AI work: what their agents were told and did.
    pub ai_work: crate::ai_work::Live,
    /// Other machines, and the dialog connecting one (see `machines`).
    pub machines: crate::machines::Machines,
    pub(crate) herdr: Box<dyn Herdr>,
    /// The last desktop's display, for the panes made.
    display: Option<Display>,
    /// When the project list was last read from disk, for an engine that
    /// reads it itself (the daemon's); a desktop's keeps its own.
    projects_read: Option<Option<Instant>>,
    /// What each running session was last seen to hold, by session.
    pub(crate) seen: BTreeMap<String, Seen>,
    /// The sessions whose last poll failed, told in the log once.
    poll_failing: BTreeSet<String>,
    /// The panes it opened lately, by project, with when: there before
    /// the facts a desktop sends list them (`OPENED_FOR`).
    opened: Vec<(String, String, Instant)>,
    /// What the desktops are to do, in order.
    pub out: Vec<Effect>,
    /// What the desktop running the flow knows of the panes.
    pub facts: PaneFacts,
    /// Every watched agent and tab (`watching_tick`).
    pub(crate) watching: super::watching::Watching,
}

/// The engine reads through its flow view: each query is written once, on
/// `View`, for the daemon and every client (ADR 0016).
impl std::ops::Deref for Engine {
    type Target = super::view::View;
    fn deref(&self) -> &super::view::View {
        &self.view
    }
}

impl Engine {
    /// What the flow has under way, for the desktops; work in `was` keeps
    /// the start it had there.
    pub(in crate::flow) fn mirror(&self, was: &crate::features::Mirror) -> crate::features::Mirror {
        crate::features::Mirror {
            machine_troubles: (self.machines.links.iter())
                .filter_map(|(name, link)| link.work.as_ref()?.flow.as_ref()?.trouble(name))
                .collect(),
            viewed: self.view.features.viewed.clone(),
            writers: (self.view.features.viewed.values().flatten())
                .filter_map(|f| Some(((f.project.clone(), f.slug.clone()), f.writer.clone()?)))
                .collect(),
            seen: self.view.features.seen.clone(),
            code_here: (self.view.features.code_here.iter())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            names: (self.machines.names.iter())
                .map(|(id, name)| (id.clone(), name.clone()))
                .collect(),
            taking: self.takes_shown(),
            links: self.machines.ridden(),
            problems: (self.view.features.problems.iter())
                .map(|(source, texts)| (source.clone(), texts.iter().cloned().collect()))
                .collect(),
            panes: was.panes.clone(),
            workspaces: was.workspaces.clone(),
            machine_panes: was.machine_panes.clone(),
            places: self.places(),
            criteria: (self.view.features.criteria.iter())
                .filter(|((p, s), c)| !c.is_empty() && self.view.feature(p, s).is_some())
                .map(|(k, c)| (k.clone(), c.clone()))
                .collect(),
            machines_saved: !self.machines.saved.is_empty(),
            no_repository: (self.view.features.all.values().flatten())
                .filter(|f| f.status == crate::feature::Status::Open)
                .filter(|f| crate::feature::layout::none_to_link(f))
                .map(|f| (f.project.clone(), f.slug.clone()))
                .collect(),
            ..self.run_state(was)
        }
    }

    /// Keep the view's mirror current with the work this engine runs: call
    /// it where that work starts, ends or changes.
    pub(crate) fn publish(&mut self) {
        self.keep_starts();
        let run = self.run_state(&self.view.mirror);
        let m = &mut self.view.mirror;
        m.busy = run.busy;
        m.agents = run.agents;
        m.retros = run.retros;
        m.verifying = run.verifying;
        m.pending_verify = run.pending_verify;
        m.setting_up = run.setting_up;
        m.sandbox_stops = run.sandbox_stops;
        m.starting = run.starting;
    }

    /// The run state part of the mirror: the work running off the thread,
    /// the stage agents' and retro agents' watches, and the checks.
    fn run_state(&self, was: &crate::features::Mirror) -> crate::features::Mirror {
        let now = crate::sys::clock::now_secs();
        let jobs = &self.jobs;
        let started = |b: &crate::features::Busy| {
            let same = |(w, _): &&(crate::features::Busy, u64)| {
                w.project == b.project && w.slug == b.slug && w.job == b.job
            };
            let since = jobs
                .running
                .since
                .get(&(b.project.clone(), b.slug.clone(), b.job));
            (was.busy.iter().find(same).map(|(_, at)| *at))
                .unwrap_or_else(|| now.saturating_sub(since.map_or(0, |at| at.elapsed().as_secs())))
        };
        crate::features::Mirror {
            busy: (jobs.running.busy.iter())
                .map(|b| (jobs.running.shown(b), started(b)))
                .collect(),
            agents: self.watching.views(),
            retros: self.watching.retro_stands(),
            verifying: jobs.build.verifying.iter().cloned().collect(),
            pending_verify: jobs.build.pending_verify.iter().cloned().collect(),
            setting_up: jobs.build.setting_up.iter().cloned().collect(),
            sandbox_stops: jobs.build.sandbox_stops.keys().cloned().collect(),
            starting: (jobs.starting.iter())
                .map(|(k, s)| (k.clone(), s.clone()))
                .collect(),
            ..Default::default()
        }
    }

    /// Tell the user `text` in the problems list, under `source`, until it
    /// is taken back (`problem_over`).
    pub(crate) fn problem(&mut self, source: &str, text: String) {
        (self
            .view
            .features
            .problems
            .entry(source.to_owned())
            .or_default())
        .insert(text);
    }

    /// `text` is no longer a problem.
    pub(crate) fn problem_over(&mut self, source: &str, text: &str) {
        if let Some(texts) = self.view.features.problems.get_mut(source) {
            texts.remove(text);
        }
    }

    pub(crate) fn new(herdr: Box<dyn Herdr>) -> Self {
        Self {
            view: Default::default(),
            jobs: FeatureJobs::default(),
            projects: crate::projects::Store::default(),
            ai_work: crate::ai_work::Live::off(),
            machines: crate::machines::Machines::default(),
            herdr,
            display: None,
            projects_read: None,
            seen: BTreeMap::new(),
            poll_failing: BTreeSet::new(),
            opened: Vec::new(),
            out: Vec::new(),
            facts: PaneFacts::default(),
            watching: Default::default(),
        }
    }

    /// Run `project`'s flow with `facts` of its panes, and publish how
    /// they stand: the pane queries read the view.
    pub(in crate::flow) fn set_facts(&mut self, project: &str, mut facts: PaneFacts) {
        // One it just opened is there, though a desktop hasn't seen it yet:
        // a second Start then finds the first's agent, not none.
        let now = Instant::now();
        (self.opened).retain(|(p, pane, at)| {
            now.duration_since(*at) < OPENED_FOR && !(p == project && facts.here.contains(pane))
        });
        let mine = (self.opened.iter()).filter(|(p, ..)| p == project);
        facts.here.extend(mine.map(|(_, pane, _)| pane.clone()));
        let m = &mut self.view.mirror;
        let panes = crate::features::Panes {
            agents: facts.agents.iter().map(|(p, s)| (p.clone(), *s)).collect(),
            here: facts.here.clone(),
        };
        m.panes.insert(project.to_owned(), panes);
        m.machine_panes = (facts.machines.iter())
            .map(|(id, panes)| {
                let listed = panes
                    .as_ref()
                    .map(|p| p.iter().map(|(b, s)| (b.clone(), *s)).collect());
                (id.clone(), listed)
            })
            .collect();
        self.facts = facts;
    }

    /// Whether the agent in herdr pane `pane` of the shown project is paused.
    pub(in crate::flow) fn pane_paused(&self, pane: &str) -> bool {
        let project = self.facts.shown.as_deref();
        (self.projects.paused_agents.iter())
            .any(|p| p.live() && Some(p.project.as_str()) == project && p.pane == pane)
    }

    /// Feature `slug` of `project`, to change: only this machine's own. The
    /// engine's alone: a client's view has none (ADR 0016).
    pub(crate) fn feature_mut(&mut self, project: &str, slug: &str) -> Option<&mut Feature> {
        (self.view.features.all.get_mut(project)?)
            .iter_mut()
            .find(|f| f.slug == slug)
    }

    /// Save feature `slug` of `project` as it is now.
    pub(crate) fn save_feature(&mut self, project: &str, slug: &str) {
        let save = Effect::Save {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        let same = |e: &Effect| matches!((e, &save), (Effect::Save { project: a, slug: b }, Effect::Save { project: c, slug: d }) if a == c && b == d);
        if !self.out.iter().any(same) {
            self.out.push(save);
        }
    }

    /// What machine `id` is called.
    pub(crate) fn machine_name(&self, id: &str) -> String {
        self.machines.machine_name(id)
    }

    /// The changes left uncommitted on machines in feature `slug`.
    pub(in crate::flow) fn machine_dirt(&self, project: &str, slug: &str) -> Vec<String> {
        self.machines.machine_dirt(project, slug)
    }

    /// Whether this machine is `id`.
    pub(crate) fn is_this_machine(id: &str) -> bool {
        crate::machines::views::own_id().as_deref() == Some(id)
    }

    /// Where the threads send what they came to (set up by the daemon).
    pub(crate) fn feature_sender(&self) -> Option<calloop::channel::Sender<crate::flow::Done>> {
        self.jobs.done.clone()
    }

    /// What the latest read of feature `slug`'s code found, if one is back.
    pub(in crate::flow) fn feature_reading(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<&crate::feature::patch::Reading> {
        self.view.features.feature_reading(project, slug)
    }

    /// The latest probe of feature `slug`, if one is back.
    pub(in crate::flow) fn last_probe(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<&crate::feature::ship::Probe> {
        self.view.features.last_probe(project, slug)
    }

    /// The acceptance criteria of feature `slug`'s brief, as last read.
    pub(in crate::flow) fn criteria(
        &self,
        project: &str,
        slug: &str,
    ) -> &[crate::feature::manual::Criterion] {
        self.view.features.criteria(project, slug)
    }

    /// Tell the user `summary` happened to feature `slug`, outside gerdr if
    /// it isn't in sight.
    pub(crate) fn notify_feature(
        &mut self,
        project: &str,
        slug: &str,
        pane: Option<String>,
        summary: &str,
    ) {
        self.out.push(Effect::Notify {
            project: project.to_owned(),
            slug: slug.to_owned(),
            pane,
            summary: summary.to_owned(),
        });
    }

    /// Whether something still runs in herdr pane `pane` of the shown
    /// project's session.
    pub(in crate::flow) fn pane_runs(&mut self, pane: &str) -> Result<bool, String> {
        let project = self.facts.shown.clone().ok_or("herdr isn't connected")?;
        let session = self.session(&project).ok_or("herdr isn't connected")?;
        self.herdr.runs(&session, pane)
    }

    /// Do `act` on the agent in pane `pane` through the agent driver: Ok
    /// once it is on its way. How it went comes back to the desktop.
    pub(in crate::flow) fn drive(
        &mut self,
        pane: &str,
        act: crate::chat::drive::Act,
        then: crate::chat::LineFor,
    ) -> Result<(), String> {
        self.out.push(Effect::Drive {
            pane: pane.to_owned(),
            act,
            then,
        });
        Ok(())
    }

    /// Type `line` to the agent in pane `pane` (see `drive`).
    pub(in crate::flow) fn type_to_agent(
        &mut self,
        pane: &str,
        line: &str,
        then: crate::chat::LineFor,
    ) -> Result<(), String> {
        self.drive(pane, crate::chat::drive::Act::Line(line.to_owned()), then)
    }

    /// Drop the toasts whose button does `button`.
    pub(crate) fn drop_toasts_doing(&mut self, button: super::button::Button) {
        self.out.push(Effect::DropToasts(button));
    }

    /// The toasts offering to send feature `slug`'s fixes or write its
    /// final plan go: that was just done, or is under way.
    pub(in crate::flow) fn forget_doc_tabs(
        &mut self,
        project: &str,
        slug: &str,
        stage: crate::feature::Stage,
    ) {
        self.out.push(Effect::ForgetDocs {
            project: project.to_owned(),
            slug: slug.to_owned(),
            stage,
        });
    }

    pub(in crate::flow) fn drop_fix_toasts(&mut self, project: &str, slug: &str) {
        use super::{Act, button::Button};
        let (p, s) = (project, slug);
        self.drop_toasts_doing(Button::act(p, s, Act::FindingsGo { unplanned: false }));
        self.drop_toasts_doing(Button::act(p, s, Act::FindingsGo { unplanned: true }));
        self.drop_toasts_doing(Button::act(p, s, Act::WriteFinalPlan));
    }

    /// Drop the toasts whose text starts with `start`.
    pub(crate) fn drop_toasts_saying(&mut self, start: &str) {
        self.out.push(Effect::DropToastsSaying(start.to_owned()));
    }

    pub(in crate::flow) fn feature_diff_changed(&mut self, project: &str, slug: &str) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.out.push(Effect::DiffChanged { project, slug });
    }

    pub(in crate::flow) fn show_shipped(&mut self, project: &str, slug: &str, text: String) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.out.push(Effect::Shipped {
            project,
            slug,
            text,
        });
    }

    pub(in crate::flow) fn ship_failed(&mut self, project: &str, slug: &str, text: String) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.out.push(Effect::ShipFailed {
            project,
            slug,
            text,
        });
    }

    pub(in crate::flow) fn ask_ship_checked(&mut self, project: &str, slug: &str, waited: bool) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.out.push(Effect::AskShip {
            project,
            slug,
            waited,
        });
    }

    /// Bring feature `slug`'s Build agent up if it waits for the user.
    pub(in crate::flow) fn show_build_agent(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::ShowBuildAgent {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// Feature `slug`'s findings went to its Build agent (`FindingsSent`).
    pub(in crate::flow) fn findings_sent(&mut self, project: &str, slug: &str, comments: bool) {
        self.out.push(Effect::FindingsSent {
            project: project.to_owned(),
            slug: slug.to_owned(),
            comments,
        });
    }

    /// Close feature `slug`'s doc tabs of `stage`, which is done.
    pub(in crate::flow) fn close_done_docs(
        &mut self,
        project: &str,
        slug: &str,
        stage: crate::feature::Stage,
    ) {
        self.out.push(Effect::CloseDoneDocs {
            project: project.to_owned(),
            slug: slug.to_owned(),
            stage,
        });
    }

    /// Close pane `pane`, and whatever shows it.
    pub(crate) fn close_herdr_pane(&mut self, pane: &str) {
        self.out.push(Effect::ClosePane(pane.to_owned()));
    }

    /// Make the check cards say what the features' Verify checks are at.
    pub(in crate::flow) fn sync_check_cards(&mut self) {
        self.out.push(Effect::CheckCards);
    }

    /// The open code review of feature `slug`, if any, shows its findings
    /// as the record has them.
    pub(in crate::flow) fn feature_findings_changed(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::FindingsChanged {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// `file` of feature `slug` is approved or sent back (`Effect::Doc`).
    pub(crate) fn doc_done(
        &mut self,
        project: &str,
        slug: &str,
        file: crate::features::stages::doc_review::DocFile,
    ) {
        self.out.push(Effect::Doc {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file,
            done: true,
        });
    }

    /// Read `file` of feature `slug` again if its tab shows.
    pub(in crate::flow) fn doc_reread_shown(
        &mut self,
        project: &str,
        slug: &str,
        file: crate::features::stages::doc_review::DocFile,
    ) {
        self.out.push(Effect::Doc {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file,
            done: false,
        });
    }

    /// Feature `slug`'s fix plan is done with (`Effect::FixPlanDone`).
    pub(in crate::flow) fn fix_plan_done(&mut self, project: &str, slug: &str, code_review: bool) {
        self.out.push(Effect::FixPlanDone {
            project: project.to_owned(),
            slug: slug.to_owned(),
            code_review,
        });
    }

    /// Code review's comments `back` of feature `slug` are back, `own` the
    /// user's own now.
    pub(in crate::flow) fn code_review_comments_back(
        &mut self,
        project: &str,
        slug: &str,
        back: Vec<crate::git::repos::review::Comment>,
        own: usize,
    ) {
        self.out.push(Effect::CommentsBack {
            project: project.to_owned(),
            slug: slug.to_owned(),
            back,
            own,
        });
    }

    /// Bring feature `slug`'s stage page to the front of its workspace.
    pub(in crate::flow) fn show_stage_page(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::ShowStagePage {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// Put the feature tab's cursor on the stage feature `slug` is at.
    pub(in crate::flow) fn feature_cursor_to_current_of(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::CursorToCurrent {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    pub(crate) fn toast_with(
        &mut self,
        text: String,
        level: crate::ui::toast::Level,
        button: Option<(String, super::button::Button)>,
    ) {
        self.out.push(Effect::Say {
            text,
            level,
            button,
        });
    }

    pub(crate) fn show_notice(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Info, None);
    }

    pub(crate) fn show_success(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Success, None);
    }

    pub(crate) fn show_warning(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Warning, None);
    }

    pub(crate) fn show_error(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Error, None);
    }

    pub(in crate::flow) fn focus_agent(&mut self, key: &crate::agents::AgentKey) {
        self.out.push(Effect::Focus(key.clone()));
    }

    /// A desktop said hello with its display.
    pub(in crate::flow) fn display(&mut self, display: Display) {
        self.display = Some(display);
    }

    /// An engine that reads the project list from disk itself, now and
    /// then: the daemon's.
    pub(in crate::flow) fn reading_projects(herdr: Box<dyn Herdr>) -> Self {
        Self {
            projects_read: Some(None),
            ..Self::new(herdr)
        }
    }

    /// The projects' files changed: read them again when next asked.
    pub(crate) fn projects_changed(&mut self) {
        if self.projects_read.is_some() {
            self.projects_read = Some(None);
        }
    }

    /// The display the panes it makes show on: none, if no window told it.
    pub(crate) fn shown_on(&self) -> Display {
        self.display.clone().unwrap_or_default()
    }

    /// Project `project`'s herdr session.
    pub(crate) fn session(&mut self, project: &str) -> Option<String> {
        if let Some(read) = self.projects_read
            && read.is_none_or(|t| t.elapsed() >= PROJECTS_AGAIN)
        {
            self.projects = crate::projects::Store::load().0;
            self.projects_read = Some(Some(Instant::now()));
        }
        Some(self.projects.project(project)?.session.clone())
    }

    /// Whether feature `slug` of `project` is held in `state`, read from
    /// disk if its project wasn't yet: refused, why not.
    pub(in crate::flow) fn commanded(
        state: &mut State,
        project: &str,
        slug: &str,
        new: bool,
    ) -> Result<(), Reply> {
        let held = state.held.get(project).and_then(|p| p.get(slug));
        if held.is_none()
            && let Err(why) = state.load(project)
        {
            return Err(refused(why, Level::Error));
        }
        match state.feature(project, slug) {
            Some(_) if new => Err(refused(
                format!("Feature {slug} of {project} is there already"),
                Level::Warning,
            )),
            Some(_) => Ok(()),
            None if new => Ok(()),
            None => Err(refused(
                format!("No feature {slug} in {project}"),
                Level::Warning,
            )),
        }
    }

    /// Do `act` to feature `slug` of `project`: what it answers.
    pub(crate) fn act(&mut self, project: &str, slug: &str, act: Act) -> serde_json::Value {
        use super::acted::{self, answer};
        use serde_json::Value;
        let (p, s) = (project, slug);
        match act {
            Act::Start { stage, fresh } => self.start_stage_agent_now(p, s, stage, fresh),
            Act::Resume { stage } => self.resume_stage_agent(p, s, stage),
            Act::Send { stage } => self.send_stage_prompt(p, s, stage),
            Act::Continue { stage } => self.continue_stage_agent(p, s, stage),
            Act::Approve { stage } => return answer::<acted::Approve>(self.approve_stage(p, s, stage)),
            Act::SendBack { stage, comments } => self.send_back_stage(p, s, stage, comments),
            Act::FreshFixes { fresh, picked } => {
                if picked {
                    (self.jobs.build.fix_agent_picked).insert((p.to_owned(), s.to_owned()));
                }
                self.set_fresh_fixes(p, s, fresh)
            }
            Act::FreshMilestones { fresh } => self.set_fresh_milestones(p, s, fresh),
            Act::StartUnplannedFixRound {
                asked,
                what,
                input,
                plan,
            } => return answer::<acted::StartUnplannedFixRound>(self.start_unplanned_fix_round(p, s, asked, &what, input, &plan)),
            Act::MakeUnplannedFixes => return answer::<acted::MakeUnplannedFixes>(self.make_unplanned_fixes(p, s)),
            Act::FixRoundGivesBack { back } => self.fix_round_gives_back(p, s, back),
            Act::FixRoundAsked { asked } => self.fix_round_asked(p, s, asked),
            Act::FixInput { what, text, again } => {
                return answer::<acted::FixInput>(self.fix_input(p, s, &what, &text, again));
            }
            Act::SendToBuild {
                asked,
                what,
                text,
                again,
            } => return answer::<acted::SendToBuild>(self.send_to_build(p, s, asked, &what, text, again)),
            Act::FindingsGo { unplanned } => self.findings_go(p, s, unplanned),
            Act::OfferFixes { text } => self.offer_fixes(p, s, text),
            Act::AfterDecision { done, undo } => self.after_decision(p, s, done, undo.map(|b| *b)),
            Act::VerifyFixesGo { unplanned } => self.verify_fixes_go(p, s, unplanned),
            Act::PlanVerifyFixes => self.plan_verify_fixes(p, s),
            Act::MakeVerifyFixes => self.make_verify_fixes(p, s),
            Act::MakeFixes => return answer::<acted::MakeFixes>(self.make_fixes(p, s)),
            Act::FixPlanSendBack { comments } => self.fix_plan_send_back(p, s, comments),
            Act::FixesGo { go, fresh } => return answer::<acted::FixesGo>(self.fixes_go(p, s, go, fresh)),
            Act::DropFixPlan => self.drop_fix_plan(p, s),
            Act::HoldFixGroup => self.hold_fix_group(p, s),
            Act::Unanswered { said } => self.unanswered(p, s, said),
            Act::AskFixPlan => self.ask_fix_plan(p, s),
            Act::KeepComments => return answer::<acted::KeepComments>(self.keep_comments(p, s)),
            Act::WriteFinalPlan => self.write_final_plan(p, s),
            Act::WriteSummary => self.write_ship_summary(p, s, true),
            Act::ChangeDecisions => self.change_decisions_now(p, s),
            Act::SkipPlanReview => self.skip_plan_review_now(p, s),
            Act::AskReviewer => self.ask_reviewer(p, s),
            Act::CloseParkedReviewer => self.close_parked_reviewer(p, s),
            Act::StartSetup { only } => return answer::<acted::StartSetup>(self.start_setup_of(p, s, only)),
            Act::SetUpAgain => self.set_up_again(p, s),
            Act::RunVerify => self.run_verify(p, s),
            Act::Recheck => self.recheck(p, s),
            Act::BackToVerify => self.back_to_verify(p, s),
            Act::LoadCriteria => self.view.load_criteria(p, s),
            Act::StopChecks { index } => self.stop_checks(p, s, index),
            Act::RerunFailedChecks => self.rerun_failed_checks(p, s),
            Act::RerunCheck { index } => self.rerun_check(p, s, index),
            Act::StartRetro { sent } => self.start_retro(p, s, sent),
            Act::CloseRetroAgent => self.close_retro_agent(p, s),
            Act::ReadAndTick { stage } => self.read_and_tick(p, s, stage),
            Act::NextPlace { stage } => return answer::<acted::NextPlace>(self.next_place(p, s, stage)),
            Act::StopOnMachine { stage } => self.stop_on_machine(p, s, stage),
            Act::Take { forced } => return answer::<acted::Take>(Some(self.take(p, s, forced))),
            Act::StopTake => self.stop_take(p, s),
            Act::HandBack => self.hand_back(p, s),
            Act::SandboxAfar { what } => self.stop_from_afar(p, s, what),
            Act::Tick { patch, by } => self.tick_feature(p, s, patch.as_deref(), &by),
            Act::RefreshGraphs { only_missing } => self.refresh_feature_graphs(p, s, only_missing),
            Act::PlanReview { change } => return self.change_plan_review(p, s, change),
            Act::Review { change } => return self.change_review(p, s, change),
            Act::Reopen { stage } => self.reopen_stage_now(p, s, stage),
            Act::StartOver { stage } => return answer::<acted::StartOver>(self.start_over_now(p, s, stage)),
            Act::PickAgent { stage, name } => self.pick_stage_agent(p, s, stage, name),
            Act::StagePick {
                stage,
                agent,
                kind,
                value,
            } => self.set_stage_pick(p, s, stage, &agent, kind, value),
            Act::Viewed { files, one } => return answer::<acted::Viewed>(self.set_viewed(p, s, &files, one)),
            Act::CommentFixRound => self.comment_fix_round(p, s),
            Act::DeleteShot { id, name } => return answer::<acted::DeleteShot>(self.delete_shot(p, s, &id, &name)),
            Act::SentBackComments { stage, sent } => self.sent_back_comments(p, s, stage, sent),
            Act::Manual { change } => return self.change_manual(p, s, change),
            Act::ManualPassed => self.manual_passed(p, s),
            Act::ManualFixesGo { unplanned } => self.send_manual_fixes(p, s, unplanned),
            Act::Ship { change } => return self.change_ship(p, s, *change),
            Act::ShipRun { run } => self.ship_run(p, s, *run),
            Act::FinishReview => {
                let finished: Option<String> = self.changed(p, s, acted::PrFinish {});
                if let Some(text) = finished {
                    let run = crate::features::shipping::run::ShipRun::Finished { text };
                    self.ship_run(p, s, run);
                }
            }
            Act::TabClosed { pane } => self.held_tab_closed(&pane),
            // The daemon does a chat's acts itself (`Daemon::chat`).
            Act::Chat { pane, .. } => {
                tracing::warn!("flow: a chat act on {pane} reached the engine")
            }
            Act::Touch { repo } => self.touch_repo(p, s, repo),
            Act::LinkRepos { adds } => self.link_repos(p.to_owned(), s.to_owned(), adds),
            Act::UpdatePrHead => self.update_pr_head(p, s),
            Act::StartReview {
                root,
                links,
                picks,
                title,
                reviewer,
            } => {
                let slug = self.start_review_of(p.to_owned(), *root, links, picks, title, reviewer);
                return answer::<acted::StartReview>(slug);
            }
            Act::AddPulls {
                root,
                links,
                picks,
                title,
            } => self.change_pulls(p.to_owned(), s.to_owned(), *root, links, picks, title),
            Act::ReadPrReviews => {
                self.jobs.github_asked.insert(p.to_owned());
            }
            Act::SandboxRun {
                run,
                by_agent: true,
            } => return answer::<acted::AgentSandboxRun>(Some(self.agent_sandbox(p, s, run))),
            Act::SandboxRun { run, .. } => {
                use crate::features::stages::gerdr_sandbox::SandboxAct;
                match run {
                    SandboxAct::Start => self.start_sandbox(p, s),
                    SandboxAct::Stop { what } => self.finish_stop(p, s, what),
                    SandboxAct::Shell => self.open_sandbox_shell(p, s),
                    SandboxAct::Fix => self.fix_sandbox(p, s),
                }
            }
            Act::Sandbox { change } => return self.change_sandbox(p, s, *change),
            Act::Research {
                change: crate::features::stages::research_change::ResearchChange::Rerun { id },
            } => return answer::<acted::ResearchRerun>(self.rerun_research(p, s, id)),
            Act::Research { change } => return self.change_research(p, s, change),
            Act::StopResearch { id } => return answer::<acted::StopResearch>(self.stop_research(p, s, id)),
            Act::DocComment { file, change } => {
                return answer::<acted::DocComment>(self.change_doc_comments(p, s, file, change));
            }
            Act::CodeComment { change } => return answer::<acted::CodeComment>(self.change_code_comments(p, s, change)),
            Act::CodeReviewFixes { unplanned } => {
                return answer::<acted::CodeReviewFixes>(self.code_review_fixes(p, s, unplanned));
            }
            Act::Record { change } => return self.change_record(p, s, change),
            Act::Pr { change } => return self.change_pr(p, s, *change),
            Act::OwnAgent { command, task } => {
                return answer::<acted::OwnAgent>(self.start_own_agent(p, s, &command, task.map(|t| *t)));
            }
            Act::MakeFeature {
                title,
                then,
                focus,
                work,
                was,
            } => return answer::<acted::MakeFeature>(self.make_feature(p, &title, (then, focus), *work, was.as_deref())),
            Act::StartFromIssue { from, issue, web } => {
                return answer::<acted::StartFromIssue>(self.start_from_issue(p.to_owned(), from, *issue, web));
            }
            Act::Starting { act } => self.starting_act(p, s, act),
            Act::RetroFeature => self.retro_feature(p, s),
            Act::AddContext { repo } => return answer::<acted::AddContext>(self.add_context_repo(p, s, repo)),
            Act::DropContext { key } => return answer::<acted::DropContext>(self.drop_context_repo(p, s, &key)),
            Act::RestoreContext { repo } => return answer::<acted::RestoreContext>(self.restore_context_repo(p, s, repo)),
            Act::RetroCreated { from, title } => {
                self.retro_created(from, p.to_owned(), title, s.to_owned())
            }
            Act::RetroFiled { filing, filed } => self.retro_filed(p, s, filing, filed),
            Act::Probe { prs, fetch } => {
                if fetch {
                    (self.view.features).fetch_now(&(p.to_owned(), s.to_owned()));
                }
                // Its pull requests are its project's GitHub state's (ADR 0033).
                if prs {
                    self.jobs.github_asked.insert(p.to_owned());
                }
                self.probe_feature(p, s);
            }
        }
        Value::Null
    }

    /// Do `acted` to feature `slug` of `project`, as the daemon itself:
    /// what it answers. A record's change is made as it is, not as a
    /// client's command (`act` reruns research rather than mark it).
    pub(crate) fn changed<A: super::acted::Acted>(
        &mut self,
        project: &str,
        slug: &str,
        acted: A,
    ) -> A::Answer {
        let value = match acted.into() {
            Act::Pr { change } => self.change_pr(project, slug, *change),
            Act::Ship { change } => self.change_ship(project, slug, *change),
            Act::Research { change } => self.change_research(project, slug, change),
            act => self.act(project, slug, act),
        };
        super::outcome::read_answer(value).unwrap_or_else(|err| {
            tracing::error!("flow: {project}/{slug}: an answer doesn't read: {err}");
            Default::default()
        })
    }

    /// Ask the session of every project of `projects` what runs there,
    /// and publish their workspaces.
    pub(in crate::flow) fn poll<'a>(&mut self, projects: impl IntoIterator<Item = &'a str>) {
        let projects: BTreeSet<String> = projects.into_iter().map(str::to_owned).collect();
        let sessions: BTreeSet<String> =
            (projects.iter()).filter_map(|p| self.session(p)).collect();
        self.seen.retain(|s, _| sessions.contains(s));
        for session in sessions {
            let polled = self.herdr.seen(&session);
            if polled.is_ok() {
                self.poll_failing.remove(&session);
            }
            match polled {
                Ok(Some(seen)) => {
                    self.seen.insert(session, seen);
                }
                Ok(None) => {
                    self.seen.remove(&session);
                }
                // Not known now: it stays as last seen.
                Err(err) if self.poll_failing.insert(session.clone()) => {
                    tracing::warn!("flow: polling {session}: {err}")
                }
                Err(err) => tracing::debug!("flow: polling {session}: {err}"),
            }
        }
        let mut workspaces = BTreeMap::new();
        for project in projects {
            let Some(p) = self.projects.project(&project) else {
                continue;
            };
            let seen = self.seen.get(&p.session);
            let none = BTreeMap::new();
            let (live, names, titles) = match seen {
                Some(seen) => (seen.workspaces.as_slice(), &seen.names, &seen.titles),
                None => (&[][..], &none, &none),
            };
            let agents = (seen.into_iter().flat_map(|s| &s.agents))
                .map(|(pane, status)| {
                    let label = names.get(pane).cloned().unwrap_or_default();
                    (pane.clone(), (label, *status, titles.get(pane).cloned()))
                })
                .collect();
            let spaces = super::spaces::of(&p.workspaces, live, &agents);
            workspaces.insert(project, spaces);
        }
        self.view.mirror.workspaces = workspaces;
    }

    /// What herdr says of `pane` of project `project`'s session: its
    /// agent's status, if known, and whether the pane is there.
    #[cfg(test)]
    fn pane_state(&self, project: &str, pane: &str) -> (Option<AgentStatus>, bool) {
        let session = self.projects.project(project).map(|p| &p.session);
        let Some(seen) = session.and_then(|s| self.seen.get(s)) else {
            return (None, false);
        };
        let status = seen.agents.get(pane).copied();
        (status, status.is_some() || seen.panes.contains(pane))
    }

    /// What the daemon's own poll knows of project `project`'s panes, for
    /// when no desktop shows it. Other machines' panes are out of reach.
    /// None while its session isn't seen running: better wait than call
    /// its panes gone, and a project stopped or forgotten isn't started
    /// again by its flow.
    pub(in crate::flow) fn own_facts(&mut self, project: &str) -> Option<PaneFacts> {
        let session = self.session(project)?;
        let seen = self.seen.get(&session)?;
        Some(PaneFacts {
            shown: Some(project.to_owned()),
            here: seen.panes.clone(),
            agents: seen.agents.iter().map(|(p, s)| (p.clone(), *s)).collect(),
            ..Default::default()
        })
    }

    /// Open a tab named `tab` of `feature`'s workspace running `command`:
    /// its pane.
    pub(in crate::flow) fn open_feature_tab(
        &mut self,
        feature: &Feature,
        tab: &str,
        cwd: &Path,
        command: &str,
    ) -> Result<String, String> {
        let (project, dir, title) = (&feature.project, &feature.dir, &feature.title);
        self.open_tab((project, dir, title), tab, cwd, command)
    }

    /// Open a tab named `tab` running `command` in `cwd`, in the workspace
    /// of `project` on `dir`, called `title` if it is made: its pane.
    pub(crate) fn open_tab(
        &mut self,
        (project, dir, title): (&str, &Path, &str),
        tab: &str,
        cwd: &Path,
        command: &str,
    ) -> Result<String, String> {
        let (session, workspace, display) = self.panes_in(project, dir)?;
        let at = Place {
            session: &session,
            workspace: workspace.as_deref(),
            dir,
            title,
            tab,
        };
        let pane = self.herdr.open(&at, cwd, command, &display)?;
        let opened = (project.to_owned(), pane.clone(), Instant::now());
        self.opened.push(opened);
        self.facts.here.insert(pane.clone());
        Ok(pane)
    }

    /// Where `feature`'s panes go: its project's session, the herdr
    /// workspace its record names, and the display they show on.
    pub(in crate::flow) fn panes_of(
        &mut self,
        feature: &Feature,
    ) -> Result<(String, Option<String>, Display), String> {
        self.panes_in(&feature.project, &feature.dir)
    }

    /// `panes_of`, for the workspace of `project` on `dir`.
    fn panes_in(
        &mut self,
        project: &str,
        dir: &Path,
    ) -> Result<(String, Option<String>, Display), String> {
        let session = self.session(project).ok_or("its project is gone")?;
        // The workspace a gerdr made for the folder: its herdr id is in the
        // record, as workspaces made before the folder tokens carry none.
        let workspace = (self.projects.project(project))
            .and_then(|p| p.workspaces.iter().find(|w| w.dir == dir))
            .and_then(|w| w.herdr_id.clone());
        let display = self.shown_on();
        Ok((session, workspace, display))
    }
}

pub(super) fn refused(why: String, level: Level) -> Reply {
    Reply::Refused { why, level }
}

/// How long a pane the engine opened counts as there with no desktop's
/// facts listing it.
const OPENED_FOR: Duration = Duration::from_secs(15);

/// The project sessions' herdr servers, connected as needed.
#[derive(Default)]
pub struct Sessions {
    open: HashMap<String, crate::panes::herdr::Herdr>,
}

impl Sessions {
    /// The server of `session`: one already connected, else one there.
    fn connected(&mut self, session: &str) -> Option<&mut crate::panes::herdr::Herdr> {
        if !self.open.contains_key(session) {
            let socket = crate::panes::herdr::socket_path(session);
            let herdr = crate::panes::herdr::Herdr::connect(&socket).ok()?;
            self.open.insert(session.to_owned(), herdr);
        }
        self.open.get_mut(session)
    }
}

impl Sessions {
    /// `Herdr::pane`, with what herdr says of it.
    fn new_pane(
        &mut self,
        at: &Place,
        beside: Option<(&str, Dir, f64)>,
        cwd: &Path,
        display: &Display,
    ) -> Result<crate::panes::herdr::PaneInfo, String> {
        let theme = if display.dark {
            Theme::Dark
        } else {
            Theme::Light
        };
        let wayland = std::ffi::OsString::from(&display.wayland);
        let x = display.x.as_ref().map(std::ffi::OsString::from);
        if self.connected(at.session).is_none() {
            let (herdr, _) = crate::panes::herdr::Herdr::connect_or_start(
                at.session,
                &wayland,
                x.as_deref(),
                theme,
            )?;
            self.open.insert(at.session.to_owned(), herdr);
        }
        let herdr = (self.open.get_mut(at.session)).ok_or("herdr went away")?;
        let env = herdr.pane_env(&wayland, x.as_deref(), theme);
        let pane = match beside {
            Some((target, dir, share)) => herdr.pane_split(target, dir, Some(share), cwd, &env),
            None => match workspace_of(herdr, at) {
                Ok(Some(id)) => herdr.tab_create(&id, cwd, Some(at.tab), &env),
                Ok(None) => {
                    (herdr.workspace_create(at.dir, at.title, false, &env)).inspect(|pane| {
                        let _ = herdr.tab_rename(&pane.tab_id, at.tab);
                    })
                }
                Err(err) => Err(err),
            },
        };
        // A server gone stale is connected anew next time.
        pane.inspect_err(|_| {
            self.open.remove(at.session);
        })
    }
}

/// The herdr workspace of `at`: the one its record names, else the one on
/// its folder.
fn workspace_of(
    herdr: &mut crate::panes::herdr::Herdr,
    at: &Place,
) -> Result<Option<String>, String> {
    let workspaces = herdr.workspace_list()?;
    let found = (workspaces.iter())
        .find(|w| Some(w.workspace_id.as_str()) == at.workspace)
        .or_else(|| (workspaces.iter()).find(|w| w.dir().as_deref() == Some(at.dir)));
    Ok(found.map(|w| w.workspace_id.clone()))
}

impl Herdr for Sessions {
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        display: &Display,
    ) -> Result<String, String> {
        let pane = self.new_pane(at, None, cwd, display)?;
        let herdr = (self.open.get_mut(at.session)).ok_or("herdr went away")?;
        let socket = herdr.socket().to_path_buf();
        let run = Some((cwd.to_path_buf(), Some(command.to_owned())));
        let opened_in = pane.cwd.clone().unwrap_or_else(|| cwd.to_path_buf());
        let prep = crate::panes::prepare::Prep::new_pane(
            pane.pane_id.clone(),
            opened_in,
            at.dir.to_path_buf(),
            Default::default(),
            run,
        );
        crate::panes::prepare::spawn_prepare(socket, vec![prep]);
        Ok(pane.pane_id)
    }

    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String> {
        let Some(herdr) = self.connected(session) else {
            return Ok(None);
        };
        let polled = (|| {
            let mut seen = Seen::default();
            for agent in herdr.agent_list()? {
                seen.names.insert(agent.pane_id.clone(), agent.label().to_owned());
                if let Some(title) = agent.shown_title() {
                    seen.titles.insert(agent.pane_id.clone(), title);
                }
                seen.agents.insert(agent.pane_id, agent.agent_status);
            }
            for w in herdr.workspace_list()? {
                let mut space = super::spaces::SeenSpace {
                    dir: w.dir(),
                    gerdr: w.is_gerdr(),
                    ..Default::default()
                };
                for pane in herdr.pane_list(&w.workspace_id)? {
                    seen.terminals
                        .insert(pane.pane_id.clone(), pane.terminal_id);
                    space.panes.push(pane.pane_id.clone());
                    seen.panes.insert(pane.pane_id);
                }
                space.id = w.workspace_id;
                space.label = w.label;
                seen.workspaces.push(space);
            }
            Ok(seen)
        })();
        if polled.is_err() {
            self.open.remove(session);
        }
        polled.map(Some)
    }

    fn close(&mut self, session: &str, pane: &str) -> Result<(), String> {
        let herdr = self.connected(session).ok_or("herdr isn't running")?;
        herdr.pane_close(pane)
    }

    fn runs(&mut self, session: &str, pane: &str) -> Result<bool, String> {
        let herdr = self.connected(session).ok_or("herdr isn't connected")?;
        let step = crate::panes::prepare::step(&herdr.process_info(pane));
        Ok(step == crate::panes::prepare::Step::Busy)
    }

    fn pane(
        &mut self,
        at: &Place,
        beside: Option<(&str, Dir, f64)>,
        cwd: &Path,
        display: &Display,
    ) -> Result<String, String> {
        self.new_pane(at, beside, cwd, display)
            .map(|pane| pane.pane_id)
    }

    fn tabs(&mut self, at: &Place) -> Result<Vec<(String, Vec<String>)>, String> {
        let Some(herdr) = self.connected(at.session) else {
            return Ok(Vec::new());
        };
        let Some(id) = workspace_of(herdr, at)? else {
            return Ok(Vec::new());
        };
        let panes = herdr.pane_list(&id)?;
        let tabs = herdr.tabs(&id)?;
        Ok((tabs.into_iter())
            .map(|tab| {
                let mine = panes.iter().filter(|p| p.tab_id == tab.tab_id);
                (tab.label, mine.map(|p| p.pane_id.clone()).collect())
            })
            .collect())
    }

    fn at_prompt(&mut self, session: &str, pane: &str) -> bool {
        self.connected(session).is_some_and(|herdr| {
            crate::panes::prepare::step(&herdr.process_info(pane))
                == crate::panes::prepare::Step::Send
        })
    }

    fn prepare(&mut self, session: &str, preps: Vec<Prep>) {
        match self.connected(session) {
            Some(herdr) => {
                crate::panes::prepare::spawn_prepare(herdr.socket().to_path_buf(), preps)
            }
            None => tracing::warn!("herdr of {session} went away before its panes were ready"),
        }
    }
}

/// A herdr in memory, for the tests: what was opened, closed and seen.
#[cfg(test)]
#[derive(Default)]
pub struct Fake {
    pub opened: std::sync::Arc<std::sync::Mutex<Vec<(String, std::path::PathBuf, String)>>>,
    pub sessions: std::sync::Arc<std::sync::Mutex<BTreeMap<String, Seen>>>,
    /// What `tabs` lists, wherever asked.
    pub tabs: std::sync::Arc<std::sync::Mutex<FakeTabs>>,
}

/// Tab labels with their panes, as `Herdr::tabs` gives them.
#[cfg(test)]
type FakeTabs = Vec<(String, Vec<String>)>;

#[cfg(test)]
impl Herdr for Fake {
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        _: &Display,
    ) -> Result<String, String> {
        let mut opened = self.opened.lock().unwrap();
        let pane = format!("p{}", opened.len() + 1);
        opened.push((at.session.to_owned(), cwd.to_path_buf(), command.to_owned()));
        let mut sessions = self.sessions.lock().unwrap();
        (sessions.entry(at.session.to_owned()).or_default())
            .panes
            .insert(pane.clone());
        Ok(pane)
    }

    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String> {
        Ok(self.sessions.lock().unwrap().get(session).cloned())
    }

    fn close(&mut self, session: &str, pane: &str) -> Result<(), String> {
        let mut sessions = self.sessions.lock().unwrap();
        let seen = sessions.get_mut(session).ok_or("not running")?;
        seen.panes.remove(pane);
        seen.agents.remove(pane);
        Ok(())
    }

    fn runs(&mut self, session: &str, pane: &str) -> Result<bool, String> {
        let sessions = self.sessions.lock().unwrap();
        Ok(sessions
            .get(session)
            .is_some_and(|s| s.panes.contains(pane)))
    }

    fn pane(
        &mut self,
        at: &Place,
        _: Option<(&str, Dir, f64)>,
        cwd: &Path,
        display: &Display,
    ) -> Result<String, String> {
        self.open(at, cwd, "", display)
    }

    fn tabs(&mut self, _: &Place) -> Result<Vec<(String, Vec<String>)>, String> {
        Ok(self.tabs.lock().unwrap().clone())
    }

    fn at_prompt(&mut self, session: &str, pane: &str) -> bool {
        self.runs(session, pane).unwrap_or(false)
    }

    fn prepare(&mut self, _: &str, _: Vec<Prep>) {}
}

impl crate::flow::view::View {
    /// Whether herdr pane `pane` is in `project`'s session.
    pub(crate) fn herdr_pane_there(&self, project: &str, pane: &str) -> bool {
        (self.mirror.panes.get(project)).is_some_and(|p| p.here.contains(pane))
    }

    /// What the writer of the feature pane `pane` is in says of it: its
    /// agent's status and whether it is there.
    pub(crate) fn seen_pane_state(&self, pane: &str) -> Option<(Option<AgentStatus>, bool)> {
        let seen = self.features.seen.get(pane)?;
        let known = seen.stands(crate::feature::now())
            && self.mirror.machine_panes.contains_key(&seen.writer);
        Some(match known {
            true => (seen.status, seen.alive),
            false => (Some(AgentStatus::Unknown), true),
        })
    }

    /// Whether what pane `pane`'s writer says can't be told now.
    pub(crate) fn seen_out_of_reach(&self, pane: &str) -> Option<bool> {
        let seen = self.features.seen.get(pane)?;
        Some(
            !seen.stands(crate::feature::now())
                || !self.mirror.machine_panes.contains_key(&seen.writer),
        )
    }

    /// What the agent `key` names does, if known, and whether it is still
    /// there.
    pub(crate) fn agent_key_state(
        &self,
        project: &str,
        key: &crate::agents::AgentKey,
    ) -> (Option<AgentStatus>, bool) {
        match key {
            crate::agents::AgentKey::Herdr(pane) => {
                if let Some(state) = self.machine_pane_state(pane) {
                    return state;
                }
                let panes = self.mirror.panes.get(project);
                let status = panes.and_then(|p| p.agents.get(pane)).copied();
                (
                    status,
                    status.is_some() || panes.is_some_and(|p| p.here.contains(pane)),
                )
            }
            _ => (None, false),
        }
    }

    /// Feature `slug` of `project`.
    pub fn feature(&self, project: &str, slug: &str) -> Option<&Feature> {
        self.features.feature(project, slug)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::{Feature, Stage};

    fn engine(root: &Path) -> (Engine, Fake) {
        let fake = Fake::default();
        let herdr = Fake {
            opened: fake.opened.clone(),
            sessions: fake.sessions.clone(),
            tabs: fake.tabs.clone(),
        };
        let mut engine = Engine::new(Box::new(herdr));
        engine.projects.projects.push(crate::projects::Project {
            id: "p".into(),
            name: "P".into(),
            session: "gerdr-p".into(),
            created: 0,
            last_used: 0,
            state: crate::projects::RunState::Kept,
            workspaces: Vec::new(),
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Default::default(),
            shared_base: None,
        });
        let _ = root;
        (engine, fake)
    }

    fn root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-engine-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Feature `a` of project `p`, with `done` stages done.
    fn at_stage(done: usize) -> Feature {
        let mut f = crate::features::fixtures::feature("a", Vec::new(), done);
        f.project = "p".into();
        f
    }

    #[test]
    fn the_flow_tick_forgets_a_done_stages_tab_once_it_stays_gone() {
        use crate::feature::{agents::StageRun, run::Phase, watch::STABLE};
        let (mut engine, _) = engine(&root("idle-tab"));
        let mut f = at_stage(2);
        let done = StageRun {
            pane: Some("p1".into()),
            phase: Phase::Gate { at: 1 },
            ..StageRun::default()
        };
        f.runs.insert(Stage::Discover, done);
        engine.view.features.all.insert("p".into(), vec![f]);
        let pane = |e: &Engine| {
            e.feature("p", "a").unwrap().runs[&Stage::Discover]
                .pane
                .clone()
        };
        let t0 = std::time::Instant::now();
        engine.flow_tick("p", t0);
        assert_eq!(
            pane(&engine).as_deref(),
            Some("p1"),
            "herdr may only be coming back"
        );
        engine.flow_tick("p", t0 + STABLE);
        assert_eq!(pane(&engine), None);
    }

    #[test]
    fn builds_watch_goes_to_its_fix_round_and_back_to_the_stage() {
        use crate::feature::{agents::StageRun, fix_round::FixPhase, watch::Work};
        let (mut engine, _) = engine(&root("fix-hand-off"));
        let mut f = at_stage(3);
        let build = StageRun {
            pane: Some("p1".into()),
            n: 1,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, build);
        let f = crate::features::fixtures::in_round(f, Stage::Verify, FixPhase::Fixing);
        engine.view.features.all.insert("p".into(), vec![f]);
        let key = ("p".to_owned(), "a".to_owned(), Stage::Build);
        let work = |e: &Engine| e.watching.watch(&key).map(|w| w.agent.work());
        let t0 = std::time::Instant::now();
        engine.flow_tick("p", t0);
        assert_eq!(
            work(&engine),
            Some(Work::Fixes),
            "the round has the Build agent"
        );
        // The round is over: the stage watch has it again, afresh.
        engine.feature_mut("p", "a").unwrap().fix_round = None;
        engine.forget_fix_watch("p", "a");
        engine.flow_tick("p", t0 + std::time::Duration::from_secs(1));
        assert_eq!(work(&engine), Some(Work::Stage));
    }

    #[test]
    fn a_removal_refused_leaves_the_features_panes_open() {
        let root = root("removal-refused");
        let (mut engine, fake) = engine(&root);
        let feature = Feature {
            project: "p".into(),
            slug: "a".into(),
            title: "A".into(),
            ..Default::default()
        };
        engine
            .view
            .features
            .all
            .insert("p".into(), vec![feature.clone()]);
        let mut seen = Seen::default();
        seen.panes.insert("p7".into());
        fake.sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        *fake.tabs.lock().unwrap() = vec![("Build".into(), vec!["p7".into()])];
        let open = || {
            fake.sessions.lock().unwrap()["gerdr-p"]
                .panes
                .contains("p7")
        };
        let (tx, _rx) = calloop::channel::channel();
        engine.jobs.done = Some(tx);
        let how = crate::features::FeatureRemoval {
            abandon: true,
            force: false,
        };
        engine.remove_here("p", "a", how);
        assert!(open(), "its panes closed before its worktrees went");
        engine.out.clear();
        let refused = Err("locked".to_owned());
        engine.feature_removed(
            "p",
            "a",
            true,
            refused,
            (Vec::new(), Vec::new(), true),
            Vec::new(),
        );
        assert!(open(), "a refused removal closed its panes");
        // Its sandbox, stopped for it, is started again: here it has no
        // commands, so the user is told why not.
        assert!(
            matches!(&engine.out[..], [Effect::Say { text, .. }, Effect::Say { .. }] if text.contains("locked")),
            "{:?}",
            engine.out
        );
        // Gone, what ran in them goes too.
        engine.close_panes_of(&feature);
        assert!(!open());
    }

    #[test]
    fn the_patch_watch_probes_the_watched_and_shown_features_once_at_a_time() {
        let root = root("watch");
        let (mut engine, _) = engine(&root);
        let (tx, _rx) = calloop::channel::channel();
        engine.jobs.done = Some(tx);
        let feature = |slug: &str| Feature {
            project: "p".into(),
            slug: slug.into(),
            ..Default::default()
        };
        // A squash under way is watched; the others only while shown.
        let watched = Feature {
            shipping: crate::feature::Shipping {
                squash_at: Some(1),
                ..Default::default()
            },
            ..feature("watched")
        };
        let all = vec![watched, feature("shown"), feature("other")];
        engine.view.features.all.insert("p".into(), all);
        let shown = BTreeSet::from([("p".to_owned(), "shown".to_owned())]);
        let running = |e: &Engine, slug: &str| {
            (e.view
                .features
                .probes
                .get(&("p".to_owned(), slug.to_owned())))
            .is_some_and(|p| p.running)
        };
        engine.watch_tick(&shown);
        assert!(running(&engine, "watched"));
        assert!(running(&engine, "shown"));
        assert!(!running(&engine, "other"));
        // One running isn't started again.
        let at = |e: &Engine| {
            e.view
                .features
                .probes
                .get(&("p".to_owned(), "watched".to_owned()))
                .and_then(|p| p.at)
        };
        let first = at(&engine);
        engine.watch_tick(&shown);
        assert_eq!(at(&engine), first);
    }

    #[test]
    fn a_stage_placed_where_its_project_puts_it_keeps_no_pick() {
        let (mut engine, _) = engine(&root("place"));
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let picked = |e: &Engine| {
            e.feature("p", "a")
                .unwrap()
                .stage_machines
                .get(&Stage::Build)
                .cloned()
        };
        assert!(engine.place_stage("p", "a", Stage::Build, "m1".into()));
        assert_eq!(picked(&engine).as_deref(), Some("m1"));
        // Here is where the project runs it: back to no pick.
        assert!(engine.place_stage("p", "a", Stage::Build, crate::machines::work::HERE.into()));
        assert_eq!(picked(&engine), None);
        assert!(!engine.place_stage("p", "gone", Stage::Build, "m1".into()));
    }

    #[test]
    fn the_poll_asks_each_projects_session_and_tells_its_panes() {
        let root = root("poll");
        let (mut engine, fake) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f.clone()]);
        // Its session not running, as once stopped: the flow waits.
        engine.poll([f.project.as_str()]);
        assert_eq!(engine.pane_state("p", "p1"), (None, false));
        assert!(engine.own_facts("p").is_none());
        let seen = Seen {
            panes: ["p1".into()].into(),
            agents: [("p1".into(), AgentStatus::Working)].into(),
            workspaces: vec![super::super::spaces::SeenSpace {
                id: "w1".into(),
                label: "api".into(),
                gerdr: true,
                panes: vec!["p1".into()],
                ..Default::default()
            }],
            names: [("p1".into(), "claude".into())].into(),
            ..Default::default()
        };
        fake.sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        engine.poll([f.project.as_str()]);
        assert_eq!(
            engine.pane_state("p", "p1"),
            (Some(AgentStatus::Working), true)
        );
        // Its workspaces are published, and kept as the mirror is made anew.
        let spaces = &engine.view.mirror.workspaces["p"];
        assert_eq!((spaces[0].id.as_str(), spaces[0].agents[0].label.as_str()), ("w1", "claude"));
        assert_eq!(&engine.mirror(&engine.view.mirror).workspaces["p"], spaces);
        assert_eq!(engine.pane_state("p", "p2"), (None, false));
        // With no desktop on it, the flow goes by what the poll saw.
        let facts = engine.own_facts("p").unwrap();
        assert_eq!(facts.shown.as_deref(), Some("p"));
        assert_eq!(facts.here, BTreeSet::from(["p1".to_owned()]));
        assert_eq!(facts.agents.get("p1"), Some(&AgentStatus::Working));
        assert!(facts.machines.is_empty());
        // Its session gone from sight, an agent's pane isn't called gone.
        fake.sessions.lock().unwrap().clear();
        engine.poll([f.project.as_str()]);
        assert!(engine.own_facts("p").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pane_states_are_read_from_the_view_by_project() {
        let mut engine = Engine::new(Box::new(Fake::default()));
        let key = crate::agents::AgentKey::Herdr("w1:p1".into());
        assert_eq!(engine.agent_key_state("p", &key), (None, false));
        let facts = PaneFacts {
            agents: [("w1:p1".into(), AgentStatus::Working)].into(),
            here: ["w1:p1".into(), "w1:p2".into()].into(),
            machines: [
                (
                    "m".into(),
                    Some([("w2:p1".into(), Some(AgentStatus::Idle))].into()),
                ),
                ("n".into(), None),
            ]
            .into(),
            ..Default::default()
        };
        engine.set_facts("p", facts);
        assert_eq!(
            engine.agent_key_state("p", &key),
            (Some(AgentStatus::Working), true)
        );
        let shell = crate::agents::AgentKey::Herdr("w1:p2".into());
        assert_eq!(engine.agent_key_state("p", &shell), (None, true));
        // Another project's session has panes of the same names.
        assert_eq!(engine.agent_key_state("q", &key), (None, false));
        let there = crate::agents::AgentKey::Herdr("m/w2:p1".into());
        assert_eq!(
            engine.agent_key_state("q", &there),
            (Some(AgentStatus::Idle), true)
        );
        let gone = crate::agents::AgentKey::Herdr("m/w2:p9".into());
        assert_eq!(engine.agent_key_state("p", &gone), (None, false));
        // A machine reached with nothing listed, or not reached: not gone.
        let unlisted = crate::agents::AgentKey::Herdr("n/w1:p1".into());
        assert_eq!(
            engine.agent_key_state("p", &unlisted),
            (Some(AgentStatus::Unknown), true)
        );
        assert!(engine.pane_out_of_reach("n/w1:p1") && !engine.pane_out_of_reach("m/w2:p1"));
        // What the daemon sends carries them, and a desktop reads the same.
        let mut desktop = Engine::new(Box::new(Fake::default()));
        desktop.view.mirror = engine.mirror(&engine.view.mirror);
        assert_eq!(
            desktop.agent_key_state("p", &key),
            (Some(AgentStatus::Working), true)
        );
        assert_eq!(
            desktop.agent_key_state("q", &there),
            (Some(AgentStatus::Idle), true)
        );
    }

    #[test]
    fn where_a_stage_runs_is_sent_and_a_desktop_reads_it() {
        use crate::machines::work::Placed;
        let (mut engine, _) = engine(&root("places"));
        let mut f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        f.stage_machines.insert(Stage::Build, "m1".into());
        engine.view.features.all.insert("p".into(), vec![f]);
        let mut desktop = Engine::new(Box::new(Fake::default()));
        desktop.view.mirror = engine.mirror(&engine.view.mirror);
        // A machine not reached is away, by what it is called.
        let away = Placed::Away(engine.machines.machine_name("m1"));
        assert_eq!(desktop.place_shown("p", "a", Stage::Build), away);
        assert_eq!(desktop.place_shown("p", "a", Stage::Plan), Placed::Here);
        assert_eq!(desktop.place_shown("p", "b", Stage::Build), Placed::Here);
        // Away, with none connected: back here, the project's own place.
        let here = crate::machines::work::HERE.to_owned();
        assert_eq!(engine.next_place("p", "a", Stage::Build), Some(here));
        assert!(engine.feature("p", "a").unwrap().stage_machines.is_empty());
        // Here, with none connected: nowhere to go.
        assert_eq!(engine.next_place("p", "a", Stage::Build), None);
    }

    #[test]
    fn a_start_is_the_daemons_and_a_desktop_reads_it_over_the_wire() {
        use crate::features::starting::{Act as StartAct, Then, Work};
        let (mut engine, _) = engine(&root("starts"));
        let work = Work::Dialog {
            root: crate::feature::layout::Root {
                path: "/nowhere".into(),
                multi: false,
                repos: Vec::new(),
                home: None,
            },
            touched: Vec::new(),
            links: Vec::new(),
        };
        let then = (Then::Plain, true);
        let slug = engine.make_feature("p", "New thing", then.clone(), work.clone(), None);
        let slug = slug.expect("begun");
        // The desktop has only what the daemon sent, as JSON.
        let sent = serde_json::to_value(engine.mirror(&engine.view.mirror)).unwrap();
        let mut desktop = Engine::new(Box::new(Fake::default()));
        desktop.view.mirror = serde_json::from_value(sent).unwrap();
        let shown = desktop.starting("p", &slug).expect("shown");
        assert_eq!(shown.title, "New thing");
        assert_eq!(shown.work.as_ref(), Some(&work));
        // One of that title is being made: no second.
        engine.out.clear();
        assert_eq!(
            engine.make_feature("p", "New thing", then, work, None),
            None
        );
        assert!(
            matches!(&engine.out[..], [Effect::Say { .. }]),
            "{:?}",
            engine.out
        );
        // Stopped with nothing running, it ends at once.
        engine.out.clear();
        engine.starting_act("p", &slug, StartAct::Stop);
        assert!(engine.starting("p", &slug).is_none());
        assert!(
            (engine.out.iter()).any(|e| matches!(e, Effect::EndStarting { slug: s } if *s == slug))
        );
    }

    #[test]
    fn a_feature_tab_opens_in_the_projects_session_with_or_without_a_display() {
        let root = root("open");
        let (mut engine, fake) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            dir: root.join("a"),
            ..Default::default()
        };
        let dir = root.join("a");
        // No desktop told one: the pane shows no windows, and opens.
        let pane = engine
            .open_feature_tab(&f, "claude · Plan", &dir, "claude")
            .unwrap();
        assert_eq!(pane, "p1");
        let opened = fake.opened.lock().unwrap().clone();
        assert_eq!(opened, [("gerdr-p".into(), dir, "claude".into())]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pane_it_just_opened_is_there_before_a_desktop_has_seen_it() {
        let root = root("opened");
        let (mut engine, _) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            dir: root.join("a"),
            ..Default::default()
        };
        let pane = (engine.open_feature_tab(&f, "claude · Plan", &f.dir, "claude")).unwrap();
        // A desktop's facts from before it opened don't list it.
        engine.set_facts("p", PaneFacts::default());
        assert!(engine.pane_there("p", &pane));
        // Another project's session has a pane of that name of its own.
        engine.set_facts("q", PaneFacts::default());
        assert!(!engine.pane_there("q", &pane));
    }

    #[test]
    fn a_command_on_a_feature_not_there_is_refused() {
        let root = root("refused");
        let _engine = engine(&root);
        let mut state = State::new(Some(root.clone()), 1);
        let Err(Reply::Refused { why, .. }) = Engine::commanded(&mut state, "p", "nope", false)
        else {
            panic!();
        };
        assert!(why.contains("nope"), "{why}");
        // Creating it is the one act it takes; once there, not again.
        assert!(Engine::commanded(&mut state, "p", "nope", true).is_ok());
        let f = Feature {
            project: "p".into(),
            slug: "nope".into(),
            ..Default::default()
        };
        assert!(matches!(state.put(f, None), Reply::Accepted { .. }));
        assert!(Engine::commanded(&mut state, "p", "nope", false).is_ok());
        let Err(Reply::Refused { why, .. }) = Engine::commanded(&mut state, "p", "nope", true)
        else {
            panic!();
        };
        assert!(why.contains("there already"), "{why}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ship_opens_a_shipped_feature_for_a_fix_once_and_logs_why() {
        use crate::features::shipping::change::ShipChange;
        use serde_json::json;
        let root = root("ship-open");
        let (mut engine, _) = engine(&root);
        let mut f = Feature {
            project: "p".into(),
            slug: "a".into(),
            status: crate::feature::Status::Done,
            ..Default::default()
        };
        let mark = crate::feature::Mark {
            at: 1,
            by: "you".into(),
            note: String::new(),
            patch: None,
        };
        f.marks.insert(crate::feature::Stage::Ship, mark);
        engine.view.features.all.insert("p".into(), vec![f]);
        let open = |e: &mut Engine| {
            let log = "CI failed".to_owned();
            e.act(
                "p",
                "a",
                Act::Ship {
                    change: Box::new(ShipChange::OpenForFix { log }),
                },
            )
        };
        assert_eq!(open(&mut engine), json!(true));
        let f = engine.feature("p", "a").unwrap();
        assert_ne!(f.status, crate::feature::Status::Done);
        assert_eq!(
            f.history.iter().filter(|e| e.what == "CI failed").count(),
            1
        );
        // Open already: nothing more to log.
        assert_eq!(open(&mut engine), json!(true));
        let f = engine.feature("p", "a").unwrap();
        assert_eq!(
            f.history.iter().filter(|e| e.what == "CI failed").count(),
            1
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_base_set_answers_the_one_before() {
        use crate::features::record_change::RecordChange;
        use serde_json::json;
        let root = root("base");
        let (mut engine, _) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            repos: vec![crate::features::fixtures::repo("r", true)],
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let set = |e: &mut Engine, to: (&str, &str)| {
            let change = RecordChange::SetBase {
                repo: "r".into(),
                to: (to.0.into(), to.1.into()),
            };
            e.act("p", "a", Act::Record { change })
        };
        assert_eq!(set(&mut engine, ("dev", "c2")), json!(["main", "abc123"]));
        assert_eq!(set(&mut engine, ("main", "abc123")), json!(["dev", "c2"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mark_sent_with_no_patch_waits_for_the_code_read() {
        use crate::features::stages::manual_test::ManualChange;
        let root = root("mark");
        let (mut engine, _) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            title: "A".into(),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        engine.out.clear();
        let mark = ManualChange::Mark {
            id: "c1".into(),
            patch: String::new(),
            note: None,
        };
        assert_eq!(
            engine.act("p", "a", Act::Manual { change: mark }),
            serde_json::Value::Null
        );
        assert!(
            (engine.out.iter()).any(|e| matches!(e, Effect::Say { text, .. }
                if text.starts_with("Still reading the code"))),
            "{:?}",
            engine.out
        );
        assert!(engine.feature("p", "a").unwrap().manual.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_clear_with_no_mark_says_so_and_stops_the_press() {
        use crate::features::stages::manual_test::ManualChange;
        let root = root("clear");
        let (mut engine, _) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        engine.out.clear();
        let act = Act::Manual {
            change: ManualChange::Clear { id: "c1".into() },
        };
        let value = engine.act("p", "a", act.clone());
        assert_eq!(value, serde_json::json!(false));
        let said = std::mem::take(&mut engine.out);
        assert!(
            (said.iter()).any(|e| matches!(e, Effect::Say { text, .. } if text == "c1 has no mark to clear")),
            "{said:?}"
        );
        assert!(crate::features::stopped(&act, &value, &said));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_research_starts_and_is_answered_once() {
        use crate::feature::agents::ResearchRun;
        use crate::features::stages::research_change::ResearchChange;
        use serde_json::{Value, json};
        let root = root("research");
        let (mut engine, _) = engine(&root);
        let waiting = ResearchRun {
            id: 1,
            question: "Which?".into(),
            ..ResearchRun::default()
        };
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            research: vec![waiting],
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let change = |e: &mut Engine, change| e.act("p", "a", Act::Research { change });
        let start = |pane: &str| ResearchChange::Started {
            id: 1,
            agent: "claude".into(),
            pane: pane.into(),
        };
        assert_eq!(change(&mut engine, start("w1:p1")), json!(true));
        // A second desktop's tab for it is one too many.
        assert_eq!(change(&mut engine, start("w1:p2")), json!(false));
        let answered = ResearchChange::Answered { id: 1 };
        assert_eq!(change(&mut engine, answered.clone()), json!(true));
        assert_eq!(change(&mut engine, answered), json!(false));
        let run = &engine.feature("p", "a").unwrap().research[0];
        assert!(run.done.is_some() && run.pane.is_none());
        assert_eq!(
            change(&mut engine, ResearchChange::Rerun { id: 1 }),
            Value::Null
        );
        // Run again, the daemon starts it at once: here no agent can, and
        // its card says why.
        let run = &engine.feature("p", "a").unwrap().research[0];
        assert!(run.done.is_none() && run.stopped.is_some(), "{run:?}");
        // Stopping one not running is refused; a running one's tab closes.
        let stop = |e: &mut Engine| e.act("p", "a", Act::StopResearch { id: 1 });
        assert_eq!(stop(&mut engine), json!("Research R1 isn't running"));
        let run = &mut engine.feature_mut("p", "a").unwrap().research[0];
        (run.stopped, run.started, run.pane) = (None, Some(1), Some("w1:p3".into()));
        engine.out.clear();
        assert_eq!(stop(&mut engine), Value::Null);
        assert!(
            matches!(&engine.out[..], [Effect::ClosePane(p)] if p == "w1:p3"),
            "{:?}",
            engine.out
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_own_agent_s_task_crosses_the_wire_whole() {
        let task = crate::features::stages::agents::OwnTask {
            template: "ship-fix".into(),
            vars: [("ship.why".to_owned(), "hook said no".to_owned())].into(),
            dirs: vec!["/x".into()],
            called: "Ship fix agent".into(),
            picked: "fix agent".into(),
            behind: true,
        };
        let act = Act::OwnAgent {
            command: "claude".into(),
            task: Some(Box::new(task.clone())),
        };
        let back: Act = serde_json::from_str(&serde_json::to_string(&act).unwrap()).unwrap();
        let Act::OwnAgent {
            command,
            task: Some(got),
        } = back
        else {
            panic!("not an own agent: {back:?}");
        };
        assert_eq!((command.as_str(), *got), ("claude", task));
    }

    #[test]
    fn a_review_titled_by_its_pull_requests_follows_those_added() {
        use crate::feature::{Kind, pr::PullRef};
        use crate::features::pr::change::PrChange;
        use serde_json::json;
        let root = root("pr-added");
        let (mut engine, _) = engine(&root);
        let pull = |number: u64, title: &str| PullRef {
            number,
            title: title.into(),
            ..Default::default()
        };
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            title: "#12 Fix it".into(),
            kind: Kind::PrReview(vec![pull(12, "Fix it")]),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let added = PrChange::Added {
            made: Vec::new(),
            repos: Vec::new(),
            pulls: vec![pull(14, "More")],
        };
        let answer = engine.act(
            "p",
            "a",
            Act::Pr {
                change: Box::new(added),
            },
        );
        assert_eq!(answer, json!(["#12 Fix it", "#12 Fix it +1"]));
        let f = engine.feature("p", "a").unwrap();
        assert_eq!(f.pulls().len(), 2);
        assert!(f.history.iter().any(|e| e.what == "added #14 at "));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_sandbox_on_another_machine_waits_for_the_setup_there() {
        let root = root("sandbox-setup");
        let (mut engine, _) = engine(&root);
        let worktree = root.join("wt");
        std::fs::create_dir_all(&worktree).unwrap();
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            repos: vec![crate::feature::Repo {
                name: "r".into(),
                main: root.join("main"),
                base: "main".into(),
                base_commit: "abc".into(),
                worktree,
                touched: true,
                branch: None,
                project: None,
            }],
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let key = ("p".to_owned(), "a".to_owned());
        // No link to the machine: no setup, and nothing waits.
        assert!(!engine.sandbox_set_up_on("p", "a", "box"));
        assert!(engine.jobs.build.pending_sandbox.is_empty());
        // A setup running: the sandbox starts once it is done.
        engine.jobs.build.setting_up.insert(key.clone());
        engine.publish();
        assert!(engine.sandbox_set_up_on("p", "a", "box"));
        assert!(engine.jobs.build.pending_sandbox.contains(&key));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn checks_under_way_are_waited_for_once() {
        let root = root("adopt");
        let (mut engine, _) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            status: crate::feature::Status::Open,
            verify: Some(crate::feature::verify::VerifyRun {
                opened: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        engine.view.features.all.insert("p".into(), vec![f]);
        let key = ("p".to_owned(), "a".to_owned());
        // Waited for already: not twice.
        engine.jobs.build.verifying.insert(key);
        engine.adopt_checks_of("p");
        assert_eq!(engine.jobs.build.verifying.len(), 1);
        assert!(engine.jobs.running.busy.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// One of each effect (both kinds of `Doc` and `RemoveAfterShip`), with
    /// whom it is for: `daemon`, `every` desktop, the caller's `eyes` or the
    /// `runner`; with no runner, done by the `daemon`, `waits` or `dropped`;
    /// and the level of the toast a web page shows of it.
    fn every_effect() -> Vec<(Effect, &'static str, &'static str, Option<&'static str>)> {
        use crate::{feature::Stage, features::stages::doc_review::DocFile, ui::toast::Level};
        let (p, s) = (|| "p".to_owned(), || "s".to_owned());
        vec![
            (
                Effect::Say {
                    text: "t".into(),
                    level: Level::Warning,
                    button: Some(("b".into(), super::super::button::Button::PauseAgents)),
                },
                "eyes",
                "waits",
                Some("warning"),
            ),
            (
                Effect::Focus(crate::agents::AgentKey::Herdr("1".into())),
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::Notify {
                    project: p(),
                    slug: s(),
                    pane: None,
                    summary: "x".into(),
                },
                "runner",
                "daemon",
                None,
            ),
            (
                Effect::CursorToCurrent {
                    project: p(),
                    slug: s(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::Drive {
                    pane: "1".into(),
                    act: crate::chat::drive::Act::Line("l".into()),
                    then: crate::chat::LineFor::Chat,
                },
                "runner",
                "daemon",
                None,
            ),
            (
                Effect::Chat {
                    pane: "1".into(),
                    op: super::super::ChatOp::Drive(crate::chat::drive::Act::Line("l".into())),
                },
                "runner",
                "dropped",
                None,
            ),
            (Effect::ClosePane("1".into()), "runner", "daemon", None),
            (
                Effect::CloseDoneDocs {
                    project: p(),
                    slug: s(),
                    stage: Stage::Plan,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::DropToasts(super::super::button::Button::PauseAgents),
                "eyes",
                "dropped",
                None,
            ),
            (Effect::CheckCards, "runner", "dropped", None),
            (
                Effect::ShowStagePage {
                    project: p(),
                    slug: s(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::FindingsChanged {
                    project: p(),
                    slug: s(),
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::FixPlanDone {
                    project: p(),
                    slug: s(),
                    code_review: true,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::CommentsBack {
                    project: p(),
                    slug: s(),
                    back: Vec::new(),
                    own: 0,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::CodeComments {
                    project: p(),
                    slug: s(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::Doc {
                    project: p(),
                    slug: s(),
                    file: DocFile::Stage(Stage::Plan),
                    done: false,
                },
                "every",
                "",
                None,
            ),
            (
                Effect::Doc {
                    project: p(),
                    slug: s(),
                    file: DocFile::Stage(Stage::Plan),
                    done: true,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::ShowMachinePane("m/1".into()),
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::Ask(Box::new(AskUser {
                    title: "t".into(),
                    body: "b".into(),
                    other: None,
                    go: "g".into(),
                    then: super::super::button::Button::PauseAgents,
                    fallback: None,
                })),
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::ShowBuildAgent {
                    project: p(),
                    slug: s(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::FindingsSent {
                    project: p(),
                    slug: s(),
                    comments: true,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::ForgetDocs {
                    project: p(),
                    slug: s(),
                    stage: Stage::Plan,
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::DiffChanged {
                    project: p(),
                    slug: s(),
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::CloseFeatureTabs {
                    project: p(),
                    slug: s(),
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::RemoveAfterShip {
                    project: p(),
                    slug: s(),
                    losses: Vec::new(),
                },
                "runner",
                "daemon",
                None,
            ),
            (
                Effect::RemoveAfterShip {
                    project: p(),
                    slug: s(),
                    losses: vec!["a".into()],
                },
                "runner",
                "daemon",
                None,
            ),
            (
                Effect::RemoveFeature {
                    project: p(),
                    slug: s(),
                    how: crate::features::FeatureRemoval {
                        abandon: false,
                        force: false,
                    },
                },
                "runner",
                "daemon",
                None,
            ),
            (
                Effect::FeatureRemoved {
                    project: p(),
                    slug: s(),
                    title: "t".into(),
                    text: "x".into(),
                    abandoned: false,
                },
                "runner",
                "waits",
                Some("success"),
            ),
            (
                Effect::SquashDraft {
                    project: p(),
                    slug: s(),
                    message: "m".into(),
                },
                "runner",
                "dropped",
                None,
            ),
            (Effect::RefreshGit, "every", "", None),
            (
                Effect::CiDone {
                    summary: "CI passed: main".into(),
                    body: "o/r".into(),
                    link: "l".into(),
                    push: false,
                },
                "every",
                "",
                None,
            ),
            (
                Effect::SelectRepo {
                    project: p(),
                    slug: s(),
                    key: "k".into(),
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::ReviewPosted {
                    project: p(),
                    slug: s(),
                    text: "x".into(),
                    url: "u".into(),
                },
                "eyes",
                "dropped",
                Some("success"),
            ),
            (
                Effect::OpenReview {
                    project: p(),
                    slug: s(),
                },
                "runner",
                "dropped",
                None,
            ),
            (
                Effect::DropRepos {
                    project: p(),
                    slug: s(),
                    keys: Vec::new(),
                },
                "runner",
                "waits",
                None,
            ),
            (
                Effect::ReviewRetitled {
                    slug: s(),
                    old: "o".into(),
                    title: "t".into(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::WorktreesBack {
                    project: p(),
                    slug: s(),
                    dirs: Vec::new(),
                    text: "x".into(),
                },
                "runner",
                "dropped",
                Some("success"),
            ),
            (
                Effect::Shipped {
                    project: p(),
                    slug: s(),
                    text: "x".into(),
                },
                "eyes",
                "dropped",
                Some("success"),
            ),
            (
                Effect::ShipFailed {
                    project: p(),
                    slug: s(),
                    text: "x".into(),
                },
                "eyes",
                "dropped",
                Some("error"),
            ),
            (
                Effect::AskShip {
                    project: p(),
                    slug: s(),
                    waited: false,
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::OpenStarting {
                    project: p(),
                    slug: s(),
                    title: "t".into(),
                    focus: true,
                },
                "runner",
                "dropped",
                None,
            ),
            (Effect::EndStarting { slug: s() }, "every", "", None),
            (
                Effect::StartingRekeyed {
                    project: p(),
                    old: "o".into(),
                    new: "n".into(),
                    title: "t".into(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::StartingMade {
                    project: p(),
                    slug: s(),
                    text: "x".into(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::SeededMade {
                    project: p(),
                    slug: s(),
                    seed: Default::default(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::IssueRead {
                    project: p(),
                    slug: s(),
                    from: None,
                    title: "t".into(),
                    seed: Default::default(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::StartingRenamed {
                    slug: s(),
                    title: "t".into(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::StartFailed {
                    project: p(),
                    slug: s(),
                },
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::DropToastsSaying("x".into()),
                "eyes",
                "dropped",
                None,
            ),
            (
                Effect::Save {
                    project: p(),
                    slug: s(),
                },
                "daemon",
                "",
                None,
            ),
            (
                Effect::Gone {
                    project: p(),
                    slug: s(),
                },
                "daemon",
                "",
                None,
            ),
            (
                Effect::LeftHere {
                    project: p(),
                    slug: s(),
                    running: "r".into(),
                    closed: "c".into(),
                },
                "every",
                "",
                None,
            ),
            (
                Effect::TakeEnded {
                    project: p(),
                    slug: s(),
                    end: crate::machines::lease::TakeOutcome::Over,
                },
                "every",
                "",
                None,
            ),
        ]
    }

    /// Each effect is for whom the table says, and tells the user what it
    /// says.
    #[test]
    fn every_effect_says_whom_once() {
        for (effect, whom, alone, level) in every_effect() {
            let got = match effect.audience() {
                Audience::Daemon => ("daemon", ""),
                Audience::EveryDesktop => ("every", ""),
                Audience::Runner { eyes, alone } => (
                    if eyes { "eyes" } else { "runner" },
                    match alone {
                        Alone::Daemon => "daemon",
                        Alone::Waits => "waits",
                        Alone::Dropped => "dropped",
                    },
                ),
            };
            assert_eq!(got, (whom, alone), "{effect:?}");
            let said = effect.words().map(|w| format!("{:?}", w.level).to_lowercase());
            assert_eq!(said.as_deref(), level, "{effect:?}");
        }
    }
}
