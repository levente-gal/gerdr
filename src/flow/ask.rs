//! One typed ask per request the flow daemon answers (ADR 0038): each kind
//! of request is a type that says what it answers, and reads that answer
//! out of the daemon's reply once, for every client: the desktop, the web
//! server, and another machine's daemon.

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Held, Level, Reply, Request};
use crate::{
    feature::{lease::LeaseAsk, view::Live},
    features::stages::code_review_flow::DiffPage,
    git::repos::review::{self, Review as ReviewNow},
    phone::flow_link::PaneChat,
    projects::{
        home_setup,
        keeper::{Kept, Save},
        run_commands,
        settings::ProjectSettings,
    },
};

/// Why a request asked of the flow daemon didn't come to its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failed {
    /// The daemon didn't answer: not running, gone, or too slow.
    Down(String),
    /// The flow answered no, for this reason.
    Refused { why: String, level: Level },
    /// The daemon failed it, or answered what doesn't read as its answer.
    NotDone(String),
}

impl Failed {
    /// Why, as the user is told it.
    pub(crate) fn why(&self) -> &str {
        match self {
            Self::Down(why) | Self::Refused { why, .. } | Self::NotDone(why) => why,
        }
    }
}

impl From<Failed> for String {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Down(why) | Failed::Refused { why, .. } | Failed::NotDone(why) => why,
        }
    }
}

/// A kind of request the flow daemon answers, and what it answers.
pub(crate) trait Asked: Into<Request> {
    /// What the daemon answers it.
    type Answer;
    /// Whether a web client may ask it (ADR 0018): every kind says so.
    const FROM_WEB: bool;
    /// What `reply` answers it, or why it didn't come to that.
    fn answer(reply: Reply) -> Result<Self::Answer, Failed>;
}

/// Ask `asked` by `call`, a client's way of sending a request and reading
/// the reply (`Err`: the daemon didn't answer): its answer, or why not.
pub(crate) fn ask<A: Asked>(
    asked: A,
    call: impl FnOnce(&Request) -> Result<Reply, String>,
) -> Result<A::Answer, Failed> {
    let reply = call(&asked.into()).map_err(Failed::Down)?;
    A::answer(reply)
}

/// What a reply that isn't the answer comes to: refused, failed, or one
/// no request is answered with.
fn not_answered(reply: Reply) -> Failed {
    match reply {
        Reply::Refused { why, level } => Failed::Refused { why, level },
        Reply::Error { why } => Failed::NotDone(why),
        other => {
            tracing::warn!("flow: unexpected answer: {other:?}");
            Failed::NotDone("The flow daemon answered something unexpected".into())
        }
    }
}

/// The answer of a kind the daemon answers with `Reply::Done`, read as `T`.
fn done<T: DeserializeOwned>(reply: Reply) -> Result<T, Failed> {
    let Reply::Done { value, .. } = reply else {
        return Err(not_answered(reply));
    };
    serde_json::from_value(value).map_err(|err| {
        tracing::error!("flow: an answer doesn't read: {err}");
        Failed::NotDone(format!("gerdr couldn't read what the flow daemon answered: {err}"))
    })
}

/// Read project `project`'s features from disk again (`Request::Load`).
pub(crate) struct Load {
    pub project: String,
}

/// A project's features as the daemon read them, with the feature files it
/// couldn't load, and how many records it moved the history of.
#[derive(Debug)]
pub(crate) struct Loaded {
    pub features: Vec<Held>,
    pub problems: Vec<(String, String)>,
    pub moved: usize,
}

impl From<Load> for Request {
    fn from(Load { project }: Load) -> Self {
        Request::Load { project }
    }
}

impl Asked for Load {
    type Answer = Loaded;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<Loaded, Failed> {
        match reply {
            Reply::Loaded {
                features,
                problems,
                moved,
            } => Ok(Loaded {
                features,
                problems,
                moved,
            }),
            other => Err(not_answered(other)),
        }
    }
}

