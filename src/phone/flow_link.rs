//! The web server's link to the flow daemon (ADR 0018): a flow view client
//! like a desktop, with no herdr of its own in the flow. It holds a flow
//! `View` of every project, kept current by its subscription, and changes
//! the flow only by commands.
//!
//! It is linked only while pages ask: the first request links it (starting
//! the daemon when none runs, as a desktop does), a page's event stream
//! counts as asking while it is open (`keep`), and a minute with none
//! drops it, so an idle server doesn't keep the daemon up.
//!
//! It forwards only `Load`, `Subscribe`, `Command`, `DiffOf`, `Chat`,
//! `Settings`, `SetSettings`, `SaveProject`, `ForgetProject`, `RunCommands`,
//! `LiveHooks`, `Showing`, `RefreshGithub` and a new project's home setup:
//! looked at, started, gone on with, its files copied and dismissed (after
//! its `Hello`). `forwarded` is the one place that says so.
//!
//! The projects with an open shell page are its shown projects (ADR 0033):
//! it says which on its subscription (`showing`), and again each time it
//! links, and keeps the GitHub state the daemon sends of them.

use std::{
    io::{BufRead, Write},
    sync::{
        Arc, Condvar, LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    flow::{Act, ClientKind, Reply, Request, client::Conn, outcome::Outcome, view::View},
    projects::{home_setup::Ask, keeper::Kept, settings::ProjectSettings},
    sys::ipc::Stream,
};

/// How long the link stays with no page asking.
const IDLE: Duration = Duration::from_secs(60);
/// How long reading a project waits: the daemon reads it from disk.
const LOAD_TIME: Duration = Duration::from_secs(30);
/// How long a command waits: it may open a pane, or make worktrees.
const COMMAND_TIME: Duration = Duration::from_secs(25);
/// How long the hello and the subscription wait.
const HELLO_TIME: Duration = Duration::from_secs(2);

/// Whether the web server may send `request` to the flow daemon. `Quit`,
/// `Lease`, `View`, `Facts` and `RetryMachine` are a desktop's or another
/// daemon's (ADR 0018).
pub(crate) fn forwarded(request: &Request) -> bool {
    matches!(
        request,
        Request::Hello { .. }
            | Request::Load { .. }
            | Request::Subscribe { .. }
            | Request::Command { .. }
            | Request::DiffOf { .. }
            | Request::Chat { .. }
            | Request::Settings { .. }
            | Request::SetSettings { .. }
            | Request::SaveProject { .. }
            | Request::ForgetProject { .. }
            | Request::RunCommands { .. }
            | Request::LiveHooks { .. }
            | Request::Review { .. }
            | Request::Showing { .. }
            | Request::RefreshGithub { .. }
            | Request::HomeSetup {
                ask: Ask::Look { .. }
                    | Ask::Start { .. }
                    | Ask::Continue { .. }
                    | Ask::Copy { .. }
                    | Ask::Dismiss,
                ..
            }
    )
}

/// A connection to the daemon that sends only what may be forwarded.
struct Forward(Conn);

impl Forward {
    fn call(&mut self, request: &Request, time: Duration) -> Result<Reply, String> {
        if !forwarded(request) {
            tracing::error!("web: refused to send the flow daemon {request:?}");
            return Err("The web server doesn't send that to the flow daemon".into());
        }
        self.0.call(request, time).map_err(|e| e.to_string())
    }
}

/// The link while it holds.
struct Link {
    conn: Mutex<Forward>,
    view: Arc<Mutex<View>>,
    /// The subscription's writing side, shut to end it.
    sub: Stream,
    /// The subscription ended: the daemon went.
    lost: Arc<AtomicBool>,
    used: Mutex<Instant>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.sub.shutdown(std::net::Shutdown::Both);
    }
}

static LINK: LazyLock<Mutex<Option<Arc<Link>>>> = LazyLock::new(Mutex::default);

/// The projects this server shows, and the subscription's writing side
/// they are said on while linked. One lock keeps what is said in order.
struct Shown {
    projects: Vec<String>,
    sub: Option<Stream>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown {
    projects: Vec::new(),
    sub: None,
});

