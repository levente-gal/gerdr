//! The desktop's side of the flow daemon: it reads features from it, saves
//! them through it, and hears the changes others make.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    time::{Duration, Instant},
};

use smithay::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
};

use super::{Act, Display, Held, PROTOCOL, Reply, Request, Version};
use crate::{Gerdr, feature::Feature, sys::ipc::Stream, ui::menu::MenuAction, ui::toast::Level};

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
    /// Where project `project`'s home setup stands.
    HomeSetup {
        project: String,
        standing: Box<crate::projects::home_setup::Standing>,
    },
    /// The daemon went away from subscription `.0`.
    Lost(u64),
}

/// The desktop's link to the daemon.
#[derive(Default)]
pub struct Client {
    conn: Option<Conn>,
    /// The subscription's writing side, to change its projects.
    sub: Option<Stream>,
    /// Which subscription is the live one: a lost older one says nothing.
    sub_gen: u64,
    /// The version each feature here was read or saved at.
    versions: HashMap<(String, String), Version>,
    /// The toast for a daemon not running was shown, and nothing was saved since.
    told: bool,
    /// This desktop's display, told the daemon with each hello.
    display: Option<Display>,
    /// A daemon was started, and isn't listening yet.
    starting: bool,
    /// While it isn't running, it is looked for (`flow_rejoin`).
    rejoining: bool,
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
                        Ok(Reply::Said { effect }) => {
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
                        Ok(Reply::HomeSetup { project, standing }) => {
                            if tx.send(Push::HomeSetup { project, standing }).is_err() {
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

impl Gerdr {
    /// Connect to the flow daemon, starting it when none runs. Failing, the
    /// user is told, with a way to try again.
    pub(crate) fn flow_start(&mut self) -> bool {
        self.flow.display = Some(self.flow_display());
        match self.flow.start() {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("flow: {err}");
                self.flow_down();
                false
            }
        }
    }

    /// Project `project`'s features, read from disk again by the daemon.
    pub(crate) fn flow_load(&mut self, project: &str) -> Result<Vec<Feature>, String> {
        let request = Request::Load {
            project: project.to_owned(),
        };
        match self.flow.call(&request, LOAD_TIME)? {
            Reply::Loaded {
                features,
                problems,
                moved,
            } => {
                told(project, problems, moved);
                Ok(features
                    .into_iter()
                    .map(|held| {
                        let key = (held.feature.project.clone(), held.feature.slug.clone());
                        self.flow.versions.insert(key, held.version);
                        held.feature
                    })
                    .collect())
            }
            Reply::Error { why } => Err(why),
            other => Err(unexpected(&other)),
        }
    }

    /// Hear the changes of the projects shown here.
    pub(crate) fn flow_subscribe(&mut self) {
        let projects: Vec<String> = self
            .projects
            .projects
            .iter()
            .map(|p| p.id.clone())
            .collect();
        if let Some(sub) = &mut self.flow.sub {
            let line = serde_json::to_string(&Request::Subscribe {
                projects: projects.clone(),
            });
            if line.is_ok_and(|line| writeln!(sub, "{line}").is_ok()) {
                return;
            }
        }
        self.flow.sub_gen += 1;
        let round = self.flow.sub_gen;
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, gerdr| {
            if let channel::Event::Msg(push) = event {
                gerdr.flow_pushed(push);
            }
        });
        if let Err(err) = inserted {
            return tracing::warn!("flow: {err}");
        }
        match subscribe(projects, round, tx) {
            Ok(write) => self.flow.sub = Some(write),
            Err(err) => tracing::warn!("flow: hearing changes: {err}"),
        }
    }

    fn flow_pushed(&mut self, push: Push) {
        match push {
            Push::Lost(round) if round == self.flow.sub_gen => {
                tracing::warn!("flow: the daemon went away");
                // What it had under way isn't known until it is back.
                self.desktop.pushed = Default::default();
                self.mirror_own_work();
                self.flow.drop_links();
                self.flow_down();
            }
            Push::Lost(_) => {}
            Push::Changed(held) => self.flow_take(*held, None),
            Push::Gone { project, slug } => self.flow_gone(&project, &slug),
            Push::News {
                project,
                slug,
                text,
                level,
            } => self.flow_news(&project, &slug, text, level),
            Push::Said(effect) => {
                self.desktop.said.push(*effect);
                self.engine_said();
            }
            Push::Mirror(mirror) => {
                crate::problems::set(MACHINES, mirror.machine_troubles.clone());
                crate::machines::set_rides(mirror.links.iter().cloned().collect());
                for source in MIRRORED_PROBLEMS {
                    let texts = mirror.problems.get(source).cloned().unwrap_or_default();
                    crate::problems::set(source, texts);
                }
                self.viewed_came(&mirror);
                self.desktop.pushed = *mirror;
                self.mirror_own_work();
                self.starts_came();
            }
            Push::Probed {
                project,
                slug,
                probe,
            } => self.probe_came(project, slug, *probe),
            Push::HomeSetup { project, standing } => {
                self.home_setup_came(&project, *standing);
            }
            Push::Settings { project, settings } => {
                self.project_settings_came(&project, *settings);
            }
        }
    }

    /// The flow daemon's settings of `project` are `settings`.
    fn project_settings_came(
        &mut self,
        project: &str,
        settings: crate::projects::settings::ProjectSettings,
    ) {
        if !self.projects.settings_came(project, settings) {
            return;
        }
        self.settings_panel_stale(project);
        // What differs from its shared file may have changed with them.
        if self.project.as_deref() == Some(project) {
            self.refresh_shared_marks();
        }
    }

    /// Take the settings the flow daemon holds: they may have changed while
    /// this desktop wasn't subscribed. One changed here too waits to be sent.
    pub(crate) fn flow_take_settings(&mut self) {
        let ids: Vec<String> = self
            .projects
            .projects
            .iter()
            .map(|p| p.id.clone())
            .collect();
        for project in ids {
            if !self.projects.settings_unchanged(&project) {
                continue;
            }
            let request = Request::Settings {
                project: project.clone(),
            };
            match self.flow.call(&request, LOAD_TIME) {
                Ok(Reply::Settings { settings, .. }) => {
                    self.project_settings_came(&project, *settings)
                }
                Ok(Reply::Error { why }) => {
                    crate::problems::report(
                        SETTINGS_PROBLEM,
                        format!("Couldn't read a project's settings: {why}"),
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("flow: reading {project}'s settings: {err}");
                    return;
                }
            }
        }
    }

    /// Project `project`'s settings changed here weren't taken: no toast
    /// offers to undo them any more.
    fn drop_setting_undo(&mut self, project: &str) {
        self.drop_toasts(|t| {
            matches!(&t.action, Some((_, MenuAction::ProjectSetting(c))) if c.project == project)
        });
    }

    /// Send the flow daemon the project settings changed here: it alone
    /// writes them (`projects::settings`). Run once all an event did is
    /// done, as any save may have changed them.
    pub(crate) fn flow_put_settings(&mut self) {
        for (project, settings, base) in self.projects.settings_to_send() {
            let request = Request::SetSettings {
                project: project.clone(),
                settings: Box::new(settings),
                base,
            };
            match self.flow.call(&request, PUT_TIME) {
                Ok(Reply::SettingsSaved { stamp }) => {
                    self.projects.settings_sent(&project, stamp);
                    crate::problems::clear(SETTINGS_PROBLEM);
                }
                Ok(Reply::Settings { settings, .. }) => {
                    self.project_settings_came(&project, *settings);
                    self.drop_setting_undo(&project);
                    self.toast(
                        "The project's settings were changed elsewhere: your change wasn't saved"
                            .into(),
                        Level::Warning,
                    );
                }
                Ok(Reply::Error { why }) => {
                    self.drop_setting_undo(&project);
                    // Each save asks again: told once.
                    let text = format!("Couldn't save the project's settings: {why}");
                    let told = crate::problems::list()
                        .iter()
                        .any(|p| p.source == SETTINGS_PROBLEM && p.text == text);
                    if !told {
                        crate::problems::report(SETTINGS_PROBLEM, text.clone());
                        self.toast(text, Level::Error);
                    }
                }
                Ok(other) => {
                    let why = unexpected(&other);
                    self.toast(
                        format!("Couldn't save the project's settings: {why}"),
                        Level::Error,
                    );
                }
                Err(err) => {
                    // Sent again once it runs (`flow_restarted`).
                    tracing::warn!("flow: saving {project}'s settings: {err}");
                    crate::problems::report(
                        SETTINGS_PROBLEM,
                        "Project settings changed now are lost if gerdr quits before the flow runs again",
                    );
                    self.flow_down();
                }
            }
        }
    }

    /// Tell the daemon what this desktop knows of the panes of the project
    /// it shows: it runs that project's flow with them.
    pub(crate) fn flow_facts(&mut self) {
        let facts = Box::new(self.pane_facts());
        let Some(sub) = &mut self.flow.sub else {
            return;
        };
        match serde_json::to_string(&Request::Facts { facts }) {
            Ok(line) => {
                if let Err(err) = writeln!(sub, "{line}") {
                    // Not told again each tick: it is lost, and said so.
                    tracing::warn!("flow: telling the panes: {err}");
                    self.flow.sub = None;
                }
            }
            Err(err) => tracing::warn!("flow: {err}"),
        }
    }

    /// This desktop's display, as the panes the flow makes take it.
    pub(crate) fn flow_display(&self) -> Display {
        Display {
            wayland: self.socket_name.to_string_lossy().into_owned(),
            x: (self.x11.display()).map(|d| d.to_string_lossy().into_owned()),
            dark: self.settings.theme() == crate::Theme::Dark,
        }
    }

    /// Do `op`, sent by a web client, to the agent in pane `pane`, as this
    /// desktop's chat does: its asks and replies held are this desktop's.
    /// A reply held that can't go comes back to this desktop's chat.
    fn web_chat(&mut self, pane: &str, op: super::ChatOp) {
        use super::ChatOp;
        match op {
            ChatOp::Drive(act) => {
                let facts = self.chat_facts(pane);
                if let Err(why) = self.drive(pane, facts, act, crate::chat::LineFor::Chat) {
                    self.show_error(format!("Couldn't type to the agent: {why}"));
                }
            }
            ChatOp::Answer {
                ask,
                reply,
                answers,
            } => {
                if !self.phone_answer(pane, &ask, reply, answers) {
                    tracing::info!("a web client's answer to {ask}: it was answered already");
                }
            }
            ChatOp::CompactSend { text } => {
                let held =
                    crate::chat::compact_send::Held::new(text.clone(), text, Vec::new(), false);
                if let Err(why) = self.compact_and_send(pane, held) {
                    tracing::warn!("a web client's compact and send to pane {pane}: {why}");
                    self.show_error(format!("Couldn't compact: {why}"));
                }
            }
            ChatOp::TakeBack => drop(self.held_take_back(pane, false)),
        }
    }

    /// Do what the flow daemon asked of this desktop (`Desktop::said`).
    pub(crate) fn engine_said(&mut self) {
        for effect in std::mem::take(&mut self.desktop.said) {
            match effect {
                super::engine::Effect::Say {
                    text,
                    level,
                    button,
                } => {
                    let button = button.and_then(|(label, b)| Some((label, menu_action(b)?)));
                    self.toast_with(text, level, button)
                }
                super::engine::Effect::Focus(key) => self.focus_agent(&key),
                // Only the daemon saves records.
                super::engine::Effect::Save { project, slug } => {
                    tracing::warn!("flow: {project}/{slug} was changed on a desktop, not saved")
                }
                // The daemon's own: it forgets the record, and says so.
                super::engine::Effect::Gone { .. } => {}
                super::engine::Effect::LeftHere {
                    project,
                    slug,
                    running,
                    closed,
                } => self.close_feature_workspace(&project, &slug, running, closed),
                super::engine::Effect::TakeEnded { project, slug, end } => {
                    self.take_ended_here(&project, &slug, end)
                }
                super::engine::Effect::Notify {
                    project,
                    slug,
                    pane,
                    summary,
                } => self.notify_feature(&project, &slug, pane, &summary),
                super::engine::Effect::Drive { pane, act, then } => {
                    // A web client's chat: guarded as this desktop's chat is.
                    let facts = match then {
                        crate::chat::LineFor::Chat => self.chat_facts(&pane),
                        _ => crate::chat::drive::Facts::default(),
                    };
                    if let Err(why) = self.drive(&pane, facts, act, then) {
                        tracing::warn!("typing to {pane}: {why}");
                        self.show_error(format!("Couldn't type to the agent: {why}"));
                    }
                }
                super::engine::Effect::Chat { pane, op } => self.web_chat(&pane, op),
                super::engine::Effect::ClosePane(pane) => self.close_herdr_pane(&pane),
                super::engine::Effect::CloseDoneDocs {
                    project,
                    slug,
                    stage,
                } => self.close_done_doc_tabs(&project, &slug, |file| file.stage() == stage),
                super::engine::Effect::ForgetDocs {
                    project,
                    slug,
                    stage,
                } => self.forget_doc_tabs(&project, &slug, stage),
                super::engine::Effect::DiffChanged { project, slug } => {
                    self.feature_diff_changed(&project, &slug);
                }
                super::engine::Effect::CloseFeatureTabs { project, slug } => {
                    let open = (self.feature_workspace(&project, &slug))
                        .map_or(0, |w| self.workspaces[w].tabs.len());
                    self.close_feature_tabs(&project, &slug, open);
                }
                super::engine::Effect::RemoveAfterShip {
                    project,
                    slug,
                    losses,
                } => self.remove_after_ship(project, slug, losses),
                super::engine::Effect::FeatureRemoved {
                    project,
                    slug,
                    title,
                    text,
                    abandoned,
                } => self.feature_removed(&project, &slug, &title, text, abandoned),
                super::engine::Effect::SquashDraft {
                    project,
                    slug,
                    message,
                } => self.keep_squash_draft(&project, &slug, "", message),
                super::engine::Effect::RefreshGit => self.refresh_git(),
                super::engine::Effect::SelectRepo { project, slug, key } => {
                    let features = &self.view.features;
                    (self.ui.overlays.feature_tab).select_repo(features, &project, &slug, &key);
                }
                super::engine::Effect::ReviewPosted {
                    project,
                    slug,
                    text,
                    url,
                } => {
                    let w =
                        (self.feature_workspace(&project, &slug)).unwrap_or(self.active_workspace);
                    let open = (
                        "Open".to_owned(),
                        crate::ui::menu::MenuAction::OpenPage(w, url),
                    );
                    self.toast_with(text, crate::ui::toast::Level::Success, Some(open));
                }
                super::engine::Effect::OpenReview { project, slug } => {
                    if self.project.as_deref() == Some(project.as_str()) {
                        self.open_feature(&project, &slug);
                    }
                }
                super::engine::Effect::DropRepos {
                    project,
                    slug,
                    keys,
                } => self.check_remove_repos(project, slug, keys, false),
                super::engine::Effect::ReviewRetitled { slug, old, title } => {
                    self.review_retitled(&slug, &old, &title)
                }
                super::engine::Effect::WorktreesBack {
                    project,
                    slug,
                    dirs,
                    text,
                } => self.worktrees_back(&project, &slug, dirs, text),
                super::engine::Effect::Shipped {
                    project,
                    slug,
                    text,
                } => self.show_shipped(&project, &slug, text),
                super::engine::Effect::ShipFailed {
                    project,
                    slug,
                    text,
                } => {
                    self.ui.overlays.feature_tab.forget_just_closed();
                    self.ship_failed(&project, &slug, text);
                }
                super::engine::Effect::AskShip {
                    project,
                    slug,
                    waited,
                } => self.ask_ship_checked(&project, &slug, waited),
                super::engine::Effect::OpenStarting {
                    project,
                    slug,
                    title,
                    focus,
                } => self.open_starting(&project, &slug, &title, focus),
                super::engine::Effect::EndStarting { slug } => self.starting_ended(&slug),
                super::engine::Effect::StartingRekeyed {
                    project: _,
                    old,
                    new,
                    title,
                } => self.rekey_starting(&old, &new, &title),
                super::engine::Effect::StartingMade {
                    project,
                    slug,
                    text,
                } => self.feature_started(&project, &slug, text),
                super::engine::Effect::SeededMade {
                    project,
                    slug,
                    seed,
                } => self.seeded_made(seed, project, slug),
                super::engine::Effect::IssueRead {
                    project,
                    slug,
                    from,
                    title,
                    seed,
                } => self.issue_read(project, slug, from, &title, seed),
                super::engine::Effect::StartingRenamed { slug, title } => {
                    if let Some(w) = self.starting_workspace(&slug) {
                        self.workspaces[w].name = title;
                    }
                }
                super::engine::Effect::StartFailed { project, slug } => {
                    self.start_failed(&project, &slug);
                }
                super::engine::Effect::DropToastsSaying(start) => {
                    self.drop_toasts(|t| t.text.starts_with(&start));
                }
                super::engine::Effect::ShowBuildAgent { project, slug } => {
                    self.show_build_agent(&project, &slug);
                }
                super::engine::Effect::FindingsSent {
                    project,
                    slug,
                    comments,
                } => self.findings_sent(&project, &slug, comments),
                super::engine::Effect::DropToasts(button) => {
                    if let Some(action) = menu_action(button) {
                        self.drop_toast_actions(|a| *a == action)
                    }
                }
                super::engine::Effect::CursorToCurrent { project, slug } => {
                    self.feature_cursor_to_current_of(&project, &slug)
                }
                super::engine::Effect::CheckCards => self.sync_check_cards(),
                super::engine::Effect::ShowStagePage { project, slug } => {
                    self.show_stage_page(&project, &slug)
                }
                super::engine::Effect::FindingsChanged { project, slug } => {
                    self.feature_findings_changed(&project, &slug)
                }
                super::engine::Effect::FixPlanDone {
                    project,
                    slug,
                    code_review,
                } => {
                    use crate::features::stages::doc_review::DocFile;
                    self.doc_done(&project, &slug, DocFile::FixPlan);
                    self.close_done_doc_tabs(&project, &slug, |file| file == DocFile::FixPlan);
                    // Code review's page shows its fixes again, whatever was
                    // looked at while they were made, or its code once there
                    // are none.
                    if code_review
                        && let Some(panel) = self.ui.overlays.feature_tab.on_mut(&project, &slug)
                    {
                        panel.review_view_by_stand();
                    }
                }
                super::engine::Effect::Doc {
                    project,
                    slug,
                    file,
                    done: true,
                } => self.doc_done(&project, &slug, file),
                super::engine::Effect::Doc {
                    project,
                    slug,
                    file,
                    done: false,
                } => self.doc_reread_shown(&project, &slug, file),
                super::engine::Effect::ShowMachinePane(pane) => {
                    self.show_machine_pane(&pane);
                }
                super::engine::Effect::Ask(ask) => {
                    let super::engine::AskUser {
                        title,
                        body,
                        other,
                        go,
                        then,
                    } = *ask;
                    let Some(then) = ask_then(then) else { continue };
                    let other = other.and_then(|(label, b)| Some((leak(label), ask_then(b)?)));
                    self.ask_or(title, body, other, leak(go), then)
                }
                super::engine::Effect::CommentsBack {
                    project, slug, own, ..
                } => self.code_review_comments_back(&project, &slug, own),
                super::engine::Effect::CodeComments { project, slug } => {
                    self.code_comments_saved(&project, &slug);
                }
            }
        }
    }

    /// What the flow did on its own to feature `slug` of `project`.
    fn flow_news(&mut self, project: &str, slug: &str, text: String, level: super::Level) {
        self.notify_feature(project, slug, None, &text);
        self.toast_with(text, toast_level(level), None);
    }

    /// Have the flow do `act` to feature `slug` of `project`: what it
    /// answers. What the flow says of it is done here, as the flow's own.
    /// Refused, or the daemon not answering, the user is told why, and the
    /// answer is `T`'s default.
    pub(crate) fn flow_act<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        act: Act,
    ) -> T {
        self.flow_try(project, slug, act).unwrap_or_default()
    }

    /// `flow_act`, but what kept it from being done comes back: refused,
    /// or not done at all (the daemon down, failing or confused). The user
    /// is told why either way.
    pub(crate) fn flow_try<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        act: Act,
    ) -> Result<T, Unsent> {
        let request = Request::Command {
            project: project.to_owned(),
            slug: slug.to_owned(),
            act,
        };
        match self.flow.call(&request, COMMAND_TIME) {
            Ok(Reply::Done {
                value,
                said,
                changed,
                ..
            }) => {
                for held in changed {
                    self.flow_take(held, None);
                }
                self.desktop.said.extend(said);
                Ok(serde_json::from_value(value).unwrap_or_default())
            }
            Ok(Reply::Refused { why, level }) => {
                tracing::debug!("flow: refused {request:?}: {why}");
                self.toast_with(why, toast_level(level), None);
                Err(Unsent::Refused)
            }
            Ok(Reply::Error { why }) => {
                self.show_error(why);
                Err(Unsent::Failed)
            }
            Ok(other) => {
                unexpected(&other);
                self.show_error("The flow daemon answered something unexpected".into());
                Err(Unsent::Failed)
            }
            Err(err) => {
                tracing::warn!("flow: {project}/{slug}: {err}");
                self.flow_down();
                Err(Unsent::Failed)
            }
        }
    }

    /// Ask the flow daemon `ask` of project `project`'s home setup: whether
    /// it took it; the user is told why not. Where it stands comes later
    /// (`home_setup_came`).
    pub(crate) fn flow_home_setup(
        &mut self,
        project: &str,
        ask: crate::projects::home_setup::Ask,
    ) -> bool {
        self.flow_home_ask(project, ask).is_some()
    }

    /// `flow_home_setup`, and what the daemon answers: none when it didn't
    /// take it.
    pub(crate) fn flow_home_ask(
        &mut self,
        project: &str,
        ask: crate::projects::home_setup::Ask,
    ) -> Option<serde_json::Value> {
        let request = Request::HomeSetup {
            project: project.to_owned(),
            ask,
        };
        match self.flow.call(&request, COMMAND_TIME) {
            Ok(Reply::Done { value, .. }) => return Some(value),
            Ok(Reply::Refused { why, level }) => self.toast_with(why, toast_level(level), None),
            Ok(Reply::Error { why }) => self.show_error(why),
            Ok(other) => {
                unexpected(&other);
                self.show_error("The flow daemon answered something unexpected".into());
            }
            Err(err) => {
                tracing::warn!("flow: {project}'s home setup: {err}");
                self.flow_down();
            }
        }
        None
    }

    /// Take record `held` from the daemon in place of the one here, unless
    /// it is already the one here. `told`: what the user is told it changed.
    fn flow_take(&mut self, held: Held, told: Option<String>) {
        let key = (held.feature.project.clone(), held.feature.slug.clone());
        if self.flow.versions.get(&key) == Some(&held.version) {
            return;
        }
        let Some(all) = self.view.features.all.get_mut(&key.0) else {
            return;
        };
        self.flow.versions.insert(key.clone(), held.version);
        let mut feature = held.feature;
        match all.iter_mut().find(|f| f.slug == key.1) {
            Some(here) => {
                feature.keep_unsaved(here);
                *here = feature;
            }
            None => all.push(feature),
        }
        if let Some(text) = told {
            self.show_warning(text);
        }
        // What shows it follows the record now.
        self.plan_doc_follows();
        self.feature_diff_stands(&key.0, &key.1);
        self.sync_feature_panel();
    }

    /// Have the flow daemon connect machine `name` again.
    pub(crate) fn flow_retry_machine(&mut self, name: &str) {
        let request = Request::RetryMachine {
            name: name.to_owned(),
        };
        if let Err(why) = self.flow.call(&request, PUT_TIME) {
            tracing::warn!("flow: connecting {name} again: {why}");
        }
    }

    /// Feature `slug` of `project` is no longer written on this machine: it
    /// moved, or its record went aside. What shows it here goes with it.
    fn flow_gone(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        self.flow.versions.remove(&key);
        if let Some(all) = self.view.features.all.get_mut(project) {
            all.retain(|f| f.slug != slug);
        }
        // Only the writer opens its sandbox to the network.
        self.desktop.sandbox_lan.remove(&key);
        self.seen_folders_changed();
        self.prune();
        self.sync_feature_panel();
        self.sync_feature_page();
    }

    /// Whether this desktop is connected to a running flow daemon.
    pub(crate) fn flow_running(&self) -> bool {
        self.flow.conn.is_some()
    }

    /// Stop the flow daemon, for every desktop: quitting, asked to.
    pub(crate) fn stop_flow(&mut self) {
        if let Err(err) = self.flow.call(&Request::Quit, PUT_TIME) {
            tracing::warn!("flow: stopping the daemon: {err}");
        }
        self.flow.drop_links();
    }

    /// Whether the daemon was found not running, and not started since.
    pub(crate) fn flow_is_down(&self) -> bool {
        self.flow.told
    }

    /// Say the daemon isn't running: with a toast unless one is shown, and
    /// in the problems until it runs again.
    fn flow_down(&mut self) {
        self.flow_rejoin();
        if !std::mem::replace(&mut self.flow.told, true) {
            crate::problems::report(
                PROBLEM,
                "The flow daemon isn't running: features aren't saved until it runs again",
            );
        }
        if self.ui.toasts.iter().any(|t| t.text == NOT_RUNNING) {
            return;
        }
        self.toast_with(
            NOT_RUNNING.into(),
            Level::Error,
            Some(("Restart".into(), MenuAction::RestartFlow)),
        );
    }

    /// While the daemon isn't running, look for it every `REJOIN_EVERY`:
    /// another machine's starts it too (`machines::flow_link`), and this
    /// desktop joins it as if restarted.
    fn flow_rejoin(&mut self) {
        if std::mem::replace(&mut self.flow.rejoining, true) {
            return;
        }
        let timer = Timer::from_duration(REJOIN_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, gerdr| {
            if !gerdr.flow.told || gerdr.flow.starting {
                gerdr.flow.rejoining = false;
                return TimeoutAction::Drop;
            }
            match Conn::open(gerdr.flow.display.as_ref()) {
                Ok((conn, Ok(()))) => {
                    tracing::info!("flow: a daemon runs again: joined");
                    gerdr.flow.drop_links();
                    gerdr.flow.conn = Some(conn);
                    gerdr.flow.told = false;
                    gerdr.flow.rejoining = false;
                    gerdr.drop_toasts(|t| t.text == NOT_RUNNING);
                    gerdr.flow_restarted();
                    TimeoutAction::Drop
                }
                _ => TimeoutAction::ToDuration(REJOIN_EVERY),
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("flow: {err}");
            self.flow.rejoining = false;
        }
    }

    /// Start the daemon again, off the event loop: the versions here
    /// become its own, and what it didn't take is saved again.
    pub(crate) fn restart_flow(&mut self) {
        if self.flow.starting {
            return;
        }
        self.flow.drop_links();
        self.flow.told = false;
        self.flow.display = Some(self.flow_display());
        match self.flow.connect_or_spawn() {
            Ok(true) => return self.flow_restarted(),
            Ok(false) => {}
            Err(err) => {
                tracing::warn!("flow: {err}");
                return self.flow_down();
            }
        }
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, gerdr| {
            let channel::Event::Msg(conn) = event else {
                return;
            };
            gerdr.flow.starting = false;
            gerdr.drop_toasts(|t| t.text == STARTING);
            match conn {
                Ok(conn) => {
                    gerdr.flow.conn = Some(conn);
                    gerdr.flow_restarted();
                }
                Err(err) => {
                    tracing::warn!("flow: {err}");
                    gerdr.flow_down();
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("flow: {err}");
            return self.flow_down();
        }
        self.flow.starting = true;
        self.show_notice(STARTING.into());
        let display = self.flow.display.clone();
        std::thread::spawn(move || {
            let _ = tx.send(started(display.as_ref(), super::ClientKind::Desktop));
        });
    }

    /// Restarted, the daemon takes what this desktop holds.
    fn flow_restarted(&mut self) {
        let projects: Vec<String> = self.view.features.all.keys().cloned().collect();
        for project in projects {
            // Only the versions: what is here was never taken, and goes on.
            if let Ok(Reply::Loaded {
                features,
                problems,
                moved,
            }) = self.flow.call(
                &Request::Load {
                    project: project.clone(),
                },
                LOAD_TIME,
            ) {
                told(&project, problems, moved);
                for held in features {
                    let key = (held.feature.project, held.feature.slug);
                    self.flow.versions.insert(key, held.version);
                }
            }
        }
        self.flow_subscribe();
        self.home_setups_again();
        // What still can't be saved says so again.
        crate::problems::clear(SETTINGS_PROBLEM);
        self.flow_take_settings();
        // What changed while it didn't run.
        self.projects.settings_all_out();
        self.flow_put_settings();
        if !self.flow.told {
            crate::problems::clear(PROBLEM);
            self.show_success("Flow running again".into());
        }
    }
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
            act => {
                tracing::warn!("flow: no toast button here does {act:?}");
                return None;
            }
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
/// agent's pick is asked.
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
