//! Features in gerdr's window: the new feature dialog, the feature tab,
//! and the work they start off the UI thread (see `feature` for the record
//! and where it lives).
//!
//! The features of every project are held here, loaded at start and when
//! the projects' file is read again, and saved after every change.
//!
//! The new feature dialog: a title, where the feature goes (found off the
//! thread), and over several repositories which ones it changes. Enter
//! creates it, Tab and Shift+Tab (Up/Down) move between the title and the
//! repositories, Space ticks one, Esc clears the title, then closes.
//!
//! The feature tab: the pinned first tab of the feature's workspace (see
//! `feature_workspace`), full size, painted from `feature_tab_view` (its
//! state is `FeaturePanel`). It can't be closed, moved or renamed; closing
//! the workspace takes it along. A header with the feature's buttons, the
//! nine stages as a rail, and under it the repositories', the picked
//! stage's page's and the activity's columns, each scrolled on its own
//! (on a narrow tab the repositories are a row of chips and the activity
//! goes at the page's end). Tab moves the keyboard between the rail and
//! the repositories; the arrows (Ctrl+J/K), Home and End pick a stage's
//! page or a repository, which scrolls into view. Enter does the page's
//! next thing (start or show the stage's agent, send it its prompt once its
//! model is picked, review what it wrote, let Build go on after a milestone,
//! run Verify's checks, mark it done, ship) or the
//! repository's (unfold the rows, press a row's button); Ctrl+PgUp/Ctrl+PgDn
//! go to the previous or next feature, Ctrl+O opens a tab in the feature's folder,
//! Ctrl+Shift+O opens the pull request of the repository picked, or on
//! Verify's page its evidence, or a fix plan already sent, Ctrl+R starts the stage's agent afresh,
//! Ctrl+Shift+R shows its agent, or goes back to its chat if its tab closed,
//! Ctrl+Shift+U sets its worktrees up (Build and Verify: copies what they lack),
//! Ctrl+Shift+I shows what the setup runs and printed,
//! on Manual test Ctrl+Shift+T asks which commands its sandbox runs and starts
//! it, or stops it (see `feature_sandbox`), Ctrl+Shift+Y opens its app, Alt+Y
//! its next page (see `feature::sandbox_pages`), Ctrl+Shift+G restarts it and
//! Ctrl+Shift+X resets its data or removes it; a feature another machine writes
//! has only its app, and Ctrl+Shift+T shows its terminals (see `machine_sandbox`),
//! Ctrl+C copies its path, Ctrl+N starts a new one, Ctrl+Shift+L unfolds the
//! repository strip into rows of every repository it can hold (Esc folds them
//! first), Del on a repository of several takes it out (asking when it is on
//! the feature's branch, else pressed twice), Del elsewhere abandons the
//! feature (or, once done, removes its worktrees) after asking, and F1 lists
//! every key in place of the page. A done stage's Enter does nothing: Reopen is
//! only clicked. Each feature's panel is kept as it was left.
//!
//! The marks from Build on are bound to the code (see `feature::patch`):
//! marking one reads the feature's patch-id off the thread first, and the
//! patch watch probes the feature shown every few seconds, and every open
//! feature with a bound mark or a squash under way every half minute (see
//! `feature::ship::probe`). Code changed since sends it back to Build, a
//! squash merged makes it done.

#[cfg(feature = "desktop")]
pub(crate) mod doc_steps;
pub(crate) mod doc_tab;
pub(crate) mod file_page;
pub(crate) mod gerdr_graph;
pub(crate) mod page_search;
pub(crate) mod page_text;
pub(crate) mod pr;
pub(crate) mod prompts;
pub(crate) mod record_change;
pub(crate) mod shipping;
pub(crate) mod stages;
pub(crate) mod workspace;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(feature = "desktop")]
use crate::{Gerdr, ui::tooltip::Tooltip};
use calloop::{
    channel,
    timer::{TimeoutAction, Timer},
};
use xkeysym::Keysym;

mod access;
mod cards;
#[cfg(feature = "desktop")]
mod desktop;
mod dialog;
#[cfg(test)]
pub(crate) mod fixtures;
mod from_issue;
pub(crate) mod gerdr_dialog;
mod gerdr_filing;
mod gerdr_panel;
mod gerdr_ship;
mod gerdr_starting;
mod gerdr_state;
pub(crate) mod gerdr_tab;
mod gerdr_watch;
mod keys;
mod link_model;
mod outcome_facts;
pub(crate) mod own_checks;
mod page_actions;
pub(crate) mod page_state;
mod page_view;
mod panel;
mod panel_model;
pub(crate) mod phone_page;
#[cfg(all(test, feature = "desktop"))]
mod pr_page_tests;
mod press;
mod probed;
pub(crate) mod project_run;
mod removal_model;
pub(crate) mod retro;
mod review_page;
mod rows;
mod ship_model;
mod ship_page;
pub(crate) mod start_files;
pub(crate) mod starting;
mod status_lines;
mod tab_model;
mod tab_steps;
#[cfg(test)]
#[cfg(feature = "desktop")]
pub(crate) mod tests;
mod texts;

pub(crate) use self::{
    cards::*,
    page_actions::*,
    page_view::*,
    phone_page::{SANDBOX_LOG, WebNew, begun, clear_ask, starting_press},
    press::{HereStep, Press, WebSees, press, stopped, why_not},
    rows::*,
    texts::*,
};
use self::{
    panel_model::{Guarded, KeyEffect, Synced, TickStep},
    probed::{CodeIs, Merged, ProbeEffect},
    removal_model::{RemovalQuestion, Removed},
    ship_model::ship_steps,
    ship_page::*,
    status_lines::*,
    tab_model::{ClickFacts, TabEffect, note_owns},
};

use keys::{AgentChoices, keys_page, ship_keys, submit_key, tab_hints};

use review_page::{review_kept, review_page_actions, review_page_sections, want_all_outcome};

use crate::feature::manual::Verdict;
use crate::features::stages::manual_test::Row;
pub(crate) use crate::features::stages::review_cards::{
    CardId, CardKey, CardPage, Item, ItemAct, ReviewCard, SUGGESTIONS_WRITING, can_decide,
    card_key, card_tag, item_buttons, item_card, item_hints, items, items_count, next_open_card,
    note_actions, offers_fix_all, outcome_note, review_cards, why_not_decide,
};
use crate::{
    agents::icons::AgentIcon,
    ai_work::{self, observe::Follow},
    chrome::{
        self, ActivityRow, AgentChip, ButtonStyle, CardStripe, CheckLine, CheckTone, Dot,
        FeatureRepoRow, FeatureTabHit, FeatureTabView, FindingCard, FindingTag, MAX_CHECK_LINES,
        NewFeatureHit, NewFeatureRepo, NewFeatureView, NodeMark, PageButton, PageSection, RailBack,
        RailNode, RepoKind, RepoNote, StageMark, StagePage, TabArea, TabColumn,
    },
    feature::{
        self, Event, Feature, Pr, Repo, Route, ShipStep, Stage, Status,
        agents::needs,
        fix_round::{FixPhase, FixRound},
        graph,
        hook::Guard,
        layout::{self, AddSpec, Created, Found, LinkSpec, Root},
        patch::{self, Reading},
        review_import::{self, Decision, Finding as ReviewFinding, FindingState, ReviewRound},
        review_items::{ItemOf, words, words_in},
        ship::{self, Action, Planned, Probe},
        store,
        verify::PlannedCheck,
    },
    features::{
        gerdr_graph::stop_graphs,
        stages::{
            checks::{check_passed, checks_running},
            doc_review::DocFile,
        },
    },
    geometry::{Logical, Point},
    git::repos::review::Comment,
    home_dir,
    keys::ModifiersState,
    panes::herdr::AgentStatus,
    projects::{
        self,
        settings_panel::{List, Place},
    },
    sys::paths,
    ui::{
        menu::MenuAction,
        scroll::{Bounds, Motion, Scroll},
        tasks::Task,
        text_field::{Edit, TextField},
        toast::Level,
    },
};

/// The feature tab: the panel of the feature it shows, those of the
/// features not shown, and what the tab keeps between showings (see ADR
/// 0009). It lives in `Ui::overlays`.
#[derive(Default)]
pub struct FeatureTab {
    pub panel: Option<FeaturePanel>,
    /// The feature last shown in the panel, by project: the features key
    /// opens it again.
    pub(crate) shown: BTreeMap<String, String>,
    /// The panels of the feature tabs not shown, by project and slug: a
    /// feature's tab shows again as it was left.
    pub(crate) parked: BTreeMap<(String, String), FeaturePanel>,
    /// A feature of another project to show in the panel once that
    /// project is entered, by project and slug (see `open_linked_feature`).
    pub(crate) pending: Option<(String, String)>,
    /// What the Ship sheet open or last open asked to do, by project and
    /// slug: what shipping does once confirmed.
    pub(crate) asked: BTreeMap<(String, String), Asked>,
    /// The feature whose workspace (or tabs) shipping closed just now, and
    /// which, for the toast saying it shipped to offer it back (see
    /// `Gerdr::show_shipped`).
    pub(crate) just_closed: Option<(String, String, crate::feature::AfterStep)>,
}

