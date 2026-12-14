//! The phone view, served by the web server: a small web page of the open
//! features, the stage each is at, what waits for the user, their history
//! and stage files, and the last lines of their agents' panes.
//!
//! It runs on its own (`gerdr --web [port]`, `--phone` the same), apart from
//! the compositor, so nothing it does can hold gerdr up; a user service keeps
//! it running (see `docs/phone.md`). It is a flow view client of the flow
//! daemon (ADR 0018, `flow_link`): features and pages come from its flow
//! view, presses go as commands, an agent's chat too (`Act::Chat`). Agents'
//! panes are read from herdr here, a client's own (ADR 0016).
//!
//! It listens on localhost only: `tailscale serve` brings the tailnet's
//! requests to it over HTTPS. A request naming any other host is refused,
//! so a web page can't reach it by rebinding a name of its own to localhost.

mod chat;
mod clone;
pub(crate) mod control;
pub(crate) mod devices;
mod flow_link;
mod home;
mod manage;
mod removal;
mod repos;
pub(crate) mod sandbox_lan;
mod settings;
mod shell;
mod shell_agent;
mod shell_console;
mod shell_feature;
mod git_tab;
mod shell_review;
mod home_page;
mod setup_page;
mod shell_repos;
mod shell_new;
mod shell_settings;
mod shell_git;
pub(crate) mod web_push;

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, Once, PoisonError},
    time::Duration,
};

use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};

use crate::{
    agents::integrations::{self, ModelSwitch},
    ai_work::AgentKind,
    ai_work::panel::chat_and_screen,
    chat::{
        drive::Act,
        live::Running,
        offers::{self, Offers, Said, Told},
        screen::{self, Screen, ScreenFacts},
    },
    feature::{Feature, Stage, Status, layout, setup, store},
    features::stages::agents::{self, Gate},
    features::workspace::feature_on,
    flow::ChatOp,
    inbox::sources,
    panes::herdr::{self, AgentInfo, AgentStatus, Herdr, WorkspaceInfo},
    projects::{self, Project, WorkspaceRecord},
    text::markdown_html,
};

/// The option that runs it in place of gerdr.
pub const COMMAND: &str = "--web";
/// What it was called first: it runs the same.
pub const ALIAS: &str = "--phone";
/// The port it listens on unless told another.
const PORT: u16 = 8390;
/// The most a request's head may take.
const HEAD_LIMIT: u64 = 16 * 1024;
/// How many lines of an agent's pane are sent, unless more are asked.
const PANE_LINES: usize = 400;
/// The most lines herdr reads with their colours; past that, all of the
/// pane's scrollback is read, plain.
const PANE_STYLED_MAX: usize = 1000;
/// How many lines of a setup log are sent: its end, where it failed.
const LOG_LINES: usize = 400;
/// How many history events a feature's page gets, latest first.
const HISTORY: usize = 300;
/// The most a request's body may take.
const BODY_LIMIT: u64 = 64 * 1024;
/// The most a file sent for an agent's chat may take (`/api/file`): the
/// page scales a photo down before it sends it.
const FILE_LIMIT: u64 = 20 * 1024 * 1024;

const INDEX: &str = include_str!("../../assets/phone/index.html");
const APP_JS: &str = include_str!("../../assets/phone/app.js");
const SW_JS: &str = include_str!("../../assets/phone/sw.js");
const APP_CSS: &str = include_str!("../../assets/phone/app.css");
const ANSI_UP: &str = include_str!("../../assets/phone/ansi_up.js");
const ICON: &str = include_str!("../../dist/gerdr.svg");
const MANIFEST: &str = include_str!("../../assets/phone/manifest.webmanifest");

/// Serve the phone view on `port` (else `PORT`) until killed.
pub fn run(port: Option<&str>) {
    use tracing_subscriber::{EnvFilter, fmt};
    fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let port = match port.map(str::parse::<u16>) {
        None => PORT,
        Some(Ok(port)) => port,
        Some(Err(_)) => {
            eprintln!("gerdr --web: the port must be a number, like {PORT}");
            std::process::exit(2);
        }
    };
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!("Couldn't listen on 127.0.0.1:{port}: {err}");
            std::process::exit(1);
        }
    };
    let icons = Icons::new();
    devices::started(port);
    tracing::info!("Web view on http://127.0.0.1:{port}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let icons = icons.clone();
                std::thread::spawn(move || serve(stream, &icons));
            }
            Err(err) => tracing::warn!("Couldn't take a connection: {err}"),
        }
    }
}

/// The most event streams open at once: each holds a thread.
const STREAMS: usize = 16;
/// How often an open stream says it is there: within `devices::CONNECTED`,
/// so a page open keeps its phone connected.
const BEAT: Duration = Duration::from_secs(10);
/// How often a shell page with a console open reads it again.
const CONSOLE_BEAT: Duration = Duration::from_secs(1);
/// How often an agent tab reads its pane again, as the agent page did.
const AGENT_BEAT: Duration = Duration::from_secs(2);
/// A home setup page's, as the old page read it.
const SETUP_BEAT: Duration = Duration::from_secs(2);
/// The event streams open now.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One of at most `most` streams counted in `open`, given back when dropped.
struct Slot<'a>(&'a std::sync::atomic::AtomicUsize);

impl<'a> Slot<'a> {
    fn take(open: &'a std::sync::atomic::AtomicUsize, most: usize) -> Option<Self> {
        use std::sync::atomic::Ordering;
        (open.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < most).then_some(n + 1)
        }))
        .ok()
        .map(|_| Self(open))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// `GET /api/events`: an event each time the flow view changes, so the page
/// reads again what it shows, and a beat when nothing does; or, for a
/// shell page of `project`, its regions that changed. The flow link stays
/// up while it is open; a phone blocked meanwhile is cut off.
/// What an event stream is of.
// One per stream, moved once: its size doesn't matter.
#[allow(clippy::large_enum_variant)]
enum Watch {
    /// The old page's: an event each time the flow changes.
    Api,
    /// A shell page's regions, with the tabs its browser has open.
    Shell(shell::Place, Vec<shell::Tab>),
    /// The home page's list.
    Home,
    /// A project's home setup, by id.
    Setup(String),
}

fn events(mut stream: TcpStream, request: &Request, watch: Watch) {
    let Some(_slot) = Slot::take(&OPEN, STREAMS) else {
        tracing::warn!("Refused an event stream: {STREAMS} are open");
        return send(stream, &Reply::error(503, "Too many pages open"));
    };
    let mut down = false;
    let still = || {
        match flow_link::keep() {
            Ok(()) => down = false,
            Err(why) if !down => {
                tracing::warn!("web: an event stream can't link to the flow daemon: {why}");
                down = true;
            }
            Err(_) => {}
        }
        refuse(request).is_none()
    };
    let ended = match watch {
        Watch::Shell(place, tabs) => {
            let _git = shell_git::watch(&place.project);
            let _tab = (place.tab == Some(shell::Tab::Git) && !place.client.is_empty())
                .then(|| git_tab::show(&place.project, &place.client));
            // A console's output, an agent's pane, change with no news:
            // they are read again each beat.
            let beat = match place.tab {
                Some(shell::Tab::Console(_)) => CONSOLE_BEAT,
                Some(shell::Tab::Agent(_)) => AGENT_BEAT,
                Some(shell::Tab::Feature(_) | shell::Tab::Git | shell::Tab::Settings | shell::Tab::New) | None => BEAT,
            };
            shell::stream(&mut stream, &flow_link::CHANGES, beat, still, || {
                shell::regions(&place, &tabs)
            })
        }
        Watch::Home => shell::stream(&mut stream, &flow_link::CHANGES, BEAT, still, home_page::regions),
        // The setup's steps come with no news: read again each beat.
        Watch::Setup(id) => shell::stream(&mut stream, &flow_link::CHANGES, SETUP_BEAT, still, || {
            setup_page::regions(&id)
        }),
        Watch::Api => stream_events(&mut stream, &flow_link::CHANGES, BEAT, still),
    };
    if let Err(err) = ended {
        tracing::debug!("An event stream ended: {err}");
    }
}

const EVENTS_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
    Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
    X-Accel-Buffering: no\r\nConnection: close\r\n\r\n";

/// Write an event stream to `out`: its head and an event at once, then an
/// event each time the flow view changes, and a beat after `beat` with
/// none, while `still` says to go on and `out` takes it.
fn stream_events(
    out: &mut impl Write,
    changes: &flow_link::Changes,
    beat: Duration,
    mut still: impl FnMut() -> bool,
) -> std::io::Result<()> {
    if !still() {
        return Ok(());
    }
    let mut seen = changes.now();
    write!(out, "{EVENTS_HEAD}retry: 3000\ndata: {seen}\n\n")?;
    out.flush()?;
    loop {
        let n = changes.wait_past(seen, beat);
        if !still() {
            return Ok(());
        }
        if n > seen {
            for line in changes.said_between(seen, n) {
                write!(out, "event: said\ndata: {line}\n\n")?;
            }
            seen = n;
            write!(out, "data: {n}\n\n")?;
        } else {
            out.write_all(b": beat\n\n")?;
        }
        out.flush()?;
    }
}

/// The app's icon drawn for the home screens that want a picture.
#[derive(Clone, Default)]
struct Icons {
    touch: Vec<u8>,
    small: Vec<u8>,
    big: Vec<u8>,
}

impl Icons {
    fn new() -> Self {
        let draw = |size| {
            png(size).unwrap_or_else(|| {
                tracing::warn!("Couldn't draw the {size} px icon");
                Vec::new()
            })
        };
        Self {
            touch: draw(180),
            small: draw(192),
            big: draw(512),
        }
    }
}

fn png(size: u32) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_str(ICON, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

/// What a request is answered with.
#[derive(Debug, PartialEq)]
struct Reply {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
    /// Its page runs Datastar, whose expressions need `'unsafe-eval'`.
    eval: bool,
}

impl Reply {
    fn ok(kind: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            kind,
            body: body.into(),
            eval: false,
        }
    }

    fn json(value: &Value) -> Self {
        Self::ok("application/json", value.to_string())
    }

    fn error(status: u16, why: &str) -> Self {
        Self {
            status,
            kind: "application/json",
            body: json!({ "error": why }).to_string().into_bytes(),
            eval: false,
        }
    }
}

fn serve(stream: TcpStream, icons: &Icons) {
    if let Err(err) = stream.set_read_timeout(Some(Duration::from_secs(10))) {
        tracing::warn!("Couldn't set a timeout on a connection: {err}");
    }
    let reply = match read_request(&stream) {
        Some(request) => {
            if !host_ok(&request.host) {
                tracing::warn!("Refused a request for host {:?}", request.host);
                Reply::error(421, "This host isn't served")
            } else if let Some(refused) = refuse(&request) {
                refused
            } else if request.method == "GET" && request.target == "/api/events" {
                return events(stream, &request, Watch::Api);
            } else if request.method == "GET" && request.target.split('?').next() == Some("/events") {
                let query = parse_query(request.target.split_once('?').map_or("", |(_, q)| q));
                let watch = query.get("setup").map_or(Watch::Home, |id| Watch::Setup(id.clone()));
                return events(stream, &request, watch);
            } else if let Some((place, tabs)) = shell_events(&request) {
                return events(stream, &request, Watch::Shell(place, tabs));
            } else if request.method == "GET" {
                answer(&request.target, icons, &request.from)
            } else if request.method == "POST" && request.target.starts_with("/home?") {
                if from_datastar(&request) {
                    home_page::act(&request.target[6..], &request.body, &request.host, &request.from)
                } else {
                    Reply::error(403, "Not from the web view")
                }
            } else if request.method == "POST" && request.target.starts_with("/p/") {
                if from_datastar(&request) {
                    shell::act(&request.target, &request.body)
                } else {
                    Reply::error(403, "Not from the web view")
                }
            } else if request.method == "POST" && request.from_page {
                act(&request.target, &request.body, &request.host, &request.from)
            } else if request.method == "POST" {
                // A form of another site can't set the header: only our page does.
                Reply::error(403, "Not from the web view")
            } else {
                Reply::error(405, "Only GET and POST")
            }
        }
        None => Reply::error(400, "Bad request"),
    };
    send(stream, &reply);
}

/// Answer with `reply`, and close.
fn send(stream: TcpStream, reply: &Reply) {
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        503 => "Service Unavailable",
        404 => "Not Found",
        405 => "Method Not Allowed",
        421 => "Misdirected Request",
        _ => "Error",
    };
    let eval = if reply.eval { " 'unsafe-eval'" } else { "" };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'self'{eval}; \
         style-src 'self' 'unsafe-inline'; img-src 'self' data:\r\n\
         Connection: close\r\n\r\n",
        reply.status,
        reply.kind,
        reply.body.len()
    );
    let mut stream = stream;
    if let Err(err) = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&reply.body))
    {
        tracing::debug!("Couldn't send a reply: {err}");
    }
}

/// A request, as far as the phone view reads it.
#[derive(Debug, Default, PartialEq)]
struct Request {
    method: String,
    target: String,
    host: String,
    /// It says it comes from the phone view's page (`X-Gerdr: phone`).
    from_page: bool,
    /// Datastar sent it (`Datastar-Request: true`).
    datastar: bool,
    /// The page it says it comes from (`Origin`).
    origin: String,
    /// The tailnet address it comes from, as `tailscale serve` passes it:
    /// empty for one from this machine itself.
    from: String,
    /// Who its sender is signed in to the tailnet as.
    login: String,
    /// What its browser says it is.
    agent: String,
    body: Vec<u8>,
}

/// A request's head, and its body as long as `Content-Length` says.
fn read_request(stream: impl Read) -> Option<Request> {
    let mut reader = BufReader::new(stream.take(HEAD_LIMIT));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let mut request = Request {
        method: parts.next()?.to_owned(),
        target: parts.next()?.to_owned(),
        ..Request::default()
    };
    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("host") {
            value.clone_into(&mut request.host);
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().ok()?;
        } else if name.eq_ignore_ascii_case("x-gerdr") {
            request.from_page = value == "phone";
        } else if name.eq_ignore_ascii_case("datastar-request") {
            request.datastar = value == "true";
        } else if name.eq_ignore_ascii_case("origin") {
            value.clone_into(&mut request.origin);
        } else if name.eq_ignore_ascii_case("x-forwarded-for") {
            // The last is the one `tailscale serve` added: what came before
            // is the sender's own say.
            let last = value.rsplit(',').next().unwrap_or_default();
            last.trim().clone_into(&mut request.from);
        } else if name.eq_ignore_ascii_case("tailscale-user-login") {
            value.clone_into(&mut request.login);
        } else if name.eq_ignore_ascii_case("user-agent") {
            value.clone_into(&mut request.agent);
        }
    }
    let path = request.target.split('?').next().unwrap_or_default();
    let most = if path == "/api/file" || (path.starts_with("/p/") && path.ends_with("/file")) {
        FILE_LIMIT
    } else {
        BODY_LIMIT
    };
    if length > most {
        return None;
    }
    // The head is read: what is left to read is its body.
    reader.get_mut().set_limit(length);
    request.body = vec![0; usize::try_from(length).ok()?];
    reader.read_exact(&mut request.body).ok()?;
    Some(request)
}

/// Whether a request for `host` is one to answer: this machine by itself,
/// or its name on the tailnet.
fn host_ok(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    let name = name.to_ascii_lowercase();
    name == "localhost" || name == "127.0.0.1" || name.ends_with(".ts.net")
}

/// Whether a POST comes from a shell page of this server: Datastar sent
/// it, which another site's form can't, and its page is on our own host.
fn from_datastar(request: &Request) -> bool {
    let host = request.host.to_ascii_lowercase();
    let origin = request.origin.to_ascii_lowercase();
    let page = (origin.strip_prefix("https://")).or_else(|| origin.strip_prefix("http://"));
    request.datastar && page == Some(host.as_str())
}

