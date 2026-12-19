//! The desktop's side of the flow daemon: it reads features from it, saves
//! them through it, and hears the changes others make.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    io::{BufRead, BufReader, Write},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use calloop::channel;

use super::{Act, Display, Held, PROTOCOL, Reply, Request};
use crate::{
    projects::keeper::Kept,
    sys::ipc::Stream,
    ui::{menu::MenuAction, toast::Level},
};

/// How long a save waits for the daemon before saying it isn't running.
const PUT_TIME: Duration = Duration::from_millis(500);

/// How long reading a project waits: the daemon reads it from disk.
const LOAD_TIME: Duration = Duration::from_secs(30);

/// How long a command waits: it may open a pane.
const COMMAND_TIME: Duration = Duration::from_secs(5);

/// How long a daemon just started has to listen.
const START_TIME: Duration = Duration::from_secs(5);
/// How often a desktop looks for a daemon while none runs.
const REJOIN_EVERY: Duration = Duration::from_secs(3);

/// What the toast says when the daemon doesn't answer.
pub const NOT_RUNNING: &str = "Flow not running";

/// The source of the problem of project settings that aren't saved.
const SETTINGS_PROBLEM: &str = "project-settings";

/// The source of the problem of a project's settings file that couldn't be
/// read, by project id (`problems::report_at`).
pub(crate) const SETTINGS_READ_PROBLEM: &str = "project-settings-read";

/// What the toast says while a daemon restarted doesn't listen yet.
const STARTING: &str = "Starting the flow daemon\u{2026}";

/// The problems' source for a daemon not running.
const PROBLEM: &str = "flow daemon";

/// The problems' source for what keeps the daemon from other machines'.
const MACHINES: &str = "machine flow";
/// The problems the flow daemon tells of, by source (`Mirror::problems`).
const MIRRORED_PROBLEMS: [&str; 4] = [
    crate::features::pr::watch::PROBLEMS,
    "lease",
    crate::machines::work::VIEW_PROBLEMS,
    crate::features::stages::gerdr_sandbox::RUN_PROBLEMS,
];

/// Why a command to the flow wasn't done (`Gerdr::flow_try`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unsent {
    /// The flow answered no.
    Refused,
    /// It never got done: the daemon down, failing, or answering oddly.
    Failed,
}

/// A connection to the daemon, asked one thing at a time.
pub(crate) struct Conn {
    read: BufReader<Stream>,
    write: Stream,
}

impl Conn {
    /// Connect, and say whether the daemon is this gerdr's own (`Ok`), or
    /// why not: another protocol, another build.
    fn open(display: Option<&Display>) -> std::io::Result<(Self, Result<(), String>)> {
        Self::open_as(display, super::ClientKind::Desktop)
    }

    /// `open`, saying hello as a client of `kind`.
    pub(crate) fn open_as(
        display: Option<&Display>,
        kind: super::ClientKind,
    ) -> std::io::Result<(Self, Result<(), String>)> {
        let path = super::socket().ok_or_else(|| std::io::Error::other("no runtime folder"))?;
        let write = Stream::connect(&path)?;
        let read = BufReader::new(write.try_clone()?);
        let mut conn = Self { read, write };
        let hello = Request::Hello {
            protocol: PROTOCOL,
            display: display.cloned(),
            kind,
        };
        match conn.call(&hello, PUT_TIME)? {
            Reply::Hello { protocol, .. } if protocol != PROTOCOL => {
                Ok((conn, Err(format!("the daemon speaks protocol {protocol}"))))
            }
            Reply::Hello { build, .. } if build != super::build() => {
                Ok((conn, Err(format!("the daemon is another build ({build})"))))
            }
            Reply::Hello { .. } => Ok((conn, Ok(()))),
            other => Err(std::io::Error::other(format!("hello answered {other:?}"))),
        }
    }

    /// Connect to the daemon on `path` as another daemon does: what it
    /// says hello with.
    pub(crate) fn hello_at(path: &std::path::Path) -> std::io::Result<(Self, Reply)> {
        let write = Stream::connect(path)?;
        let read = BufReader::new(write.try_clone()?);
        let mut conn = Self { read, write };
        let hello = Request::Hello {
            protocol: PROTOCOL,
            display: None,
            kind: super::ClientKind::Desktop,
        };
        let reply = conn.call(&hello, PUT_TIME)?;
        Ok((conn, reply))
    }