/// The features of every project, and what is kept on them.
#[derive(Default)]
pub struct Features {
    /// By project id, oldest first.
    pub all: BTreeMap<String, Vec<Feature>>,
    /// The features other machines write that are shown here, the same way:
    /// apart from `all`, so what walks those never acts on these (see
    /// `machine_views`).
    pub(crate) viewed: BTreeMap<String, Vec<Feature>>,
    /// The panes their records name, as their writers say (see `feature::view`).
    pub(crate) seen: BTreeMap<String, feature::view::SeenPane>,
    /// The skills found in gerdr's folder of them on other machines, by
    /// machine id, as last checked (`Checked::there`): their stages'
    /// prompts name only those.
    pub(crate) skills_there: BTreeMap<String, Vec<crate::feature::skills::Found>>,
    /// What was last said of this gerdr's own panes of each project, and when.
    pub(crate) live_last: BTreeMap<String, (feature::view::Live, u64)>,
    /// The viewed features whose code the desktops want here, by project
    /// and slug (`engine::PaneFacts::code_wanted`).
    pub(crate) code_wanted: BTreeSet<(String, String)>,
    /// What the flow daemon has to tell of the features of other machines,
    /// by source of the problems list, for the desktops to list.
    pub(crate) problems: BTreeMap<String, BTreeSet<String>>,
    /// How the code of those shown here stands, by project and slug.
    pub(crate) code_here: BTreeMap<(String, String), crate::machines::views::CodeHere>,
    /// The features of other machines already said not to show, by machine and
    /// slug: their names are taken here.
    pub(crate) clashes: BTreeSet<(String, String)>,
    /// The latest probe of each feature, by project and slug.
    pub(crate) probes: BTreeMap<(String, String), Probed>,
    /// The feature folders whose docs link was seen to this run:
    /// `link_feature_docs` goes once for each.
    pub(crate) docs_linked: BTreeSet<PathBuf>,
    /// The acceptance criteria of each open feature's brief, by project
    /// and slug, as last read here: empty for a brief without.
    pub(crate) criteria: BTreeMap<(String, String), Vec<feature::manual::Criterion>>,
}

/// What a desktop keeps of the features for itself: never the flow's, so
/// never the daemon's (ADR 0016).
#[derive(Default)]
pub struct Desktop {
    /// The review card to go to after a press (`HereStep::NoteCard`).
    pub(crate) press_card: Option<CardId>,
    /// The feature whose Ship check was waited for, asking Ship again
    /// (`HereStep::WaitForProbe`).
    pub(crate) ship_waited: Option<(String, String)>,
    /// Cursor's models, for the picker of a stage's model.
    pub listed_models: crate::features::stages::models::ListedModels,
    /// The project roots `layout::free_for_cursor` went over this run.
    pub(crate) cursor_freed: BTreeSet<PathBuf>,
    /// The last lines of the shown feature's current stage agent's pane,
    /// while its tab shows and the pane is there.
    pub(crate) tail: Option<AgentTail>,
    /// The last lines of the panes of the Verify checks running on the page
    /// shown, by pane.
    pub(crate) check_tails: HashMap<String, AgentTail>,
    /// Whether the tail's timer runs: only while a feature's tab shows.
    pub(crate) tailing: bool,
    /// What was pressed on a feature of another machine, while the user is
    /// asked whether to take it over.
    pub(crate) take_asked: BTreeMap<(String, String), Option<PanelOutcome>>,
    /// What was pressed on one the flow daemon takes over now, for when it
    /// has it (`Effect::TakeEnded`).
    pub(crate) take_presses: BTreeMap<(String, String), Option<PanelOutcome>>,
    /// The workspace record each start shown here began from, by slug:
    /// Stop goes back there.
    pub(crate) starting_back: BTreeMap<String, String>,
    /// The starts cut off this desktop told of, by project and slug.
    pub(crate) cut_told: BTreeSet<(String, String)>,
    /// This desktop's own reads off the thread (before it asks, tails,
    /// probes): they show beside the flow's in the mirror.
    pub(crate) running: Running,
    /// Where they send what they came to.
    pub(crate) done: Option<channel::Sender<Done>>,
    /// The mirror as the flow daemon last sent it, under this desktop's own
    /// work (`Gerdr::mirror_own_work`).
    pub(crate) pushed: Mirror,
    /// The features whose Ship asks once the read of their code is back.
    pub(crate) ship_waits: BTreeSet<(String, String)>,
    /// The page of each feature's sandbox last opened, by its index in
    /// `SandboxRun::pages`: where Alt+Y goes on from.
    pub(crate) sandbox_pages: BTreeMap<(String, String), usize>,
    /// Sandboxes open to the network, for a phone (see `sandbox_lan`).
    pub(crate) sandbox_lan: BTreeMap<(String, String), crate::phone::sandbox_lan::LanOpen>,
    /// The ask for who makes a fix group last popped up, by workspace,
    /// project, slug and when it was asked: it pops up again only on the
    /// next entry to its workspace (`Gerdr::fix_group_ask_here`).
    pub(crate) fix_group_shown: Option<(usize, String, String, u64)>,
    /// Whether the patch watch's timer runs.
    pub(crate) watching: bool,
    /// What the flow daemon asked of this desktop, to do once the event
    /// that brought it is done.
    pub(crate) said: Vec<crate::flow::engine::Effect>,
}

impl Desktop {
    /// A read of pane `pane`'s tail is back. One for a pane no longer the
    /// tail's (the agent or the tab changed meanwhile) is dropped: the
    /// tail of the new one is read on its own.
    pub(crate) fn feature_tail_read(&mut self, pane: &str, lines: Result<Vec<String>, String>) {
        let Some(tail) = self.tail.as_mut().filter(|t| t.pane == pane) else {
            return;
        };
        tail.read(pane, lines);
    }
}

/// What runs off the thread on features, for the tasks panel and the feature
/// tab's strip: the daemon's work, or a desktop's own reads.
#[derive(Default)]
pub struct Running {
    /// What runs now.
    pub(crate) busy: Vec<Busy>,
    /// When each of `busy`'s kinds of work on a feature started, for the
    /// feature tab's strip of what runs.
    pub(crate) since: HashMap<(String, String, Job), Instant>,
    /// What each of `busy`'s kinds of work waits for, while it waits: a
    /// repository's turn ("waiting for a fetch").
    pub(crate) waiting: HashMap<(String, String, Job), String>,
}

/// The features' work off the thread: its sender, what runs and since
/// when, the tails being read and the timers that run, and what is under
/// way on them: the stage agents watched, the leases, Build's state and
/// the features being made (see ADR 0009, "Panel jobs").
#[derive(Default)]
pub struct FeatureJobs {
    /// What runs off the thread now.
    pub(crate) running: Running,
    /// The features whose summary was started on its own this run: once,
    /// whatever came of it.
    pub(crate) summary_tried: BTreeSet<(String, String)>,
    /// Features whose Ship was pressed before their code was read: it asks once
    /// the read is back.
    pub(crate) ship_waits: BTreeSet<(String, String)>,
    /// The code graph builds running, by project and slug, to stop.
    pub(crate) graphs: BTreeMap<(String, String), Arc<graph::Run>>,
    /// The features whose repositories changed under a code graph build:
    /// another follows it.
    pub(crate) graphs_again: BTreeSet<(String, String)>,
    /// Whether the user was told graphify is missing, this run.
    pub(crate) graphify_told: bool,
    /// Where the features' work off the thread sends what came of it.
    pub(crate) done: Option<channel::Sender<Done>>,
    /// Those being taken over from another machine, by project and slug.
    pub(crate) taking: BTreeMap<(String, String), crate::machines::lease::Taking>,
    /// This gerdr's features another machine was told it can have, until it has.
    pub(crate) handing: BTreeMap<(String, String), crate::machines::lease::Handing>,
    /// Sandboxes running here for features another machine writes now, by
    /// project and slug: this gerdr's tabs run their commands (`lease::KEPT`).
    pub(crate) kept: BTreeMap<(String, String), feature::lease::Kept>,
    /// Features this gerdr takes back because the machine writing them handed
    /// them back (`lease::HAND_BACK`): taken, they have nobody to hand back to.
    pub(crate) taking_back: std::collections::BTreeSet<(String, String)>,
    /// When each machine was last told its record lost, by machine, project, slug.
    pub(crate) claims: HashMap<(String, String, String), Instant>,
    /// What Build and Verify keep while gerdr runs (see `feature_build`).
    pub(crate) build: crate::features::stages::build::BuildState,
    /// How each feature's `research.md` stood when last read, by project and
    /// slug: it is read again only once it changes.
    pub(crate) research_read: HashMap<(String, String), crate::features::stages::agents::Stamp>,
    /// The features being made (Starting), by project and slug, until
    /// their worktrees are (see `starting`).
    pub(crate) starting: BTreeMap<(String, String), starting::Starting>,
    /// Where they are kept on disk meanwhile; none in a test.
    pub(crate) start_files: Option<start_files::StartFiles>,
    /// The starts as their files have them.
    pub(crate) starts_kept: BTreeMap<(String, String), starting::Starting>,
    /// When the pull requests under review were last read (`pr_watch_tick`).
    pub(crate) prs_read_at: Option<Instant>,
}