/// The place of a shell page's event stream, `GET <place>/events`, and
/// the console tabs its page has open: Datastar adds its signals as
/// `?datastar={"tabs":[...]}`.
fn shell_events(request: &Request) -> Option<(shell::Place, Vec<shell::Tab>)> {
    let (path, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
    let (mobile, place) = match path.strip_prefix("/m/") {
        Some(rest) => (true, rest),
        None => (false, path.strip_prefix("/p/")?),
    };
    let place = place.strip_suffix("/events")?;
    let place = (request.method == "GET").then(|| shell::place(place)).flatten()?;
    let mut place = place;
    place.mobile = mobile;
    let mut query = parse_query(query);
    place.look = shell::Look::of(&query);
    let signals = query.remove("datastar").unwrap_or_default();
    let signals: Value = serde_json::from_str(&signals).unwrap_or_default();
    let tabs: Vec<String> = serde_json::from_value(signals["tabs"].clone()).unwrap_or_default();
    place.client = signals["gc"].as_str().unwrap_or_default().to_owned();
    // The page keeps them as its paths name them.
    Some((place, tabs.iter().filter_map(|t| shell::Tab::parse(t)).collect()))
}

/// A phone's request, written down (see `phone_devices`): refused while
/// it is blocked. One from this machine itself isn't a phone's.
fn refuse(request: &Request) -> Option<Reply> {
    if request.from.is_empty() {
        return None;
    }
    match devices::seen(&request.from, &request.agent, &request.login) {
        Ok(false) => None,
        Ok(true) => Some(Reply::error(403, "This phone is blocked in gerdr")),
        Err(err) => {
            tracing::warn!("Couldn't read the phones: {err}");
            Some(Reply::error(503, "gerdr can't read its list of phones"))
        }
    }
}

/// gerdr's live hooks, asked `what` of the flow daemon: how they stand
/// after it, with what it did said.
fn hooks(what: &str) -> Reply {
    use crate::agents::integrations::live_hooks::Ask;
    let (ask, done) = match what {
        "look" => (Ask::Look, ""),
        "add" => (Ask::Add, "Agent chats now hear their agents at once"),
        "undo" => (Ask::Undo, "gerdr's hooks are out"),
        "decline" => (Ask::Decline, "gerdr adds no hooks"),
        _ => return Reply::error(400, "Bad request"),
    };
    match flow_link::live_hooks(ask) {
        Ok(mut look) => {
            if !done.is_empty() {
                look["said"] = json!([{ "text": done, "level": "success" }]);
            }
            Reply::json(&look)
        }
        Err(why) => Reply::error(502, &why),
    }
}

fn answer(target: &str, icons: &Icons, from: &str) -> Reply {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = parse_query(query);
    let arg = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    match path {
        "/" => home_page::get(),
        "/add" => home_page::add(target.split_once('?').map_or("", |(_, q)| q)),
        // shortcut: the old page, while what isn't drawn on the server yet is there; goes in W8.
        "/old" => Reply::ok("text/html; charset=utf-8", INDEX),
        "/home-new" => setup_page::new_form(),
        path if path.starts_with("/setup/") => setup_page::get(&decode(&path[7..])),
        "/home.js" => Reply::ok("text/javascript; charset=utf-8", shell::HOME_JS),
        "/app.js" => Reply::ok("text/javascript; charset=utf-8", APP_JS),
        "/app.css" => Reply::ok("text/css; charset=utf-8", APP_CSS),
        "/datastar.js" => Reply::ok("text/javascript; charset=utf-8", shell::DATASTAR),
        "/shell.css" => Reply::ok("text/css; charset=utf-8", shell::SHELL_CSS),
        "/composer.js" => Reply::ok("text/javascript; charset=utf-8", shell::COMPOSER),
        "/feature.js" => Reply::ok("text/javascript; charset=utf-8", shell::FEATURE_JS),
        "/git.js" => Reply::ok("text/javascript; charset=utf-8", shell::GIT_JS),
        "/settings.js" => Reply::ok("text/javascript; charset=utf-8", shell::SETTINGS_JS),
        "/new.js" => Reply::ok("text/javascript; charset=utf-8", shell::NEW_JS),
        "/feature.css" => Reply::ok("text/css; charset=utf-8", shell::FEATURE_CSS),
        "/m" => home_page::get(),
        path if path.starts_with("/p/") || path.starts_with("/m/") => match shell::place(&path[3..]) {
            Some(mut place) => {
                place.mobile = path.starts_with("/m/");
                place.look = shell::Look::of(&query);
                shell::get(&place)
            }
            None => Reply::error(404, "Not found"),
        },
        "/theme.css" => Reply::ok("text/css; charset=utf-8", crate::chrome::web_css()),
        "/ansi_up.js" => Reply::ok("text/javascript; charset=utf-8", ANSI_UP),
        "/icon.svg" => Reply::ok("image/svg+xml", ICON),
        "/icon-180.png" => Reply::ok("image/png", icons.touch.clone()),
        "/icon-192.png" => Reply::ok("image/png", icons.small.clone()),
        "/icon-512.png" => Reply::ok("image/png", icons.big.clone()),
        "/manifest.webmanifest" => Reply::ok("application/manifest+json", MANIFEST),
        "/api/features" => all_features(),
        "/api/projects" => manage::list(),
        "/api/project" => manage::page(arg("p")),
        "/api/console" => manage::console(arg("p"), arg("c")),
        "/api/repo" => repos::page(arg("p"), arg("r"), arg("f")),
        "/api/home" => home::page(arg("p")),
        "/api/hooks" => hooks("look"),
        "/api/folders" => manage::folders(arg("d")),
        "/api/new" => new_offer(),
        "/api/settings" => settings::page(arg("p")),
        "/api/issues" => issues(arg("p")),
        "/api/pulls" => pulls(arg("p")),
        "/api/feature" => feature_page(arg("p"), arg("s"), arg("stage").parse().ok()),
        "/api/doc" => doc(arg("p"), arg("s"), arg("f")),
        "/api/diff" => diff(arg("p"), arg("s"), arg("repo"), arg("file")),
        "/api/image" => image(arg("p"), arg("s"), arg("f")),
        "/api/pane" => pane(arg("p"), arg("s"), arg("pane"), arg("lines")),
        "/api/commands" => commands(arg("p"), arg("s"), arg("pane")),
        "/sw.js" => Reply::ok("text/javascript; charset=utf-8", SW_JS),
        "/api/push" => match web_push::public_key() {
            Ok(key) => Reply::json(&json!({ "key": key, "on": web_push::claim(arg("e"), from) })),
            Err(why) => Reply::error(500, &why),
        },
        _ => Reply::error(404, "Nothing here"),
    }
}

/// A phone asks for notifications, or no more: `{subscription, on}`, the
/// subscription as its browser's `toJSON` gives it. Notes go out from the
/// phone view's address on `host`, for the phone at `from`.
fn push(body: &[u8], host: &str, from: &str) -> Reply {
    #[derive(serde::Deserialize)]
    struct Keys {
        p256dh: String,
        auth: String,
    }
    #[derive(serde::Deserialize)]
    struct Sub {
        endpoint: String,
        keys: Keys,
    }
    #[derive(serde::Deserialize)]
    struct Ask {
        subscription: Sub,
        on: bool,
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(body) else {
        return Reply::error(400, "Bad request");
    };
    let sub = web_push::Subscription {
        endpoint: ask.subscription.endpoint,
        p256dh: ask.subscription.keys.p256dh,
        auth: ask.subscription.keys.auth,
        origin: format!("https://{host}"),
        device: from.to_owned(),
    };
    match web_push::subscribe(sub, ask.on) {
        Ok(()) => Reply::json(&json!({ "on": ask.on })),
        Err(why) => Reply::error(400, &why),
    }
}

fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect()
}

/// `text` with its `%XX` escapes and `+` decoded.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A press from the page: `/api/new`, `/api/press`, `/api/button` and
/// `/api/send-back` go to the flow daemon as commands, `/api/settings` as a
/// project's settings changed, `/api/answer` to the
/// gerdr on the desktop, `/api/agent` to the agent's pane.
fn act(target: &str, body: &[u8], host: &str, from: &str) -> Reply {
    if target == "/api/push" {
        return push(body, host, from);
    }
    if let Some(query) = target.strip_prefix("/api/file?") {
        let name = parse_query(query).remove("name").unwrap_or_default();
        return match crate::chat::files::save(&name, body) {
            Ok(path) => Reply::json(&json!({ "path": path })),
            Err(why) => {
                tracing::warn!("a file sent from the phone: {why}");
                Reply::error(500, &format!("Couldn't save the file: {why}"))
            }
        };
    }
    if target == "/api/push-test" {
        let note = web_push::Note {
            title: "gerdr".into(),
            body: "Notifications work.".into(),
            tag: "test".into(),
            url: "/".into(),
        };
        return match web_push::send_all(&note) {
            Ok(0) => Reply::error(400, "No phone asked for notifications"),
            Ok(n) => Reply::json(
                &json!({ "said": [{ "text": format!("Sent to {n}"), "level": "success" }] }),
            ),
            Err(why) => Reply::error(502, &format!("Couldn't send: {why}")),
        };
    }
    let Ok(Value::Object(mut args)) = serde_json::from_slice::<Value>(body) else {
        return Reply::error(400, "Bad request");
    };
    let asked = args.remove("asked").unwrap_or_default();
    let reply = args.remove("reply").unwrap_or_default();
    let answers = args.remove("answers");
    // How many letters of a model menu's search go before what is typed.
    let erase = args.get("erase").and_then(Value::as_u64).unwrap_or(0);
    let mut text = |name: &str| match args.remove(name) {
        Some(Value::String(text)) => text,
        _ => String::new(),
    };
    let (project, slug) = (text("p"), text("s"));
    match target {
        "/api/settings" => settings::change(&project, Value::Object(args)),
        "/api/new" => create(&project, Value::Object(args)),
        "/api/project-add" => manage::add(&text("folder"), &text("name")),
        "/api/project-clone" => clone::project(&text("url"), &text("into"), &text("name")),
        "/api/home-look" => {
            let (name, folder) = (text("name"), text("folder"));
            home::look(&name, &folder, &text("repos"))
        }
        "/api/home-start" => {
            let (toml, agents, github_name) = (text("toml"), text("agents"), text("github_name"));
            let author = crate::projects::home_setup::Author {
                name: text("author_name"),
                email: text("author_email"),
            };
            let edits = home::Edits {
                toml,
                agents,
                commit: bools(args.get("commit")),
                author,
                github: args.get("github").and_then(Value::as_bool) == Some(true),
                owner: args.get("owner").and_then(Value::as_u64).unwrap_or(0) as usize,
                github_name,
            };
            home::start(&project, edits)
        }
        "/api/hooks" => hooks(&text("what")),
        "/api/home" => {
            let (what, url) = (text("what"), text("url"));
            home::act(&project, &what, &url, &bools(args.get("ticked")))
        }
        "/api/missing" => {
            let (what, seen) = (text("what"), text("seen"));
            let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
            clone::act(&project, &what, confirm, &seen)
        }
        "/api/project-rename" => manage::rename(&project, &text("name")),
        "/api/project-forget" => {
            let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
            manage::forget(&project, confirm)
        }
        "/api/run" => {
            let (what, command, seen) = (text("what"), text("c"), text("seen"));
            let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
            manage::run(&project, &what, &command, confirm, &seen)
        }
        "/api/repo" => {
            let (repo, what, branch, msg) = (text("r"), text("what"), text("branch"), text("msg"));
            let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
            let done = repos::act(&project, &repo, &what, branch.trim(), msg.trim(), confirm);
            // The phone's git tab shows it at once.
            flow_link::CHANGES.bump();
            done
        }
        "/api/review" => review(&project, Value::Object(args)),
        "/api/press" => press(&project, &slug, &Value::Object(args)),
        "/api/button" => match args.get("button").and_then(Value::as_u64) {
            Some(id) => match handed_back(id) {
                Some(Handed::Flow(button)) => said_reply(do_button(button)),
                Some(Handed::Setting(change)) => said_reply(settings::undo(change)),
                None => Reply::json(&json!({ "error": "That button is gone: look again" })),
            },
            None => Reply::error(400, "Bad request"),
        },
        "/api/send-back" => send_back(&project, &slug, &text("text")),
        "/api/doc-comment" => doc_comment(&project, &slug, &Value::Object(args)),
        "/api/doc-approve" => {
            let name = text("f");
            let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
            doc_approve(&project, &slug, &name, confirm)
        }
        "/api/code-review" => code_review(&project, &slug, &Value::Object(args)),
        "/api/remove" => {
            let flag = |name| args.get(name).and_then(Value::as_bool) == Some(true);
            removal::remove(&project, &slug, flag("confirm"), flag("force"))
        }
        "/api/restore" => removal::restore(&project, &slug),
        "/api/ship" => {
            let Ok(asked) = serde_json::from_value(asked) else {
                return Reply::error(400, "Bad request");
            };
            ship(&project, &slug, &asked, &text("message"))
        }
        "/api/answer" => {
            let Ok(reply) = serde_json::from_value(reply) else {
                return Reply::error(400, "Bad request");
            };
            let answers = answers.and_then(|a| serde_json::from_value(a).ok());
            let (pane, ask) = (text("pane"), text("ask"));
            let op = ChatOp::Answer {
                ask,
                reply,
                answers,
            };
            agent_chat(&project, &slug, &pane, op, "Couldn't answer")
        }
        "/api/agent" => {
            let (pane, line, key) = (text("pane"), text("text"), text("key"));
            let mode = text("mode");
            if !mode.is_empty() {
                return agent_mode(&project, &slug, &pane, &mode);
            }
            let picked = text("model");
            if !picked.is_empty() {
                return agent_model(&project, &slug, &pane, &picked);
            }
            let effort = text("effort");
            if !effort.is_empty() {
                return agent_effort(&project, &slug, &pane, &effort);
            }
            if !text("compact").is_empty() {
                return agent_compact(&project, &slug, &pane);
            }
            let auto = text("auto_approve");
            if !auto.is_empty() {
                return agent_auto_approve(&project, &slug, &pane, auto == "on");
            }
            if !text("compact_send").is_empty() {
                return agent_compact_send(&project, &slug, &pane, &line);
            }
            if !text("take_back").is_empty() {
                return agent_take_back(&project, &slug, &pane);
            }
            let (row, typed) = (text("pick"), text("type"));
            if !row.is_empty() || !typed.is_empty() || erase > 0 {
                return agent_menu(&project, &slug, &pane, &row, &typed, erase);
            }
            agent_input(&project, &slug, &pane, &line, &key)
        }
        _ => Reply::error(404, "Nothing here"),
    }
}

/// What came of a press done here: what the flow said, a question it asks,
/// or why not.
#[derive(Debug, Default, PartialEq)]
struct Went {
    said: Vec<Value>,
    asks: Option<Value>,
    error: Option<String>,
}

fn said_reply(said: Went) -> Reply {
    match said.error {
        Some(why) => Reply::json(&json!({ "error": why })),
        None => Reply::json(&json!({ "said": said.said, "asks": said.asks })),
    }
}

/// A list of true and false a page sent; anything else is false.
fn bools(value: Option<&Value>) -> Vec<bool> {
    (value.and_then(Value::as_array).into_iter().flatten())
        .map(|b| b.as_bool() == Some(true))
        .collect()
}

fn refused(why: String) -> Reply {
    said_reply(Went {
        error: Some(why),
        ..Went::default()
    })
}

/// A toast's level as the page's styles name it.
fn level_word(level: crate::ui::toast::Level) -> &'static str {
    use crate::ui::toast::Level;
    match level {
        Level::Info => "info",
        Level::Success => "success",
        Level::Warning => "warning",
        Level::Error => "error",
    }
}

/// What flow effect `effect` says, as a toast of the page; none for what
/// shows a desktop's tab or page.
pub(crate) fn said_json(effect: crate::flow::engine::Effect) -> Option<Value> {
    use crate::{flow::engine::Effect, ui::toast::Level};
    let (text, level, button) = match effect {
        Effect::Say {
            text,
            level,
            button,
        } => (text, level, button),
        Effect::Shipped { text, .. }
        | Effect::ReviewPosted { text, .. }
        | Effect::WorktreesBack { text, .. }
        | Effect::FeatureRemoved { text, .. } => (text, Level::Success, None),
        Effect::ShipFailed { text, .. } => (text, Level::Error, None),
        _ => return None,
    };
    let button = button.and_then(|(label, b)| button_json(&label, &b));
    Some(json!({ "text": text, "level": level_word(level), "button": button }))
}

/// A flow button as the page offers it on a toast: a link for what it
/// shows, a press for what it does; none for one the page can't do.
/// shortcut: Pause agents has no command yet: left off the page.
fn button_json(label: &str, button: &crate::flow::button::Button) -> Option<Value> {
    use crate::flow::button::{Button, Target};
    let link = |parts: &[&str]| {
        let parts: Vec<String> = parts.iter().map(|p| encode(p)).collect();
        format!("#/{}", parts.join("/"))
    };
    Some(match button {
        Button::Act { .. } | Button::FixAgent { .. } => {
            json!({ "label": label, "flow": hand_out(Handed::Flow(button.clone())) })
        }
        Button::Open(Target::Doc {
            project,
            slug,
            file,
        }) => match file.name() {
            Some(name) => json!({ "label": label, "href": link(&["doc", project, slug, name]) }),
            None => json!({ "label": label, "href": link(&["f", project, slug]) }),
        },
        Button::Open(Target::SetupLog { project, slug }) => {
            json!({ "label": label, "href": link(&["doc", project, slug, setup::LOG]) })
        }
        Button::Open(Target::SandboxLog { project, slug }) => {
            let name = crate::features::SANDBOX_LOG;
            json!({ "label": label, "href": link(&["doc", project, slug, name]) })
        }
        Button::Open(Target::Feature { project, slug }) => {
            json!({ "label": label, "href": link(&["f", project, slug]) })
        }
        Button::Open(Target::Checks { project, .. }) => {
            json!({ "label": label, "href": link(&["settings", project]) })
        }
        Button::PauseAgents => return None,
    })
}