    /// Its reading and writing sides, for a subscription read on a thread.
    pub(crate) fn into_parts(self) -> (BufReader<Stream>, Stream) {
        (self.read, self.write)
    }

    /// A connection on `stream`, as tests make one.
    #[cfg(test)]
    pub(crate) fn for_test(stream: Stream) -> Self {
        let read = BufReader::new(stream.try_clone().unwrap());
        Self {
            read,
            write: stream,
        }
    }

    pub(crate) fn call(&mut self, request: &Request, time: Duration) -> std::io::Result<Reply> {
        let line = serde_json::to_string(request).map_err(std::io::Error::other)?;
        self.write.set_write_timeout(Some(time))?;
        writeln!(self.write, "{line}")?;
        self.next(time)
    }

    /// The next line the daemon sends, waiting `time` for it.
    pub(crate) fn next(&mut self, time: Duration) -> std::io::Result<Reply> {
        self.read.get_ref().set_read_timeout(Some(time))?;
        let mut answer = String::new();
        if self.read.read_line(&mut answer)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        serde_json::from_str(&answer).map_err(std::io::Error::other)
    }
}

/// What the subscription's thread passes to the loop.
pub enum Push {
    Changed(Box<Held>),
    /// The feature is no longer written on this machine.
    Gone {
        project: String,
        slug: String,
    },
    /// What the flow did on its own.
    News {
        project: String,
        slug: String,
        text: String,
        level: super::Level,
    },
    /// What the flow asks of this desktop, running its project's flow.
    Said(Box<super::engine::Effect>),
    /// What the flow has under way now.
    Mirror(Box<crate::features::Mirror>),
    /// What a probe of a feature read.
    Probed {
        project: String,
        slug: String,
        probe: Box<crate::feature::ship::Probe>,
    },
    /// Project `project`'s settings, as changed by any client.
    Settings {
        project: String,
        settings: Box<crate::projects::settings::ProjectSettings>,
    },
    /// Project `project`'s settings file doesn't read, as `why` says.
    SettingsUnread {
        project: String,
        why: String,
    },
    /// Where project `project`'s home setup stands.
    HomeSetup {
        project: String,
        standing: Box<crate::projects::home_setup::Standing>,
    },
    /// Project `.0`'s file was saved or removed, by any client.
    Project(String),
    /// Project `project`'s GitHub state, whole (ADR 0033).
    Github {
        project: String,
        version: super::Version,
        state: Box<crate::github::state::GithubState>,
    },
    /// The daemon went away from subscription `.0`.
    Lost(u64),
}

/// Have the daemon save or remove a project's file, as `request` asks: what
/// it answered, or why it couldn't be asked. On a connection of its own, as
/// what holds the projects (`projects::Store`) has no `Client`.
pub(crate) fn keep(request: &Request) -> Result<Result<Kept, String>, String> {
    static CONN: Mutex<Option<Conn>> = Mutex::new(None);
    let mut held = CONN.lock().unwrap_or_else(PoisonError::into_inner);
    // A daemon started again since ended that one: then on a new one.
    let first = held.take().and_then(|mut conn| {
        let reply = conn.call(request, PUT_TIME);
        let gone = (reply.as_ref()).is_err_and(|err| {
            use std::io::ErrorKind::{TimedOut, WouldBlock};
            !matches!(err.kind(), TimedOut | WouldBlock)
        });
        (!gone).then_some((conn, reply))
    });
    let (conn, reply) = match first {
        Some(asked) => asked,
        None => {
            let (mut conn, ours) = Conn::open(None).map_err(|e| e.to_string())?;
            ours?;
            let reply = conn.call(request, PUT_TIME);
            (conn, reply)
        }
    };
    let reply = reply.map_err(|e| e.to_string())?;
    *held = Some(conn);
    match reply {
        Reply::Kept { kept } => Ok(Ok(kept)),
        Reply::Error { why } => Ok(Err(why)),
        other => Ok(Err(unexpected(&other))),
    }
}