/// Say `request` on the subscription `to`, if linked: one the daemon
/// doesn't answer. A write that fails leaves it unlinked, until the next
/// link.
fn tell(to: &mut Option<Stream>, request: &Request) {
    if !forwarded(request) {
        tracing::error!("web: refused to send the flow daemon {request:?}");
        return;
    }
    let Some(sub) = to else {
        return;
    };
    let line = match serde_json::to_string(request) {
        Ok(line) => line + "\n",
        Err(err) => return tracing::warn!("web: {err}"),
    };
    if let Err(err) = sub.write_all(line.as_bytes()) {
        tracing::warn!("web: telling the flow daemon: {err}");
        *to = None;
    }
}

/// The web shows `projects` now, those with an open page: said to the
/// daemon when it changed, and again on each link.
pub(super) fn showing(mut projects: Vec<String>) {
    projects.sort();
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if shown.projects == projects {
        return;
    }
    shown.projects = projects.clone();
    tell(&mut shown.sub, &Request::Showing { projects });
}

/// Ask the daemon for a GitHub round of project `project` now, with
/// `pulls` its open pull requests too: what it reads comes on the
/// subscription.
pub(crate) fn refresh_github(project: &str, pulls: bool) {
    if let Err(why) = keep() {
        return tracing::warn!("web: asking for {project}'s GitHub state: {why}");
    }
    let project = project.to_owned();
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    tell(&mut shown.sub, &Request::RefreshGithub { project, pulls });
}

/// Project `project`'s GitHub state, after asking for a round (with
/// `pulls`, its open pull requests too): the first read since, waited for
/// up to `wait`, else as held.
pub(crate) fn github(
    project: &str,
    pulls: bool,
    wait: Duration,
) -> Result<Option<crate::github::state::GithubState>, String> {
    let asked = crate::sys::clock::now_secs();
    refresh_github(project, pulls);
    let until = Instant::now() + wait;
    loop {
        let seen = CHANGES.now();
        let held = with_view(|view| view.github(project).cloned())?;
        let left = until.saturating_duration_since(Instant::now());
        if held.as_ref().is_some_and(|s| s.at >= asked) || left.is_zero() {
            return Ok(held);
        }
        CHANGES.wait_past(seen, left);
    }
}

/// How many times the flow view changed: a page's event stream waits on it
/// (`/events`), and draws the page again.
pub(crate) struct Changes {
    n: Mutex<u64>,
    rung: Condvar,
    /// What the flow said with no desktop there to say it, as toasts of the
    /// page, each with the change it came with and when it was said: the
    /// newest few.
    said: Mutex<std::collections::VecDeque<(u64, u64, super::SaidLine)>>,
}

pub(crate) static CHANGES: Changes = Changes::new();

impl Changes {
    pub(crate) const fn new() -> Self {
        Self {
            n: Mutex::new(0),
            rung: Condvar::new(),
            said: Mutex::new(std::collections::VecDeque::new()),
        }
    }

    /// A change that says `line`, a toast the flow said `at`, to the pages
    /// listening; one heard already (the daemon says them again when the
    /// link comes back) isn't.
    pub(crate) fn say(&self, line: super::SaidLine, at: u64) {
        let mut n = self.n.lock().unwrap_or_else(PoisonError::into_inner);
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if said.back().is_some_and(|(_, last, _)| at <= *last) {
            return;
        }
        *n += 1;
        said.push_back((*n, at, line));
        if said.len() > 20 {
            said.pop_front();
        }
        drop(said);
        drop(n);
        self.rung.notify_all();
    }

    /// What was said after change `seen`, up to change `upto`, each with
    /// when.
    pub(crate) fn said_between(&self, seen: u64, upto: u64) -> Vec<(u64, super::SaidLine)> {
        self.said_where(|n, _| n > seen && n <= upto)
    }

    /// What was said after time `after`, up to change `upto`, each with when.
    pub(crate) fn said_after(&self, after: u64, upto: u64) -> Vec<(u64, super::SaidLine)> {
        self.said_where(|n, at| at > after && n <= upto)
    }

    /// When the last thing said up to change `upto` was, 0 if none is kept.
    pub(crate) fn last_said(&self, upto: u64) -> u64 {
        self.said_where(|n, _| n <= upto).last().map_or(0, |(at, _)| *at)
    }