/// What the daemon's flow has under way, for the desktops to show
/// (`Engine::mirror`): its work off the thread, its stage agents' watches
/// and its retro agents.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mirror {
    /// Its work running, as shown, with the Unix second each started.
    pub(crate) busy: Vec<(Busy, u64)>,
    pub(crate) agents: Vec<(
        crate::features::stages::agents::WatchKey,
        crate::features::stages::agents::WatchView,
    )>,
    pub(crate) retros: Vec<((String, String, u32), retro::RetroAgent)>,
    /// The features whose checks run, wait for their setup, or are set up
    /// (`BuildState`).
    #[serde(default)]
    pub(crate) verifying: Vec<(String, String)>,
    #[serde(default)]
    pub(crate) pending_verify: Vec<(String, String)>,
    #[serde(default)]
    pub(crate) setting_up: Vec<(String, String)>,
    /// The features whose sandbox is being started or stopped.
    #[serde(default)]
    pub(crate) sandbox_stops: Vec<(String, String)>,
    /// What keeps the flow daemon from the flow daemons of other machines,
    /// for the problems list.
    #[serde(default)]
    pub(crate) machine_troubles: Vec<String>,
    /// The features other machines write, by project, as the flow daemon
    /// views them (`Features::viewed`), and the panes they name.
    #[serde(default)]
    pub(crate) viewed: BTreeMap<String, Vec<Feature>>,
    /// Who writes each of those, by project and slug: a record never
    /// carries that (`Feature::writer`).
    #[serde(default)]
    pub(crate) writers: Vec<((String, String), String)>,
    #[serde(default)]
    pub(crate) seen: BTreeMap<String, feature::view::SeenPane>,
    #[serde(default)]
    pub(crate) code_here: Vec<((String, String), crate::machines::views::CodeHere)>,
    /// What the machines' ids are called.
    #[serde(default)]
    pub(crate) names: BTreeMap<String, String>,
    /// The features being taken over, by project and slug: where from, and
    /// what the take does now.
    #[serde(default)]
    pub(crate) taking: Vec<((String, String), String, String)>,
    /// How the flow daemon's links stand, by address: a desktop's ride them
    /// (`machines::ride`).
    #[serde(default)]
    pub(crate) links: Vec<(
        String,
        Result<crate::machines::LinkInfo, crate::machines::Failure>,
    )>,
    /// What the flow daemon tells of other machines' features, by source of
    /// the problems list (`Features::problems`).
    #[serde(default)]
    pub(crate) problems: BTreeMap<String, Vec<String>>,
    /// What herdr says of the panes of each project's session, by project,
    /// as the flow last saw it (`Engine::set_facts`).
    #[serde(default)]
    pub(crate) panes: BTreeMap<String, Panes>,
    /// Each polled project's workspaces, by project (`flow::spaces::of`).
    #[serde(default)]
    pub(crate) workspaces: BTreeMap<String, Vec<crate::flow::spaces::Space>>,
    /// The machines reached, by id: the panes each listed last (bare, with
    /// its agent's status), if it listed any.
    #[serde(default)]
    pub(crate) machine_panes: BTreeMap<String, Option<BTreeMap<String, Option<AgentStatus>>>>,
    /// Where the open features' stages run their next agent, by project,
    /// slug and stage, where that is not here (`Engine::placed`).
    #[serde(default)]
    pub(crate) places: Vec<((String, String, Stage), crate::machines::work::Placed)>,
    /// The features being made (Starting), by project and slug.
    #[serde(default)]
    pub(crate) starting: Vec<((String, String), starting::Starting)>,
    /// The acceptance criteria of each open feature's brief, its comments
    /// after them, as the flow daemon last read them (`View::criteria_of`).
    #[serde(default)]
    pub(crate) criteria: Vec<((String, String), Vec<feature::manual::Criterion>)>,
    /// The settings name a machine: placing an agent is offered.
    #[serde(default)]
    pub(crate) machines_saved: bool,
    /// The open features whose project has no repository for Build yet
    /// (`layout::none_to_link`), by project and slug.
    #[serde(default)]
    pub(crate) no_repository: Vec<(String, String)>,
}

/// What herdr says of the panes of a project's session (see `Mirror::panes`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Panes {
    /// What each agent does.
    pub(crate) agents: BTreeMap<String, AgentStatus>,
    /// The panes there.
    pub(crate) here: BTreeSet<String>,
}

/// The last lines of a stage agent's pane (see `page::tail`).
#[derive(Debug, Default)]
pub(crate) struct AgentTail {
    pane: String,
    lines: Vec<String>,
    /// A read runs now: only one at a time.
    reading: bool,
    /// The read error last logged: a new one only goes to the log.
    logged: Option<String>,
}

impl AgentTail {
    /// A read of its pane `pane` is back. On an error what was read before
    /// stays; the card's status still says how it runs.
    fn read(&mut self, pane: &str, lines: Result<Vec<String>, String>) {
        self.reading = false;
        match lines {
            Ok(lines) => {
                self.lines = lines;
                self.logged = None;
            }
            Err(why) if self.logged.as_ref() != Some(&why) => {
                tracing::warn!("reading the feature's pane {pane}: {why}");
                self.logged = Some(why);
            }
            Err(_) => {}
        }
    }
}

/// How often the patch watch looks: the feature shown, and one whose
/// squash is under way, are probed this often, the others every
/// `WATCH_EVERY`.
const PANEL_EVERY: Duration = Duration::from_secs(5);
const WATCH_EVERY: Duration = Duration::from_secs(30);
/// How far a notch of the wheel moves a column of the feature tab, in
/// logical pixels: as far as the sidebar's.
const TAB_NOTCH: f64 = 48.0;
/// How much of the page column PgUp / PgDn keep in view, in logical
/// pixels: a line or two of what showed.
const PAGE_KEEP: i32 = 48;

/// A feature's probes (see `ship::probe`).
#[derive(Debug, Default)]
pub(crate) struct Probed {
    /// The latest one that came back.
    last: Option<Probe>,
    /// When the latest one started.
    pub(crate) at: Option<Instant>,
    /// One runs now: only one at a time per feature.
    pub(crate) running: bool,
    /// Probe again once the one running is back: what it reads may be
    /// from before a change.
    again: bool,
    /// The reading error last logged: a new one only goes to the log.
    logged: Option<String>,
    /// When its pull requests were last asked of GitHub (`ship::read_prs`).
    prs_at: Option<Instant>,
    /// When its bases were last fetched from origin (`ship::read_bases`).
    fetch_at: Option<Instant>,
}

/// How often a feature's bases are fetched from origin while its page shows.
const FETCH_EVERY: Duration = Duration::from_secs(300);

/// How often a feature's pull requests are asked of GitHub while its page
/// shows.
const PRS_EVERY: Duration = Duration::from_secs(60);

/// What the Ship sheet asked to do.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Asked {
    pub(crate) actions: Vec<Action>,
    /// The patch-id the check was on, for Ship's mark.
    pub(crate) patch: Option<String>,
}

/// What a feature's work off the thread is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Job {
    Create,
    /// Linking projects to an open feature.
    Link,
    Touch,
    Losses,
    Remove,
    /// Taking repositories out of an open feature: what they lose first,
    /// then their worktrees.
    RemoveRepos,
    /// Reading the patch-id to mark a stage done.
    Read,
    Ship,
    /// Setting up its worktrees (see `feature::setup`).
    Setup,
    /// Running Verify's checks (see `feature::verify`).
    Verify,
    /// Building its code graphs (see `feature::graph`): holds nothing up.
    Graph,
    /// Starting or stopping its sandbox (see `feature::sandbox_run`).
    Sandbox,
    /// Asking the machine it was taken over from to take it back
    /// (see `machine_handback`).
    HandBack,
    /// Moving a pull request's review to its new head (see `pr_watch`).
    PrHead,
}

/// Work on a feature running off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Busy {
    pub(crate) project: String,
    /// The feature's slug; for one being created, the slug it gets.
    pub(crate) slug: String,
    pub(crate) job: Job,
    /// The repository being touched, if that is the work.
    pub(crate) repo: Option<String>,
    /// What it does, for the tasks panel: "Creating “Bulk export”".
    pub(crate) what: String,
}