/// Have the daemon stop project `project`'s run commands, and wait up to
/// `wait` for them to end: on a connection of its own, for a thread that
/// stops the project. Why not, if it couldn't be asked.
pub(crate) fn stop_runs(project: &str, wait: Duration) -> Result<(), String> {
    use crate::projects::run_commands::{Ask, CommandState, RunStanding};
    let (mut conn, ours) = Conn::open(None).map_err(|e| e.to_string())?;
    ours?;
    let mut ask = |ask| {
        let request = Request::RunCommands {
            project: project.to_owned(),
            ask,
        };
        let reply = conn.call(&request, COMMAND_TIME).map_err(|e| e.to_string());
        super::outcome::Outcome::of(reply).value()
    };
    ask(Ask::Stop { only: None })?;
    let deadline = std::time::Instant::now() + wait;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        let standing: RunStanding =
            serde_json::from_value(ask(Ask::Standing)?).map_err(|e| e.to_string())?;
        if !standing.commands.iter().any(CommandState::up) && standing.doing.is_none() {
            return Ok(());
        }
    }
    Ok(())
}

/// The desktop's link to the daemon.
#[derive(Default)]
pub struct Client {
    conn: Option<Conn>,
    /// The subscription's writing side, to change its projects.
    sub: Option<Stream>,
    /// Which subscription is the live one: a lost older one says nothing.
    sub_gen: u64,
    /// The toast for a daemon not running was shown, and nothing was saved since.
    told: bool,
    /// This desktop's display, told the daemon with each hello.
    display: Option<Display>,
    /// A daemon was started, and isn't listening yet.
    starting: bool,
    /// While it isn't running, it is looked for (`flow_rejoin`).
    rejoining: bool,
    /// The projects this desktop shows (`flow_showing`), and whether the
    /// subscription was told them.
    showing: Vec<String>,
    showing_told: bool,
}

impl Client {
    /// Connect, starting a daemon when none runs or the one running isn't
    /// this gerdr's own (`Conn::open`).
    fn start(&mut self) -> Result<(), String> {
        if self.conn.is_some() || self.connect_or_spawn()? {
            return Ok(());
        }
        self.conn = Some(started(self.display.as_ref(), super::ClientKind::Desktop)?);
        Ok(())
    }

    /// Connect if this gerdr's own daemon runs; else tell one of another
    /// build to quit, and start ours: `false` then, as it isn't listening
    /// yet (`started`).
    fn connect_or_spawn(&mut self) -> Result<bool, String> {
        match Conn::open(self.display.as_ref()) {
            Ok((conn, Ok(()))) => {
                self.conn = Some(conn);
                return Ok(true);
            }
            Ok((mut old, Err(why))) => {
                tracing::info!("flow: {why}, starting ours");
                let _ = old.call(&Request::Quit, PUT_TIME);
            }
            Err(err) => tracing::info!("flow: no daemon ({err}), starting one"),
        }
        spawn()?;
        Ok(false)
    }

    fn call(&mut self, request: &Request, time: Duration) -> Result<Reply, String> {
        if self.conn.is_none() {
            // Not started again here: a save waits for no new daemon.
            let (conn, ours) = Conn::open(self.display.as_ref()).map_err(|e| e.to_string())?;
            ours?;
            self.conn = Some(conn);
        }
        let conn = self.conn.as_mut().ok_or("no connection")?;
        conn.call(request, time).map_err(|err| {
            self.conn = None;
            err.to_string()
        })
    }

    /// Forget the daemon: the next call connects again.
    fn drop_links(&mut self) {
        self.conn = None;
        if let Some(sub) = self.sub.take() {
            let _ = sub.shutdown(std::net::Shutdown::Both);
        }
        self.sub_gen += 1;
    }
}

/// What the user is told of an answer that isn't one of the request's;
/// the answer itself goes to the log.
fn unexpected(reply: &Reply) -> String {
    tracing::warn!("flow: unexpected answer: {reply:?}");
    "the flow daemon answered something unexpected".into()
}

fn toast_level(level: super::Level) -> Level {
    match level {
        super::Level::Success => Level::Success,
        super::Level::Notice => Level::Info,
        super::Level::Warning => Level::Warning,
        super::Level::Error => Level::Error,
    }
}