/// How long a toast's button handed to the page can be pressed.
const HANDED_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// What a toast's button does, pressed on a page.
#[derive(Clone, Debug, PartialEq)]
enum Handed {
    Flow(crate::flow::button::Button),
    /// A project's setting, put back as it was.
    Setting(crate::projects::settings_rows::Change),
}

/// The buttons handed to pages, by the id the page sends back: a page
/// presses only what it was offered, never a command of its own making.
static HANDED: LazyLock<Mutex<Handing>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Handing {
    next: u64,
    out: HashMap<u64, (std::time::Instant, Handed)>,
}

/// Keep `button` for a page to press: its id.
fn hand_out(button: Handed) -> u64 {
    let mut handed = HANDED.lock().unwrap_or_else(PoisonError::into_inner);
    let now = std::time::Instant::now();
    handed
        .out
        .retain(|_, (at, _)| now.duration_since(*at) < HANDED_FOR);
    handed.next += 1;
    let id = handed.next;
    handed.out.insert(id, (now, button));
    id
}

/// The button handed out as `id`, taken: none once pressed or too old.
fn handed_back(id: u64) -> Option<Handed> {
    let mut handed = HANDED.lock().unwrap_or_else(PoisonError::into_inner);
    let (at, button) = handed.out.remove(&id)?;
    (at.elapsed() < HANDED_FOR).then_some(button)
}

/// `text` with what a link's part can't hold escaped.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Have the flow do `acts` to feature `slug` of `project`, in turn, the
/// next only once the one before was done (not refused, not answering
/// false, nor warning): what it said, the question it asks (`confirm`:
/// answered by its button, Go or `other`, as the phone asked the user
/// first), or why not.
fn run_acts(project: &str, slug: &str, acts: Vec<crate::flow::Act>, confirm: Option<bool>) -> Went {
    use crate::flow::{Act, Reply as Flow, engine::Effect};
    let mut out = Went::default();
    for act in acts {
        // These answer why not, if not.
        let answers_why = matches!(
            act,
            Act::Research { .. }
                | Act::StopResearch { .. }
                | Act::DocComment { .. }
                | Act::CodeComment { .. }
                | Act::CodeReviewFixes { .. }
        );
        let (said, value) = match flow_link::command(project, slug, act) {
            Ok(Flow::Done { said, value, .. }) => (said, value),
            Ok(Flow::Refused { why, level }) => {
                let level = match level {
                    crate::flow::Level::Success => "success",
                    crate::flow::Level::Notice => "info",
                    crate::flow::Level::Warning => "warning",
                    crate::flow::Level::Error => "error",
                };
                out.said.push(json!({ "text": why, "level": level }));
                return out;
            }
            Ok(Flow::Error { why }) | Err(why) => {
                out.error = Some(why);
                return out;
            }
            Ok(other) => {
                tracing::warn!("web: a command answered {other:?}");
                out.error = Some("The flow daemon answered something unexpected".into());
                return out;
            }
        };
        let mut stop = value == Value::Bool(false);
        if answers_why && let Some(why) = value.as_str() {
            out.said.push(json!({ "text": why, "level": "warning" }));
            stop = true;
        }
        for effect in said {
            let effect = match effect {
                Effect::Ask(ask) => {
                    match confirm {
                        None => {
                            let other = ask.other.as_ref().map(|(label, _)| label.clone());
                            out.asks = Some(json!({
                                "title": ask.title, "body": ask.body, "go": ask.go, "other": other,
                            }));
                        }
                        Some(other) => {
                            let then = match (other, ask.other) {
                                (true, Some((_, b))) => b,
                                _ => ask.then,
                            };
                            let done = do_button(then);
                            out.said.extend(done.said);
                            out.error = out.error.or(done.error);
                        }
                    }
                    continue;
                }
                effect => effect,
            };
            // What shows a desktop's tab or page has nothing to show here.
            let Some(line) = said_json(effect) else {
                continue;
            };
            // Not done, as it says: what comes after it isn't either.
            stop |= matches!(line["level"].as_str(), Some("warning" | "error"));
            out.said.push(line);
        }
        if stop {
            break;
        }
    }
    out
}

/// Do flow button `button`, pressed on the page: its command, or the fix
/// round's agent picked and the round started again.
fn do_button(button: crate::flow::button::Button) -> Went {
    use crate::flow::{Act, button::Button};
    match button {
        Button::Act { project, slug, act } => run_acts(&project, &slug, vec![act], None),
        Button::FixAgent {
            project,
            slug,
            fresh,
            again,
        } => {
            let go = again.act();
            let picked = Act::FreshFixes {
                fresh,
                picked: true,
            };
            run_acts(&project, &slug, vec![picked, go], None)
        }
        Button::Open(_) | Button::PauseAgents => Went {
            error: Some("Not from the web view".into()),
            ..Went::default()
        },
    }
}

/// Ship feature `slug` as its Ship sheet on the page showed it (`asked`),
/// the squash committed with `message`: the command a desktop's sheet sends.
fn ship(project: &str, slug: &str, asked: &crate::features::Asked, message: &str) -> Reply {
    let store = projects::Store::load().0;
    match flow_link::with_view(|v| v.web_ship_go(&store, project, slug, asked, message)) {
        Err(why) => Reply::error(502, &why),
        Ok(Err(why)) => Reply::json(&json!({ "error": why })),
        Ok(Ok(act)) => said_reply(run_acts(project, slug, vec![act], None)),
    }
}

/// What a press of the page's button names, as found on its feature's page.
enum Pressed {
    Acts(Vec<crate::flow::Act>),
    /// The Ship sheet to ask with, `.1` sent before it asks.
    Ship(Value, Vec<crate::flow::Act>),
    /// Asked first: these words, then `.1` once the user said Go; `.2`
    /// goes before it asks.
    Asks(Value, Vec<crate::flow::Act>, Vec<crate::flow::Act>),
    Refused(String),
}

/// Press button `id` of the page of `stage` of feature `slug` (`args`, as
/// the page sends them): a command, as a desktop sends it. A review
/// reopened reads its pull requests' CI first, here (ADR 0012).
fn press(project: &str, slug: &str, args: &Value) -> Reply {
    use crate::features::{WebPress, starting_press};
    let id = args["id"].as_str().unwrap_or_default();
    let stage = args["stage"].as_u64().and_then(|n| usize::try_from(n).ok());
    let confirm = args["confirm"].as_bool().unwrap_or(false);
    let other = args["other"].as_bool().unwrap_or(false);
    let text = args["text"].as_str().unwrap_or_default().trim();
    let store = projects::Store::load().0;
    // What the desktop says after it is read from how things stood before.
    let (mut before, mut pick, mut reads) = (Vec::new(), None, Vec::new());
    let found = flow_link::with_view(|view| {
        use crate::features::PanelOutcome as O;
        let (before, pick, reads) = (&mut before, &mut pick, &mut reads);
        let feature = view.feature(project, slug);
        if let Some(machine) = feature.and_then(|f| f.writer.as_deref()) {
            let why = format!("{machine} writes it: act there, or take it over on the desktop");
            return Pressed::Refused(why);
        }
        if feature.is_none()
            && let Some(s) = view.starting(project, slug)
        {
            let Some(act) = starting_press(s, id) else {
                return Pressed::Refused("That button isn't on its page any more".into());
            };
            let start = |act| crate::flow::Act::Starting { act };
            return match s.asks(act) {
                None => Pressed::Acts(vec![start(act)]),
                Some((title, body, go)) => {
                    let asks = json!({ "title": title, "body": body, "go": go, "other": null });
                    // Ending a start stops it, as the desktop's confirm does.
                    let stop = start(crate::features::starting::Act::Stop);
                    Pressed::Asks(asks, vec![stop], Vec::new())
                }
            };
        }
        let (outcome, asks) = match view.phone_button(&store, project, slug, stage, id) {
            Err(why) => return Pressed::Refused(why),
            Ok((outcome, asks, _)) => (outcome, asks),
        };
        *before = view.suggestion_states(project, slug);
        *pick = match outcome {
            O::PickAgent(stage, _) | O::PickModel(stage) | O::PickEffort(stage) => Some(stage),
            _ => None,
        };
        // A pick's empty answer is the agent's own default.
        let picks = matches!(outcome, O::PickModel(_) | O::PickEffort(_));
        if asks.is_some() && text.is_empty() && !picks {
            return Pressed::Refused("Write what it asks for first".into());
        }
        let press = match view.web_press(&store, project, slug, &outcome, text) {
            WebPress::CiFirst { reads: ci, then } => {
                *reads = ci;
                *then
            }
            press => press,
        };
        match press {
            WebPress::Acts(acts) => Pressed::Acts(acts),
            WebPress::Asks {
                title,
                body,
                go,
                acts,
                first,
            } => {
                let asks = json!({ "title": title, "body": body, "go": go, "other": null });
                Pressed::Asks(asks, acts, first)
            }
            WebPress::Ship {
                title,
                body,
                message,
                asked,
                first,
            } => {
                let sheet = json!({
                    "title": title,
                    "body": body,
                    "message": message,
                    "field": "Commit message",
                    "go": "Ship",
                    "asked": asked,
                });
                Pressed::Ship(sheet, first)
            }
            WebPress::Refused(why) => Pressed::Refused(why),
            WebPress::CiFirst { .. } => Pressed::Refused("Reopen it again".into()),
        }
    });
    // Its checks failing, it isn't reviewed again: its CI is its Verify.
    if matches!(found, Ok(Pressed::Acts(_) | Pressed::Asks(..)))
        && let Some(why) = crate::feature::pr::ci_refusals(&reads)
    {
        return Reply::json(&json!({ "error": why }));
    }
    match found {
        Err(why) => Reply::error(502, &why),
        Ok(Pressed::Refused(why)) => Reply::json(&json!({ "error": why })),
        Ok(Pressed::Asks(asks, _, first)) if !confirm => {
            let went = run_acts(project, slug, first, None);
            match went.error {
                Some(why) => Reply::json(&json!({ "error": why })),
                None => Reply::json(&json!({ "said": went.said, "asks": asks })),
            }
        }
        Ok(Pressed::Ship(sheet, first)) => {
            let went = run_acts(project, slug, first, None);
            match went.error {
                Some(why) => Reply::json(&json!({ "error": why })),
                None => Reply::json(&json!({ "said": went.said, "ship": sheet })),
            }
        }
        Ok(Pressed::Asks(_, acts, _)) => {
            if let Some(why) = acts
                .iter()
                .find_map(|a| code_review_refusal(project, slug, a))
            {
                return Reply::json(&json!({ "error": why }));
            }
            let mut went = run_acts(project, slug, acts, None);
            said_after(project, slug, &store, &before, pick, &mut went);
            said_reply(went)
        }
        Ok(Pressed::Acts(acts)) => {
            if let Some(why) = acts
                .iter()
                .find_map(|a| code_review_refusal(project, slug, a))
            {
                return Reply::json(&json!({ "error": why }));
            }
            let mut went = run_acts(project, slug, acts, confirm.then_some(other));
            said_after(project, slug, &store, &before, pick, &mut went);
            said_reply(went)
        }
    }
}

/// Why `act` can't approve feature `slug`'s Code review now, as a desktop's
/// Approve asks it (`FeatureOf::gate`) of the diff the daemon reads now;
/// none for another act.
fn code_review_refusal(project: &str, slug: &str, act: &crate::flow::Act) -> Option<String> {
    use crate::flow::Act;
    let (Act::ReadAndTick { stage } | Act::Approve { stage }) = act else {
        return None;
    };
    if *stage != Stage::CodeReview {
        return None;
    }
    match flow_link::diff_of(project, slug, None, None) {
        Ok(diff) => diff["refusal"].as_str().map(str::to_owned),
        Err(why) => Some(why),
    }
}

/// Feature `slug`'s diff for its Code review page (`Request::DiffOf`): of
/// `repo`'s `file`, its hunks too.
fn diff(project: &str, slug: &str, repo: &str, file: &str) -> Reply {
    let only = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let (repo, file) = (only(repo), only(file));
    match flow_link::diff_of(project, slug, repo.as_deref(), file.as_deref()) {
        Ok(mut diff) => {
            let n = diff["counts"]["comments"].as_u64().unwrap_or(0) as usize;
            diff["words"] = json!({
                "clear": "Clear review",
                "clearAsk": crate::features::clear_ask(n),
                "add": "Comment",
                "edit": "Edit comment",
                "delete": "Delete",
                "deleteAsk": "Delete this comment?",
                "field": "Your comment",
                "general": "Add comment",
                "generalField": "What should change?",
                "file": "Comment on file",
            });
            Reply::json(&diff)
        }
        Err(why) => Reply::error(502, &why),
    }
}

/// A press on a feature's Code review page (`args`: `op` and what it
/// takes): a comment added, edited or deleted, the review cleared (asked
/// first on the page), a file ticked viewed, Approve (refused as a
/// desktop's is, by the gate), the comments sent to fix, or where fixes go.
fn code_review(project: &str, slug: &str, args: &Value) -> Reply {
    use crate::flow::Act;
    let writer = flow_link::with_view(|v| v.feature(project, slug).map(|f| f.writer.clone()));
    match writer {
        Err(why) => return Reply::error(502, &why),
        Ok(None) => return Reply::error(404, "No such feature"),
        Ok(Some(Some(machine))) => {
            let why = format!("{machine} writes it: act there, or take it over on the desktop");
            return Reply::json(&json!({ "error": why }));
        }
        Ok(Some(None)) => {}
    }
    let acts = match args["op"].as_str().unwrap_or_default() {
        "viewed" => {
            let file = (
                args["key"].as_str().unwrap_or_default().to_owned(),
                args["blob"].as_str().map(str::to_owned),
                args["dirty"].as_bool().unwrap_or(false),
            );
            if file.0.is_empty() {
                return Reply::error(400, "Bad request");
            }
            vec![Act::Viewed {
                files: vec![file],
                one: true,
            }]
        }
        "approve" => {
            let act = Act::ReadAndTick {
                stage: Stage::CodeReview,
            };
            if let Some(why) = code_review_refusal(project, slug, &act) {
                return Reply::json(&json!({ "error": why }));
            }
            vec![act]
        }
        "fixes" => vec![Act::CodeReviewFixes {
            unplanned: args["unplanned"].as_bool().unwrap_or(false),
        }],
        "agent" => vec![Act::FreshFixes {
            fresh: args["fresh"].as_bool().unwrap_or(false),
            picked: true,
        }],
        _ => match flow_link::with_view(|v| v.web_code_comment(project, slug, args)) {
            Err(why) => return Reply::error(502, &why),
            Ok(Err(why)) => return Reply::json(&json!({ "error": why })),
            Ok(Ok(act)) => vec![act],
        },
    };
    let confirm = args["confirm"].as_bool() == Some(true);
    said_reply(run_acts(
        project,
        slug,
        acts,
        confirm.then_some(args["other"].as_bool() == Some(true)),
    ))
}

/// Approve feature `slug`'s file `name` waiting for review, from its page:
/// asked first as the desktop's review asks (`confirm`: the user said Go).
fn doc_approve(project: &str, slug: &str, name: &str, confirm: bool) -> Reply {
    use crate::features::WebPress;
    let store = projects::Store::load().0;
    let pressed = flow_link::with_view(|v| v.web_doc_approve(&store, project, slug, name));
    let acts = match pressed {
        Err(why) => return Reply::error(502, &why),
        Ok(WebPress::Refused(why)) => return Reply::json(&json!({ "error": why })),
        Ok(WebPress::CiFirst { .. } | WebPress::Ship { .. }) => {
            return Reply::json(&json!({ "error": "Approve it on the desktop" }));
        }
        Ok(WebPress::Acts(acts)) => acts,
        Ok(WebPress::Asks {
            title,
            body,
            go,
            acts,
            first,
        }) => {
            if confirm {
                acts
            } else {
                let went = run_acts(project, slug, first, None);
                let asks = json!({ "title": title, "body": body, "go": go, "other": null });
                return match went.error {
                    Some(why) => Reply::json(&json!({ "error": why })),
                    None => Reply::json(&json!({ "said": went.said, "asks": asks })),
                };
            }
        }
    };
    said_reply(run_acts(project, slug, acts, None))
}