/// What the work off the thread came to.
pub(crate) enum Done {
    /// A project run's records were read and kept, ready for its agent;
    /// or not (see `project_run`).
    RunReady {
        result: Result<project_run::Run, String>,
    },
    /// A retro's or a project run's proposals were filed as issues, then a
    /// run's umbrella issue, up to what failed, if anything did (see
    /// `feature::filing`).
    ProposalsFiled {
        origin: crate::feature::filing::Origin,
        went: crate::feature::filing::Went,
    },
    /// An issue's text was read and, on the team's tracker, the issue
    /// taken, to start a feature from (see `from_issue`); or not.
    IssueTaken {
        project: String,
        /// The slug its Starting page has for now.
        slug: String,
        from: Option<PathBuf>,
        issue: Box<crate::inbox::issues::Issue>,
        result: Result<
            (
                crate::inbox::tracker::Text,
                Option<crate::inbox::tracker::Before>,
            ),
            String,
        >,
    },
    /// An issue taken for a start that ended went back, or not.
    GivenBack {
        key: String,
        result: Result<(), String>,
    },
    /// What a stopped or discarded start made was taken down, `all` of it
    /// or the log says what stayed.
    Undone {
        project: String,
        slug: String,
        all: bool,
    },
    /// How the pull requests under review stand on GitHub (see `pr_watch`).
    PrRead {
        reads: Vec<(String, String, String, Result<feature::pr::Remote, String>)>,
    },
    /// A pull request's review was submitted to GitHub, or not.
    ReviewPosted {
        project: String,
        slug: String,
        results: Vec<(
            u64,
            Result<Box<crate::features::shipping::pr_post::Submitted>, String>,
        )>,
    },
    /// Whether the user can push to each pull request's branch was read:
    /// by number, its repository, or why not.
    PushAccess {
        project: String,
        slug: String,
        results: Vec<(String, u64, feature::pr::Access)>,
    },
    /// The user's own pull request's commits were pushed, or not: the head.
    PrPushed {
        project: String,
        slug: String,
        results: Vec<(String, u64, Result<String, String>)>,
    },
    /// A pull request's failed runs were asked to run again on GitHub:
    /// how many went, and why the others didn't.
    CiRerun {
        project: String,
        slug: String,
        number: String,
        ran: usize,
        failed: Vec<String>,
    },
    /// A pull request's review moved to its new head, or not.
    PrMoved {
        project: String,
        slug: String,
        results: Vec<(String, Result<feature::layout::MovedPr, String>)>,
    },
    /// Pull requests were added to a review, or not; `drops` go next.
    ReviewAdded {
        project: String,
        slug: String,
        drops: Vec<String>,
        result: Result<Box<crate::features::pr::review::Added>, String>,
    },
    /// The open pull requests of a repository of the review dialog of
    /// `serial` were listed, or not.
    OpenPulls {
        serial: u64,
        repo: RepoKey,
        result: Result<Vec<feature::pr::OpenPull>, String>,
    },
    /// The checks of feature `slug`'s pull requests were read before
    /// press plan `then` (`Press::CiFirst`): `refusal` when one failed.
    PressChecked {
        project: String,
        slug: String,
        then: Box<Press>,
        after: Vec<HereStep>,
        refusal: Option<String>,
    },
    /// A pull request's review was made, or not (see `pr_review`).
    PrReview {
        project: String,
        slug: String,
        numbers: String,
        result: Result<Box<(Feature, Vec<PathBuf>)>, String>,
    },
    /// Looking for the open project's repositories on machine `id` ended.
    SameRepos {
        id: String,
        project: String,
        result: Result<crate::machines::repos::Paired, String>,
    },
    /// Asking the machine a feature came from to take it back ended.
    HandBack {
        project: String,
        slug: String,
        result: Result<(), String>,
    },
    /// What was asked of a sandbox another machine's gerdr writes of ended.
    SandboxAsked {
        project: String,
        slug: String,
        result: Result<crate::machines::remote_sandbox::StopAfar, String>,
    },
    /// What a sandbox needs here was looked for before asking for its
    /// commands: what is missing, in words, and the branches checked out in
    /// the main worktrees it runs commands in.
    SandboxTools {
        project: String,
        slug: String,
        missing: Option<String>,
        branches: BTreeMap<PathBuf, String>,
    },
    /// Starting a feature's sandbox ended; `stopped`: because it was asked to.
    Sandbox {
        project: String,
        slug: String,
        run: feature::sandbox_run::SandboxRun,
        /// It opened its terminals on the machine it runs on: those it couldn't.
        opened: Option<Vec<String>>,
        stopped: bool,
    },
    /// Stopping a feature's sandbox ended.
    SandboxStopped {
        project: String,
        slug: String,
        what: crate::features::stages::gerdr_sandbox::StopFor,
        result: Result<(), String>,
    },
    /// A shell inside a sandbox on another machine opened there, as that
    /// machine's pane; or why not.
    SandboxShellThere {
        project: String,
        slug: String,
        result: Result<String, String>,
    },
    /// What a removed feature left on a machine went, or still can't.
    SandboxLeftGone {
        file: PathBuf,
        title: String,
        name: String,
        result: Result<(), String>,
    },
    /// The compose projects of sandboxes whose feature is gone.
    SandboxLeftovers {
        /// Where they were looked for: none, here.
        machine: Option<String>,
        stacks: Vec<crate::features::stages::gerdr_sandbox::LeftStack>,
        /// Containers a copy cut short left paused that wouldn't unpause.
        still_paused: Vec<String>,
    },
    /// Removing those ended.
    SandboxLeftoversRemoved {
        removed: Vec<crate::features::stages::gerdr_sandbox::LeftStack>,
        problems: Vec<String>,
    },
    /// The repositories of `project`, for its settings panel.
    SettingsRepos {
        project: String,
        result: Result<crate::projects::settings_panel::Look, String>,
    },
    Found {
        serial: u64,
        /// The main worktree of the repository it was opened from, if any.
        from: Option<PathBuf>,
        result: Result<Root, String>,
    },
    /// The root of `project`, another project the dialog can link.
    /// A root the feature panel looks in for repositories to offer (see
    /// `Gerdr::find_repo_sources`).
    FoundRepos {
        project: String,
        slug: String,
        /// The project it is of; `None`: the feature's home project.
        source: Option<String>,
        result: Result<Root, String>,
    },
    FoundOther {
        serial: u64,
        project: String,
        result: Result<Root, String>,
    },
    /// The branches a repository of the dialog of `serial` can start from.
    BaseBranches {
        serial: u64,
        repo: RepoKey,
        result: Result<Vec<String>, String>,
    },
    /// The branch origin says is that repository's default.
    RemoteBase {
        serial: u64,
        repo: RepoKey,
        result: Result<Option<String>, String>,
    },
    Created {
        project: String,
        title: String,
        slug: String,
        root: Root,
        result: Result<(Created, Vec<(feature::Link, Created)>), String>,
    },
    /// A feature's folder linked to its stage files, and the exclude file
    /// that changed for it, or why not.
    DocsLinked {
        title: String,
        result: Result<Option<PathBuf>, String>,
    },
    /// `.features` was taken out of `.cursorignore` in `root` if it was
    /// there, and whether it was, or why not.
    CursorFreed {
        root: PathBuf,
        result: Result<bool, String>,
    },
    /// A build of feature `slug`'s code graphs ended.
    Graphed {
        project: String,
        slug: String,
        title: String,
        built: graph::Built,
    },
    /// Projects linked to open feature `slug`, or not.
    Linked {
        project: String,
        slug: String,
        names: Vec<String>,
        result: Result<layout::MoreLinked, String>,
    },
    Touched {
        project: String,
        slug: String,
        repo: String,
        result: Result<feature::Repo, String>,
    },
    Losses {
        project: String,
        slug: String,
        losses: Vec<String>,
    },
    Removed {
        project: String,
        slug: String,
        abandon: bool,
        result: Result<(), String>,
        /// Its worktrees' commits before they went, and its workspace's
        /// tabs: what restoring them takes.
        heads: Vec<feature::KeptHead>,
        tabs: Vec<serde_json::Value>,
        /// What `workflow.cleanup` failed at, a line each.
        cleanup: Vec<String>,
        /// Its sandbox ran before it stopped for the removal.
        sandbox_ran: bool,
    },
    /// Restoring feature `slug`'s worktrees, removed after it shipped, ended.
    WorktreesRestored {
        project: String,
        slug: String,
        result: Result<(), String>,
    },
    /// What taking repositories `keys` out of feature `slug` would lose, or
    /// why they can't go.
    RemovalLosses {
        project: String,
        slug: String,
        keys: Vec<String>,
        result: Result<Vec<String>, String>,
        to_context: bool,
    },
    /// Repositories taken out of feature `slug`, or not: per `Repo::key`.
    ReposRemoved {
        project: String,
        slug: String,
        results: Vec<(String, Result<(), String>)>,
        to_context: bool,
    },
    Probed {
        project: String,
        slug: String,
        probe: Box<Probe>,
    },
    /// The last lines of herdr pane `pane`, the shown feature's current
    /// stage agent's (see `page::read_tail`).
    Tail {
        pane: String,
        lines: Result<Vec<String>, String>,
    },
    /// What the card of the Verify check in herdr pane `pane` previews (see
    /// `page::read_check_tail`).
    CheckTail {
        pane: String,
        lines: Result<Vec<String>, String>,
    },
    /// The patch-id read to mark `stage` done.
    Read {
        project: String,
        slug: String,
        stage: Stage,
        result: Result<Reading, String>,
    },
    /// The code read once run `n` of the `stage` agent was done, its file
    /// at `stamp` (see `Gerdr::code_checked`).
    Checked {
        project: String,
        slug: String,
        stage: Stage,
        n: u32,
        stamp: crate::features::stages::agents::Stamp,
        result: Result<crate::features::stages::code_check::Read, String>,
    },
    /// The code and `review.json` read once run `n` of the AI review
    /// agent was done, its file at `stamp` (see `feature_review`).
    PlanReviewBaseline {
        project: String,
        slug: String,
        /// The code's patch-id as a plan review's agent starts.
        result: Result<String, String>,
    },
    /// What changed since the last AI review, read before its agent starts
    /// (see `Gerdr::review_scope`).
    ReviewScope {
        project: String,
        slug: String,
        title: String,
        /// AI review's last run then: one started meanwhile has it.
        n: Option<u32>,
        result: Result<crate::feature::review_import::SinceReview, String>,
    },
    Shipped {
        project: String,
        slug: String,
        /// The patch-id the Ship check was on.
        patch: Option<String>,
        /// The squash steps, to run once the code is found unchanged:
        /// then done once merged, not now.
        squash: Vec<Action>,
        /// The squash's commit message, as the user left it.
        message: String,
        /// The repositories whose branch the steps push.
        pushed: Vec<String>,
        /// Each step that ran, however it ended, and the decision records
        /// renamed before a push (`ship::Ran`).
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    },
    /// Taking a base into a feature's branch ended.
    BaseUpdated {
        project: String,
        slug: String,
        results: Vec<Result<(feature::BaseUpdate, Option<String>), String>>,
    },
    /// A repository's base moved on to origin's, by that many commits, or
    /// didn't (see `ship::pull_base`).
    BasePulled {
        project: String,
        slug: String,
        repo: String,
        result: Result<usize, String>,
    },
    /// The merges for an agent to resolve began, or the plan of them is to
    /// be written: each repository's that did, and why the rest didn't.
    ConflictsBegun {
        project: String,
        slug: String,
        planning: bool,
        begun: Vec<(String, ship::MergeBegun)>,
        failed: Option<String>,
    },
    /// The merges an agent resolved were stopped: the repositories whose
    /// merge was committed already; or why not.
    ResolvingStopped {
        project: String,
        slug: String,
        result: Result<Vec<String>, String>,
    },
    /// Undoing steps shipping ran ended: those undone, and why it stopped.
    ShipUndone {
        project: String,
        slug: String,
        undone: Vec<(String, ShipStep)>,
        failed: Option<String>,
    },
    /// A feature's squash ran (`ship::squash`): its `squash` steps, and
    /// how far it went.
    Squashed {
        project: String,
        slug: String,
        squash: Vec<Action>,
        /// The commit message, kept for the next try when it fails.
        message: String,
        done: crate::feature::ship::Squashed,
    },
    /// The bases a merged feature ticked to push, each by its
    /// `Repo::key`, its name and how it went.
    BasesPushed {
        project: String,
        slug: String,
        results: Vec<(String, String, Result<String, String>)>,
        /// They are what finishes Ship: what follows it runs after.
        finishing: bool,
    },
    /// What putting a shipped feature's memory into the home folder did
    /// (`feature::memory::apply`).
    MemoryKept {
        project: String,
        slug: String,
        result: Result<Option<String>, String>,
    },
    /// What removing a shipped feature's worktrees loses, as ticked.
    ShippedLosses {
        project: String,
        slug: String,
        losses: Vec<String>,
    },
    /// Work under way waits for `what` ("waiting for a fetch"); "" once it
    /// goes on.
    Waiting {
        project: String,
        slug: String,
        job: Job,
        what: String,
    },
    /// Work under way says what it does now, for the tasks panel.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    Progress {
        project: String,
        slug: String,
        job: Job,
        what: String,
    },
    /// The setup of feature `slug`'s worktrees ended.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    SetUp {
        project: String,
        slug: String,
        report: feature::setup::Report,
    },
    /// A setup on another machine has this terminal there.
    SetupPane {
        project: String,
        slug: String,
        pane: String,
    },
    /// The terminals of run `n` of feature `slug`'s checks on another machine
    /// were told to run: each one's qualified pane, or why it has none.
    ChecksOpened {
        project: String,
        slug: String,
        n: u32,
        panes: Vec<(usize, Result<String, String>)>,
    },
    /// The code run `n` of feature `slug`'s checks is to run on was read.
    ChecksBegun {
        project: String,
        slug: String,
        n: u32,
        begun: feature::verify::Begun,
    },
    /// Check `index` of run `n` of feature `slug` ended.
    CheckEnded {
        project: String,
        slug: String,
        n: u32,
        index: usize,
        outcome: feature::verify::Outcome,
    },
    /// Check `index` of run `n` of feature `slug` has to wait, or started.
    CheckTurn {
        project: String,
        slug: String,
        n: u32,
        index: usize,
        turn: feature::verify::Turn,
    },
    /// Verify's checks of feature `slug` ran: run `n`.
    #[allow(dead_code)] // sent from `feature_build` (inc 4 contract)
    Verified {
        project: String,
        slug: String,
        n: u32,
        evidence: feature::verify::Evidence,
    },
    /// The AI work's index was read for the stats panel.
    AiStats {
        scope: crate::ai_work::stats::Scope,
        result: Result<crate::ai_work::stats::View, String>,
    },
    /// What the AI work's thread came to.
    AiWork(crate::ai_work::Report),
}