/// Connect to a daemon just started, once it listens, as a client of `kind`.
pub(crate) fn started(display: Option<&Display>, kind: super::ClientKind) -> Result<Conn, String> {
    let until = Instant::now() + START_TIME;
    loop {
        let why = match Conn::open_as(display, kind) {
            Ok((conn, Ok(()))) => return Ok(conn),
            // The old one may not have gone yet.
            Ok((_, Err(why))) => why,
            Err(err) => err.to_string(),
        };
        if Instant::now() >= until {
            return Err(why);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Start a daemon, on its own: it outlives this gerdr.
pub(crate) fn spawn() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = super::log_path().ok_or("no runtime folder")?;
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let mut command = std::process::Command::new(exe);
    command
        .arg(super::COMMAND)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(log);
    crate::sys::process::detach(&mut command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    // Reaped when it ends, while this gerdr runs.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Show here what the daemon found reading project `project`: the feature
/// files it couldn't load, and how many records it moved the history of.
fn told(project: &str, problems: Vec<(String, String)>, moved: usize) {
    let source = crate::feature::store::FILE_PROBLEMS;
    crate::problems::clear_under(source, &super::files_under(None, project));
    for (at, text) in problems {
        crate::problems::report_at(source, &at, text);
    }
    crate::feature::store::add_moved(moved);
}

/// A connection of its own doing git work for this client (ADR 0026):
/// `Request::Git` is written on what this answers; what the work comes to
/// is handed to `tell`, and once the daemon is gone, `lost`.
pub(crate) fn git_link(
    tell: crate::git::work::Tell,
    lost: impl FnOnce() + Send + 'static,
) -> Result<Stream, String> {
    let (conn, ours) = Conn::open(None).map_err(|e| e.to_string())?;
    ours?;
    let Conn { mut read, write } = conn;
    read.get_ref()
        .set_read_timeout(None)
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("git work".into())
        .spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                match read.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => match serde_json::from_str::<Reply>(&line) {
                        Ok(Reply::Git { event }) => tell(*event),
                        Ok(other) => tracing::warn!("git link: unexpected {other:?}"),
                        Err(err) => tracing::warn!("git link: unread: {err}"),
                    },
                }
            }
            lost();
        })
        .map_err(|e| e.to_string())?;
    Ok(write)
}

/// Ask `work` of the daemon on a link `git_link` made.
pub(crate) fn git_ask(link: &mut Stream, work: &crate::git::work::Work) -> std::io::Result<()> {
    /// `Request::Git`, borrowing its work.
    #[derive(serde::Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Ask<'a> {
        Git { work: &'a crate::git::work::Work },
    }
    let line = serde_json::to_string(&Ask::Git { work }).map_err(std::io::Error::other)?;
    writeln!(link, "{line}")
}

/// Hear the changes of `projects` on a connection of its own, passed to the
/// loop by `tx`.
fn subscribe(
    projects: Vec<String>,
    round: u64,
    tx: channel::Sender<Push>,
) -> Result<Stream, String> {
    let (mut conn, ours) = Conn::open(None).map_err(|e| e.to_string())?;
    ours?;
    match conn.call(&Request::Subscribe { projects }, PUT_TIME) {
        Ok(Reply::Subscribed) => {}
        Ok(other) => return Err(format!("subscribe answered {other:?}")),
        Err(err) => return Err(err.to_string()),
    }
    let Conn { mut read, write } = conn;
    read.get_ref()
        .set_read_timeout(None)
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("flow changes".into())
        .spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                match read.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => match serde_json::from_str::<Reply>(&line) {
                        Ok(Reply::Changed { held }) => {
                            if tx.send(Push::Changed(held)).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Gone { project, slug }) => {
                            if tx.send(Push::Gone { project, slug }).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::News {
                            project,
                            slug,
                            text,
                            level,
                        }) => {
                            let news = Push::News {
                                project,
                                slug,
                                text,
                                level,
                            };
                            if tx.send(news).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Said { effect, .. }) => {
                            if tx.send(Push::Said(effect)).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Mirror { mirror }) => {
                            if tx.send(Push::Mirror(mirror)).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Probed {
                            project,
                            slug,
                            probe,
                        }) => {
                            if tx
                                .send(Push::Probed {
                                    project,
                                    slug,
                                    probe,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        Ok(Reply::Settings {
                            project, settings, ..
                        }) => {
                            if tx.send(Push::Settings { project, settings }).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::SettingsUnread { project, why }) => {
                            if tx.send(Push::SettingsUnread { project, why }).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::HomeSetup { project, standing }) => {
                            if tx.send(Push::HomeSetup { project, standing }).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Project { project }) => {
                            if tx.send(Push::Project(project)).is_err() {
                                return;
                            }
                        }
                        Ok(Reply::Github {
                            project,
                            version,
                            state,
                        }) => {
                            let github = Push::Github {
                                project,
                                version,
                                state,
                            };
                            if tx.send(github).is_err() {
                                return;
                            }
                        }
                        Ok(_) => {}
                        Err(err) => tracing::warn!("flow: a change unread: {err}"),
                    },
                }
            }
            let _ = tx.send(Push::Lost(round));
        })
        .map_err(|e| e.to_string())?;
    Ok(write)
}