/// What the desktop says after a press that `went` well, the flow said
/// nothing of: a suggestion decided (from how they stood `before`), or a
/// pick of `stage`'s agent that the open one doesn't take.
fn said_after(
    project: &str,
    slug: &str,
    store: &projects::Store,
    before: &[(String, crate::feature::plan_review::State)],
    pick: Option<Stage>,
    went: &mut Went,
) {
    let bad = |s: &Value| matches!(s["level"].as_str(), Some("warning" | "error"));
    if went.error.is_some() || went.asks.is_some() || went.said.iter().any(bad) {
        return;
    }
    let more = flow_link::with_view(|view| {
        let mut said = Vec::new();
        if let Some((text, button)) = view.suggestions_said(project, slug, before) {
            let button = button.and_then(|(label, b)| button_json(&label, &b));
            said.push(json!({ "text": text, "level": "success", "button": button }));
        }
        if let Some(text) = pick.and_then(|s| view.picked_notice(store, project, slug, s)) {
            said.push(json!({ "text": text, "level": "info" }));
        }
        said
    });
    went.said.extend(more.unwrap_or_default());
}

/// Send feature `slug`'s file waiting for review back to its agent, with
/// `text` and the line comments saved on it.
fn send_back(project: &str, slug: &str, text: &str) -> Reply {
    let found = flow_link::with_view(|view| {
        let feature = view.feature(project, slug);
        if let Some(machine) = feature.and_then(|f| f.writer.as_deref()) {
            return Err(format!(
                "{machine} writes it: act there, or take it over on the desktop"
            ));
        }
        view.web_send_back(project, slug, text)
    });
    match found {
        Err(why) => Reply::error(502, &why),
        Ok(Err(why)) => Reply::json(&json!({ "error": why })),
        Ok(Ok(acts)) => said_reply(run_acts(project, slug, acts, None)),
    }
}

/// Start the feature the page asked for (`args`, a `WebNew`: its title,
/// the repositories it changes and their bases, linked projects', its idea,
/// Discover's agent, or the issue it starts from): its page opens at once,
/// and shows the start's steps.
fn create(project: &str, args: Value) -> Reply {
    let Ok(ask) = serde_json::from_value::<crate::features::WebNew>(args) else {
        return Reply::error(400, "Bad request");
    };
    let store = projects::Store::load().0;
    let title = match &ask.issue {
        Some(issue) => issue.key.clone(),
        None => ask.title.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    let made = flow_link::with_view(|view| view.phone_make(&store, project, ask));
    let act = match made {
        Err(why) => return Reply::error(502, &why),
        Ok(Err(why)) => return Reply::json(&json!({ "error": why })),
        Ok(Ok(act)) => act,
    };
    match flow_link::command(project, "", act) {
        Ok(crate::flow::Reply::Done { value, .. }) => match value.as_str() {
            Some(slug) => Reply::json(&crate::features::begun(project, slug)),
            None => {
                Reply::json(&json!({ "error": format!("\u{201c}{title}\u{201d} wasn't begun") }))
            }
        },
        Ok(crate::flow::Reply::Refused { why, .. } | crate::flow::Reply::Error { why }) => {
            Reply::json(&json!({ "error": why }))
        }
        Ok(other) => Reply::error(502, &format!("The flow daemon answered {other:?}")),
        Err(why) => Reply::error(502, &why),
    }
}

/// `reply` with what the phone's Send does (`compact_first`, as gerdr's
/// chat decides it from `context` and the settings' limit), whether a
/// reply waits for the compact, words given back, and what came of what
/// was typed to it (`told`, `write`), as `answer` (`Request::Chat`) says.
fn with_compact_send(
    mut reply: Value,
    answer: &Value,
    context: Option<&crate::ai_work::context::Context>,
    compact: bool,
) -> Value {
    let limit = crate::config::load().chat.compact_above;
    let first = crate::chat::compact_send::compact_first(context, limit, compact, "");
    reply["compact_first"] = json!(first);
    reply["held"] = json!(answer["held"].as_bool().unwrap_or(false));
    reply["given_back"] = answer["given_back"].clone();
    reply["told"] = answer["told"].clone();
    reply["write"] = json!(answer["write"].as_bool().unwrap_or(false));
    if let Some(context) = context {
        reply["context"] = json!(context.said_over(limit));
        reply["context_over"] = json!(context.over(limit));
    }
    reply
}

/// How long agent pane `pane` of `project`'s turn has run, in seconds,
/// while it works (`status`) and asks nothing (`unasked`), as its chat says
/// it: its user's last words in `items` date the turn, else when this
/// server first saw it working (`chat::Turn`).
fn turn_took(
    project: &str,
    pane: &str,
    status: Option<AgentStatus>,
    unasked: bool,
    items: Option<&[crate::chat::Item]>,
) -> Option<u64> {
    static TURNS: LazyLock<Mutex<HashMap<(String, String), crate::chat::Turn>>> =
        LazyLock::new(Mutex::default);
    let now = crate::ai_work::now_ms();
    let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    let key = (project.to_owned(), pane.to_owned());
    let Some(status) = status else {
        turns.remove(&key);
        return None;
    };
    let turn = turns.entry(key).or_default();
    turn.note(status, now);
    if status != AgentStatus::Working || !unasked {
        return None;
    }
    let since = turn.since(items.unwrap_or_default())?;
    Some(now.saturating_sub(since) / 1000)
}

/// The models the CLI that lists its own lists (`chat::model::read_from`),
/// read once on a thread of their own: none till then, or when it failed.
fn listed_models() -> Value {
    static LISTED: LazyLock<Mutex<Option<Vec<Value>>>> = LazyLock::new(Mutex::default);
    static READ: Once = Once::new();
    READ.call_once(|| {
        let Some(base) = crate::chat::model::read_from() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("web models".into())
            .spawn(move || {
                let agent = integrations::by_command(base);
                match agent.list_models(base) {
                    Ok(offers) => {
                        let listed = (offers.iter())
                            .map(|o| json!({ "id": o.id, "name": o.name }))
                            .collect();
                        *LISTED.lock().unwrap_or_else(PoisonError::into_inner) = Some(listed);
                    }
                    Err(why) => tracing::warn!("web: reading {base}'s models: {why}"),
                }
            });
        if let Err(err) = spawned {
            tracing::warn!("web: reading the models: {err}");
        }
    });
    let listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    json!(listed.clone().unwrap_or_default())
}

/// The models a pane's chat offers (`offers`), for an agent switched by a
/// typed line, the one it is on, and that one's id among them: `[models,
/// model, model_id]`. Empty for an agent gerdr can't switch so.
fn pane_models(offers: Option<&Offers>) -> [Value; 3] {
    let Some(offers) = offers.filter(|o| o.models.how.typed()) else {
        return [json!([]), Value::Null, Value::Null];
    };
    let listed: Vec<Value> = (offers.models.list.iter())
        .map(|o| json!({ "id": o.id, "name": o.name }))
        .collect();
    [
        json!(listed),
        json!(offers.models.on),
        json!(offers.model_id()),
    ]
}

/// The models gerdr read from an agent's CLI, as `pane_ask` gives them.
fn read_models(read: &Value) -> Vec<crate::features::stages::models::Offer> {
    (read.as_array().into_iter().flatten())
        .filter_map(|o| {
            Some(crate::features::stages::models::Offer {
                id: o["id"].as_str()?.to_owned(),
                name: o["name"].as_str()?.to_owned(),
            })
        })
        .collect()
}

/// Type `line` to an agent of feature `slug` (with no `slug`, of a
/// workspace: see `agent_of`), Enter after it, or press `key`, or type a
/// menu's number; `close` closes a feature agent's pane, as closing its
/// tab on the desktop does: a research agent that answered nothing.
fn agent_input(project: &str, slug: &str, pane: &str, line: &str, key: &str) -> Reply {
    let found = match agent_of(project, slug, pane) {
        Ok((found, _)) => found,
        Err(reply) => return reply,
    };
    // A side question (`/btw …`) is followed for its answer by whoever
    // types it. Line breaks stay: pasted, they don't send it (see `chat_send`).
    if !line.trim().is_empty() {
        let act = Act::Line(line.trim().to_owned());
        return agent_act(project, slug, pane, act, "Not sent");
    }
    if key == "close" && !slug.is_empty() {
        let project = found;
        let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
        return match herdr.pane_close(pane) {
            Ok(()) => Reply::json(&json!({ "said": [] })),
            Err(err) => Reply::error(502, &format!("Couldn't reach the agent: {err}")),
        };
    }
    let Some(key) = crate::chat::drive::key_named(key) else {
        return Reply::error(400, "Nothing to send");
    };
    // The free-answer row picked: the reply box takes the answer once the
    // pane's read says so (`write`).
    agent_act(project, slug, pane, Act::Answer(key), "Not sent")
}

/// Switch the agent in `pane` to mode `want`, as the desktop chat does
/// (the agent driver). Answers once its screen shows it, or why not.
fn agent_mode(project: &str, slug: &str, pane: &str, want: &str) -> Reply {
    let act = Act::Mode {
        want: want.to_owned(),
    };
    let failed = format!("Couldn't switch the agent to {want}");
    agent_act(project, slug, pane, act, &failed)
}

/// Switch the agent in `pane` to model `id`, as the desktop chat does: its
/// own `/model` line typed.
fn agent_model(project: &str, slug: &str, pane: &str, id: &str) -> Reply {
    let failed = format!("Couldn't switch the agent to {id}");
    agent_act(project, slug, pane, Act::Model(id.to_owned()), &failed)
}

/// Do `act` on the agent in `pane` through the agent driver; a refusal
/// said after `failed`. What it comes to later shows on the pane's next
/// read (`told`).
fn agent_act(project: &str, slug: &str, pane: &str, act: Act, failed: &str) -> Reply {
    if let Err(refusal) = crate::chat::drive::given(&act) {
        return Reply::error(refusal.status(), &format!("{failed}: {refusal}"));
    }
    agent_chat(project, slug, pane, ChatOp::Drive(act), failed)
}

/// Have the agent in `pane` (of feature `slug`, else of a workspace) do
/// `op`, as its chat would: a command the flow daemon does, or the desktop
/// running the project's flow (`Act::Chat`). A refusal said after
/// `failed`; what it answers is the reply's `text`.
fn agent_chat(project: &str, slug: &str, pane: &str, op: ChatOp, failed: &str) -> Reply {
    let project = match agent_of(project, slug, pane) {
        Ok((project, _)) => project,
        Err(reply) => return reply,
    };
    let act = crate::flow::Act::Chat {
        pane: pane.to_owned(),
        op,
    };
    match flow_link::command(&project.id, "", act) {
        Ok(crate::flow::Reply::Done { value, .. }) => {
            Reply::json(&json!({ "said": [], "text": value }))
        }
        Ok(crate::flow::Reply::Refused { why, .. } | crate::flow::Reply::Error { why }) => {
            Reply::error(409, &format!("{failed}: {why}"))
        }
        Ok(other) => Reply::error(502, &format!("The flow daemon answered {other:?}")),
        Err(why) => Reply::error(502, &format!("{failed}: {why}")),
    }
}

/// Set the effort of the agent in `pane` to `level`, as the desktop chat
/// does: typed or picked in its own menu, `level` fitted to those it has.
fn agent_effort(project: &str, slug: &str, pane: &str, level: &str) -> Reply {
    let act = Act::Effort(level.to_owned());
    agent_act(project, slug, pane, act, "Couldn't set the effort")
}

/// Have the agent in `pane` compact its context, as the desktop chat's
/// Compact does (`chat::commands::compact_now`).
fn agent_compact(project: &str, slug: &str, pane: &str) -> Reply {
    agent_act(project, slug, pane, Act::Compact, "Couldn't compact")
}

/// Have the agent in `pane` approve every tool itself (`on`), or ask again,
/// as the desktop chat's Auto-approve does.
fn agent_auto_approve(project: &str, slug: &str, pane: &str, on: bool) -> Reply {
    agent_act(
        project,
        slug,
        pane,
        Act::AutoApprove(on),
        "Couldn't switch auto-approve",
    )
}

/// Have the agent in `pane` compact its context, then send `line` ("Compact
/// and send"): held till the compact is done.
fn agent_compact_send(project: &str, slug: &str, pane: &str, line: &str) -> Reply {
    if line.trim().is_empty() {
        return Reply::error(400, "Nothing to send");
    }
    let op = ChatOp::CompactSend {
        text: line.trim().to_owned(),
    };
    agent_chat(project, slug, pane, op, "Couldn't compact")
}

/// Take back the reply held for the compact of the agent in `pane`: its
/// words (`text`) when the flow daemon held it; a desktop holding it puts
/// them back in its own chat.
fn agent_take_back(project: &str, slug: &str, pane: &str) -> Reply {
    agent_chat(
        project,
        slug,
        pane,
        ChatOp::TakeBack,
        "Couldn't take it back",
    )
}

/// In the model menu of the agent in `pane` (`model_menu`): pick the row
/// labelled `row`, its arrow moved onto it on the screen as it is now, then
/// Enter; or take back `erase` letters of its search and type `typed`.
fn agent_menu(project: &str, slug: &str, pane: &str, row: &str, typed: &str, erase: u64) -> Reply {
    let Ok(erase) = u8::try_from(erase) else {
        return Reply::error(400, "Not a search");
    };
    match row.is_empty() {
        true => {
            let typed = typed.to_owned();
            let act = Act::Search { erase, typed };
            agent_act(project, slug, pane, act, "Couldn't search")
        }
        false => {
            let failed = format!("Couldn't pick {row}");
            agent_act(project, slug, pane, Act::Pick(row.to_owned()), &failed)
        }
    }
}

/// The model or effort menu agent `kind` shows on its screen (`facts`),
/// as the page draws it (`{ask, rows: [{label, detail, at}], sideways}`),
/// or null. Nothing for an agent without one.
fn pane_menu(kind: Option<AgentKind>, facts: &ScreenFacts) -> Value {
    if !kind.is_some_and(|k| integrations::caps(k).model == ModelSwitch::OwnMenu) {
        return Value::Null;
    }
    let menu = facts.own_menu.as_ref().map(|m| {
        let rows: Vec<Value> = (m.choices.iter())
            .map(|c| json!({ "label": c.label, "detail": c.detail, "at": c.picked }))
            .collect();
        let ask: Vec<&str> = m.ask.iter().map(|(text, _)| text.as_str()).collect();
        json!({ "ask": ask, "rows": rows, "sideways": m.sideways, "search": m.search })
    });
    menu.unwrap_or(Value::Null)
}

/// What a new feature can be started on: each project with a workspace
/// folder, its repositories as the new feature dialog finds them, and the
/// agents gerdr may run its Discover on.
fn new_offer() -> Reply {
    Reply::json(&new_offer_value())
}

/// What a new feature can be started on: each project's repositories,
/// bases, agents, or why it can't take one.
fn new_offer_value() -> Value {
    let store = projects::Store::load().0;
    let ids: Vec<String> = store.projects.iter().map(|p| p.id.clone()).collect();
    let (mut agents, error) = match flow_link::with_view(|v| v.phone_new_offer(&store, &ids)) {
        Ok(answer) => (answer, None),
        Err(why) => (Value::Null, Some(why)),
    };
    let projects: Vec<Value> = (store.projects.iter())
        .map(|p| {
            let mut entry = json!({ "id": p.id, "name": p.name });
            let (dirs, ignore, bases) = crate::features::root_search(p);
            let found = match dirs.first() {
                None => Err("It has no workspace folder".to_owned()),
                Some(from) => layout::find_project_root(from, &dirs, &[], &ignore, &bases),
            };
            match found {
                Ok(root) => {
                    entry["multi"] = root.multi.into();
                    let names: Vec<&str> = root.repos.iter().map(|r| r.name.as_str()).collect();
                    entry["repos"] = names.into();
                    // The base each starts from as found, and its branches
                    // to pick another, as the dialog's base column offers.
                    let bases: serde_json::Map<String, Value> = (root.repos.iter())
                        .map(|r| {
                            let branches = layout::branches_of(&r.main).unwrap_or_default();
                            (
                                r.name.clone(),
                                json!({ "base": r.base, "branches": branches }),
                            )
                        })
                        .collect();
                    entry["bases"] = bases.into();
                }
                Err(why) => entry["error"] = why.into(),
            }
            entry["agents"] = agents["agents"][&p.id].take();
            entry
        })
        .collect();
    json!({ "projects": projects, "error": error })
}

/// The open pull requests of each repository of `project` on GitHub, as
/// the review dialog lists them: the user's own first, then the newest.
fn pulls(project: &str) -> Reply {
    let Ok(project) = project_of(project) else {
        return Reply::error(404, "gerdr has no such project");
    };
    let root = match crate::features::project_root(&project) {
        Ok(root) => root,
        Err(why) => return Reply::json(&json!({ "repos": [], "error": why })),
    };
    let repos: Vec<Value> = std::thread::scope(|scope| {
        let reads: Vec<_> = (root.repos.iter())
            .map(|r| {
                (
                    r,
                    scope.spawn(|| crate::feature::pr::open_pulls(&r.main, None)),
                )
            })
            .collect();
        (reads.into_iter())
            .map(|(r, read)| match read.join() {
                Ok(Ok(pulls)) => {
                    let pulls: Vec<Value> = (pulls.iter())
                        .map(|p| {
                            json!({ "number": p.number, "title": p.title, "head_ref": p.head_ref,
                                "author": p.author, "draft": p.draft, "mine": p.mine, "failed": p.failed })
                        })
                        .collect();
                    json!({ "repo": r.name, "pulls": pulls })
                }
                Ok(Err(why)) => json!({ "repo": r.name, "pulls": [], "error": why }),
                Err(_) => json!({ "repo": r.name, "pulls": [], "error": "reading it failed" }),
            })
            .collect()
    });
    Reply::json(&json!({ "repos": repos }))
}

/// Start the review of the pull requests the page picked (`args`: each
/// pick's repository, number and head branch, a title, the AI review's
/// agent), as the review dialog does: of the project's repositories as
/// found now. One whose required checks failed isn't reviewed (ADR 0012).
fn review(project: &str, args: Value) -> Reply {
    #[derive(serde::Deserialize)]
    struct Picked {
        repo: String,
        number: u64,
        #[serde(default)]
        head_ref: String,
    }
    #[derive(serde::Deserialize)]
    struct Ask {
        picks: Vec<Picked>,
        #[serde(default)]
        title: String,
        #[serde(default)]
        reviewer: Option<String>,
    }
    let Ok(ask) = serde_json::from_value::<Ask>(args) else {
        return Reply::error(400, "Bad request");
    };
    if ask.picks.is_empty() {
        return Reply::json(&json!({ "error": "Pick a pull request to review" }));
    }
    let Ok(p) = project_of(project) else {
        return Reply::error(404, "gerdr has no such project");
    };
    let root = match crate::features::project_root(&p) {
        Ok(root) => root,
        Err(why) => return Reply::json(&json!({ "error": why })),
    };
    let mut picks = Vec::new();
    for picked in ask.picks {
        let Some(repo) = root.repos.iter().find(|r| r.name == picked.repo) else {
            return Reply::json(
                &json!({ "error": format!("It has no repository {}", picked.repo) }),
            );
        };
        let web = crate::git::web_url(&repo.main);
        let Some((host, slug)) = web
            .as_deref()
            .and_then(crate::github::ci::github_repository)
        else {
            return Reply::json(&json!({ "error": format!("{} isn't on GitHub", repo.name) }));
        };
        picks.push(crate::features::pr::review::Pick {
            project: None,
            repo: repo.name.clone(),
            main: repo.main.clone(),
            host,
            slug,
            number: picked.number,
            head_ref: picked.head_ref,
        });
    }
    let reads: Vec<(PathBuf, String, u64)> = (picks.iter())
        .map(|p| {
            (
                p.main.clone(),
                crate::feature::pr::repo_arg(&p.host, &p.slug),
                p.number,
            )
        })
        .collect();
    if let Some(why) = crate::feature::pr::ci_refusals(&reads) {
        return Reply::json(&json!({ "error": why }));
    }
    let reviewer = ask.reviewer.filter(|r| !r.trim().is_empty());
    let act = crate::flow::Act::StartReview {
        root: Box::new(root),
        links: Vec::new(),
        picks,
        title: ask.title.trim().to_owned(),
        reviewer,
    };
    match flow_link::command(&p.id, "", act) {
        Ok(crate::flow::Reply::Done { value, .. }) => {
            let said = [json!({ "text": "Starting the review", "level": "success" })];
            Reply::json(&json!({ "slug": value, "said": said }))
        }
        Ok(crate::flow::Reply::Refused { why, .. } | crate::flow::Reply::Error { why }) => {
            Reply::json(&json!({ "error": why }))
        }
        Ok(other) => Reply::error(502, &format!("The flow daemon answered {other:?}")),
        Err(why) => Reply::error(502, &why),
    }
}

/// The open issues assigned to the user that a feature of `project` can
/// start from, as its inbox reads them: on GitHub in its repositories, its
/// ticket boards, Linear, and its team's ready ones. Read now: it takes as
/// long as the trackers do.
fn issues(project: &str) -> Reply {
    use crate::inbox::issues::{self, GhRepo, IssuesState};
    let store = projects::Store::load().0;
    let Some(p) = store.project(project) else {
        return Reply::error(404, "gerdr has no such project");
    };
    let (dirs, ignore, bases) = crate::features::root_search(p);
    let found = match dirs.first() {
        None => Err("It has no workspace folder".to_owned()),
        Some(from) => layout::find_project_root(from, &dirs, &[], &ignore, &bases),
    };
    let mut github: Vec<GhRepo> = Vec::new();
    for repo in found.map(|root| root.repos).unwrap_or_default() {
        let web = crate::git::web_url(&repo.main);
        let Some((host, slug)) = web
            .as_deref()
            .and_then(crate::github::ci::github_repository)
        else {
            continue;
        };
        if !github.iter().any(|r| r.host == host && r.slug == slug) {
            github.push(GhRepo {
                root: repo.main,
                host,
                slug,
            });
        }
    }
    let home = crate::projects::home::of(p).map(|h| crate::projects::home::team_dir(&h));
    let linear = crate::config::load().linear;
    let read = issues::read_all(github, p.tickets.clone(), linear, home);
    let errors: Vec<String> = (read.github.iter().map(|(_, r)| r))
        .chain(read.tickets.iter().map(|(_, r)| r))
        .chain(read.linear.iter())
        .chain(read.ready.iter())
        .filter_map(|r| r.as_ref().err().cloned())
        .collect();
    let state = IssuesState {
        last: read,
        ..Default::default()
    };
    let listed: Vec<&issues::Issue> = (state.issues().into_iter())
        .filter(|i| !i.umbrella())
        .collect();
    Reply::json(&json!({ "issues": listed, "errors": errors }))
}

/// The projects gerdr keeps, as saved.
fn projects() -> Vec<Project> {
    listed().0
}

/// Every project, and why none are listed when the store can't be read
/// (the log has the reason).
fn listed() -> (Vec<Project>, Option<&'static str>) {
    let (store, loaded) = projects::Store::load();
    let error = (loaded == projects::Loaded::Failed)
        .then_some("Couldn't read gerdr's projects, so none are listed. gerdr's log says why.");
    (store.projects, error)
}

/// How the flow view says the agent in `pane` of `project` does, while it
/// is there (ADR 0016: the same for every client).
fn pane_status(view: &crate::flow::view::View, project: &str, pane: &str) -> Option<AgentStatus> {
    let key = crate::agents::AgentKey::Herdr(pane.to_owned());
    let (status, there) = view.agent_key_state(project, &key);
    there.then(|| status.unwrap_or(AgentStatus::Unknown))
}

/// Every agent of a project's session, and its workspaces; an error when
/// its session can't be asked.
fn session_agents(session: &str) -> Result<(Vec<AgentInfo>, Vec<WorkspaceInfo>), String> {
    let mut herdr = Herdr::on_socket(herdr::socket_path(session));
    Ok((herdr.agent_list()?, herdr.workspace_list()?))
}

/// The agents of `agents` that aren't `features`' (a project's): in no
/// feature's workspace, nor one of a feature's own panes. Each with the
/// name of its workspace, if herdr has it. A workspace's folder is the
/// project's record of it (`records`), else the one gerdr gave herdr: a
/// restored herdr server keeps no metadata.
fn workspace_agents<'a>(
    agents: &'a [AgentInfo],
    workspaces: &'a [WorkspaceInfo],
    records: &[WorkspaceRecord],
    features: &[Feature],
) -> Vec<(&'a AgentInfo, Option<&'a str>)> {
    let feature_pane =
        |pane: &str| (features.iter()).any(|f| agent_panes(f).any(|(_, p, _)| p == pane));
    (agents.iter())
        .filter(|a| !feature_pane(&a.pane_id))
        .filter_map(|a| {
            let ws = workspaces.iter().find(|w| w.workspace_id == a.workspace_id);
            let record = |w: &WorkspaceInfo| {
                let r = records.iter().find(|r| r.mirrors(&w.workspace_id));
                r.map(|r| r.dir.clone())
            };
            let dir = ws.and_then(|w| record(w).or_else(|| w.dir()));
            match dir.is_some_and(|d| feature_on(features, &d).is_some()) {
                true => None,
                false => Some((a, ws.map(|w| w.label.as_str()))),
            }
        })
        .collect()
}