/// Where a feature would go, as the dialog knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Looking,
    Found(Root),
    Failed(String),
}

/// A project the feature panel looks for repositories in, as far as it is
/// known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSource {
    /// The project's id; `None`: the feature's home project.
    pub project: Option<String>,
    /// Its name.
    pub name: String,
    pub finding: Finding,
}

/// Another project of the store the new feature dialog can link: the
/// feature then spans its repositories too.
#[derive(Debug)]
pub struct Other {
    pub project: String,
    pub name: String,
    /// Its root, found like the home one's.
    pub root: Finding,
    pub linked: bool,
    /// Per repository of its root: whether the feature holds it.
    pub touched: Vec<bool>,
}

/// A repository of the new feature dialog: the linked project it is of
/// (`None`: the home one), and its name.
pub type RepoKey = (Option<String>, String);

/// What the new feature dialog knows of a repository's branches. The branch
/// a feature would start from is the `Found::base` of the root it holds.
#[derive(Debug, Default)]
pub struct RepoBranches {
    /// The branch the repository's features start from by itself.
    default: String,
    /// Those it can start from, once read.
    branches: Option<Result<Vec<String>, String>>,
    /// The user picked one: what origin says no longer moves it.
    picked: bool,
}

/// The repository whose base branch the new feature dialog is choosing.
#[derive(Debug)]
struct Choosing {
    repo: RepoKey,
    /// The focus and first row to go back to.
    back: (Option<usize>, usize),
}

/// The new feature dialog's state, while it is open.
#[derive(Debug)]
pub struct NewFeatureDialog {
    pub project: String,
    pub serial: u64,
    pub title: TextField,
    pub root: Finding,
    /// Whether the feature holds each repository of the root.
    pub touched: Vec<bool>,
    /// The row with the keyboard; `None`: the title.
    pub focus: Option<usize>,
    /// The first row shown, when not all fit.
    pub top: usize,
    pub error: Option<String>,
    pub hover: Option<NewFeatureHit>,
    /// The folder it was opened from: the repository ticked first.
    pub from: PathBuf,
    /// The store's other projects, once the project picker opened.
    pub others: Vec<Other>,
    /// The rows are the project picker's, not the repositories.
    pub picking: bool,
    /// The repositories' branches, read as each is found or linked.
    bases: BTreeMap<RepoKey, RepoBranches>,
    /// The rows are this repository's branches, not the repositories.
    choosing: Option<Choosing>,
    /// What filters those branches.
    query: TextField,
    /// It picks pull requests to review, not repositories to change.
    pub review: Option<Reviewing>,
    /// Projects to link as soon as the store's others are listed: those
    /// the review it changes spans.
    link_first: Vec<String>,
    /// What it was opened to start a feature from, if anything.
    pub seed: Option<Seed>,
    /// The slug of the Starting page it was opened for (an issue's start),
    /// if any: sent, the start goes on there; cancelled, it ends.
    pub starting: Option<String>,
}