/// What a flow button does on this desktop: the menu action its own
/// toasts have for it, which does what the desktop does first (saving the
/// open review, asking before stopping an agent). None for one no toast
/// here has.
fn menu_action(button: super::button::Button) -> Option<MenuAction> {
    use super::button::{Button, Target};
    Some(match button {
        Button::Act { project, slug, act } => match act {
            Act::FindingsGo { unplanned: false } => MenuAction::PlanFixes(project, slug),
            Act::FindingsGo { unplanned: true } => MenuAction::MakeFindingFixes(project, slug),
            Act::WriteFinalPlan => MenuAction::WriteFinalPlan(project, slug),
            Act::RerunFailedChecks => MenuAction::RunFailedChecks { project, slug },
            Act::UpdatePrHead => MenuAction::UpdatePrHead(project, slug),
            Act::Reopen { stage } => MenuAction::ReopenStage(project, slug, stage),
            Act::Record {
                change: crate::features::record_change::RecordChange::SetBase { repo, to },
            } => MenuAction::SetFeatureBase {
                project,
                slug,
                repo,
                to,
                undoing: false,
            },
            // As the press plan's Undo does.
            act => MenuAction::FlowAct {
                project,
                slug,
                act: Box::new(act),
            },
        },
        Button::Open(Target::Doc {
            project,
            slug,
            file,
        }) => MenuAction::ReviewDoc(project, slug, file),
        Button::Open(Target::SetupLog { project, slug }) => MenuAction::SetupLog(project, slug),
        Button::Open(Target::SandboxLog { project, slug }) => MenuAction::SandboxLog(project, slug),
        Button::Open(Target::Feature { project, slug }) => MenuAction::OpenFeature(project, slug),
        Button::Open(Target::Checks { project, slug }) => MenuAction::EditCommands {
            project,
            slug: Some(slug),
            to: {
                use crate::projects::settings_panel::{List, Place};
                Place::Lines(List::Checks)
            },
        },
        Button::PauseAgents => MenuAction::ToggleAgentsPaused,
        Button::FixAgent { .. } => {
            tracing::warn!("flow: picking the fix agent is an ask's, not a toast's");
            return None;
        }
    })
}

/// What a flow ask's button does on this desktop: none but the fix
/// agent's picks are asked.
fn ask_then(button: super::button::Button) -> Option<crate::ui::confirm::Then> {
    match button {
        super::button::Button::FixAgent {
            project,
            slug,
            fresh,
            again,
        } => Some(crate::ui::confirm::Then::FixAgent {
            project,
            slug,
            fresh,
            again,
        }),
        super::button::Button::Act {
            project,
            slug,
            act:
                super::Act::FixesGo {
                    go,
                    fresh: Some(fresh),
                },
        } => Some(crate::ui::confirm::Then::FixesGo {
            project,
            slug,
            go,
            fresh,
        }),
        other => {
            tracing::warn!("flow: asking {other:?} isn't done here");
            None
        }
    }
}

/// shortcut: a flow ask's label is leaked, a few bytes an ask; make the
/// confirm dialog's labels `String` if asks ever come often.
fn leak(label: String) -> &'static str {
    Box::leak(label.into_boxed_str())
}