    fn said_where(&self, take: impl Fn(u64, u64) -> bool) -> Vec<(u64, super::SaidLine)> {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        (said.iter())
            .filter(|(n, at, _)| take(*n, *at))
            .map(|(_, at, line)| (*at, line.clone()))
            .collect()
    }

    pub(crate) fn bump(&self) {
        *self.n.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.rung.notify_all();
    }

    pub(crate) fn now(&self) -> u64 {
        *self.n.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The count once it passes `seen`, or as it is after `wait` with none.
    pub(crate) fn wait_past(&self, seen: u64, wait: Duration) -> u64 {
        let n = self.n.lock().unwrap_or_else(PoisonError::into_inner);
        let (n, _) = (self.rung.wait_timeout_while(n, wait, |n| *n <= seen))
            .unwrap_or_else(PoisonError::into_inner);
        *n
    }
}

/// Keep the link up for a page that listens for changes (its event
/// stream counts as a page asking), linked again if it was lost.
pub(crate) fn keep() -> Result<(), String> {
    link().map(drop)
}

/// The link, made now if there is none or it was lost.
fn link() -> Result<Arc<Link>, String> {
    let mut held = LINK.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(link) = held.as_ref().filter(|l| !l.lost.load(Ordering::Relaxed)) {
        *link.used.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        return Ok(link.clone());
    }
    *held = None;
    let link = Arc::new(connect()?);
    *held = Some(link.clone());
    drop(held);
    reap_when_idle();
    // A new view: what pages show may have changed while there was none.
    CHANGES.bump();
    Ok(link)
}

/// Drop the link once no page asked for `IDLE`, looking now and then.
fn reap_when_idle() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let reaper = std::thread::Builder::new().name("web flow link".into());
        let spawned = reaper.spawn(|| {
            loop {
                std::thread::sleep(IDLE / 4);
                let mut held = LINK.lock().unwrap_or_else(PoisonError::into_inner);
                let idle = (held.as_ref()).is_some_and(|l| {
                    let used = *l.used.lock().unwrap_or_else(PoisonError::into_inner);
                    used.elapsed() >= IDLE
                });
                if idle {
                    tracing::info!("web: no page asked for a minute: the flow link goes");
                    *held = None;
                }
            }
        });
        if let Err(err) = spawned {
            tracing::warn!("web: watching the flow link: {err}");
        }
    });
}

/// Say hello as a web client, starting the daemon when none runs. One of
/// another build is left running, and said: a web client never tells the
/// daemon to quit.
fn hello() -> Result<Conn, String> {
    match Conn::open_as(None, ClientKind::Web) {
        Ok((conn, Ok(()))) => return Ok(conn),
        Ok((_, Err(why))) => {
            return Err(format!(
                "The flow daemon running is another gerdr's ({why}): restart gerdr --web"
            ));
        }
        Err(err) => tracing::info!("web: no flow daemon ({err}), starting one"),
    }
    crate::flow::client::spawn()?;
    crate::flow::client::started(None, ClientKind::Web)
}

/// Link up: read every project's features, hear their changes from now on.
fn connect() -> Result<Link, String> {
    let mut conn = Forward(hello()?);
    let mut view = View::default();
    view.take_settings();
    let projects: Vec<String> = (crate::projects::Store::load().0.projects.into_iter())
        .map(|p| p.id)
        .collect();
    for project in &projects {
        let load = Request::Load {
            project: project.clone(),
        };
        match conn.call(&load, LOAD_TIME)? {
            Reply::Loaded { features, .. } => view.take_loaded(project, features),
            Reply::Error { why } => tracing::warn!("web: reading {project}: {why}"),
            other => tracing::warn!("web: reading {project} answered {other:?}"),
        }
    }
    let view = Arc::new(Mutex::new(view));
    let lost = Arc::new(AtomicBool::new(false));
    let sub = subscribe(projects, view.clone(), lost.clone())?;
    // A new subscription shows nothing until it is told.
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    shown.sub = (sub.try_clone())
        .inspect_err(|err| tracing::warn!("web: the shown projects can't be told: {err}"))
        .ok();
    let projects = shown.projects.clone();
    tell(&mut shown.sub, &Request::Showing { projects });
    drop(shown);
    Ok(Link {
        conn: Mutex::new(conn),
        view,
        sub,
        lost,
        used: Mutex::new(Instant::now()),
    })
}