/// What the new feature dialog was opened with: an issue of the team's
/// tracker or a todo to start a feature from.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seed {
    /// Where it came from, said in the heading: `#12`, a todo.
    pub from: String,
    /// What it is for, given to Discover as its idea.
    pub idea: String,
    pub issue: Option<feature::IssueRef>,
    /// Its brief, written already: Discover approved with it at once.
    pub brief: Option<String>,
    /// The project run (`project_run`) and which of its proposals it is
    /// made from.
    pub run: Option<(u64, usize)>,
}

/// The new feature dialog picking pull requests to review together: one per
/// repository, the rest left out.
#[derive(Debug, Default)]
pub struct Reviewing {
    pulls: BTreeMap<RepoKey, RepoPulls>,
    /// The pull request it was opened for (host, slug, number): picked once
    /// its repository's list is in.
    wanted: Option<(String, String, u64)>,
    /// What picking did besides, said where the root is: the same branch
    /// picked in other repositories.
    note: Option<String>,
    /// The open review it changes the pull requests of: its slug and title.
    into: Option<(String, String)>,
    /// The agents a new review's AI review may start with (see
    /// `new_review_chips`), the one it will lit.
    reviewers: Vec<AgentChip>,
    /// The one it starts unless another is picked: no pick to save.
    default_reviewer: Option<String>,
}

/// `NewFeatureDialog::focus` on the Reviewer row: past the rows, however
/// many there come to be.
const REVIEWER: usize = usize::MAX;

/// What the review dialog knows of a repository's open pull requests.
#[derive(Debug, Default)]
struct RepoPulls {
    /// Once listed.
    list: Option<Result<Vec<feature::pr::OpenPull>, String>>,
    picked: Option<u64>,
    /// The user picked or cleared it: same-branch suggestions leave it be.
    chosen: bool,
    /// Its list was asked for.
    asked: bool,
    /// The one the review holds, as it has it, until listed.
    known: Option<feature::pr::OpenPull>,
}

impl RepoPulls {
    fn listed(&self) -> &[feature::pr::OpenPull] {
        match &self.list {
            Some(Ok(all)) => all,
            _ => &[],
        }
    }

    fn picked_pull(&self) -> Option<&feature::pr::OpenPull> {
        let n = self.picked?;
        (self.listed().iter().find(|p| p.number == n))
            .or(self.known.as_ref().filter(|p| p.number == n))
    }
}

/// The one pull request of `listed` on branch `head`, if only one is.
fn same_branch<'a>(
    listed: &'a [feature::pr::OpenPull],
    head: &str,
) -> Option<&'a feature::pr::OpenPull> {
    match listed
        .iter()
        .filter(|p| p.head_ref == head)
        .collect::<Vec<_>>()[..]
    {
        [one] => Some(one),
        _ => None,
    }
}

/// What a row of the new feature dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogRow {
    /// The home root's repository `i`.
    Home(usize),
    /// Repository `i` of linked project `k` of `others`.
    Linked(usize, usize),
    /// Project `k` of `others`, in the picker.
    Project(usize),
    /// Branch `i` of `branch_rows`, in the base branch list.
    Branch(usize),
}

/// What the new feature dialog asks gerdr to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogOutcome {
    Cancel,
    /// Create a feature with this title in the root found, holding these
    /// repositories, spanning these linked projects too.
    Create {
        title: String,
        root: Root,
        touched: Vec<String>,
        links: Vec<LinkSpec>,
    },
    /// Review these pull requests together, of the root found and these
    /// linked projects; titled so, or after the first if empty.
    Review {
        title: String,
        root: Root,
        links: Vec<LinkSpec>,
        picks: Vec<crate::features::pr::review::Pick>,
        /// The open review whose pull requests become these, by slug.
        into: Option<String>,
        /// The agent its AI review starts with, when not the one it would
        /// anyway.
        reviewer: Option<String>,
    },
}

/// The feature panel's state, while it is open.
#[derive(Debug, Default)]
pub struct FeaturePanel {
    pub project: String,
    pub slug: String,
    /// The feature tab's area with the keyboard.
    pub focus: TabArea,
    /// The stage whose page shows, if the user picked one; none shows
    /// the current stage.
    pub stage: Option<Stage>,
    /// The current stage when `stage` was picked: once the feature moves
    /// on (a tick, a send-back, code changed), the pick is dropped.
    pub picked_at: Option<Stage>,
    /// The repository with the keyboard while `focus` is `Repos`.
    pub repo: usize,
    /// The card with the keyboard while `focus` is `Findings`: a finding, a
    /// check or a criterion, in the page's order.
    pub finding: usize,
    /// The repository (`Repo::key`) a first Del was on: a second takes it
    /// out, any other key lets it go.
    pub armed: Option<String>,
    /// The card a note is being written on, and the note. It stays with the
    /// panel when another tab shows.
    pub note: Option<(CardNote, TextField)>,
    /// Notes Esc put away unsaved, by the card they were on: opening a note
    /// there again goes on with one (Esc never saves, nor throws a note away).
    pub drafts: Vec<(CardNote, TextField)>,
    /// The feature's code review on its Code review page, once that showed
    /// (see `feature_diff::inline_review`): where it stands stays with the
    /// panel.
    pub review: Option<Box<crate::git::worktrees::diff::WorktreeDiff>>,
    /// That page's review is up to date with what shows, read as it came to
    /// show: another diff or panel over it, or another page, and it isn't.
    pub review_shown: bool,
    /// Where that review goes, and the tab area and repositories' unfolding
    /// it was worked out with: the head over it grows as they unfold.
    pub review_rect: Option<chrome::Rect>,
    pub review_area: Option<(chrome::Rect, bool)>,
    /// On that page, the rail has the keys, not the review (Esc there).
    pub rail_keys: bool,
    /// The last press on the page's bar: when, where, and the button's
    /// label (see `bar_press_again`).
    pub bar_press: Option<(Instant, Point<f64, Logical>, String)>,
    /// Each column's scroll, indexed by `TabColumn` (logical pixels).
    pub scroll: [Scroll; 3],
    /// The page the Page column's scroll is for: the stage, and whether
    /// the keys list showed. Another page starts at its top.
    pub page_of: Option<(Stage, bool)>,
    /// Every key of the tab is listed in place of the page (F1).
    pub keys: bool,
    pub tab_hover: Option<FeatureTabHit>,
    /// Where the expanded repositories look (home first): the feature's
    /// project, which they offer the rest of, and those it already links,
    /// for what it holds or held of them. Read off the thread when it opens
    /// and on each expand.
    pub sources: Vec<RepoSource>,
    /// The repositories show as rows, with all they could be, over the page.
    pub expanded: bool,
    /// Where the keyboard goes back to when they collapse.
    pub collapse_to: TabArea,
    /// The earlier AI reviews showing their findings, by run.
    pub rounds_open: BTreeSet<u32>,
    /// The review cards the user opened (true) or folded: they stay so,
    /// selected or not. The rest show as their decision has them.
    pub(crate) cards_open: Vec<(CardId, bool)>,
    /// The fix round cards the user opened or folded, by round: a card shows
    /// open when it is the newest, unless it is here (see `fix_round_open`).
    pub fix_rounds_flipped: BTreeSet<u32>,
    /// What the user picked Code review's page to show; none, what goes by
    /// where the feature stands (`review_view_of`).
    pub review_view: Option<chrome::ReviewView>,
    /// The button Left and Right picked on the selected row (see
    /// `FeaturePanel::picked`).
    pub repo_pick: Option<usize>,
    /// Page search, while open.
    pub search: Option<crate::features::page_search::Search>,
    /// The text selected on the page with the pointer.
    pub pick: Option<chrome::TextPick>,
    /// What the selection on the page goes by (chars, or the words or
    /// lines a double or triple click took) and the span its press took,
    /// which it keeps whichever way it is dragged or Shift+clicked on.
    pub(crate) pick_by: Option<(
        crate::panes::scrollback::Grain,
        (chrome::TextSpot, chrome::TextSpot),
    )>,
}

/// What follows shipping, as the Ship page ticks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShipAfter {
    /// The worktrees and branches go.
    Remove,
}

/// A row of the Ship page the keyboard and pointer can reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShipRow {
    /// Repository `repo`'s choice of way, now `route`.
    Route { repo: String, route: Route },
    /// A tick box of repository `repo`.
    Step { repo: String, step: ShipStep },
    /// A tick box of what follows.
    After(ShipAfter),
}

impl ShipRow {
    /// What Space does on it, and a click on a tick box.
    fn outcome(&self) -> PanelOutcome {
        match self {
            Self::Route { repo, route } => PanelOutcome::ShipRoute(repo.clone(), route.next()),
            Self::Step { repo, step } => PanelOutcome::ShipTick(repo.clone(), *step),
            Self::After(after) => PanelOutcome::ShipAfter(*after),
        }
    }
}