/// Feature `slug`'s diff as the daemon reads it now; of `repo`'s `file`,
/// its hunks too (`Request::DiffOf`).
pub(crate) struct DiffOf {
    pub project: String,
    pub slug: String,
    pub repo: Option<String>,
    pub file: Option<String>,
}

impl From<DiffOf> for Request {
    fn from(DiffOf { project, slug, repo, file }: DiffOf) -> Self {
        Request::DiffOf {
            project,
            slug,
            repo,
            file,
        }
    }
}

impl Asked for DiffOf {
    type Answer = DiffPage;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<DiffPage, Failed> {
        match reply {
            Reply::Diff { diff } => Ok(*diff),
            other => Err(not_answered(other)),
        }
    }
}

/// What agent pane `pane` of `project` says for its chat (`Request::Chat`).
pub(crate) struct ChatOf {
    pub project: String,
    pub pane: String,
}

impl From<ChatOf> for Request {
    fn from(ChatOf { project, pane }: ChatOf) -> Self {
        Request::Chat { project, pane }
    }
}

impl Asked for ChatOf {
    type Answer = PaneChat;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<PaneChat, Failed> {
        match reply {
            Reply::Chat { chat } => serde_json::from_value(chat)
                .map_err(|why| Failed::NotDone(format!("The flow daemon's chat: {why}"))),
            other => Err(not_answered(other)),
        }
    }
}

/// How the panes of project `project`'s features stand, unless they are
/// as they were at stamp `known` (`Request::View`). A desktop's or another
/// daemon's.
pub(crate) struct View {
    pub project: String,
    pub known: u64,
}

/// How they stand: their stamp, and none when they are as at `known`.
#[derive(Debug)]
pub(crate) struct ViewNow {
    pub stamp: u64,
    pub live: Option<Box<Live>>,
}

impl From<View> for Request {
    fn from(View { project, known }: View) -> Self {
        Request::View { project, known }
    }
}

impl Asked for View {
    type Answer = ViewNow;
    const FROM_WEB: bool = false;
    fn answer(reply: Reply) -> Result<ViewNow, Failed> {
        match reply {
            Reply::View { stamp, live } => Ok(ViewNow { stamp, live }),
            other => Err(not_answered(other)),
        }
    }
}

/// Ask `ask` of the lease of feature `slug` of `project`, written by the
/// daemon asked (`Request::Lease`): why it refused, if it did. Another
/// daemon's.
pub(crate) struct Lease {
    pub project: String,
    pub slug: String,
    pub ask: LeaseAsk,
}

impl From<Lease> for Request {
    fn from(Lease { project, slug, ask }: Lease) -> Self {
        Request::Lease { project, slug, ask }
    }
}

impl Asked for Lease {
    type Answer = Option<String>;
    const FROM_WEB: bool = false;
    fn answer(reply: Reply) -> Result<Option<String>, Failed> {
        match reply {
            Reply::Leased { refused } => Ok(refused),
            other => Err(not_answered(other)),
        }
    }
}

/// Project `project`'s settings as the daemon holds them
/// (`Request::Settings`).
pub(crate) struct SettingsOf {
    pub project: String,
}

/// A project's settings, and their stamp.
#[derive(Debug)]
pub(crate) struct Stamped {
    pub settings: ProjectSettings,
    pub stamp: String,
}

impl From<SettingsOf> for Request {
    fn from(SettingsOf { project }: SettingsOf) -> Self {
        Request::Settings { project }
    }
}

impl Asked for SettingsOf {
    type Answer = Stamped;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<Stamped, Failed> {
        match reply {
            Reply::Settings {
                settings, stamp, ..
            } => Ok(Stamped {
                settings: *settings,
                stamp,
            }),
            other => Err(not_answered(other)),
        }
    }
}

/// Make project `project`'s settings `settings`, changed from those of
/// stamp `base` (`Request::SetSettings`).
pub(crate) struct SetSettings {
    pub project: String,
    pub settings: ProjectSettings,
    pub base: Option<String>,
}