/// Hear the changes of `projects` on a connection of its own, into `view`
/// on a thread; `lost` once it ends.
fn subscribe(
    projects: Vec<String>,
    view: Arc<Mutex<View>>,
    lost: Arc<AtomicBool>,
) -> Result<Stream, String> {
    let known = projects.clone();
    let mut conn = Forward(hello()?);
    match conn.call(&Request::Subscribe { projects }, HELLO_TIME)? {
        Reply::Subscribed => {}
        other => return Err(format!("subscribe answered {other:?}")),
    }
    let (mut read, write) = conn.0.into_parts();
    read.get_ref()
        .set_read_timeout(None)
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("web flow changes".into())
        .spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                match read.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => match serde_json::from_str::<Reply>(&line) {
                        Ok(Reply::Project { project }) => {
                            // One added or forgotten: the next page links
                            // again, to all there are.
                            let there = crate::projects::project_file(&project).exists();
                            if known.contains(&project) != there {
                                lost.store(true, Ordering::Relaxed);
                            }
                            CHANGES.bump();
                        }
                        Ok(reply) => took(
                            &mut view.lock().unwrap_or_else(PoisonError::into_inner),
                            reply,
                        ),
                        Err(err) => tracing::warn!("web: a change unread: {err}"),
                    },
                }
            }
            tracing::info!("web: the flow daemon went away");
            lost.store(true, Ordering::Relaxed);
        })
        .map_err(|e| e.to_string())?;
    Ok(write)
}

/// Keep in `view` what the subscription told.
fn took(view: &mut View, reply: Reply) {
    match reply {
        Reply::Changed { held } => {
            if !view.take_record(*held) {
                return;
            }
        }
        Reply::Gone { project, slug } => {
            if !view.take_gone(&project, &slug) {
                return;
            }
        }
        // Its other parts show on the pages too: they look again.
        Reply::Mirror { mirror } => {
            view.take_mirror(*mirror);
        }
        Reply::Probed {
            project,
            slug,
            probe,
        } => view.features.took_probe(&(project, slug), *probe),
        Reply::Github {
            project,
            version,
            state,
        } => {
            if !view.take_github(&project, version, *state) {
                return;
            }
        }
        // Read when a page shows them: it only has to look again.
        Reply::Settings { .. } => {}
        // What the flow said with no desktop there: the pages say it.
        Reply::Said { effect, at } => {
            if let Some(line) = super::said_of(*effect) {
                CHANGES.say(line, at);
            }
            return;
        }
        // What the flow did on its own isn't a web client's: the daemon
        // pushes its notifications itself.
        _ => return,
    }
    CHANGES.bump();
}

/// Read the flow view, linked first if need be.
pub(crate) fn with_view<T>(read: impl FnOnce(&View) -> T) -> Result<T, String> {
    let link = link()?;
    let view = link.view.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(read(&view))
}

/// Read the flow view if linked now; `None` if not, with no link made.
pub(crate) fn held_view<T>(read: impl FnOnce(&View) -> T) -> Option<T> {
    let held = LINK.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let link = held.filter(|l| !l.lost.load(Ordering::Relaxed))?;
    let view = link.view.lock().unwrap_or_else(PoisonError::into_inner);
    Some(read(&view))
}

/// Have the flow do `act` to feature `slug` of `project`: what came of it.
/// The records it changed are in the view before this returns.
pub(crate) fn command(project: &str, slug: &str, act: Act) -> Outcome {
    let link = match link() {
        Ok(link) => link,
        Err(why) => return Outcome::NotDone(why),
    };
    let request = Request::Command {
        project: project.to_owned(),
        slug: slug.to_owned(),
        act,
    };
    let reply =
        (link.conn.lock().unwrap_or_else(PoisonError::into_inner)).call(&request, COMMAND_TIME);
    let reply = match reply {
        Ok(reply) => reply,
        Err(why) => {
            // The next request links again.
            link.lost.store(true, Ordering::Relaxed);
            return Outcome::NotDone(format!("The flow daemon didn't answer: {why}"));
        }
    };
    let outcome = Outcome::of(Ok(reply));
    if let Outcome::Done(done) = &outcome {
        let mut view = link.view.lock().unwrap_or_else(PoisonError::into_inner);
        for held in &done.changed {
            took(
                &mut view,
                Reply::Changed {
                    held: Box::new(held.clone()),
                },
            );
        }
    }
    outcome
}