/// What the feature panel asks gerdr to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelOutcome {
    /// Mark the current stage done.
    Tick,
    /// Ship it, after the Ship sheet: the current stage is Ship.
    Ship,
    /// Finish it with nothing shipped, after asking: the current stage is
    /// Ship, and no step is ticked.
    Finish,
    /// Send repository `.0` of the Ship page the way `.1` says.
    ShipRoute(String, Route),
    /// Flip a tick of repository `.0` on the Ship page.
    ShipTick(String, ShipStep),
    /// Flip a tick of what follows shipping.
    ShipAfter(ShipAfter),
    /// Start this agent stage's agent (fresh: even if one runs).
    StartAgent(Stage, bool),
    /// Add a repository to the project, which has none for Build yet.
    AddRepository,
    /// Tell the agent waiting on this stage to read its prompt.
    SendPrompt(Stage),
    /// Show this agent stage's agent.
    ShowAgent(Stage),
    /// Show the feature's own agent `n` (`Feature::own_agents`).
    ShowOwnAgent(u32),
    /// Show the agent taking on Ship's conflicts (`Shipping::resolving`).
    ShowResolvingAgent,
    /// Go back to the chat of this agent stage's agent, its tab closed.
    ResumeAgent(Stage),
    /// Show the stage's file in its tab: one already open as it stands, a
    /// new one as `DocMode::default_for` it.
    OpenDoc(Stage),
    /// Show Build's log at the line where its agent says why it is blocked.
    OpenBlocked,
    /// Approve `stage`'s file from its page, without opening its tab.
    ApproveDoc(Stage),
    /// Let this agent stage's agent go on after a milestone stop.
    Continue(Stage),
    /// Run Verify's checks (again).
    RunChecks,
    /// Run again those of Verify's checks that didn't pass.
    RunFailed,
    /// Run this one of Verify's checks again.
    RerunCheck(usize),
    /// Stop this one of Verify's checks.
    StopCheck(usize),
    /// Stop all of Verify's checks.
    StopChecks,
    /// Start the sandbox.
    StartSandbox,
    /// Open the sandbox's app: the first of its pages.
    OpenSandbox,
    /// Open this page of the sandbox's app, by its index in
    /// `SandboxRun::pages`.
    OpenSandboxPage(usize),
    /// Open the page of the sandbox's app after the one last opened.
    NextSandboxPage,
    /// Open the sandbox to the network, for a phone, asking; or close it.
    SandboxLan,
    /// Show the terminals of a sandbox on another machine.
    ShowSandbox,
    /// Open a shell inside the running sandbox, in a tab of its own.
    SandboxShell,
    /// Start the sandbox again on the same data.
    RestartSandbox,
    /// Start the sandbox again on a new copy of main's data, asking.
    ResetSandbox,
    /// Stop the sandbox, asking; at once while it starts.
    StopSandbox,
    /// Remove the stopped sandbox with its data, asking.
    RemoveSandbox,
    /// Have an agent of its own fix what failed the sandbox's Prepare step.
    FixSandbox,
    /// Show what the sandbox's failed Prepare step printed.
    SandboxLog,
    /// Show the terminal of this one of Verify's checks.
    ShowCheck(usize),
    /// Skip this check the feature borrows, or stop skipping it.
    SkipCheck {
        repo: String,
        command: String,
        skip: bool,
    },
    /// Set the feature's worktrees up (again): copy what they lack.
    SetUp,
    /// Show what the setup runs and printed.
    SetupLog,
    /// Show the diff at AI review's first finding to decide.
    Findings,
    /// Open AI review's findings as a page, in their own tab.
    FindingsDoc,
    /// Send AI review's findings to fix to the Build agent, through a plan.
    SendFixes,
    /// The same with no plan: nothing of the user's asks for one.
    MakeFindingFixes,
    /// Mark every undecided finding of its AI review to fix.
    FixAllFindings,
    /// Start a fix round on Verify's failures.
    PlanFixes,
    /// Open the fix plan under review.
    ReviewFixPlan,
    /// The user approved the fix plan: the agent makes the fixes.
    MakeFixes,
    /// The next fix group of a round whose agent is full goes to a fresh
    /// agent (`fresh`), or to the one there (`FixRound::asking`).
    FixGroup {
        fresh: bool,
    },
    /// The fixes of the last round, over, go once more, unticked
    /// (`Gerdr::resend_fixes`).
    ResendFixes,
    /// Verify's failures go to the Build agent with no plan.
    MakeVerifyFixes,
    /// Show round `n`'s fix plan, from Build's page: the latest in its tab,
    /// an earlier one only to read.
    OpenRoundPlan(u32),
    /// Show what the final plan changed in the plan, only to read.
    PlanChanges,
    /// Show what draft `k` of the stage's file changed from the one before.
    DraftChanges(Stage, u32),
    /// Show what round `n`'s fixes changed, in a diff only to read.
    RoundDiff(u32),
    /// Open fix round `n`'s card on its page, or fold it.
    FoldFixRound(u32),
    /// Tell the agent again to write the fix plan: it stopped without one.
    AskFixPlan,
    /// Drop the open fix plan, after asking.
    DropFixPlan,
    /// Open the project's settings where its commands for the page are.
    EditCommands(crate::projects::settings_panel::Place),
    /// Ask for the checks only this feature runs.
    OwnChecks,
    /// Decide this finding of AI review.
    DecideFinding(String, Decision),
    /// Ask why, then dismiss this finding.
    AskDismiss(String),
    /// Ask for this finding's fix and comment.
    EditFinding(String),
    /// Write or edit the user's comment on a finding, on its card.
    CommentFinding(String),
    /// Delete the user's comment on a finding.
    DeleteFindingComment(String),
    /// Delete this item of the user's own.
    DeleteOwnFinding(String),
    /// Ask for what this comment of the user's in the diff should say.
    EditDiffNote(Comment),
    /// Delete this comment of the user's in the diff.
    DeleteDiffNote(Comment),
    /// Show this comment of the user's in the diff.
    ShowDiffNote(Comment),
    /// Ask for a comment of the user's own, to go with the fixes.
    AddComment,
    /// Show this finding in the diff.
    ShowFinding(String),
    /// Say why a key did nothing to a finding.
    FindingRefused(&'static str),
    /// Show this earlier review's findings on its page, or fold them.
    FoldRound(u32),
    /// Show Code review's code, or the fixes it asked for.
    ReviewView(chrome::ReviewView),
    /// Review the feature's diff (Code review).
    CodeReview,
    /// Give the keyboard to Manual test's criteria.
    ManualTest,
    /// What a Manual test page's criteria ask.
    Manual(crate::features::stages::manual_test::Outcome),
    /// Open Manual test's criterion `.0` to its steps (true), or fold it.
    FoldCriterion(usize, bool),
    /// Show Manual test's criterion `.0`'s screenshot `.1` in the
    /// screenshot viewer (see `shot_viewer`).
    ShowShot(usize, usize),
    /// Ask to delete screenshot `.1` of criterion row `.0`.
    DeleteShot(usize, usize),
    /// Open review card `.0` (true), or fold it to its line.
    FoldCard(usize, bool),
    /// Open the criteria `.0` names (true), or fold them.
    FoldCriteria(crate::feature::manual::FoldScope, bool),
    /// Save the note or comment being written on its card.
    NoteSave,
    /// Drop the note or comment being written: the card stays as it was.
    NoteDiscard,
    /// Show Plan review's suggestions in the plan, to decide them there.
    ReviewInPlan,
    /// Do `.1` to Plan review's suggestion `.0`, from its card.
    OnSuggestion(String, ItemAct),
    /// Accept every open suggestion of Plan review's that can be.
    AcceptAllSuggestions,
    /// Send the notes on Plan review's suggestions to its reviewer.
    AskReviewer,
    /// The suggestions are decided: start the final plan, or with nothing
    /// accepted, go on with the plan as it is.
    WriteFinalPlan,
    /// Skip Plan review, asking first when something would be lost.
    SkipPlanReview,
    /// Back from the final plan to the decisions on the suggestions.
    ChangeDecisions,
    /// Show Verify's `evidence.md`.
    Evidence,
    /// Show Discover's decision log.
    Decisions,
    /// Show the tab of the agent researching this question (`ResearchRun`).
    ShowResearch(u32),
    /// Show the answer to this research question.
    OpenResearch(u32),
    /// Research this question again, with a fresh agent.
    RerunResearch(u32),
    /// Stop the agent researching this question: its tab closes, and the
    /// question shows as stopped (`Act::StopResearch`). A browser's: the
    /// desktop closes the tab itself.
    StopResearch(u32),
    /// Open this pull request's page.
    OpenPr(String),
    /// Open the repositories panel on the feature's worktree of this
    /// repository (by key), all its worktrees ticked.
    OpenRepos(String),
    /// A pull request's review: move its worktree to the head GitHub has
    /// now (see `pr_watch`).
    UpdatePrHead,
    /// A pull request's review whose pull request ended: finish it, after
    /// asking.
    FinishReview,
    /// A pull request's review: submit it to GitHub as this, after asking
    /// (see `pr_post`).
    SubmitReview(feature::pr_submit::Event),
    /// The user's own pull request's review: push its commits, after asking;
    /// only the pull request of this repository (`PullRef::repo`), when given.
    PushPr(Option<String>),
    /// Someone else's pull request's review: fix it here, after asking, or
    /// comment on it again (see `pr_post::toggle_fix_here`).
    FixHere,
    /// Add pull requests to the review, or leave some out (see
    /// `Gerdr::open_review_edit`).
    EditPulls,
    /// Ask an agent to write the feature's summary again.
    WriteSummary,
    /// Read Ship's check again now, fetching origin too.
    CheckShip,
    /// Undo step `.1` that shipping ran for repository `.0`, after asking.
    UndoShip(String, ShipStep),
    /// Undo what followed shipping: bring back its workspace's tabs, or its
    /// worktrees.
    UndoAfter(feature::AfterStep),
    /// Take repository `.0`'s base into its branch, `.1`, after asking.
    UpdateBase(String, feature::UpdateWay),
    /// Move repository `.0`'s base on to origin's, which its branch took
    /// in already: what its squash waits for.
    PullBase(String),
    /// Close the workspace of a feature that ended (see `close_left`).
    CloseShipped,
    /// Have an agent take on the conflicts of repository `.0` with its
    /// base: plan their resolution (`.1`), or resolve them.
    ResolveConflicts(String, bool),
    /// Have an agent take on the conflicts of every repository with its
    /// base at once: plan their resolution (`.0`), or resolve them.
    ResolveAllConflicts(bool),
    /// Merge their bases into every repository behind with no conflict,
    /// after asking once.
    UpdateAllBases,
    /// Open the plan of the conflicts' resolution. `.0` is the repository
    /// whose card shows the button: each taken on has its own.
    ReviewConflictPlan(String),
    /// Stop the conflicts an agent takes on, after asking; `.0` as for
    /// `ReviewConflictPlan`.
    StopResolving(String),
    /// Send the checks failing on GitHub on every pull request shipping
    /// opened to the Build agent at once, as a fix round: planned first
    /// (`.1`), or not. `.0` is the repository whose card shows the button.
    FixCi(String, bool),
    /// Run the failed GitHub Actions runs of repository `.0`'s pull request
    /// again on GitHub.
    RerunShipCi(String),
    /// Tick pushing the base of repository `.0`, merged here only, and ship
    /// that, after asking.
    PushBase(String),
    /// Have an agent fix why shipping last stopped (`Shipping::problem`):
    /// plan first (`.0`), or fix at once.
    FixShipProblem(bool),
    /// Open the feature's summary to edit; a pull request's review's text.
    EditSummary,
    /// Open the summary of a pull request's review's own repositories to
    /// edit: the body of their pull requests (ADR 0032).
    EditOwnSummary,
    /// Reopen this done stage, once it isn't locked (see
    /// `Gerdr::reopen_stage`).
    Untick(Stage),
    /// Show the stage the feature is at, from a done one's page.
    GoToCurrent,
    /// Start this current stage over, after asking (see
    /// `Gerdr::ask_start_over`).
    StartOver(Stage),
    /// A later stage can't be marked yet: this one comes first.
    NotYet(Stage),
    /// Run this agent stage with this agent, from its next start on.
    PickAgent(Stage, String),
    /// Open the picker of the stage's model.
    PickModel(Stage),
    /// Open the picker of the stage's effort.
    PickEffort(Stage),
    /// Run this agent stage's next agent on the next machine that is up.
    CycleMachine(Stage),
    /// Stop this stage's agent, on another machine.
    StopOnMachine(Stage),
    /// Make a feature another machine writes this machine's, with nothing else to
    /// do. Any other that changes it does that first.
    TakeOver,
    /// Hand a feature written here back to the machine it was taken over from:
    /// that machine's gerdr takes it (see `machine_handback`).
    HandBack,
    /// Install the skills its stages name into gerdr's folder of them, in a
    /// new terminal tab (see `skills::install_lines`).
    InstallSkills,
    /// Start the done feature's retro agent (see `retro::start_retro`).
    StartRetro,
    /// Review the retro its agent wrote (`DocFile::Retro`).
    ReviewRetro,
    /// Pick the next agent this agent stage's chips offer.
    CycleAgent(Stage),
    /// Build with a fresh agent per milestone, or one through them all.
    FreshMilestones(bool),
    /// Send fixes to a fresh Build agent each round, or to the one open.
    FreshFixes(bool),
    /// Make this repository one the feature changes.
    Touch(String),
    /// Take this repository (`Repo::key`) out of the feature.
    RemoveRepo(String),
    /// Make the feature hold this repository, on its branch: one it
    /// doesn't hold now, offered by `FeaturePanel::sources`.
    AddToFeature(String),
    /// Let agents read this repository's main checkout, as context.
    AddContext(String),
    /// Take this repository out of the feature, keeping it as context.
    MakeContext(String),
    /// Stop offering this repository to agents as context.
    DropContext(String),
    /// Open a tab in this folder: the feature's, or a repository's
    /// worktree.
    Open(PathBuf),
    CopyPath,
    /// Show what its AI work came to, in the stats panel.
    Stats,
    /// Abandon it, or once done remove its worktrees, after asking.
    Remove,
    New,
    /// Show the feature with this slug.
    Show(String),
}