/// What came of settings sent.
#[derive(Debug)]
pub(crate) enum SettingsSet {
    /// Saved.
    Saved,
    /// Not saved: they changed since `base`, to these.
    Newer { settings: Box<ProjectSettings> },
}

impl From<SetSettings> for Request {
    fn from(SetSettings { project, settings, base }: SetSettings) -> Self {
        Request::SetSettings {
            project,
            settings: Box::new(settings),
            base,
        }
    }
}

impl Asked for SetSettings {
    type Answer = SettingsSet;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<SettingsSet, Failed> {
        match reply {
            Reply::SettingsSaved { .. } => Ok(SettingsSet::Saved),
            Reply::Settings { settings, .. } => Ok(SettingsSet::Newer { settings }),
            other => Err(not_answered(other)),
        }
    }
}

/// Ask `ask` of project `project`'s home setup (`Request::HomeSetup`):
/// where it stands comes later, told.
pub(crate) struct HomeSetup {
    pub project: String,
    pub ask: home_setup::Ask,
}

impl HomeSetup {
    /// Whether a web client may ask `ask`: what a home setup page offers.
    pub(crate) fn from_web(ask: &home_setup::Ask) -> bool {
        use home_setup::Ask;
        matches!(
            ask,
            Ask::Look { .. } | Ask::Start { .. } | Ask::Continue { .. } | Ask::Copy { .. } | Ask::Dismiss
        )
    }
}

impl From<HomeSetup> for Request {
    fn from(HomeSetup { project, ask }: HomeSetup) -> Self {
        Request::HomeSetup { project, ask }
    }
}

impl Asked for HomeSetup {
    type Answer = ();
    // Only what `from_web` lets through.
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<(), Failed> {
        done(reply)
    }
}

/// Start an agent drafting the files of project `project`'s home, set up:
/// `agent` is the command of one installed (`Request::HomeDraft`). Its pane.
pub(crate) struct HomeDraft {
    pub project: String,
    pub agent: String,
}

impl From<HomeDraft> for Request {
    fn from(HomeDraft { project, agent }: HomeDraft) -> Self {
        Request::HomeDraft { project, agent }
    }
}

impl Asked for HomeDraft {
    type Answer = String;
    const FROM_WEB: bool = false;
    fn answer(reply: Reply) -> Result<String, Failed> {
        done(reply)
    }
}

/// Do `ask` of project `project`'s run commands (ADR 0025,
/// `Request::RunCommands`).
pub(crate) struct RunCommands {
    pub project: String,
    pub ask: run_commands::Ask,
}

impl From<RunCommands> for Request {
    fn from(RunCommands { project, ask }: RunCommands) -> Self {
        Request::RunCommands { project, ask }
    }
}

impl Asked for RunCommands {
    type Answer = ();
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<(), Failed> {
        done(reply)
    }
}

/// How project `project`'s run commands stand (`Request::RunStanding`).
pub(crate) struct RunStanding {
    pub project: String,
}

impl From<RunStanding> for Request {
    fn from(RunStanding { project }: RunStanding) -> Self {
        Request::RunStanding { project }
    }
}

impl Asked for RunStanding {
    type Answer = run_commands::RunStanding;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<run_commands::RunStanding, Failed> {
        done(reply)
    }
}

/// How command `only` of project `project` stands, with the end of its
/// console's output (`Request::RunConsole`).
pub(crate) struct RunConsole {
    pub project: String,
    pub only: String,
}

impl From<RunConsole> for Request {
    fn from(RunConsole { project, only }: RunConsole) -> Self {
        Request::RunConsole { project, only }
    }
}

impl Asked for RunConsole {
    type Answer = run_commands::RunConsole;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<run_commands::RunConsole, Failed> {
        done(reply)
    }
}

/// Save a project's file (`Request::SaveProject`).
pub(crate) struct SaveProject {
    pub save: Save,
}

impl From<SaveProject> for Request {
    fn from(SaveProject { save }: SaveProject) -> Self {
        Request::SaveProject { save }
    }
}