/// What the phone calls a workspace's agent: its workspace, then its name.
fn workspace_agent_label(agent: &AgentInfo, workspace: Option<&str>) -> String {
    match workspace {
        Some(w) => format!("{w} · {}", agent.label()),
        None => agent.label().to_owned(),
    }
}

/// The agent in `pane` of `project` the phone may read and type to, and
/// what to call it: one of feature `slug`'s agents; with no `slug`, any
/// agent herdr runs in the project's session. Never a plain shell.
fn agent_of(project: &str, slug: &str, pane: &str) -> Result<(Project, String), Reply> {
    if !slug.is_empty() {
        let (project, f) = find(project, slug)?;
        let found = agent_panes(&f).find(|(_, p, _)| *p == pane);
        let (label, _, _) =
            found.ok_or_else(|| Reply::error(404, "Not one of this feature's agents"))?;
        return Ok((project, label));
    }
    let project = project_of(project)?;
    let (agents, workspaces) = session_agents(&project.session)
        .map_err(|err| Reply::error(502, &format!("Couldn't ask herdr: {err}")))?;
    let agent = (agents.iter().find(|a| a.pane_id == pane))
        .ok_or_else(|| Reply::error(404, "No such agent"))?;
    let ws = workspaces
        .iter()
        .find(|w| w.workspace_id == agent.workspace_id);
    let label = workspace_agent_label(agent, ws.map(|w| w.label.as_str()));
    Ok((project, label))
}

/// Every open feature of every project, the ones waiting for the user
/// first, with their cards; and each project's agents in workspaces of no
/// feature, as herdr has them here.
fn all_features() -> Reply {
    let store = projects::Store::load().0;
    let listed = flow_link::with_view(|view| {
        let mut features = Vec::new();
        let mut all = Vec::new();
        for project in &store.projects {
            let mine = view.features.all.get(&project.id).cloned();
            let mine = mine.unwrap_or_default();
            let status = |pane: &str| pane_status(view, &project.id, pane);
            let open = mine.iter().filter(|f| f.status == Status::Open);
            features.extend(open.map(|f| summary(project, f, &status)));
            all.push(mine);
        }
        features.sort_by_key(|f| {
            let waits = f["waits"]["since"].as_u64();
            let updated = f["updated"].as_u64().unwrap_or(0);
            (waits.is_none(), waits.unwrap_or(0), u64::MAX - updated)
        });
        add_cards(view, &store, &mut features);
        (features, all)
    });
    let (features, all) = match listed {
        Ok(listed) => listed,
        Err(why) => return Reply::error(502, &why),
    };
    let mut others = Vec::new();
    for (project, all) in store.projects.iter().zip(&all) {
        let session = session_agents(&project.session);
        let Ok((agents, workspaces)) = &session else {
            // Normal for a project gerdr isn't running.
            continue;
        };
        let found = workspace_agents(agents, workspaces, &project.workspaces, all);
        let theirs: Vec<Value> = (found.into_iter())
            .map(|(a, ws)| {
                json!({
                    "pane": a.pane_id,
                    "label": workspace_agent_label(a, ws),
                    "workspace": ws,
                    "name": a.label(),
                    "title": a.shown_title(),
                    "status": status_word(a.agent_status),
                })
            })
            .collect();
        if !theirs.is_empty() {
            let entry =
                json!({ "project": project.id, "projectName": project.name, "agents": theirs });
            others.push(entry);
        }
    }
    Reply::json(&json!({
        "features": features,
        "agents": others,
        "problems": [],
        "now": crate::sys::clock::now_secs(),
    }))
}

/// Put on each of `features` its sidebar card as gerdr draws it (marks,
/// line, tone), from the flow view.
fn add_cards(view: &crate::flow::view::View, store: &projects::Store, features: &mut [Value]) {
    let asked: Vec<(String, String)> = (features.iter())
        .map(|f| {
            let part = |k: &str| f[k].as_str().unwrap_or_default().to_owned();
            (part("project"), part("slug"))
        })
        .collect();
    let mut cards = view.phone_cards(store, &asked);
    for (f, (project, slug)) in features.iter_mut().zip(&asked) {
        f["card"] = cards["cards"][format!("{project}/{slug}")].take();
    }
}

/// What the list shows of feature `f`; `status`: how its agent in a pane
/// does, while there.
fn summary(project: &Project, f: &Feature, status: &dyn Fn(&str) -> Option<AgentStatus>) -> Value {
    let current = f.current();
    let stages: Vec<Value> = Stage::ALL
        .into_iter()
        .map(|s| json!({ "label": s.label(), "done": f.is_done(s), "now": Some(s) == current }))
        .collect();
    // shortcut: no manual test counts here (they need the criteria read),
    // so a Manual test gate isn't shown; read them if that one is missed.
    let waits = agents::gate_of(f, |_| None).map(|(stage, since, kind)| {
        let gate = Gate {
            project: project.id.clone(),
            slug: f.slug.clone(),
            title: f.title.clone(),
            stage,
            since,
            kind,
        };
        let (title, next, _) = sources::gate_words(&gate);
        json!({ "title": title, "next": next, "since": since })
    });
    let last = f.history.last();
    json!({
        "project": project.id,
        "projectName": project.name,
        "slug": f.slug,
        "title": f.title,
        "stage": current.map_or("Shipped", Stage::label),
        "stages": stages,
        "waits": waits,
        "agents": agents(f, status),
        "updated": last.map_or(f.created, |e| e.at),
        "last": last.map(|e| e.what.clone()),
    })
}

/// Feature `f`'s agents with a pane on this machine: their names, panes and
/// when they started.
fn agent_panes(f: &Feature) -> impl Iterator<Item = (String, &str, u64)> {
    let stage_runs = f
        .runs
        .iter()
        .filter(|(_, run)| run.machine.is_none())
        .filter_map(|(stage, run)| {
            Some((
                format!("{} · {}", stage.label(), run.agent),
                run.pane.as_deref()?,
                run.started,
            ))
        });
    let own = f
        .own_agents
        .iter()
        .filter_map(|run| Some((run.name(), run.pane.as_deref()?, run.started)));
    let research = f.research.iter().filter_map(|r| {
        let label = format!("Research R{} · {}", r.id, r.agent);
        Some((label, r.pane.as_deref()?, r.started.unwrap_or_default()))
    });
    stage_runs.chain(own).chain(research)
}

/// Feature `f`'s agents still in a pane here, with how they do.
fn agents(f: &Feature, status: &dyn Fn(&str) -> Option<AgentStatus>) -> Vec<Value> {
    agent_panes(f)
        .filter_map(|(label, pane, started)| {
            let status = status(pane)?;
            Some(json!({
                "label": label,
                "pane": pane,
                "status": status_word(status),
                "started": started,
            }))
        })
        .collect()
}

fn status_word(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Working => "working",
        AgentStatus::Blocked => "waiting for you",
        AgentStatus::Done => "done",
        AgentStatus::Idle => "idle",
        AgentStatus::Unknown => "unknown",
    }
}

fn project_of(id: &str) -> Result<Project, Reply> {
    (projects().into_iter().find(|p| p.id == id))
        .ok_or_else(|| Reply::error(404, "No such project"))
}

/// Feature `slug` of `project`, as the flow view has it.
fn find(project: &str, slug: &str) -> Result<(Project, Feature), Reply> {
    let project = project_of(project)?;
    let feature = flow_link::with_view(|v| v.feature(&project.id, slug).cloned())
        .map_err(|why| Reply::error(502, &why))?
        .ok_or_else(|| Reply::error(404, "No such feature"))?;
    Ok((project, feature))
}

/// The page of a feature being made, from gerdr's `offer` for it.
fn starting_of(mut offer: Value, project_name: &str) -> Option<Value> {
    let starting = offer["starting"].take();
    starting
        .is_object()
        .then(|| json!({ "starting": starting, "projectName": project_name }))
}

/// Feature `slug`'s Code review figures as the flow daemon reads its diff
/// (`Request::DiffOf`), the desktop's open review's: only while it is at
/// Code review or that page is asked (`stage`), as the read is whole.
fn code_counts(
    project: &str,
    slug: &str,
    stage: Option<usize>,
) -> Option<crate::features::stages::code_review::Counts> {
    let at = |s: Option<Stage>| s == Some(Stage::CodeReview);
    let asked = stage.and_then(|i| Stage::ALL.get(i).copied());
    let now = flow_link::with_view(|v| v.feature(project, slug).and_then(Feature::current));
    if !at(asked) && !(asked.is_none() && at(now.ok().flatten())) {
        return None;
    }
    let diff = flow_link::diff_of(project, slug, None, None)
        .inspect_err(|why| tracing::warn!("web: {project}/{slug}: Code review's figures: {why}"))
        .ok()?;
    let n = |k: &str| diff["counts"][k].as_u64().unwrap_or(0) as usize;
    Some(crate::features::stages::code_review::Counts {
        files: n("files"),
        viewed: n("viewed"),
        changed: n("changed"),
        comments: n("comments"),
    })
}