impl PanelOutcome {
    /// Whether it acts on a feature's sandbox as it is: that goes on on the machine
    /// that started it, whichever writes the feature.
    pub fn acts_on_sandbox(&self) -> bool {
        matches!(
            self,
            Self::StopSandbox | Self::RestartSandbox | Self::ResetSandbox | Self::RemoveSandbox
        )
    }

    /// Whether it only shows something: all a feature another machine writes can
    /// do here without moving it here. Anything new counts as changing it until
    /// said otherwise.
    pub fn reads_only(&self) -> bool {
        matches!(
            self,
            Self::ShowAgent(_)
                | Self::CheckShip
                | Self::ShowOwnAgent(_)
                | Self::ShowResolvingAgent
                | Self::ShowCheck(_)
                | Self::OpenSandbox
                | Self::OpenSandboxPage(_)
                | Self::NextSandboxPage
                | Self::SandboxLan
                | Self::ShowSandbox
                | Self::SandboxShell
                | Self::OpenDoc(_)
                | Self::OpenBlocked
                | Self::ReviewFixPlan
                | Self::Evidence
                | Self::Decisions
                | Self::ShowResearch(_)
                | Self::OpenResearch(_)
                | Self::SetupLog
                | Self::SandboxLog
                | Self::Findings
                | Self::FindingsDoc
                | Self::ShowFinding(_)
                | Self::ShowDiffNote(_)
                | Self::ReviewInPlan
                | Self::OnSuggestion(_, ItemAct::Show | ItemAct::OpenCode)
                | Self::FoldRound(_)
                | Self::FoldFixRound(_)
                | Self::RoundDiff(_)
                | Self::PlanChanges
                | Self::DraftChanges(..)
                | Self::OpenRoundPlan(_)
                | Self::FoldCriterion(..)
                | Self::ShowShot(..)
                | Self::FoldCard(..)
                | Self::FoldCriteria(..)
                | Self::NoteDiscard
                | Self::ReviewView(_)
                | Self::CodeReview
                | Self::OpenPr(_)
                | Self::GoToCurrent
                | Self::CopyPath
                | Self::Stats
                | Self::Show(_)
        )
    }
}

/// A row of the feature panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelRow {
    Repo(usize),
    /// A repository row the feature doesn't hold: only its buttons act.
    Other,
    Stage(Stage),
}

/// A row of the feature tab's repositories, which `FeaturePanel::repo`
/// counts in. See `repo_entries`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoEntry {
    /// `Feature::repos` at this index.
    Held(usize),
    /// `Feature::context` at this index.
    Context(usize),
    /// `Feature::removed` at this index.
    Removed(usize),
    /// A repository of the feature's project it has nothing to do with
    /// yet: `repo` in the root of `FeaturePanel::sources[source]`.
    Offered { source: usize, repo: usize },
}

/// How `Gerdr::remove_feature` takes a feature's worktrees away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeatureRemoval {
    /// Mark the feature abandoned after.
    pub abandon: bool,
    /// Remove them with what they lose.
    pub force: bool,
}

/// How `Gerdr::remove_repos` takes repositories out of a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepoRemoval {
    /// Remove their worktrees and branches with what they lose.
    pub force: bool,
    /// Agents go on reading their main checkouts.
    pub to_context: bool,
}