/// Feature `slug`'s diff as the flow daemon reads it now
/// (`Request::DiffOf`): of `repo`'s `file`, its hunks too.
pub(crate) fn diff_of(
    project: &str,
    slug: &str,
    repo: Option<&str>,
    file: Option<&str>,
) -> Result<crate::features::stages::code_review_flow::DiffPage, String> {
    let link = link()?;
    let request = Request::DiffOf {
        project: project.to_owned(),
        slug: slug.to_owned(),
        repo: repo.map(str::to_owned),
        file: file.map(str::to_owned),
    };
    let reply =
        (link.conn.lock().unwrap_or_else(PoisonError::into_inner)).call(&request, COMMAND_TIME);
    match reply {
        Ok(Reply::Diff { diff }) => Ok(*diff),
        Ok(Reply::Error { why }) => Err(why),
        Ok(other) => Err(format!("The flow daemon answered {other:?}")),
        Err(why) => {
            link.lost.store(true, Ordering::Relaxed);
            Err(format!("The flow daemon didn't answer: {why}"))
        }
    }
}

/// Project `project`'s settings as the flow daemon holds them, and their
/// stamp (`Request::Settings`).
pub(crate) fn settings(project: &str) -> Result<(ProjectSettings, String), String> {
    let project = project.to_owned();
    match asked(Request::Settings { project })? {
        Reply::Settings {
            settings, stamp, ..
        } => Ok((*settings, stamp)),
        Reply::Error { why } => Err(why),
        other => Err(format!("The flow daemon answered {other:?}")),
    }
}

/// Make project `project`'s settings `settings`, changed from those of
/// stamp `base` (`Request::SetSettings`).
pub(crate) fn set_settings(
    project: &str,
    settings: ProjectSettings,
    base: String,
) -> Result<(), String> {
    let request = Request::SetSettings {
        project: project.to_owned(),
        settings: Box::new(settings),
        base: Some(base),
    };
    match asked(request)? {
        Reply::SettingsSaved { .. } => Ok(()),
        Reply::Settings { .. } => Err(crate::projects::press::CHANGED.into()),
        Reply::Error { why } => Err(why),
        other => Err(format!("The flow daemon answered {other:?}")),
    }
}

fn asked(request: Request) -> Result<Reply, String> {
    let link = link()?;
    let reply =
        (link.conn.lock().unwrap_or_else(PoisonError::into_inner)).call(&request, COMMAND_TIME);
    reply.map_err(|why| {
        link.lost.store(true, Ordering::Relaxed);
        format!("The flow daemon didn't answer: {why}")
    })
}

/// Save or forget a project, as `request` asks.
pub(crate) fn keep_project(request: Request) -> Result<Kept, String> {
    match asked(request)? {
        Reply::Kept { kept } => Ok(kept),
        Reply::Error { why } => Err(why),
        other => Err(format!("The flow daemon answered {other:?}")),
    }
}

/// How long a piece of git work may take: a push or a pull over a slow
/// network included.
#[cfg_attr(test, allow(dead_code))]
const GIT_TIME: Duration = Duration::from_secs(120);

/// Have the flow daemon do `work` in git (ADR 0026), on a connection of
/// its own, and wait for what it comes to (`work::ends_work`).
// shortcut: the page waits on its git work; the rewrite's git tab (W5)
// is told as it goes instead.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn git(work: crate::git::work::Work) -> Result<crate::git::repos::RepoEvent, String> {
    use std::io::BufRead;
    let (mut read, mut write) = hello()?.into_parts();
    (read.get_ref().set_read_timeout(Some(GIT_TIME))).map_err(|e| e.to_string())?;
    crate::flow::client::git_ask(&mut write, &work).map_err(|e| e.to_string())?;
    let mut line = String::new();
    loop {
        line.clear();
        match read.read_line(&mut line) {
            Ok(0) => return Err("The flow daemon went away".into()),
            Err(err) => return Err(format!("git took too long: {err}")),
            Ok(_) => {}
        }
        if let Ok(Reply::Git { event }) = serde_json::from_str::<Reply>(&line)
            && crate::git::work::ends_work(&event)
        {
            return Ok(*event);
        }
    }
}