impl Asked for SaveProject {
    type Answer = Kept;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<Kept, Failed> {
        kept(reply)
    }
}

/// Forget project `project`, as seen at `seen` (`Request::ForgetProject`).
pub(crate) struct ForgetProject {
    pub project: String,
    pub seen: Option<u64>,
}

impl From<ForgetProject> for Request {
    fn from(ForgetProject { project, seen }: ForgetProject) -> Self {
        Request::ForgetProject { project, seen }
    }
}

impl Asked for ForgetProject {
    type Answer = Kept;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<Kept, Failed> {
        kept(reply)
    }
}

fn kept(reply: Reply) -> Result<Kept, Failed> {
    match reply {
        Reply::Kept { kept } => Ok(kept),
        other => Err(not_answered(other)),
    }
}

/// Ask `ask` of gerdr's live hooks (`Request::LiveHooks`): how they stand
/// after it.
pub(crate) struct LiveHooks {
    pub ask: crate::agents::integrations::live_hooks::Ask,
}

/// How gerdr's live hooks stand: whether to ask (they are wanted and a
/// file would change), the files they'd go in, the files gerdr's old ones
/// would come out of, and the files the daemon changed, by which it did.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HooksLook {
    pub ask: bool,
    pub missing: Vec<String>,
    pub leaving: Vec<String>,
    pub added: Vec<String>,
    pub took_out: Vec<String>,
}

impl From<LiveHooks> for Request {
    fn from(LiveHooks { ask }: LiveHooks) -> Self {
        Request::LiveHooks { ask }
    }
}

impl Asked for LiveHooks {
    type Answer = HooksLook;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<HooksLook, Failed> {
        done(reply)
    }
}

/// Do `ask` of the review files the daemon keeps (ADR 0026,
/// `Request::Review`): the review as it is now.
pub(crate) struct Review {
    pub ask: review::Ask,
}

impl From<Review> for Request {
    fn from(Review { ask }: Review) -> Self {
        Request::Review { ask }
    }
}

impl Asked for Review {
    type Answer = ReviewNow;
    const FROM_WEB: bool = true;
    fn answer(reply: Reply) -> Result<ReviewNow, Failed> {
        done(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answered(value: serde_json::Value) -> Reply {
        Reply::Done {
            value,
            said: Vec::new(),
            changed: Vec::new(),
        }
    }

    #[test]
    fn a_reply_comes_to_its_answer_or_why_not() {
        let stamp = ask(RunStanding { project: "p".into() }, |request| {
            assert!(matches!(request, Request::RunStanding { project } if project == "p"));
            Ok(answered(json!(run_commands::RunStanding::default())))
        });
        assert_eq!(stamp, Ok(run_commands::RunStanding::default()));
        let down = ask(RunCommands { project: "p".into(), ask: run_commands::Ask::StopProject }, |_| {
            Err("gone".into())
        });
        assert_eq!(down, Err(Failed::Down("gone".into())));
        let refused = ask(RunCommands { project: "p".into(), ask: run_commands::Ask::StopProject }, |_| {
            Ok(Reply::Refused { why: "no".into(), level: Level::Warning })
        });
        assert_eq!(refused, Err(Failed::Refused { why: "no".into(), level: Level::Warning }));
        let failed = ask(Load { project: "p".into() }, |_| Ok(Reply::Error { why: "broke".into() }));
        assert!(matches!(failed, Err(Failed::NotDone(why)) if why == "broke"));
        let odd = ask(Load { project: "p".into() }, |_| Ok(Reply::Subscribed));
        assert!(matches!(odd, Err(Failed::NotDone(_))));
        // An answer that isn't its type is never a default.
        let unread = ask(HomeDraft { project: "p".into(), agent: "claude".into() }, |_| {
            Ok(answered(json!(true)))
        });
        assert!(matches!(unread, Err(Failed::NotDone(why)) if why.starts_with("gerdr couldn't read")));
        assert_eq!(String::from(Failed::Down("gone".into())), "gone");
    }
}