/// A feature's page: what the list shows, its history, and the page of
/// its `stage` (by its place in `Stage::ALL`, else the one it is at) as
/// gerdr's feature tab says it, with that stage's files. A feature being
/// made shows its start's steps.
fn feature_page(project: &str, slug: &str, stage: Option<usize>) -> Reply {
    let project = match project_of(project) {
        Ok(project) => project,
        Err(reply) => return reply,
    };
    let store = projects::Store::load().0;
    // shortcut: no tail of the stage agent's pane on its card (a desktop
    // shows one only for the feature its tab shows); read it here if missed.
    let code_counts = code_counts(&project.id, slug, stage);
    let client = || crate::features::page_state::ClientPage {
        code_review: code_counts
            .as_ref()
            .and_then(crate::features::stages::code_review::line),
        code_counts,
        ..Default::default()
    };
    let built = flow_link::with_view(|view| {
        let offer = view.phone_offer(&store, &project.id, slug, stage, client());
        let Some(f) = view.feature(&project.id, slug) else {
            return Err(offer);
        };
        let status = |pane: &str| pane_status(view, &project.id, pane);
        let mut page = summary(&project, f, &status);
        add_cards(view, &store, std::slice::from_mut(&mut page));
        let touched = f.touched().next().is_some();
        page["removal"] = removal::offer(f);
        Ok((page, offer, fix_plan_waits(f), f.history.clone(), touched))
    });
    let (mut page, mut offer, waits, history, touched) = match built {
        Err(why) => return Reply::error(502, &why),
        Ok(Err(offer)) => {
            return match starting_of(offer, &project.name) {
                Some(page) => Reply::json(&page),
                None => Reply::error(404, "No such feature"),
            };
        }
        Ok(Ok(built)) => built,
    };
    let history: Vec<Value> = (history.iter().rev().take(HISTORY))
        .map(|e| json!({ "at": e.at, "what": e.what }))
        .collect();
    page["history"] = history.into();
    let mut shown = offer["page"].take();
    // Code review's page opens its code (`#/review`), once there is some.
    let stage = (shown["stage"].as_u64()).and_then(|i| Stage::ALL.get(i as usize).copied());
    shown["review_code"] = (touched && stage == Some(Stage::CodeReview)).into();
    add_files(
        &mut shown,
        &store::dir(None, &project.id, slug),
        waits,
        (&project.id, slug),
    );
    // The file waiting for review takes line comments where it shows.
    let Value::Object(parts) = &mut shown else {
        return Reply::error(502, "The page came without its sections");
    };
    let docs = (parts.iter_mut())
        .filter(|(k, _)| *k == "sections" || *k == "files")
        .filter_map(|(_, v)| v.as_array_mut())
        .flatten()
        .filter(|d| d["html"].is_string());
    for d in docs {
        let name = d["name"].as_str().unwrap_or_default().to_owned();
        if let Ok(Some(review)) =
            flow_link::with_view(|v| v.web_doc_review(&project.id, slug, &name))
        {
            d["review"] = review;
        }
    }
    page["page"] = shown;
    page["offer"] = offer;
    page["now"] = crate::sys::clock::now_secs().into();
    Reply::json(&page)
}

/// A stage's pages, the one to read first first: its own files' (as its
/// start over archives them), then what else goes with it. Those a fix
/// round or a merge writes go with the stages that ask for one.
fn stage_files(stage: Stage) -> Vec<&'static str> {
    let fix_plan = crate::feature::fix_round::FILE;
    let also: &[&str] = match stage {
        Stage::Discover => &["decisions.md", "idea.md"],
        Stage::Plan | Stage::PlanReview => &[],
        Stage::Build | Stage::Verify | Stage::AiReview | Stage::CodeReview => &[fix_plan],
        Stage::ManualTest => &[crate::feature::verify::EVIDENCE, fix_plan],
        Stage::Ship => &["summary.md"],
    };
    let own = stage.facts().files().filter(|n| n.ends_with(".md"));
    own.chain(also.iter().copied()).collect()
}

/// The stage file `name` goes with, if any: research's with Discover's,
/// a merge's conflicts with Ship's.
fn file_stage(name: &str) -> Option<Stage> {
    if name.starts_with("research") {
        return Some(Stage::Discover);
    }
    if name.starts_with("conflicts-") {
        return Some(Stage::Ship);
    }
    Stage::ALL
        .into_iter()
        .find(|s| stage_files(*s).contains(&name))
}

/// The files shown folded under Latest files, not as a page's doc: what
/// a check or a fix round left, the fix plan first.
const FOLDED: [&str; 2] = [crate::feature::fix_round::FILE, "evidence.md"];

/// Whether `f`'s fix plan waits for the user: written, not yet made.
fn fix_plan_waits(f: &Feature) -> bool {
    f.fix_round.as_ref().is_some_and(|r| {
        !r.fixes_stopped() && r.phase == crate::feature::fix_round::FixPhase::Ready
    })
}

/// Put the files of stage page `page` on it: the one to read in its doc
/// section, rendered, where gerdr's page has one; else the stage's first,
/// after all else, unless the page already says what it holds (Build's
/// milestones, Ship's recap). The others go under Latest files: the fix
/// plan and evidence there rendered, folded, the plan open while it
/// `waits`; the rest named, to open: the stage's others and those of no
/// stage.
fn add_files(page: &mut Value, dir: &Path, waits: bool, (project, slug): (&str, &str)) {
    let stage = (page["stage"].as_u64()).and_then(|i| Stage::ALL.get(i as usize).copied());
    let names = docs(dir);
    let mine_too = |n: &str| stage.is_some_and(|s| stage_files(s).contains(&n));
    let mut mine: Vec<&String> = names
        .iter()
        .filter(|n| {
            stage.is_some_and(|s| file_stage(n) == Some(s))
                || file_stage(n).is_none()
                || mine_too(n)
        })
        .collect();
    let order = |n: &str| (stage.map(stage_files).unwrap_or_default().iter()).position(|x| *x == n);
    let first = |n: &str| (FOLDED.iter().position(|x| *x == n)).unwrap_or(usize::MAX);
    mine.sort_by_key(|n| (first(n), order(n).unwrap_or(usize::MAX)));
    let Some(sections) = page["sections"].as_array_mut() else {
        return;
    };
    let kind = |s: &Value, k: &str| s["kind"].as_str() == Some(k);
    let folded = |s: &Value| FOLDED.contains(&s["name"].as_str().unwrap_or_default());
    // Code review's fix plan goes with the files, as on the other pages.
    sections.retain(|s| !(kind(s, "doc") && folded(s)));
    // Verify's and AI review's files are what a check or a fix round left:
    // under Latest files, not shown as the page's.
    let said = matches!(stage, Some(Stage::Verify | Stage::AiReview))
        || sections
            .iter()
            .any(|s| kind(s, "milestones") || kind(s, "recap"));
    if !said && !sections.iter().any(|s| kind(s, "doc")) {
        let first = (mine.iter()).find(|n| order(n).is_some() && !FOLDED.contains(&n.as_str()));
        sections.extend(first.map(|n| json!({ "kind": "doc", "name": n })));
    }
    let read_into = |s: &mut Value, name: &str| {
        let text = (doc_name_ok(name))
            .then(|| inside(dir, name))
            .flatten()
            .and_then(|path| std::fs::read_to_string(path).ok());
        match text {
            Some(text) => s["html"] = doc_html(project, slug, &text).into(),
            None => s["error"] = format!("Couldn't read {name}").into(),
        }
    };
    let mut read = Vec::new();
    for s in sections.iter_mut().filter(|s| kind(s, "doc")) {
        let name = s["name"].as_str().unwrap_or_default().to_owned();
        read_into(s, &name);
        read.push(name);
    }
    mine.retain(|n| !read.contains(n));
    let mut files: Vec<Value> = (mine.into_iter())
        .map(|n| {
            let mut file = json!({ "name": n });
            if FOLDED.contains(&n.as_str()) {
                read_into(&mut file, n);
                file["open"] = (waits && n == crate::feature::fix_round::FILE).into();
            }
            file
        })
        .collect();
    // What setup printed, where a failed one is set up again.
    if matches!(stage, Some(Stage::Build | Stage::Verify)) && dir.join(setup::LOG).is_file() {
        files.push(json!({ "name": setup::LOG }));
    }
    page["files"] = files.into();
}

/// The markdown files in a feature's folder, by name: not the copies kept
/// of a stage's file as written and as approved.
fn docs(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| doc_name_ok(n))
        .filter(|n| !n.ends_with("-written.md") && !n.ends_with("-approved.md"))
        .collect();
    names.sort();
    names
}