/// Do `ask` of the review comments the flow daemon keeps (ADR 0026): the
/// review as it is now, or why not.
pub(crate) fn review(ask: crate::git::repos::review::Ask) -> Result<crate::git::repos::review::Review, String> {
    let value = Outcome::of(asked(Request::Review { ask })).value()?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// Do `ask` of project `project`'s run commands: what it answers.
pub(crate) fn run_commands(
    project: &str,
    ask: crate::projects::run_commands::Ask,
) -> Result<serde_json::Value, String> {
    let project = project.to_owned();
    Outcome::of(asked(Request::RunCommands { project, ask })).value()
}

/// How project `project`'s run commands stand, or why that isn't known.
pub(crate) fn run_standing(
    project: &str,
) -> Result<crate::projects::run_commands::RunStanding, String> {
    let value = run_commands(project, crate::projects::run_commands::Ask::Standing)?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// Command `only` of project `project` with the end of its console's
/// output, or why that isn't known.
pub(crate) fn run_console(
    project: &str,
    only: String,
) -> Result<crate::projects::run_commands::RunConsole, String> {
    let value = run_commands(
        project,
        crate::projects::run_commands::Ask::Console { only },
    )?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// Ask `ask` of gerdr's live hooks: how they stand after it, or why not.
pub(crate) fn live_hooks(
    ask: crate::agents::integrations::live_hooks::Ask,
) -> Result<serde_json::Value, String> {
    Outcome::of(asked(Request::LiveHooks { ask })).value()
}

/// Ask `ask` of project `project`'s home setup: done, or why not.
pub(crate) fn home_setup(project: &str, ask: Ask) -> Result<(), String> {
    let request = Request::HomeSetup {
        project: project.to_owned(),
        ask,
    };
    Outcome::of(asked(request)).value().map(drop)
}

/// What an agent pane says for its chat (`chat_of`), as the flow daemon's
/// `chat_of` and a desktop's `web_chats` put it.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct PaneChat {
    pub ask: Option<crate::chat::live::WebAsk>,
    pub sides: Vec<crate::chat::btw::WebSide>,
    /// A reply waits for its compact.
    pub held: bool,
    /// Words a reply held for its compact gave back.
    pub given_back: Option<String>,
    pub running: Vec<crate::chat::live::Running>,
    pub session: Option<crate::panes::herdr::AgentSession>,
    /// Its chat as the desktop found it.
    pub source: Option<crate::chat::Source>,
    /// Why what was typed to it failed.
    pub told: Vec<String>,
}

/// What agent pane `pane` of `project` says for its chat, as the flow
/// daemon holds it, or the desktop running the project's flow
/// (`Request::Chat`).
pub(crate) fn chat_of(project: &str, pane: &str) -> Result<PaneChat, String> {
    let link = link()?;
    let request = Request::Chat {
        project: project.to_owned(),
        pane: pane.to_owned(),
    };
    let reply =
        (link.conn.lock().unwrap_or_else(PoisonError::into_inner)).call(&request, HELLO_TIME);
    match reply {
        Ok(Reply::Chat { chat }) => {
            serde_json::from_value(chat).map_err(|why| format!("The flow daemon's chat: {why}"))
        }
        Ok(other) => Err(format!("The flow daemon answered {other:?}")),
        Err(why) => {
            link.lost.store(true, Ordering::Relaxed);
            Err(format!("The flow daemon didn't answer: {why}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{feature::Feature, flow::Held};

    #[test]
    fn only_what_a_web_client_does_is_forwarded() {
        let hello = Request::Hello {
            protocol: crate::flow::PROTOCOL,
            display: None,
            kind: ClientKind::Web,
        };
        assert!(forwarded(&hello));
        assert!(forwarded(&Request::Load {
            project: "p".into()
        }));
        assert!(forwarded(&Request::Subscribe {
            projects: Vec::new()
        }));
        assert!(forwarded(&Request::Command {
            project: "p".into(),
            slug: "s".into(),
            act: Act::RunVerify,
        }));
        assert!(forwarded(&Request::DiffOf {
            project: "p".into(),
            slug: "s".into(),
            repo: None,
            file: None,
        }));
        assert!(forwarded(&Request::Chat {
            project: "p".into(),
            pane: "w1:p2".into(),
        }));
        assert!(forwarded(&Request::Settings {
            project: "p".into()
        }));
        assert!(forwarded(&Request::SetSettings {
            project: "p".into(),
            settings: Box::default(),
            base: None,
        }));
        assert!(forwarded(&Request::Review {
            ask: crate::git::repos::review::Ask::Project { project: "p".into() },
        }));
        assert!(forwarded(&Request::Showing {
            projects: vec!["p".into()]
        }));
        assert!(forwarded(&Request::RefreshGithub {
            project: "p".into(),
            pulls: true,
        }));
        let never = [
            Request::Quit,
            Request::HomeSetup {
                project: "p".into(),
                ask: Ask::Standing,
            },
            Request::HomeSetup {
                project: "p".into(),
                ask: Ask::Draft {
                    agent: "claude".into(),
                },
            },
            Request::RetryMachine { name: "m".into() },
            Request::View {
                project: "p".into(),
                known: 0,
            },
            Request::Facts {
                facts: Box::default(),
            },
        ];
        for request in never {
            assert!(!forwarded(&request), "{request:?}");
        }
        // Refused before it leaves.
        let (a, b) = Stream::pair().unwrap();
        drop(b);
        let mut conn = Forward(Conn::for_test(a));
        let err = conn.call(&Request::Quit, HELLO_TIME).unwrap_err();
        assert!(err.contains("doesn't send"), "{err}");
    }

    #[test]
    fn the_view_follows_what_the_subscription_tells() {
        let mut view = View::default();
        view.take_loaded("p", Vec::new());
        let feature = |slug: &str, title: &str| Feature {
            project: "p".into(),
            slug: slug.into(),
            title: title.into(),
            ..Default::default()
        };
        let held = |f: Feature, n: u64| Reply::Changed {
            held: Box::new(Held {
                feature: f,
                version: crate::flow::Version { boot: 1, n },
            }),
        };
        took(&mut view, held(feature("a", "One"), 1));
        took(&mut view, held(feature("a", "Two"), 3));
        // Sent before the one held, it came late.
        took(&mut view, held(feature("a", "Late"), 2));
        took(&mut view, held(feature("b", "Bee"), 4));
        let titles: Vec<&str> = view.features.all["p"]
            .iter()
            .map(|f| f.title.as_str())
            .collect();
        assert_eq!(titles, ["Two", "Bee"]);
        took(
            &mut view,
            Reply::Gone {
                project: "p".into(),
                slug: "a".into(),
            },
        );
        assert_eq!(view.features.all["p"].len(), 1);
        let mut mirror = crate::features::Mirror::default();
        mirror.verifying.push(("p".into(), "b".into()));
        took(
            &mut view,
            Reply::Mirror {
                mirror: Box::new(mirror),
            },
        );
        assert!(view.checks_under_way("p", "b"));
        let github = |n, at| Reply::Github {
            project: "p".into(),
            version: crate::flow::Version { boot: 1, n },
            state: Box::new(crate::github::state::GithubState {
                at,
                ..Default::default()
            }),
        };
        took(&mut view, github(5, 50));
        took(&mut view, github(4, 40));
        assert_eq!(view.github("p").map(|g| g.at), Some(50));
    }

    #[test]
    fn what_is_told_goes_as_a_line_and_only_what_may_be_forwarded() {
        let (a, b) = Stream::pair().unwrap();
        let mut to = Some(a);
        tell(&mut to, &Request::Quit);
        tell(
            &mut to,
            &Request::RefreshGithub {
                project: "p".into(),
                pulls: false,
            },
        );
        drop(to);
        let mut line = String::new();
        std::io::BufReader::new(b).read_line(&mut line).unwrap();
        let told: Request = serde_json::from_str(&line).unwrap();
        assert!(matches!(told, Request::RefreshGithub { project, .. } if project == "p"));
    }
}