/// Whether `name` is a markdown file name, with no way out of the folder.
fn doc_name_ok(name: &str) -> bool {
    name.ends_with(".md")
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The last lines of a log, as a block of code to render.
fn log_block(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let last = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    // A fence longer than any run of backticks in it.
    let mut fence = "```".to_owned();
    while last.contains(&fence) {
        fence.push('`');
    }
    format!("{fence}\n{last}\n{fence}\n")
}

/// Markdown `text` of feature `slug`'s folder as HTML: its images from the
/// folder, through `/api/image`, and none from elsewhere.
fn doc_html(project: &str, slug: &str, text: &str) -> String {
    doc_html_boxed(project, slug, text, &[])
}

/// File `name` of feature `slug`'s folder as `doc_html`, `boxes` among its
/// blocks: none when it can't be read.
fn doc_boxed(project: &str, slug: &str, name: &str, boxes: &[markdown_html::Boxed]) -> Option<String> {
    let path = inside(&store::dir(None, project, slug), name)?;
    let text = std::fs::read_to_string(path).ok()?;
    Some(doc_html_boxed(project, slug, &text, boxes))
}

/// `doc_html` with `boxes` among its blocks.
fn doc_html_boxed(project: &str, slug: &str, text: &str, boxes: &[markdown_html::Boxed]) -> String {
    let (p, s) = (encode(project), encode(slug));
    markdown_html::render_boxed(text, move |url: &str| {
        let local = !url.contains(':') && !url.starts_with('/') && !url.starts_with('\\');
        match local {
            true => format!("/api/image?p={p}&s={s}&f={}", encode(&decode(url))),
            false => String::new(),
        }
    }, boxes)
}

/// The kind of image file `path` is by its name, if one served: no SVG, as
/// it can hold a script.
fn image_kind(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// `path` under folder `dir`, if it stays in it: no way up or to the root,
/// and none out through a link.
fn inside(dir: &Path, path: &str) -> Option<PathBuf> {
    use std::path::Component;
    let rel = Path::new(path);
    if path.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let (dir, file) = (dir.canonicalize().ok()?, dir.join(rel).canonicalize().ok()?);
    (file.starts_with(&dir) && file.is_file()).then_some(file)
}

/// An image a doc of feature `slug` shows, at `path` in its folder.
fn image(project: &str, slug: &str, path: &str) -> Reply {
    let Some(kind) = image_kind(path) else {
        return Reply::error(404, "No such image");
    };
    let (project, _) = match find(project, slug) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    let file = inside(&store::dir(None, &project.id, slug), path);
    match file.map(std::fs::read) {
        Some(Ok(bytes)) => Reply::ok(kind, bytes),
        _ => Reply::error(404, "No such image"),
    }
}

/// A change to the line comments on a feature's file waiting for review,
/// from its doc (`args`: `f` its name, `op` add, edit or delete, and the
/// lines, place, words before and text it takes): the flow daemon makes it.
fn doc_comment(project: &str, slug: &str, args: &Value) -> Reply {
    use crate::features::stages::doc_review::DocCommentChange as Change;
    let n = |k: &str| args[k].as_u64().and_then(|n| usize::try_from(n).ok());
    let t = |k: &str| args[k].as_str().unwrap_or_default().to_owned();
    let change = match (args["op"].as_str(), n("first"), n("last"), n("at")) {
        (Some("add"), Some(first), Some(last), _) => Change::Add {
            first,
            last,
            text: t("text"),
        },
        (Some("edit"), _, _, Some(at)) => Change::Edit {
            at,
            was: t("was"),
            text: t("text"),
        },
        (Some("delete"), _, _, Some(at)) => Change::Delete { at, was: t("was") },
        (Some("file"), ..) => Change::OnFile { text: t("text") },
        (Some("clear"), ..) => Change::Clear,
        _ => return Reply::error(400, "Bad request"),
    };
    let name = t("f");
    match flow_link::with_view(|v| v.web_doc_comment(project, slug, &name, change)) {
        Err(why) => Reply::error(502, &why),
        Ok(Err(why)) => Reply::json(&json!({ "error": why })),
        Ok(Ok(act)) => said_reply(run_acts(project, slug, vec![act], None)),
    }
}

/// Markdown file `name` of a feature, rendered, with its line comments if
/// it takes them now; its setup log, as code.
fn doc(project: &str, slug: &str, name: &str) -> Reply {
    if name == crate::features::SANDBOX_LOG {
        return sandbox_log(project, slug);
    }
    if !doc_name_ok(name) && name != setup::LOG {
        return Reply::error(404, "No such file");
    }
    let (project, _) = match find(project, slug) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    // Not through a link out of the folder, as an image isn't.
    let Some(path) = inside(&store::dir(None, &project.id, slug), name) else {
        return Reply::error(404, &format!("Couldn't read {name}: no such file"));
    };
    match std::fs::read_to_string(path) {
        Ok(text) if name == setup::LOG => {
            Reply::json(&json!({ "html": markdown_html::render(&log_block(&text)) }))
        }
        Ok(text) => {
            let html = doc_html(&project.id, slug, &text);
            match flow_link::with_view(|v| v.web_doc_review(&project.id, slug, name)) {
                Ok(review) => Reply::json(&json!({ "html": html, "review": review })),
                Err(why) => {
                    let why =
                        format!("Can't reach the flow daemon, so its review isn't shown: {why}");
                    Reply::json(&json!({ "html": html, "reviewError": why }))
                }
            }
        }
        Err(err) => Reply::error(404, &format!("Couldn't read {name}: {err}")),
    }
}

/// The output of feature `slug`'s sandbox's failed Prepare step, as the
/// desktop's Show log has it: read only from its own sandbox folder.
fn sandbox_log(project: &str, slug: &str) -> Reply {
    let (path, line) = match flow_link::with_view(|v| v.web_sandbox_log(project, slug)) {
        Err(why) => return Reply::error(502, &why),
        Ok(Err(why)) => return Reply::error(404, &why),
        Ok(Ok(found)) => found,
    };
    match std::fs::read(&path) {
        Ok(raw) => {
            let text = String::from_utf8_lossy(&raw);
            let text = crate::feature::sandbox_run::last_step_output(&text, &line);
            Reply::json(&json!({ "html": markdown_html::render(&log_block(text)) }))
        }
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            Reply::error(404, &format!("Couldn't read the sandbox's log: {err}"))
        }
    }
}

/// The last lines of an agent's pane, with their colours: `lines` of them
/// (`PANE_LINES` when not a number), or `all` its scrollback, plain. Only
/// a pane an agent runs in (see `agent_of`): not the user's own shells.
/// `more`: its scrollback holds more than was sent. A Claude Code pane on
/// the alternate screen keeps no scrollback: read deeper, it gives the
/// end of its chat's transcript, then its screen.
/// The slash commands the agent in `pane` takes (as `agent_of` finds it), for the
/// reply box's `/` menu: `[{name, about, hint}]`, none when herdr finds no
/// agent there.
fn commands(project: &str, slug: &str, pane: &str) -> Reply {
    let (project, _) = match agent_of(project, slug, pane) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
    let agents = match herdr.agent_list() {
        Ok(agents) => agents,
        Err(err) => return Reply::error(502, &format!("Couldn't ask herdr: {err}")),
    };
    let listed = (agents.iter().find(|a| a.pane_id == pane))
        .and_then(|a| {
            let kind = crate::chat::source::kind(a)?;
            Some(crate::chat::commands::here(kind, a.cwd.as_deref()?))
        })
        .unwrap_or_default();
    let listed: Vec<Value> = (listed.iter())
        .map(|c| json!({ "name": c.name, "line": c.line(), "about": c.about, "hint": c.hint }))
        .collect();
    Reply::json(&Value::Array(listed))
}

fn pane(project: &str, slug: &str, pane: &str, lines: &str) -> Reply {
    let (project, label) = match agent_of(project, slug, pane) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
    // Its title, for the page's head, and what it suggests saying next.
    let agent =
        (herdr.agent_list().ok()).and_then(|agents| agents.into_iter().find(|a| a.pane_id == pane));
    let title = agent.as_ref().and_then(|a| a.shown_title());
    let agent_kind = agent.as_ref().and_then(crate::chat::source::kind);
    // What its agent's screen says, read as the desktop's chat reads it.
    let facts = match agent_kind.map(|_| Screen::read(&mut herdr, pane)) {
        Some(Ok(screen)) => screen::facts(agent_kind, &screen),
        Some(Err(why)) => {
            tracing::debug!("phone: the screen of pane {pane}: {why}");
            ScreenFacts::default()
        }
        None => ScreenFacts::default(),
    };
    let suggestion = (agent.as_ref())
        .filter(|a| crate::chat::suggests(a))
        .and(facts.suggestion.clone());
    // The user's last words in its chat: the page keeps the last of them
    // scrolled past on top.
    // Its models are read from its CLI: this server reads them once.
    let read = agent_kind.is_some_and(crate::chat::model::read);
    let listed = match read {
        true => listed_models(),
        false => json!([]),
    };
    // Its ask, side questions, a reply held, its tools running: as the
    // flow daemon holds them, or the desktop running the project's flow.
    let answer = flow_link::chat_of(&project.id, pane).unwrap_or_else(|why| {
        tracing::debug!("web: the chat of pane {pane}: {why}");
        Value::Null
    });
    let (ask, sides) = (answer["ask"].clone(), answer["sides"].clone());
    // Its chat: the one gerdr's chat found (its hook may have named it),
    // else the one of the session gerdr takes for it, else the one herdr
    // names, else one guessed by folder and time.
    let desktop = serde_json::from_value::<crate::chat::Source>(answer["source"].clone()).ok();
    let heard = serde_json::from_value::<herdr::AgentSession>(answer["session"].clone()).ok();
    let source = agent.as_ref().map(|agent| match desktop {
        Some(found) if Some(found.agent) == agent_kind => Ok(found),
        _ => {
            let mut agent = agent.clone();
            if heard.is_some() {
                agent.agent_session = heard;
            }
            let homes = crate::ai_work::locate::Homes::here().ok_or("no home folder")?;
            crate::chat::tail::find_or_guess(&mut herdr, &agent, &homes)
        }
    });
    let items = source
        .clone()
        .and_then(|source| chat::pane_chat(pane, source));
    let status = agent.as_ref().map(|a| a.agent_status);
    let working = turn_took(&project.id, pane, status, ask.is_null(), items.as_deref());
    let said = items.as_deref().map(chat::said_in).unwrap_or_default();
    let said = json!(said[said.len().saturating_sub(chat::SAID)..]);
    // Its chat drawn as gerdr's chat view has it: the page shows that in
    // place of the screen, which stays a button away. The tools its hooks
    // say run come with gerdr's `answer`.
    let cwd = agent.as_ref().and_then(|a| a.cwd.clone());
    let chat_rows = |answer: &Value| {
        let running: Vec<Running> =
            serde_json::from_value(answer["running"].clone()).unwrap_or_default();
        items.as_deref().map_or(Value::Null, |items| {
            let home = crate::home_dir();
            json!(chat::chat_json(
                items,
                &running,
                cwd.as_deref(),
                home.as_deref()
            ))
        })
    };
    let all = lines == "all";
    let want = lines
        .parse()
        .unwrap_or(PANE_LINES)
        .clamp(1, PANE_STYLED_MAX);
    let rows = herdr.pane_scrollback_rows(pane).ok();
    // Its transcript, for its model, and for its words with no scrollback.
    let transcript =
        agent_kind.and_then(|kind| integrations::of(kind).pane_transcript(&mut herdr, pane));
    let chat = transcript.clone().filter(|_| rows == Some(0));
    // What its chat offers, by its transcript and screen, as the desktop's
    // chat has it; its lists once gerdr says its models. The transcript is
    // the one herdr names, else its chat as found: a chat its hook named
    // has no id in herdr.
    let found = source.as_ref().and_then(|s| s.as_ref().ok());
    let context = found
        .and_then(|source| crate::ai_work::context::read(source.agent, &source.path, &source.id));
    let told_in = transcript.as_deref().or(found.map(|s| s.path.as_path()));
    let offered = agent_kind.map(|kind| {
        let agent = integrations::of(kind);
        let mut said = Said::default();
        let told = Told {
            model: agent.model_now(told_in),
            effort: agent.effort_now(told_in),
            context,
        };
        said.told(told, false);
        said.shown(&facts, false);
        (kind, offers::of(kind, &said))
    });
    let offers_listed = |listed: &Value| {
        let (kind, offers) = offered.clone()?;
        let agent = integrations::of(kind);
        Some(offers.listed(kind, &read_models(listed), |model| agent.efforts(model)))
    };
    // The modes it offers and the one its screen shows.
    let base = offered.as_ref().map(|(_, offers)| offers);
    let modes = json!(base.map_or_else(Vec::new, |o| o.modes.list.clone()));
    let mode = json!(
        base.filter(|o| !o.modes.list.is_empty())
            .and_then(|o| o.modes.on.clone())
    );
    // An agent picking its model in a menu of its own: the menu while it
    // shows, the model it is on, a button that opens the menu.
    let picker = pane_menu(agent_kind, &facts);
    let menu = agent_kind.is_some_and(|k| integrations::caps(k).model == ModelSwitch::OwnMenu);
    let compact = base.is_some_and(|o| o.compact.is_some());
    // Its effort: the levels its model has, for one gerdr can switch (typed
    // or in its own menu), and the one it is on; Auto-approve, for one
    // that can switch it.
    let with_menu = |mut reply: Value, answer: &Value, offers: Option<&Offers>| {
        reply["chat"] = chat_rows(answer);
        reply["picker"] = picker.clone();
        reply["menu"] = json!(menu);
        if menu {
            reply["model"] = json!(offers.and_then(|o| o.models.on.clone()));
        }
        let effort = (offers.and_then(|o| o.efforts.on.clone()))
            .map(|e| integrations::effort::named(&e).map_or(e, str::to_owned));
        reply["efforts"] = json!(offers.map_or_else(Vec::new, |o| o.efforts.list.clone()));
        reply["effort"] = json!(effort);
        reply["compact"] = json!(compact);
        reply["auto_approve"] = json!(offers.and_then(|o| o.auto_approve.clone()));
        reply
    };
    // How full its context is, as gerdr's chat head says it.
    let context_said = context.map(|c| c.said());
    if let Some(path) = &chat
        && (all || want > PANE_LINES)
    {
        return match herdr.pane_read(pane, "visible", PANE_LINES) {
            Ok(screen) => {
                let text = chat_and_screen(path, &screen);
                let offers = offers_listed(&listed);
                let [models, model, model_id] = pane_models(offers.as_ref());
                let reply = json!({ "label": label, "title": title, "text": text, "more": false, "ask": ask, "working": working, "sides": sides, "suggestion": suggestion, "modes": modes, "mode": mode, "models": models, "model": model, "model_id": model_id, "said": said, "context": context_said });
                let reply = with_compact_send(
                    with_menu(reply, &answer, offers.as_ref()),
                    &answer,
                    context.as_ref(),
                    compact,
                );
                Reply::json(&reply)
            }
            Err(err) => Reply::error(502, &format!("Couldn't read the pane: {err}")),
        };
    }
    let text = match all {
        true => herdr.pane_scrollback(pane).map(|(text, _)| text),
        false => herdr.pane_styled(pane, want),
    };
    // An app on the alternate screen has no scrollback: its screen.
    let text = text.and_then(|text| match text.trim().is_empty() {
        true => herdr.pane_read(pane, "visible", PANE_LINES),
        false => Ok(text),
    });
    match text {
        Ok(text) => {
            // The rows above its screen, wrapped: at worst one more read, of all.
            let more = chat.is_some()
                || (!all && rows.is_some_and(|rows| rows > text.lines().count() as u64));
            let offers = offers_listed(&listed);
            let [models, model, model_id] = pane_models(offers.as_ref());
            let reply = json!({ "label": label, "title": title, "text": text, "more": more, "ask": ask, "working": working, "sides": sides, "suggestion": suggestion, "modes": modes, "mode": mode, "models": models, "model": model, "model_id": model_id, "said": said, "context": context_said });
            let reply = with_compact_send(
                with_menu(reply, &answer, offers.as_ref()),
                &answer,
                context.as_ref(),
                compact,
            );
            Reply::json(&reply)
        }
        Err(err) => Reply::error(502, &format!("Couldn't read the pane: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn no_press_or_chat_goes_to_a_desktop_any_more() {
        // The web view asks the flow daemon only (ADR 0018): no desktop
        // socket is listened on or asked.
        let sources = [
            include_str!("mod.rs"),
            include_str!("control.rs"),
            include_str!("../features/phone_page.rs"),
        ];
        // Each in two parts: whole, this test would find itself.
        let gone = [
            ["phone-", "{}.sock"],
            ["WebPress::", "Desk"],
            ["fn answer_", "phone"],
            ["fn de", "sk("],
        ];
        for source in sources {
            for parts in gone {
                let needle = parts.concat();
                assert!(!source.contains(&needle), "{needle} is back");
            }
        }
    }

    #[test]
    fn only_this_machine_and_its_tailnet_name_are_served() {
        assert!(host_ok("127.0.0.1:8390"));
        assert!(host_ok("localhost"));
        assert!(host_ok("desk.tail1234.ts.net"));
        assert!(host_ok("Desk.Tail1234.TS.NET:443"));
        assert!(!host_ok("evil.example"));
        assert!(!host_ok("ts.net.evil.example"));
        assert!(!host_ok(""));
    }

    #[test]
    fn the_sender_is_the_address_tailscale_added_last() {
        let head = "GET / HTTP/1.1\r\nHost: x.ts.net\r\nX-Forwarded-For: 1.2.3.4, 100.64.0.7\r\n\
                    Tailscale-User-Login: me@example.com\r\nUser-Agent: Pixel\r\n\r\n";
        let request = read_request(head.as_bytes()).expect("request");
        assert_eq!(request.from, "100.64.0.7");
        assert_eq!(request.login, "me@example.com");
        assert_eq!(request.agent, "Pixel");
        let local = read_request("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n".as_bytes());
        assert_eq!(local.expect("request").from, "");
    }

    #[test]
    fn a_request_gives_method_target_host_and_body() {
        let head = "GET /api/feature?p=a&s=b HTTP/1.1\r\nhost: x.ts.net\r\nAccept: */*\r\n\r\n";
        let request = read_request(head.as_bytes()).expect("request");
        assert_eq!(
            (
                request.method.as_str(),
                request.target.as_str(),
                request.host.as_str()
            ),
            ("GET", "/api/feature?p=a&s=b", "x.ts.net")
        );
        assert!(!request.from_page && request.body.is_empty());
        assert_eq!(read_request("GET / HTTP/1.1\r\nHost: a".as_bytes()), None);
        let post = "POST /api/press HTTP/1.1\r\nHost: a\r\nX-Gerdr: phone\r\nContent-Length: 7\r\n\r\n{\"p\":1}";
        let request = read_request(post.as_bytes()).expect("post");
        assert!(request.from_page);
        assert_eq!(request.body, b"{\"p\":1}");
        let big = format!(
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            BODY_LIMIT + 1
        );
        assert_eq!(read_request(big.as_bytes()), None);
        // A file may be bigger, only on its own route.
        let image =
            |n: u64| format!("POST /api/file?name=a HTTP/1.1\r\nContent-Length: {n}\r\n\r\n");
        let fits = format!(
            "{}{}",
            image(BODY_LIMIT + 1),
            "x".repeat(BODY_LIMIT as usize + 1)
        );
        assert_eq!(
            read_request(fits.as_bytes()).expect("image").body.len() as u64,
            BODY_LIMIT + 1
        );
        assert_eq!(read_request(image(FILE_LIMIT + 1).as_bytes()), None);
        // And on the shell's, `/p/<project>/file`.
        let shell = format!("POST /p/a/file?name=a HTTP/1.1\r\nContent-Length: {}\r\n\r\n", BODY_LIMIT + 1);
        let fits = format!("{shell}{}", "x".repeat(BODY_LIMIT as usize + 1));
        assert!(read_request(fits.as_bytes()).is_some());
    }

    #[test]
    fn a_feature_being_made_shows_its_start() {
        let offer = json!({ "starting": { "title": "Dark mode", "acts": ["Stop"] } });
        let page = starting_of(offer, "gerdr").expect("starting");
        assert_eq!(page["starting"]["title"], "Dark mode");
        assert_eq!(page["projectName"], "gerdr");
        // Made, or gone: gerdr says so, and the page isn't a start's.
        let gone = json!({ "error": "gerdr has no such feature" });
        assert_eq!(starting_of(gone, "gerdr"), None);
    }

    #[test]
    fn a_press_needs_a_body_and_a_known_route() {
        assert_eq!(act("/api/press", b"nope", "localhost", "").status, 400);
        assert_eq!(act("/api/nope", b"{}", "localhost", "").status, 404);
        // Ship takes back only what its sheet showed.
        let ship = br#"{"p":"a","s":"b","asked":5,"message":"m"}"#;
        assert_eq!(act("/api/ship", ship, "localhost", "").status, 400);
        assert_eq!(
            act("/api/agent", br#"{"p":"no-such","s":"x"}"#, "localhost", "").status,
            404
        );
        // A workspace's agent: no feature named.
        assert_eq!(
            act("/api/agent", br#"{"p":"no-such","s":""}"#, "localhost", "").status,
            404
        );
    }

    #[test]
    fn a_model_menus_search_is_letters_only() {
        let typed = |body: &[u8]| act("/api/agent", body, "localhost", "").status;
        assert_eq!(
            typed(br#"{"p":"no-such","s":"","pane":"w1:p1","type":"son\r"}"#),
            400
        );
        assert_eq!(
            typed(br#"{"p":"no-such","s":"","pane":"w1:p1","type":"\u001b[A"}"#),
            400
        );
        assert_eq!(
            typed(br#"{"p":"no-such","s":"","pane":"w1:p1","erase":1000}"#),
            400
        );
        // Fine words, for an agent that isn't there.
        assert_eq!(
            typed(br#"{"p":"no-such","s":"","pane":"w1:p1","type":"son"}"#),
            404
        );
        assert_eq!(
            typed(br#"{"p":"no-such","s":"","pane":"w1:p1","pick":"GPT-6"}"#),
            404
        );
    }

    #[test]
    fn a_model_is_one_word() {
        let body = br#"{"p":"no-such","s":"","pane":"w1:p1","model":"opus; rm"}"#;
        assert_eq!(act("/api/agent", body, "localhost", "").status, 400);
        assert_eq!(pane_models(None), [json!([]), Value::Null, Value::Null]);
    }

    #[test]
    fn cursors_model_reads_off_the_bottom_of_a_long_scrollback() {
        // Its chat ran long: an earlier folder row far up, with a row under
        // it that reads as a model in screen order.
        let mut text = String::from("  ~/old · main\n  Sonnet 9 · 1% · 1 file edited\n");
        text.push_str(&"● a step of its work\n".repeat(300));
        text.push_str(include_str!("../chat/fixtures/screen/cursor-idle.ansi"));
        // The page's model is this, when Cursor's own chats name none: not
        // asked of its chats here, which are read on this machine.
        let said = screen::facts(Some(AgentKind::Cursor), &Screen::parse(&text)).model;
        assert_eq!(said.as_deref(), Some("Composer 2.5 Fast"));
    }

    #[test]
    fn workspace_agents_are_those_of_no_feature() {
        let agent = |pane: &str, ws: &str| -> AgentInfo {
            serde_json::from_value(json!({
                "pane_id": pane, "terminal_id": "t", "workspace_id": ws, "tab_id": "x",
                "agent": "claude", "agent_status": "working",
            }))
            .expect("agent")
        };
        let workspace = |id: &str, label: &str, dir: &str| -> WorkspaceInfo {
            serde_json::from_value(json!({
                "workspace_id": id, "label": label, "tokens": { "gerdr_kind": "terminal", "gerdr_dir_0": dir },
            }))
            .expect("workspace")
        };
        let mut f = crate::feature::tests::feature("f", 1);
        f.dir = "/work/.features/f".into();
        let run = crate::feature::agents::StageRun {
            pane: Some("w3:p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, run);
        let workspaces = [
            workspace("w1", "f", "/work/.features/f"),
            workspace("w2", "api", "/work/api"),
            // Restored: no metadata, only the project's record.
            serde_json::from_value(json!({ "workspace_id": "w5", "label": "f" })).expect("ws"),
        ];
        let records: Vec<WorkspaceRecord> = serde_json::from_value(json!([
            { "herdr_id": "w5", "label": "f", "kind": "terminal", "dir": "/work/.features/f" },
        ]))
        .expect("records");
        // Its feature's workspaces, its own agent elsewhere, and the user's.
        let agents = [
            agent("w1:p1", "w1"),
            agent("w5:p1", "w5"),
            agent("w3:p1", "w3"),
            agent("w2:p1", "w2"),
            agent("w4:p1", "w4"),
        ];
        let kept: Vec<String> = workspace_agents(&agents, &workspaces, &records, &[f])
            .into_iter()
            .map(|(a, ws)| format!("{} {}", a.pane_id, workspace_agent_label(a, ws)))
            .collect();
        assert_eq!(kept, ["w2:p1 api · claude", "w4:p1 claude"]);
    }

    #[test]
    fn an_agents_title_is_its_own_else_its_terminals() {
        let agent = |extra: Value| -> AgentInfo {
            let mut a =
                json!({ "pane_id": "p", "terminal_id": "t", "workspace_id": "w", "tab_id": "x" });
            a.as_object_mut()
                .expect("object")
                .extend(extra.as_object().expect("object").clone());
            serde_json::from_value(a).expect("agent")
        };
        let both = agent(json!({ "title": "Fix login", "terminal_title": "✳ Claude Code" }));
        assert_eq!(both.shown_title().as_deref(), Some("Fix login"));
        let term = agent(json!({ "title": "", "terminal_title": "✳ Bulk edit" }));
        assert_eq!(term.shown_title().as_deref(), Some("Bulk edit"));
        assert_eq!(agent(json!({})).shown_title(), None);
    }

    #[test]
    fn query_values_are_decoded() {
        let q = parse_query("p=ao%2Dapp&s=log+in&bad=%zz&end=%4");
        assert_eq!(q["p"], "ao-app");
        assert_eq!(q["s"], "log in");
        assert_eq!(q["bad"], "%zz");
        assert_eq!(q["end"], "%4");
    }

    #[test]
    fn doc_names_stay_in_the_feature_folder() {
        assert!(doc_name_ok("plan.md"));
        assert!(doc_name_ok("plan-written.md"));
        assert!(!doc_name_ok("../x.md"));
        assert!(!doc_name_ok("a/b.md"));
        assert!(!doc_name_ok(".hidden.md"));
        assert!(!doc_name_ok("feature.json"));
        assert_eq!(doc("p", "s", "../../x.md").status, 404);
        assert_eq!(commands("no-such", "x", "p1").status, 404);
    }

    #[test]
    fn a_stage_page_reads_its_first_file_and_names_the_rest() {
        let dir = std::env::temp_dir().join(format!("gerdr-phone-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        for name in [
            "brief.md",
            "brief-written.md",
            "research-R1.md",
            "decisions.md",
            "plan.md",
            "notes.md",
        ] {
            std::fs::write(dir.join(name), "# Hi").expect("file");
        }
        let mut page = json!({ "stage": 0, "sections": [] });
        add_files(&mut page, &dir, false, ("p", "s"));
        assert_eq!(page["sections"][0]["name"], "brief.md");
        assert!(
            page["sections"][0]["html"]
                .as_str()
                .is_some_and(|h| h.contains("Hi"))
        );
        assert_eq!(
            page["files"],
            json!([{ "name": "decisions.md" }, { "name": "notes.md" }, { "name": "research-R1.md" }])
        );
        // Build's milestones say what its log holds: the log is only named.
        let mut page = json!({ "stage": 3, "sections": [{ "kind": "milestones" }] });
        add_files(&mut page, &dir, false, ("p", "s"));
        assert_eq!(page["sections"].as_array().map(Vec::len), Some(1));
        // Manual test's evidence folds under the fix plan, open while it waits.
        std::fs::write(dir.join("evidence.md"), "# Ev").expect("file");
        std::fs::write(dir.join("fix-plan.md"), "# Fix").expect("file");
        let mut page = json!({ "stage": 7, "sections": [] });
        add_files(&mut page, &dir, true, ("p", "s"));
        assert_eq!(page["sections"], json!([]));
        let files = page["files"].as_array().expect("files");
        let names: Vec<&str> = files.iter().filter_map(|f| f["name"].as_str()).collect();
        assert_eq!(names[..2], ["fix-plan.md", "evidence.md"]);
        assert_eq!(
            (files[0]["open"].clone(), files[1]["open"].clone()),
            (json!(true), json!(false))
        );
        assert!(files[1]["html"].as_str().is_some_and(|h| h.contains("Ev")));
        // Code review's fix plan leaves the page for the files, folded once made.
        let doc = json!({ "kind": "doc", "name": "fix-plan.md" });
        let mut page = json!({ "stage": 6, "sections": [doc] });
        add_files(&mut page, &dir, false, ("p", "s"));
        assert_eq!(page["sections"], json!([]));
        assert_eq!(page["files"][0]["name"], "fix-plan.md");
        assert_eq!(page["files"][0]["open"], false);
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[cfg(unix)]
    #[test]
    fn a_doc_linked_out_of_the_feature_folder_is_not_read() {
        let root = std::env::temp_dir().join(format!("gerdr-web-doclink-{}", std::process::id()));
        let dir = root.join("feature");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(root.join("secret.md"), "SECRET").expect("file");
        std::os::unix::fs::symlink(root.join("secret.md"), dir.join("brief.md")).expect("link");
        // `/api/doc` reads through `inside` too.
        assert_eq!(inside(&dir, "brief.md"), None);
        let mut page = json!({ "stage": 0, "sections": [{ "kind": "doc", "name": "brief.md" }] });
        add_files(&mut page, &dir, false, ("p", "s"));
        assert!(!page.to_string().contains("SECRET"), "{page}");
        std::fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn a_toast_button_is_pressed_only_as_handed_out() {
        use crate::flow::{Act, button::Button};
        let button = Button::Act {
            project: "p".into(),
            slug: "s".into(),
            act: Act::Approve {
                stage: crate::feature::Stage::CodeReview,
            },
        };
        let handed = button_json("Approve", &button).expect("offered");
        let id = handed["flow"].as_u64().expect("an id, not the command");
        assert_eq!(handed_back(id), Some(Handed::Flow(button)));
        // Once pressed it is gone, and one never handed out isn't there.
        assert_eq!(handed_back(id), None);
        assert_eq!(handed_back(id + 1000), None);
        // A crafted command in its place is a bad request.
        let crafted = json!({ "button": { "Act": { "project": "p", "slug": "s",
            "act": { "Approve": { "stage": "CodeReview" } } } } });
        let reply = act(
            "/api/button",
            crafted.to_string().as_bytes(),
            "localhost",
            "127.0.0.1",
        );
        assert_eq!(reply.status, 400);
    }

    #[test]
    fn an_image_is_served_only_from_inside_the_feature_folder() {
        let root = std::env::temp_dir().join(format!("gerdr-web-images-{}", std::process::id()));
        let dir = root.join("feature");
        std::fs::create_dir_all(dir.join("shots")).expect("dir");
        std::fs::write(dir.join("shots/a.png"), b"png").expect("file");
        std::fs::write(root.join("secret.png"), b"no").expect("file");
        assert_eq!(
            inside(&dir, "shots/a.png"),
            dir.join("shots/a.png").canonicalize().ok()
        );
        assert_eq!(inside(&dir, "../secret.png"), None);
        assert_eq!(inside(&dir, "shots/../../secret.png"), None);
        assert_eq!(
            inside(&dir, &root.join("secret.png").to_string_lossy()),
            None
        );
        assert_eq!(inside(&dir, ""), None);
        // Out through a link is out.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("secret.png"), dir.join("link.png"))
                .expect("link");
            assert_eq!(inside(&dir, "link.png"), None);
        }
        assert_eq!(image_kind("a.svg"), None);
        assert_eq!(image_kind("a.PNG"), Some("image/png"));
        assert_eq!(image("p", "s", "../../x.png").status, 404);
        assert_eq!(image("p", "s", "a.svg").status, 404);
        // A doc's images go through the route; others have no address.
        let html = doc_html(
            "p",
            "s",
            "![a](shots/a%20b.png) ![b](https://t.example/b.png)",
        );
        assert!(
            html.contains("src=\"/api/image?p=p&amp;s=s&amp;f=shots%2Fa%20b.png\""),
            "{html}"
        );
        assert!(html.contains("src=\"\""), "{html}");
        std::fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn a_doc_comment_is_a_known_change_or_refused() {
        let post = |body: &[u8]| act("/api/doc-comment", body, "localhost", "").status;
        assert_eq!(
            post(br#"{"p":"p","s":"s","f":"brief.md","op":"nope"}"#),
            400
        );
        assert_eq!(
            post(br#"{"p":"p","s":"s","f":"brief.md","op":"add","first":1}"#),
            400
        );
    }

    #[test]
    fn a_log_is_its_last_lines_fenced_past_its_own_backticks() {
        let text: String = (0..LOG_LINES + 5).map(|i| format!("line {i}\n")).collect();
        let block = log_block(&format!("{text}```"));
        assert!(block.starts_with("````\n"), "{}", &block[..10]);
        assert!(!block.contains("line 4\n"));
        assert!(block.contains(&format!("line {}", LOG_LINES + 4)));
    }

    #[test]
    fn unknown_paths_are_not_found() {
        assert_eq!(answer("/nope", &Icons::default(), "").status, 404);
        assert_eq!(answer("/", &Icons::default(), "").status, 200);
    }

    #[test]
    fn the_icon_draws() {
        assert!(png(32).is_some_and(|png| png.starts_with(b"\x89PNG")));
    }

    #[test]
    fn an_event_stream_says_so_at_once_then_beats() {
        let changes = flow_link::Changes::new();
        let mut out = Vec::new();
        let mut wakes = 0;
        let started = Instant::now();
        let still = || {
            wakes += 1;
            wakes <= 3
        };
        stream_events(&mut out, &changes, Duration::from_millis(10), still).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        let out = String::from_utf8(out).unwrap();
        assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "{out}");
        assert!(out.contains("Content-Type: text/event-stream\r\n"));
        assert!(out.contains("Cache-Control: no-store\r\n"));
        // The first event at once, then a beat at each wake with no change.
        let body = out.split("\r\n\r\n").nth(1).unwrap();
        assert_eq!(body, "retry: 3000\ndata: 0\n\n: beat\n\n: beat\n\n");
    }

    #[test]
    fn an_event_stream_tells_a_change_without_waiting_for_the_beat() {
        let changes = std::sync::Arc::new(flow_link::Changes::new());
        let bumps = changes.clone();
        let bumper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            bumps.bump();
        });
        let mut out = Vec::new();
        let mut wakes = 0;
        let started = Instant::now();
        let still = || {
            wakes += 1;
            wakes <= 2
        };
        stream_events(&mut out, &changes, Duration::from_millis(300), still).unwrap();
        bumper.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        let out = String::from_utf8(out).unwrap();
        assert!(out.ends_with("data: 0\n\ndata: 1\n\n"), "{out}");
    }

    #[test]
    fn an_event_stream_says_what_the_flow_said_once() {
        let changes = std::sync::Arc::new(flow_link::Changes::new());
        changes.say(json!({ "text": "before" }));
        let says = changes.clone();
        let sayer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            says.say(json!({ "text": "Review posted", "level": "success" }));
        });
        let mut out = Vec::new();
        let mut wakes = 0;
        let still = || {
            wakes += 1;
            wakes <= 2
        };
        stream_events(&mut out, &changes, Duration::from_millis(300), still).unwrap();
        sayer.join().unwrap();
        let out = String::from_utf8(out).unwrap();
        // What was said before the page listened isn't said again.
        assert!(!out.contains("before"), "{out}");
        assert!(
            out.ends_with("data: 1\n\nevent: said\ndata: {\"level\":\"success\",\"text\":\"Review posted\"}\n\ndata: 2\n\n"),
            "{out}"
        );
    }

    #[test]
    fn a_stream_refused_says_nothing_and_one_failing_ends() {
        let changes = flow_link::Changes::new();
        let mut out = Vec::new();
        stream_events(&mut out, &changes, Duration::from_millis(1), || false).unwrap();
        assert!(out.is_empty());
        struct Gone;
        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(stream_events(&mut Gone, &changes, Duration::from_millis(1), || true).is_err());
    }

    #[test]
    fn a_shell_post_needs_datastar_from_our_own_host() {
        let post = |datastar: bool, origin: &str, host: &str| Request {
            method: "POST".into(),
            target: "/p/a/x".into(),
            host: host.into(),
            datastar,
            origin: origin.into(),
            ..Request::default()
        };
        assert!(from_datastar(&post(true, "http://localhost:8080", "localhost:8080")));
        assert!(from_datastar(&post(true, "https://Me.ts.net", "me.ts.net")));
        assert!(!from_datastar(&post(false, "http://localhost:8080", "localhost:8080")));
        assert!(!from_datastar(&post(true, "https://evil.com", "localhost:8080")));
        assert!(!from_datastar(&post(true, "", "localhost:8080")));
        assert!(!from_datastar(&post(true, "http://localhost:9999", "localhost:8080")));
        let head = "POST /p/a HTTP/1.1\r\nHost: a\r\nDatastar-Request: true\r\n\
                    Origin: http://a\r\nContent-Length: 0\r\n\r\n";
        let read = read_request(head.as_bytes()).unwrap();
        assert!(read.datastar && read.origin == "http://a" && from_datastar(&read));
    }

    #[test]
    fn a_shell_event_stream_names_its_project() {
        let get = |target: &str| Request {
            method: "GET".into(),
            target: target.into(),
            ..Request::default()
        };
        let at = |p: &str, w: Option<&str>| shell::Place {
            project: p.into(),
            workspace: w.map(Into::into),
            tab: None,
            look: shell::Look::default(),
            client: String::new(),
            mobile: false,
        };
        assert_eq!(shell_events(&get("/p/my-app/events")), Some((at("my-app", None), vec![])));
        let screen = shell_events(&get("/p/my-app/g1/agent/x/events?view=screen&datastar=%7B%7D")).unwrap();
        assert_eq!(screen.0.look, shell::Look { screen: true, ..shell::Look::default() });
        let signals = get("/p/my-app/events?datastar=%7B%7D");
        assert_eq!(shell_events(&signals), Some((at("my-app", None), vec![])));
        // {"tabs":["console/c1","agent/c%2F2","old"]}
        let tabs = get("/p/a/g1/events?datastar=%7B%22tabs%22%3A%5B%22console%2Fc1%22%2C%22agent%2Fc%252F2%22%2C%22old%22%5D%7D");
        let open = vec![shell::Tab::Console("c1".into()), shell::Tab::Agent("c/2".into())];
        assert_eq!(shell_events(&tabs), Some((at("a", Some("g1")), open)));
        assert_eq!(shell_events(&get("/p/a/g1/events")), Some((at("a", Some("g1")), vec![])));
        let phone = shell::Place { mobile: true, ..at("a", Some("g1")) };
        assert_eq!(shell_events(&get("/m/a/g1/events")), Some((phone, vec![])));
        assert_eq!(shell_events(&get("/p/a/b/c/events")), None);
        assert_eq!(shell_events(&get("/p/my-app")), None);
        assert_eq!(shell_events(&get("/api/events")), None);
    }

    #[test]
    fn the_shell_files_are_served_and_only_its_pages_allow_eval() {
        assert!(!Reply::ok("text/html; charset=utf-8", "x").eval);
        assert!(!Reply::error(404, "x").eval);
        assert_eq!(answer("/datastar.js", &Icons::default(), "").body, shell::DATASTAR.as_bytes());
        assert_eq!(answer("/composer.js", &Icons::default(), "").body, shell::COMPOSER.as_bytes());
        assert_eq!(answer("/feature.js", &Icons::default(), "").body, shell::FEATURE_JS.as_bytes());
        assert!(String::from_utf8_lossy(&answer("/feature.css", &Icons::default(), "").body).starts_with(":is(.feature, .settings, .new-feature, .home) {"));
        assert_eq!(answer("/p/a/b/c", &Icons::default(), "").status, 404);
    }

    #[test]
    fn event_streams_are_capped_and_give_their_place_back() {
        let open = std::sync::atomic::AtomicUsize::new(0);
        let held: Vec<Slot> = (0..STREAMS)
            .map_while(|_| Slot::take(&open, STREAMS))
            .collect();
        assert_eq!(held.len(), STREAMS);
        assert!(Slot::take(&open, STREAMS).is_none());
        drop(held);
        assert!(Slot::take(&open, STREAMS).is_some());
    }

    #[test]
    fn the_theme_gives_every_colour_the_page_uses() {
        let theme = crate::chrome::web_css();
        // Those the page sets itself, as it measures.
        let set: Vec<&str> = APP_JS
            .split("setProperty(\"--")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        let used: std::collections::BTreeSet<&str> = APP_CSS
            .split("var(--")
            .skip(1)
            .filter_map(|s| s.split([')', ',']).next())
            .collect();
        assert!(used.len() > 10);
        for name in used {
            let given = theme.contains(&format!("--{name}:"))
                || set.contains(&name)
                || APP_CSS.contains(&format!("--{name}:"));
            assert!(given, "--{name} isn't in /theme.css");
        }
        // Dark too, where the browser prefers it; the page's own palette
        // is gone, so it can't drift.
        assert!(theme.contains("@media (prefers-color-scheme: dark)"));
        assert!(!APP_CSS.contains("--bg:") && !APP_CSS.contains("--accent:"));
        assert!(INDEX.contains("/theme.css"));
        assert_eq!(answer("/theme.css", &Icons::default(), "").status, 200);
    }
}
