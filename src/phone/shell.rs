//! The wide shell at `/p/<project>` (ADR 0027): its HTML is built here
//! with maud, and its regions are pushed over SSE when what they show
//! changes, for Datastar to morph in.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use maud::{DOCTYPE, Markup, html};
use serde_json::Value;

use super::{EVENTS_HEAD, Reply, decode, encode, flow_link, icons, parse_query};
use crate::{
    flow::spaces::Space,
    git::GitStatus,
    github::ci::{CiState, Group, RepoCi},
    panes::herdr::AgentStatus,
    projects::{self, run_commands::Ask},
};

/// Datastar v1.0.5, `bundles/datastar.js` at its tag (git blob 6943114011a4cd301238e6cfdbba23b1c2cae6d9).
pub(super) const DATASTAR: &str = include_str!("../../assets/web/datastar.js");
pub(super) const SHELL_CSS: &str = include_str!("../../assets/web/shell.css");
pub(super) const COMPOSER: &str = include_str!("../../assets/web/composer.js");
pub(super) const FEATURE_JS: &str = include_str!("../../assets/web/feature.js");
pub(super) const GIT_JS: &str = include_str!("../../assets/web/git.js");
pub(super) const SETTINGS_JS: &str = include_str!("../../assets/web/settings.js");
pub(super) const NEW_JS: &str = include_str!("../../assets/web/new.js");
pub(super) const KEYS_JS: &str = include_str!("../../assets/web/keys.js");
pub(super) const SHELL_JS: &str = include_str!("../../assets/web/shell.js");

/// This run of the web: a page drawn by another run reloads when it hears
/// from this one, as its scripts may be another's (`back`, shell.js).
static RUN: LazyLock<String> = LazyLock::new(|| {
    let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{}-{started}", std::process::id())
});

/// The desktop's actions a wide page runs after the prefix (keys.js), in
/// its help's order: the rest mean nothing on the web.
const WEB_ACTIONS: &[&str] = &[
    "next-tab",
    "previous-tab",
    "go-to-tab-1",
    "go-to-tab-2",
    "go-to-tab-3",
    "go-to-tab-4",
    "go-to-tab-5",
    "go-to-tab-6",
    "go-to-tab-7",
    "go-to-tab-8",
    "go-to-tab-9",
    "close-tab",
    "next-workspace",
    "previous-workspace",
    "go-back",
    "go-forward",
    "repos",
    "project-settings",
    "features",
    "new-feature",
    "shortcuts",
];

/// The keys a wide page runs, as the config file has them now.
fn web_keys() -> Value {
    crate::keys::web_keys(&crate::config::load().keymap, WEB_ACTIONS)
}

/// The keys running `action` in `keys`, like "Ctrl+B G", for a tooltip.
fn key_tip(keys: &Value, action: &str) -> Option<String> {
    let prefix = keys["prefix"]["label"].as_str()?;
    let key = (keys["keys"].as_array()?.iter()).find(|k| k["action"] == action)?;
    Some(format!("{prefix} {}", key["label"].as_str()?))
}
pub(super) const HOME_JS: &str = include_str!("../../assets/web/home.js");
/// The old page's look, for a feature or Settings tab's parts: nested under
/// them, its rules reach nothing else of the shell.
pub(super) const FEATURE_CSS: &str = concat!(":is(.feature, .settings, .new-feature, .home) {\n", include_str!("../../assets/web/feature.css"), "\n}\n");

/// A part of the page pushed on its own: the id of its outer element, and
/// its HTML.
pub(super) struct Region {
    pub(super) id: &'static str,
    pub(super) html: Markup,
}

/// What a shell path names: `<project>`, `<project>/<workspace>` or
/// `<project>/<workspace>/<tab>`, a tab past Run.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Place {
    pub(super) project: String,
    pub(super) workspace: Option<String>,
    /// The tab open past Run. None, the Run tab.
    pub(super) tab: Option<Tab>,
    /// How an agent tab shows, from the page's query.
    pub(super) look: Look,
    /// The page's own id (its `gc` signal): what its git tab is kept by.
    pub(super) client: String,
    /// The phone's shell (`/m/…`): one page at a time, its workspaces
    /// listed on a page of their own, and a lighter git tab.
    pub(super) mobile: bool,
}

/// How an agent tab shows: its chat, or its screen (`?view=screen`), and
/// how far back its screen is read (`depth`, an index of `DEPTHS`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Look {
    pub(super) screen: bool,
    pub(super) depth: usize,
    /// The stage page a feature tab shows (`?stage=N`); none, its current.
    pub(super) stage: Option<usize>,
    /// The file of its folder a feature tab shows (`?doc=plan.md`), in place
    /// of its stage's page.
    pub(super) doc: Option<String>,
    /// Its code review shows (`?code=1`), with this file's diff open
    /// (`&file=<key>`).
    pub(super) code: bool,
    pub(super) file: Option<String>,
    /// The page a Settings tab shows (`?page=repositories/api`); none, the first.
    pub(super) page: Option<String>,
}

/// How many lines of its screen an agent tab reads, deeper each time
/// more is asked for, as the agent page did.
pub(super) const DEPTHS: [&str; 3] = ["400", "1000", "all"];

impl Look {
    pub(super) fn of(query: &HashMap<String, String>) -> Look {
        Look {
            screen: query.get("view").is_some_and(|v| v == "screen"),
            depth: (query.get("depth").and_then(|d| d.parse().ok()))
                .unwrap_or(0usize)
                .min(DEPTHS.len() - 1),
            stage: query.get("stage").and_then(|s| s.parse().ok()),
            doc: query.get("doc").filter(|d| !d.is_empty()).cloned(),
            code: query.get("code").is_some_and(|c| c == "1"),
            file: query.get("file").filter(|f| !f.is_empty()).cloned(),
            page: query.get("page").filter(|p| !p.is_empty()).cloned(),
        }
    }

    /// Its query, to follow a page's path: empty for the chat.
    pub(super) fn query(&self) -> String {
        let mut parts = Vec::new();
        if self.screen {
            parts.push("view=screen".to_string());
        }
        if self.depth > 0 {
            parts.push(format!("depth={}", self.depth));
        }
        if let Some(stage) = self.stage {
            parts.push(format!("stage={stage}"));
        }
        if let Some(doc) = &self.doc {
            parts.push(format!("doc={}", encode(doc)));
        }
        if self.code {
            parts.push("code=1".to_string());
        }
        if let Some(file) = &self.file {
            parts.push(format!("file={}", encode(file)));
        }
        if let Some(page) = &self.page {
            parts.push(format!("page={}", encode(page)));
        }
        if parts.is_empty() { String::new() } else { format!("?{}", parts.join("&")) }
    }
}

/// A tab past Run: a run command's console, an agent's pane, or a
/// feature's page (by its slug).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tab {
    Console(String),
    Agent(String),
    Feature(String),
    /// The project's repositories panel (`git_tab`).
    Git,
    /// The project's settings (`shell_settings`).
    Settings,
    /// The form a new feature is started from (`shell_new`).
    New,
}

impl Tab {
    /// Its part of a path, `console/<command>` or `agent/<pane>`: also its
    /// name in the browser's list of open tabs.
    pub(super) fn key(&self) -> String {
        match self {
            Tab::Console(c) => format!("console/{}", encode(c)),
            Tab::Agent(p) => format!("agent/{}", encode(p)),
            Tab::Feature(s) => format!("feature/{}", encode(s)),
            Tab::Git => "git/repos".to_owned(),
            Tab::Settings => "settings/project".to_owned(),
            Tab::New => "new/feature".to_owned(),
        }
    }

    /// The tab a key names, if one does.
    pub(super) fn parse(key: &str) -> Option<Tab> {
        let (kind, id) = key.split_once('/')?;
        Tab::of(kind, id)
    }

    fn of(kind: &str, id: &str) -> Option<Tab> {
        if id.is_empty() || id.contains('/') {
            return None;
        }
        match kind {
            "console" => Some(Tab::Console(decode(id))),
            "agent" => Some(Tab::Agent(decode(id))),
            "feature" => Some(Tab::Feature(decode(id))),
            "git" if id == "repos" => Some(Tab::Git),
            "settings" if id == "project" => Some(Tab::Settings),
            "new" if id == "feature" => Some(Tab::New),
            _ => None,
        }
    }
}

impl Place {
    /// The path of this place's page.
    pub(super) fn path(&self) -> String {
        let shell = if self.mobile { "m" } else { "p" };
        let mut path = format!("/{shell}/{}", encode(&self.project));
        if let Some(w) = &self.workspace {
            path.push_str(&format!("/{}", encode(w)));
            if let Some(tab) = &self.tab {
                path.push('/');
                path.push_str(&tab.key());
            }
        }
        path
    }

    /// This place with `tab` open; none, the Run tab.
    pub(super) fn with(&self, tab: Option<Tab>) -> Place {
        Place { tab, ..self.clone() }
    }
}

pub(super) fn place(path: &str) -> Option<Place> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let (workspace, tab) = match parts[1..] {
        [] => (None, None),
        [w] => (Some(w), None),
        [w, kind, id] => (Some(w), Some(Tab::of(kind, id)?)),
        _ => return None,
    };
    Some(Place {
        project: decode(parts[0]),
        workspace: workspace.map(decode),
        tab,
        look: Look::default(),
        client: String::new(),
        mobile: false,
    })
}

/// `GET /p/<project>[/<workspace>[/<tab>]]`: the page, with its
/// regions as they are now; with no workspace named, its first.
pub(super) fn get(place: &Place) -> Reply {
    let store = projects::Store::load().0;
    let Some(project) = store.project(&place.project) else {
        return Reply::error(404, "No such project");
    };
    let mut place = place.clone();
    // The phone lists the workspaces on a page of their own.
    if place.workspace.is_none() && !place.mobile {
        let first = flow_link::with_view(|view| {
            (view.mirror.workspaces.get(&place.project)).and_then(|s| s.first().map(|s| s.id.clone()))
        });
        place.workspace = first.ok().flatten();
    }
    let html = page(&place, &project.name, regions(&place, &[]));
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// `POST /p/<project>/run?what=…`, from a page Datastar drives (the caller
/// checked that): its answer, as patches of the page's `#said` and `#ask`;
/// `POST /p/<project>/agent?…`, to an agent (see `shell_agent::act`).
pub(super) fn act(target: &str, body: &[u8]) -> Reply {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/agent")) {
        return super::shell_agent::act(&decode(id), &parse_query(query), body);
    }
    if let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/git")) {
        return super::git_tab::act(&decode(id), body);
    }
    if let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/feature")) {
        return super::shell_feature::act(&decode(id), query, body);
    }
    if let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/settings")) {
        return super::shell_settings::act(&decode(id), query, body);
    }
    if let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/new")) {
        return super::shell_new::act(&decode(id), query, body);
    }
    // A file for an agent, attached to a reply: saved as the agent page's are.
    if path.strip_prefix("/p/").is_some_and(|p| p.ends_with("/file")) {
        let name = parse_query(query).remove("name").unwrap_or_default();
        return super::act(&format!("/api/file?name={}", encode(&name)), body, "", "");
    }
    let Some(id) = path.strip_prefix("/p/").and_then(|p| p.strip_suffix("/run")) else {
        return Reply::error(404, "Not found");
    };
    let id = decode(id);
    let query = parse_query(query);
    let arg = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let what = arg("what");
    let only = arg("only");
    let answer = super::manage::run(&id, what, only, arg("confirm") == "1", arg("seen"));
    let answer: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
    let mut out = Vec::new();
    let asks = answer.get("asks").filter(|a| !a.is_null());
    let ask = match asks {
        Some(asks) => {
            let seen = asks["with"]["seen"].as_str().unwrap_or_default();
            let go = format!(
                "@post('/p/{}/run?what={}&only={}&confirm=1&seen={}')",
                encode(&id),
                encode(what),
                encode(only),
                encode(seen),
            );
            ask_html(text(&asks["title"]), text(&asks["body"]), text(&asks["go"]), &go)
        }
        None => html! { div #ask {} },
    };
    let said = match answer.get("error").and_then(Value::as_str) {
        Some(why) => said_html(why, "error"),
        None => {
            let first = &answer["said"][0];
            said_html(text(&first["text"]), first["level"].as_str().unwrap_or("info"))
        }
    };
    // Writing to a Vec can't fail.
    let _ = patch(&mut out, &ask.into_string());
    let _ = patch(&mut out, &said.into_string());
    Reply::ok("text/event-stream", out)
}

/// A desktop key as its table writes it ("Ctrl+Enter"), for a button:
/// `data-chord`, which keys.js presses, and its tooltip, `why` first
/// when it has one (checklist K7: on hover, never on the button).
pub(super) fn keyed(hint: &str, why: Option<&str>) -> (Option<String>, Option<String>) {
    let key = crate::keys::web_chord(hint);
    let label = key.as_ref().and_then(|k| k["label"].as_str());
    let tip = match (why, label) {
        (Some(why), Some(k)) => Some(format!("{why} ({k})")),
        (why, k) => why.or(k).map(str::to_owned),
    };
    (key.map(|k| k.to_string()), tip)
}

pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// A question before an action: `go` (a Datastar expression) does it.
fn ask_html(title: &str, body: &str, go_label: &str, go: &str) -> Markup {
    let close = "el.closest('#ask').replaceChildren()";
    html! {
        div #ask {
            div.ask role="dialog" aria-modal="true" aria-labelledby="ask-title"
                data-on:keydown__window=(format!("evt.key === 'Escape' && {close}")) {
                h2 #ask-title { (title) }
                p.ask-body { (body) }
                div.buttons {
                    button type="button" data-on:click=(close) { "Cancel" }
                    button.go type="button" autofocus data-on:click=(go) { (go_label) }
                }
            }
        }
    }
}

/// What an action said, shown under the header.
pub(super) fn said_html(text: &str, level: &str) -> Markup {
    html! {
        div #said {
            @if !text.is_empty() {
                p class=(format!("said {level}")) role="status" { (text) }
            }
        }
    }
}

/// `#said` holding `lines`, toasts of the flow's: each with its button, a
/// link (`href`) or a press handed out (`flow`, feature.js).
pub(super) fn said_lines(lines: &[serde_json::Value]) -> Markup {
    // Many at once, after a page was away: the last five.
    let lines = &lines[lines.len().saturating_sub(5)..];
    html! {
        div #said {
            @for l in lines {
                p class=(format!("said {}", l["level"].as_str().unwrap_or("info"))) role="status" {
                    (text(&l["text"]))
                    @let b = &l["button"];
                    @if let Some(href) = b["href"].as_str() {
                        " " a.button href=(href) { (text(&b["label"])) }
                    } @else if !b["flow"].is_null() {
                        " " button type="button" data-flow=(b["flow"].to_string()) { (text(&b["label"])) }
                    }
                }
            }
        }
    }
}

/// The key of `place`'s workspace's open tabs in the browser's storage.
fn tabs_key(place: &Place) -> String {
    let w = place.workspace.as_deref().unwrap_or_default();
    format!("gerdr.tabs.{}/{}", encode(&place.project), encode(w))
}

/// The page: it reads its workspace's open tabs from the browser's
/// storage, adds its own, and listens on its events with them.
fn page(place: &Place, name: &str, regions: Vec<Region>) -> Markup {
    let key = tabs_key(place);
    let own = match &place.tab {
        Some(tab) => format!("$tabs = $tabs.includes('{0}') ? $tabs : [...$tabs, '{0}']; ", tab.key()),
        None => String::new(),
    };
    // A narrow screen gets the phone's shell, from any link to the wide one.
    let narrow = match place.mobile {
        true => "",
        false => "matchMedia('(max-width: 640px)').matches && location.replace('/m' + location.pathname.slice(2) + location.search); ",
    };
    let init = format!(
        "{narrow}{HEAR}$gc = Math.random().toString(36).slice(2) + Date.now().toString(36); \
         $tabs = JSON.parse(localStorage.getItem('{key}') || '[]'); {own}\
         localStorage.setItem('{key}', JSON.stringify($tabs)); {}",
        listen(&format!("{}/events{}", place.path(), place.look.query())),
    );
    // The phone's shell is touched, not typed: it gets no keys.
    let keys = (!place.mobile).then(|| web_keys().to_string());
    let go = (!place.mobile && place.workspace.is_some()).then(|| {
        let at = |tab| place.with(Some(tab)).path();
        serde_json::json!({
            "repos": at(Tab::Git),
            "project-settings": at(Tab::Settings),
            "new-feature": at(Tab::New),
        })
        .to_string()
    });
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                title { (name) " · gerdr" }
                link rel="icon" href="/icon.svg" type="image/svg+xml";
                link rel="stylesheet" href="/theme.css";
                link rel="stylesheet" href="/shell.css";
                script type="module" src="/datastar.js" {}
                script type="module" src="/composer.js" {}
                link rel="stylesheet" href="/feature.css";
                script type="module" src="/feature.js" {}
                script type="module" src="/git.js" {}
                script type="module" src="/settings.js" {}
                script type="module" src="/new.js" {}
                script type="module" src="/shell.js" {}
                @if !place.mobile { script type="module" src="/keys.js" {} }
            }
            body.mobile[place.mobile] data-signals:tabs="[]" data-signals:gc="''" data-signals:heard="''" data-effect=(KEEP_HEARD) data-init=(init)
                data-keys=[keys] data-go=[go] {
                header {
                    (home_mark())
                    @if let (true, Some(_)) = (place.mobile, &place.workspace) {
                        a.quiet-chip.back href=(Place { workspace: None, tab: None, ..place.clone() }.path()) { "‹ Workspaces" }
                    }
                    (project_chip(place, name))
                    @if place.workspace.is_some() {
                        a.quiet-chip.head-git href=(place.with(Some(Tab::Git)).path())
                            title=(tab_tip(place, "Show the project's repositories", "repos")) {
                            (icons::icon("git-branch")) " Git"
                        }
                    }
                    span #work hidden { span.sdot.blink {} " working " span.clock {} }
                    span.grow {}
                    @if !place.mobile { button.quiet-chip type="button" data-keys-help title="Show the keys" { "Keys" } }
                }
                (back())
                (said_html("", "info"))
                @for region in regions { (region.html) }
                div #ask {}
            }
        }
    }
}

/// The project's name in the header, a chip opening the list of every
/// project to go to, and the ways to add one.
fn project_chip(place: &Place, name: &str) -> Markup {
    let projects = super::home_page::read(super::manage::list()).unwrap_or_default();
    let listed = projects["projects"].as_array().cloned().unwrap_or_default();
    let base = if place.mobile { "/m/" } else { "/p/" };
    html! {
        details.menu.project-chip {
            summary.quiet-chip title="Pick a project" {
                h1 { (name) } (icons::icon("chevron-down"))
            }
            div.menu-list {
                @for x in &listed {
                    @let id = text(&x["id"]);
                    a href=(format!("{base}{}", encode(id))) aria-current=[(id == place.project).then_some("page")] {
                        (text(&x["name"]))
                        span.quiet { (if x["running"] == true { " running" } else { " stopped" }) }
                    }
                }
                hr;
                a href="/add" { "Add a project" }
                a href="/home-new" { "New project with a home repository" }
            }
        }
    }
}

/// A header or tab bar link's tooltip: `what`, with the keys of `action`
/// on a wide page.
fn tab_tip(place: &Place, what: &str, action: &str) -> String {
    let keys = (!place.mobile).then(web_keys).unwrap_or_default();
    match key_tip(&keys, action) {
        Some(key) => format!("{what} ({key})"),
        None => what.to_owned(),
    }
}

/// The regions of `place`'s page, read from the flow daemon: `tabs`, the
/// tabs its browser has open in the workspace.
pub(super) fn regions(place: &Place, tabs: &[Tab]) -> Vec<Region> {
    let id = place.project.as_str();
    let read = flow_link::with_view(|view| {
        let spaces = view.mirror.workspaces.get(id).cloned().unwrap_or_default();
        let features: Vec<Listed> = (view.features.all.get(id).into_iter().flatten())
            .filter(|f| f.status == crate::feature::Status::Open)
            .map(|f| Listed { slug: f.slug.clone(), title: f.title.clone(), dir: f.dir.clone() })
            .collect();
        (spaces, features)
    });
    let (spaces, features) = match read {
        Ok((spaces, features)) => (Ok(spaces), features),
        Err(why) => (Err(why), Vec::new()),
    };
    let open = match (&spaces, &place.workspace) {
        (Ok(spaces), Some(w)) => spaces.iter().find(|s| s.id == *w),
        _ => None,
    };
    let standing = open.map(|_| flow_link::run_commands(id, Ask::Standing));
    let commands = (standing.as_ref())
        .and_then(|s| s.as_ref().ok())
        .and_then(|s| s["commands"].as_array().cloned())
        .unwrap_or_default();
    let body = match (open.zip(standing), &place.tab) {
        (None, _) => body_none(place.workspace.is_some()),
        (Some(_), Some(Tab::Console(c))) => super::shell_console::tab(
            place,
            flow_link::run_commands(id, Ask::Console { only: c.clone() }),
        ),
        (Some(_), Some(Tab::Agent(pane))) => super::shell_agent::tab(place, pane),
        (Some(_), Some(Tab::Feature(slug))) => super::shell_feature::tab(place, slug),
        (Some(_), Some(Tab::Git)) if place.mobile => super::shell_repos::tab(id),
        (Some(_), Some(Tab::Git)) => super::git_tab::tab(id, id, &place.client),
        (Some(_), Some(Tab::Settings)) => super::shell_settings::tab(place),
        (Some(_), Some(Tab::New)) => super::shell_new::tab(place),
        (Some((space, standing)), None) => body_run(place, space, standing),
    };
    let side = side(place, open.map(|s| s.id.as_str()), &spaces, &features);
    let tabs = tabs_region(place, tabs, &commands, open, &features);
    let body = Region { id: "body", html: html! { main #body { (body) } } };
    match (place.mobile, &place.workspace) {
        (false, _) => vec![side, tabs, body],
        (true, None) => vec![side],
        (true, Some(_)) => vec![tabs, body],
    }
}

/// An open feature of the project, as the shell lists it.
pub(super) struct Listed {
    pub(super) slug: String,
    pub(super) title: String,
    /// Its folder (`<root>/.features/<slug>`): the workspace whose folder
    /// it is holds it.
    pub(super) dir: std::path::PathBuf,
}

fn side(place: &Place, open: Option<&str>, spaces: &Result<Vec<Space>, String>, features: &[Listed]) -> Region {
    let id = place.project.as_str();
    // A feature opens in its own workspace's tabs, else in the open one's.
    let feature_at = |f: &Listed| {
        let own = (spaces.iter().flatten()).find(|s| s.dir == f.dir).map(|s| s.id.clone());
        Place {
            project: id.to_owned(),
            workspace: own.or_else(|| place.workspace.clone()),
            tab: Some(Tab::Feature(f.slug.clone())),
            look: Look::default(),
            client: String::new(),
            mobile: place.mobile,
        }
    };
    let html = html! {
        nav #side aria-label="Workspaces" {
            @if !features.is_empty() {
                details.features open {
                    summary { "Features" span.count { (features.len()) } }
                    ul.feature-list {
                        @for f in features {
                            li { a href=(feature_at(f).path()) { (f.title) } }
                        }
                    }
                }
            }
            @if let Some(why) = super::shell_git::problem(id) { p.error.small { (why) } }
            @match spaces {
                Ok(spaces) if spaces.is_empty() => p.quiet { "No workspaces" },
                Ok(spaces) => ul {
                    @for space in spaces {
                        @let blocked = space.agents.iter().filter(|a| a.status == AgentStatus::Blocked).count();
                        li.space.on[Some(space.id.as_str()) == open].closed[!space.open] {
                            a href=(Place { workspace: Some(space.id.clone()), tab: None, ..place.clone() }.path())
                                aria-current=[(Some(space.id.as_str()) == open).then_some("page")] {
                                (icons::icon("folder"))
                                span.name { (space.label) }
                                @if !space.open { span.quiet.state { "closed" } }
                                @if blocked > 0 { span.pill.turn title="Agents waiting for you" { (blocked) } }
                            }
                            @let (status, ci) = super::shell_git::of(id, &space.dir);
                            (space_git(status.as_ref(), ci.as_ref()))
                            @for f in features.iter().filter(|f| f.dir == space.dir) {
                                p.feature-link { a href=(feature_at(f).path()) title="Open its page" { (f.title) } }
                            }
                            @if !space.agents.is_empty() {
                                ul.agents {
                                    @for agent in &space.agents {
                                        @let at = Place {
                                            project: id.to_owned(),
                                            workspace: Some(space.id.clone()),
                                            tab: Some(Tab::Agent(agent.pane.clone())),
                                            look: Look::default(),
                                            client: String::new(),
                                            mobile: place.mobile,
                                        };
                                        @let shown = place.tab == Some(Tab::Agent(agent.pane.clone()));
                                        li.agent.open[shown].blocked[agent.status == AgentStatus::Blocked] {
                                            a href=(at.path()) title="Open its tab" aria-current=[shown.then_some("page")] {
                                                span class=(format!("dot {}", status_word(agent.status))) title=(status_word(agent.status)) {}
                                                (icons::agent(&agent.label))
                                                span.name { (agent.label) }
                                                @if agent.status == AgentStatus::Blocked { span.pill.turn { "your turn" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                Err(why) => p.error { "The flow daemon can't be reached: " (why) },
            }
        }
    };
    Region { id: "side", html }
}

/// The most worktrees needing a look a workspace lists, as a window does.
const WORKTREE_LINES: usize = 3;

/// Where a workspace's repository stands: its branch with what it has to
/// push and pull and whether it has changes, the count of its other
/// worktrees, those of them that need a look, then its CI and pull
/// requests, a line per group, each a chip opening its page on GitHub.
fn space_git(status: Option<&GitStatus>, ci: Option<&RepoCi>) -> Markup {
    let short = |head: &Option<String>| head.as_deref().map_or("detached", |h| &h[..h.len().min(7)]).to_owned();
    html! {
        @if let Some(s) = status {
            p.git {
                (icons::icon("git-branch"))
                span.branch { (s.branch.clone().unwrap_or_else(|| short(&s.head))) }
                @if s.ahead > 0 { " " span.quiet title="Commits to push" { "↑" (s.ahead) } }
                @if s.behind > 0 { " " span.quiet title="Commits to pull" { "↓" (s.behind) } }
                @if s.dirty { " " span.changed title="Uncommitted changes" { "●" } }
                @if !s.worktrees.is_empty() {
                    " " span.quiet title="Other worktrees" { "+" (s.worktrees.len()) (if s.worktrees.len() == 1 { " worktree" } else { " worktrees" }) }
                }
            }
            @let needing: Vec<_> = s.worktrees.iter().filter(|w| w.needs_attention()).collect();
            @if !needing.is_empty() {
                ul.worktrees {
                    @for w in needing.iter().take(WORKTREE_LINES) {
                        li {
                            span.branch { (w.branch.clone().unwrap_or_else(|| short(&w.head))) }
                            @if w.dirty { " " span.changed title="Uncommitted changes" { "●" } }
                            @if let Some(tag) = w.attention_tag() { " " span.quiet { (tag) } }
                        }
                    }
                    @if needing.len() > WORKTREE_LINES {
                        li.quiet { "+" (needing.len() - WORKTREE_LINES) " more" }
                    }
                }
            }
        }
        @if let Some(ci) = ci {
            @for (group, label) in [(Group::Branch, "CI"), (Group::Mine, "Mine"), (Group::Review, "Review")] {
                @let rows: Vec<_> = ci.rows.iter().filter(|r| r.group == group).collect();
                @if !rows.is_empty() {
                    p.ci {
                        (icons::github())
                        span.quiet { (label) }
                        @for row in rows {
                            " "
                            a.chip href=[row.link.starts_with("https://").then_some(&row.link)]
                                target="_blank" rel="noopener noreferrer"
                                title=(row.title.clone().unwrap_or_else(|| ci_word(row.state).into())) {
                                span class=(format!("dot {}", ci_word(row.state))) {} " "
                                (crate::github::ci::subject_label(&row.subject))
                            }
                        }
                    }
                }
            }
            @if ci.other_prs > 0 { p.quiet { "+" (ci.other_prs) " PRs" } }
        }
    }
}

fn ci_word(state: CiState) -> &'static str {
    match state {
        CiState::Running => "running",
        CiState::Passed => "passed",
        CiState::Failed => "failed",
        CiState::Unknown => "unknown",
    }
}

fn status_word(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "idle",
        AgentStatus::Working => "working",
        AgentStatus::Blocked => "blocked",
        AgentStatus::Done => "done",
        AgentStatus::Unknown => "unknown",
    }
}

/// The tab bar: Run, which stays, then each tab open whose command or
/// agent is still there, which closes with its ×.
fn tabs_region(place: &Place, tabs: &[Tab], commands: &[Value], space: Option<&Space>, features: &[Listed]) -> Region {
    let mut open: Vec<&Tab> = tabs.iter().collect();
    if let Some(tab) = &place.tab
        && !open.contains(&tab)
    {
        open.push(tab);
    }
    let key = tabs_key(place);
    let close = |tab: &Tab| {
        let to = match place.tab.as_ref() == Some(tab) {
            true => place.with(None).path(),
            false => place.path(),
        };
        format!(
            "$tabs = $tabs.filter(t => t !== '{}'); \
             localStorage.setItem('{key}', JSON.stringify($tabs)); window.location.replace('{to}')",
            tab.key(),
        )
    };
    // Its name, while there is what it shows: a command, an agent.
    let name = |tab: &Tab| match tab {
        Tab::Console(c) => (commands.iter())
            .find(|x| x["id"] == c.as_str())
            .map(|x| text(&x["command"]).to_owned()),
        Tab::Agent(p) => (space.into_iter().flat_map(|s| &s.agents))
            .find(|a| a.pane == *p)
            .map(|a| a.label.clone()),
        Tab::Feature(slug) => features.iter().find(|f| f.slug == *slug).map(|f| f.title.clone()),
        Tab::Git => Some("Git".to_owned()),
        Tab::Settings => Some("Settings".to_owned()),
        Tab::New => Some("New feature".to_owned()),
    };
    let on = |tab: Option<&Tab>| (place.tab.as_ref() == tab).then_some("page");
    let tip = |what: &str, action: &str| tab_tip(place, what, action);
    // The tabs shown, numbered as the keys go to them: Run is 1.
    let shown: Vec<(&Tab, String)> = open.into_iter().filter_map(|t| name(t).map(|n| (t, n))).collect();
    let html = html! {
        nav #tabs aria-label="Tabs" {
            a.tab.run.on[place.tab.is_none()] href=(place.with(None).path()) aria-current=[on(None)] {
                span.num { "1" } "Run"
            }
            @for (i, (tab, full)) in shown.iter().enumerate() {
                span.tab.on[place.tab.as_ref() == Some(*tab)].feature[matches!(tab, Tab::Feature(_))] {
                    a href=(place.with(Some((*tab).clone())).path()) aria-current=[on(Some(*tab))] title=(full) {
                        @if i + 2 <= 9 { span.num { (i + 2) } }
                        @if let Tab::Agent(_) = tab { (icons::agent(full)) }
                        (short(full))
                    }
                    button.close type="button" aria-label="Close the tab" title="Close the tab"
                        data-on:click=(close(tab)) { (icons::icon("cross")) }
                }
            }
            @if !shown.iter().any(|(t, _)| **t == Tab::Settings) && space.is_some() {
                a.tab.add href=(place.with(Some(Tab::Settings)).path()) title=(tip("Open the project's settings", "project-settings"))
                    aria-label="Settings" { (icons::icon("sliders")) }
            }
            @if !shown.iter().any(|(t, _)| **t == Tab::New) && space.is_some() {
                a.tab.add href=(place.with(Some(Tab::New)).path()) title=(tip("Start a new feature", "new-feature"))
                    aria-label="New feature" { (icons::icon("plus")) }
            }
        }
    };
    Region { id: "tabs", html }
}

/// The most characters a tab's name shows, as the desktop's console tabs.
const TAB_NAME: usize = 28;

/// `name`, cut to `TAB_NAME` characters.
fn short(name: &str) -> String {
    match name.chars().count() > TAB_NAME {
        true => name.chars().take(TAB_NAME - 1).chain(['…']).collect(),
        false => name.to_owned(),
    }
}

fn body_none(named: bool) -> Markup {
    match named {
        true => html! { p.quiet { "No such workspace" } },
        false => html! { p.quiet { "No workspace" } },
    }
}

/// The Run tab: the commands of the open workspace's repositories, with how
/// each does.
fn body_run(place: &Place, space: &Space, standing: Result<Value, String>) -> Markup {
    match standing {
        Err(why) => html! { p.error { "Couldn't read the run commands: " (why) } },
        Ok(standing) => run_tab(place, space, &standing),
    }
}

/// The action `what` of command `only` (none, all of them) as a Datastar
/// expression.
pub(super) fn post(id: &str, what: &str, only: &str) -> String {
    format!("@post('/p/{}/run?what={what}&only={}')", encode(id), encode(only))
}

fn run_tab(place: &Place, space: &Space, standing: &Value) -> Markup {
    let id = place.project.as_str();
    let all = standing["commands"].as_array().map(Vec::as_slice).unwrap_or_default();
    // shortcut: a command is the workspace's by its repository's folder
    // name (the workspace is that folder, or holds it); one in a worktree
    // named otherwise shows none. Upgrade once the daemon knows each
    // workspace's repositories.
    let mine: Vec<&Value> = (all.iter())
        .filter(|c| {
            let repo = text(&c["repo"]);
            space.dir.file_name().is_some_and(|n| n == repo) || space.dir.join(repo).is_dir()
        })
        .collect();
    let post = |what: &str, only: &str| post(id, what, only);
    html! {
        @if let Some(doing) = standing["doing"].as_str() { p.quiet { (doing) } }
        @if let Some(failed) = standing["failed"].as_str() { p.error { (failed) } }
        @if mine.is_empty() {
            p.quiet { "No run commands for this workspace" }
        } @else {
            div.buttons {
                button type="button" title="Stops every run command of the project"
                    data-on:click=(post("stop", "")) { "Stop all" }
            }
            ul.runs {
                @for c in &mine {
                    @let cid = text(&c["id"]);
                    @let (word, class) = state_word(c);
                    li {
                        span.repo.quiet { (text(&c["repo"])) }
                        a.command href=(place.with(Some(Tab::Console(cid.to_owned()))).path()) title="Open its console" {
                            code { (text(&c["command"])) }
                        }
                        @if c["on"] == false { span.quiet { " off" } }
                        span class=(format!("state {class}")) { (word) }
                        @if c["state"] == "elsewhere" {
                        } @else if matches!(text(&c["state"]), "running" | "starting") {
                            button type="button" data-on:click=(post("stop", cid)) { "Stop" }
                            button type="button" data-on:click=(post("restart", cid)) { "Restart" }
                        } @else {
                            button type="button" data-on:click=(post("start", cid)) { "Start" }
                        }
                    }
                }
            }
        }
    }
}

/// How a run command does, in words, and its style.
pub(super) fn state_word(command: &Value) -> (String, &'static str) {
    match text(&command["state"]) {
        "starting" => ("starting".into(), "wait"),
        "running" => ("running".into(), "ok"),
        // gerdr didn't start it: it can't stop it or show its output.
        "elsewhere" => ("running in a terminal".into(), "ok"),
        "stopped" => ("stopped".into(), "quiet"),
        "ended" => match command["code"].as_i64() {
            Some(0) | None => ("ended".into(), "quiet"),
            Some(code) => (format!("failed ({code})"), "bad"),
        },
        _ => ("not started".into(), "quiet"),
    }
}

/// How a page starts: the last `heard` its browser kept, to listen from.
pub(super) const HEAR: &str = "$heard = localStorage.getItem('gerdr-heard') || ''; ";

/// How a page listens on its event stream at `url`: opened again whenever
/// it ends, the web view restarted too, for as long as the page is open.
pub(super) fn listen(url: &str) -> String {
    format!("@get('{url}', {{retry: 'always', retryMaxCount: Infinity}})")
}

/// gerdr's icon at the start of every header: a press goes home.
pub(super) fn home_mark() -> Markup {
    html! { a.home-mark href="/" title="Home" { img src="/icon.svg" alt="Home" width="28" height="28"; } }
}

/// The line saying gerdr can't be reached (shell.js), hidden: in the page,
/// and sent again each time its stream opens, with which run of the web
/// this is.
pub(super) fn back() -> Markup {
    html! { div #offline role="status" hidden data-run=(*RUN) {} }
}

/// How a page keeps the `heard` its stream sends, for its next page.
pub(super) const KEEP_HEARD: &str = "$heard && localStorage.setItem('gerdr-heard', $heard)";

/// Write the shell's event stream to `out`: its head, what the flow said
/// after time `heard` (as the page last heard it), and every region at once, then, each time the flow
/// view changes or `beat` goes by, the regions whose HTML changed (a beat
/// when none did), while `still` says to go on and `out` takes it.
pub(super) fn stream(
    out: &mut impl Write,
    changes: &flow_link::Changes,
    beat: Duration,
    heard: Option<u64>,
    mut still: impl FnMut() -> bool,
    mut render: impl FnMut() -> Vec<Region>,
) -> std::io::Result<()> {
    if !still() {
        return Ok(());
    }
    let mut sent = HashMap::new();
    let mut seen = changes.now();
    out.write_all(EVENTS_HEAD.as_bytes())?;
    // Datastar waits longer each time it opens a stream again; open, it
    // starts over from a second.
    out.write_all(b"retry: 1000\n\n")?;
    // What was said while the page was away, or before it opened.
    let mut said_at = changes.last_said(seen);
    if let Some(after) = heard {
        said(out, &changes.said_after(after, seen))?;
        said_at = said_at.max(after);
    }
    heard_to(out, said_at)?;
    patch(out, &back().into_string())?;
    push(out, &mut sent, render())?;
    out.flush()?;
    loop {
        let n = changes.wait_past(seen, beat);
        if !still() {
            return Ok(());
        }
        // What the flow said with no window there: toasts of this page.
        if let Some(at) = said(out, &changes.said_between(seen, n))? {
            heard_to(out, at)?;
        }
        seen = seen.max(n);
        // A beat renders too: a console's output changes with no news.
        if !push(out, &mut sent, render())? {
            out.write_all(b": beat\n\n")?;
        }
        out.flush()?;
    }
}

/// `said`, what the flow said, to the page; when the last was said.
fn said(out: &mut impl Write, said: &[(u64, serde_json::Value)]) -> std::io::Result<Option<u64>> {
    let Some((at, _)) = said.last() else { return Ok(None) };
    let lines: Vec<serde_json::Value> = said.iter().map(|(_, line)| line.clone()).collect();
    patch(out, &said_lines(&lines).into_string())?;
    Ok(Some(*at))
}

/// That the page has heard what was said up to time `at`: the stream's
/// event id, which Datastar sends back when it opens the stream again, and
/// the page's `heard`, which it keeps for its next page (`KEEP_HEARD`).
fn heard_to(out: &mut impl Write, at: u64) -> std::io::Result<()> {
    write!(out, "event: datastar-patch-signals\nid: {at}\ndata: signals {{\"heard\":\"{at}\"}}\n\n")
}

/// Each region of `regions` whose HTML isn't the one last sent, as a
/// Datastar patch; whether there was one.
fn push(
    out: &mut impl Write,
    sent: &mut HashMap<&'static str, u64>,
    regions: Vec<Region>,
) -> std::io::Result<bool> {
    let mut any = false;
    for region in regions {
        let html = region.html.into_string();
        let mut hasher = DefaultHasher::new();
        html.hash(&mut hasher);
        let hash = hasher.finish();
        if sent.insert(region.id, hash) != Some(hash) {
            patch(out, &html)?;
            any = true;
        }
    }
    Ok(any)
}

/// `html` as a `datastar-patch-elements` event, morphed in by its id.
pub(super) fn patch(out: &mut impl Write, html: &str) -> std::io::Result<()> {
    out.write_all(b"event: datastar-patch-elements\n")?;
    // SSE ends a line at \r too: one there would cut the HTML short.
    for line in html.replace("\r\n", "\n").replace('\r', "\n").lines() {
        writeln!(out, "data: elements {line}")?;
    }
    out.write_all(b"\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(id: &'static str, text: &str) -> Region {
        Region {
            id,
            html: html! { div id=(id) { (text) } },
        }
    }

    #[test]
    fn a_patch_is_one_event_with_every_line_of_its_html() {
        let mut out = Vec::new();
        patch(&mut out, "<pre id=\"a\">x\r\ny\rz</pre>").unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "event: datastar-patch-elements\ndata: elements <pre id=\"a\">x\n\
             data: elements y\ndata: elements z</pre>\n\n"
        );
    }

    #[test]
    fn only_the_regions_that_changed_are_pushed_again() {
        let changes = flow_link::Changes::new();
        let mut out = Vec::new();
        let mut round = 0;
        let mut turns = 0;
        let still = || {
            turns += 1;
            if turns == 2 {
                changes.bump();
            }
            turns <= 3
        };
        let render = || {
            round += 1;
            let b = if round == 1 { "one" } else { "two" };
            vec![region("a", "same"), region("b", b)]
        };
        stream(&mut out, &changes, Duration::from_millis(1), NEW, still, render).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.starts_with(EVENTS_HEAD));
        assert_eq!(out.matches("id=\"a\"").count(), 1, "{out}");
        assert_eq!(out.matches("id=\"b\"").count(), 2, "{out}");
        assert!(out.contains(">two</div>"), "{out}");
    }

    #[test]
    fn a_stream_says_what_the_flow_said_once() {
        let changes = flow_link::Changes::new();
        changes.say(serde_json::json!({ "text": "before" }), 1);
        let mut out = Vec::new();
        let mut turns = 0;
        let still = || {
            turns += 1;
            if turns == 2 {
                changes.say(serde_json::json!({ "text": "Review <posted>", "level": "success",
                    "button": { "label": "Open", "href": "/go?p=a&s=b" } }), 2);
            }
            turns <= 3
        };
        stream(&mut out, &changes, Duration::from_millis(1), NEW, still, Vec::new).unwrap();
        let out = String::from_utf8(out).unwrap();
        // What was said before the page listened isn't said again.
        assert!(!out.contains("before"), "{out}");
        assert_eq!(out.matches("id=\"said\"").count(), 1, "{out}");
        assert!(out.contains("<p class=\"said success\" role=\"status\">Review &lt;posted&gt; <a class=\"button\" href=\"/go?p=a&amp;s=b\">Open</a></p>"), "{out}");
    }

    /// A page that heard nothing yet.
    const NEW: Option<u64> = None;

    #[test]
    fn a_page_back_hears_what_was_said_while_it_was_away() {
        let changes = flow_link::Changes::new();
        for n in 1..=7 {
            changes.say(serde_json::json!({ "text": format!("line {n}") }), n * 10);
        }
        // Said again when the link came back: heard already.
        changes.say(serde_json::json!({ "text": "line 7 again" }), 70);
        changes.bump();
        let back = |after| {
            let mut out = Vec::new();
            let mut turns = 0;
            let still = || {
                turns += 1;
                turns <= 1
            };
            stream(&mut out, &changes, Duration::from_millis(1), after, still, Vec::new).unwrap();
            String::from_utf8(out).unwrap()
        };
        // It heard what was said at 50: only 6 and 7 are said, then where it is.
        let out = back(Some(50));
        assert!(out.contains("retry: 1000\n\n"), "{out}");
        assert!(!out.contains("line 5") && out.contains("line 6") && out.contains("line 7<"), "{out}");
        assert!(!out.contains("again"), "{out}");
        assert!(out.contains("event: datastar-patch-signals\nid: 70\ndata: signals {\"heard\":\"70\"}\n\n"), "{out}");
        // Back from long away: the last five.
        let out = back(Some(0));
        assert!(!out.contains("line 2<") && out.contains("line 3") && out.contains("line 7"), "{out}");
        // Up to date, or nothing heard: nothing again, and it heard all.
        assert!(!back(Some(70)).contains("line "));
        let out = back(None);
        assert!(!out.contains("line ") && out.contains("id: 70\n"), "{out}");
        // Each time it opens: the line saying gerdr can't be reached, hidden,
        // with which run of the web this is, for a page of another to reload.
        assert!(out.contains(&format!("<div id=\"offline\" role=\"status\" hidden data-run=\"{}\">", *RUN)), "{out}");
    }

    #[test]
    fn a_stream_refused_says_nothing() {
        let changes = flow_link::Changes::new();
        let mut out = Vec::new();
        stream(&mut out, &changes, Duration::from_millis(1), NEW, || false, Vec::new).unwrap();
        assert!(out.is_empty());
    }

    fn space(id: &str, label: &str, dir: &str) -> Space {
        Space {
            id: id.into(),
            label: label.into(),
            dir: dir.into(),
            open: true,
            agents: Vec::new(),
        }
    }

    #[test]
    fn shell_paths_name_a_project_a_workspace_and_a_tab() {
        let at = |p: &str, w: Option<&str>, tab: Option<Tab>| Place {
            project: p.into(),
            workspace: w.map(Into::into),
            tab,
            look: Look::default(),
            client: String::new(),
            mobile: false,
        };
        assert_eq!(place("my%20app"), Some(at("my app", None, None)));
        assert_eq!(place("a/g1"), Some(at("a", Some("g1"), None)));
        let console = at("a", Some("g 1"), Some(Tab::Console("c/1".into())));
        assert_eq!(place("a/g%201/console/c%2F1"), Some(console.clone()));
        assert_eq!(console.path(), "/p/a/g%201/console/c%2F1");
        assert_eq!(console.with(None).path(), "/p/a/g%201");
        let agent = at("a", Some("g1"), Some(Tab::Agent("w-1:p 2".into())));
        assert_eq!(place("a/g1/agent/w-1%3Ap%202"), Some(agent.clone()));
        assert_eq!(agent.path(), "/p/a/g1/agent/w-1%3Ap%202");
        assert_eq!(Tab::parse("agent/w-1%3Ap%202"), agent.tab);
        assert_eq!(Tab::parse("nope/x"), None);
        assert_eq!(place("a/"), None);
        assert_eq!(place("a/b/c"), None);
        assert_eq!(place("a/b/other/c"), None);
        assert_eq!(place("a/b/console/"), None);
        assert_eq!(place(""), None);
    }

    #[test]
    fn the_tab_bar_keeps_run_and_each_tab_open_that_is_still_there() {
        let place = Place { project: "p".into(), workspace: Some("w".into()), tab: Some(Tab::Console("c2".into())), ..Place::default() };
        let commands = [
            serde_json::json!({ "id": "c1", "command": "make <up>" }),
            serde_json::json!({ "id": "c2", "command": "worker" }),
        ];
        let mut w = space("w", "w", "/w");
        w.agents.push(crate::flow::spaces::SpaceAgent {
            pane: "p9".into(),
            label: "<claude>".into(),
            status: AgentStatus::Working,
        });
        let tabs = [
            Tab::Console("c1".into()),
            Tab::Console("gone".into()),
            Tab::Agent("p9".into()),
            Tab::Agent("left".into()),
        ];
        let html = tabs_region(&place, &tabs, &commands, Some(&w), &[]).html.into_string();
        assert!(html.contains("href=\"/p/p/w\"><span class=\"num\">1</span>Run</a>"), "{html}");
        assert!(html.contains("make &lt;up&gt;"), "{html}");
        assert!(html.contains("aria-current=\"page\" title=\"worker\"><span class=\"num\">4</span>worker</a>"), "{html}");
        assert!(html.contains("href=\"/p/p/w/agent/p9\" title=\"&lt;claude&gt;\""), "{html}");
        assert!(!html.contains("gone") && !html.contains("left"), "{html}");
        assert_eq!(short(&"x".repeat(40)).chars().count(), TAB_NAME);
        // Closing another tab stays; closing this one goes to Run.
        assert!(html.contains("t !== 'console/c1'") && html.contains("replace('/p/p/w/console/c2')"), "{html}");
        assert!(html.contains("t !== 'console/c2'") && html.contains("replace('/p/p/w')"), "{html}");
    }

    #[test]
    fn a_workspace_shows_its_branch_worktrees_needing_a_look_and_its_ci() {
        use crate::git::Worktree;
        use crate::github::ci::{CiRow, Subject};
        let worktree = |branch: &str, merged| Worktree {
            branch: Some(branch.into()),
            merged,
            ..Worktree::default()
        };
        let status = GitStatus {
            branch: Some("main".into()),
            ahead: 2,
            dirty: true,
            worktrees: vec![worktree("feat/<x>", false), worktree("done", true)],
            ..GitStatus::default()
        };
        let row = |subject, group, link: &str| CiRow {
            subject,
            title: Some("Fix <it>".into()),
            head: None,
            state: CiState::Failed,
            checks: Vec::new(),
            link: link.into(),
            group,
            watched: false,
        };
        let ci = RepoCi {
            slug: "o/r".into(),
            host: "github.com".into(),
            rows: vec![
                row(Subject::Branch("main".into()), Group::Branch, "https://github.com/o/r/actions/runs/1"),
                row(Subject::Pr(7), Group::Review, "javascript:alert(1)"),
            ],
            other_prs: 3,
            closed: Vec::new(),
            error: None,
        };
        let html = space_git(Some(&status), Some(&ci)).into_string();
        assert!(html.contains(r#"<span class="branch">main</span>"#), "{html}");
        assert!(html.contains("↑2") && html.contains("+2 worktrees"), "{html}");
        // Only the unmerged worktree needs a look; its name is escaped.
        assert!(html.contains("feat/&lt;x&gt;") && html.contains("unmerged"), "{html}");
        assert!(!html.contains(">done<"), "{html}");
        assert!(html.contains(r#"href="https://github.com/o/r/actions/runs/1""#), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("Review") && html.contains("#7") && html.contains("dot failed"), "{html}");
        assert!(html.contains("Fix &lt;it&gt;") && html.contains("+3 PRs"), "{html}");
        assert_eq!(space_git(None, None).into_string(), "");
    }

    #[test]
    fn the_sidebar_links_each_workspace_and_escapes_its_text() {
        let mut first = space("g1", "<b>api</b>", "/a");
        first.agents.push(crate::flow::spaces::SpaceAgent {
            pane: "p1".into(),
            label: "<claude>".into(),
            status: AgentStatus::Blocked,
        });
        let mut second = space("g2", "web", "/b");
        second.open = false;
        let at = Place { project: "p".into(), workspace: Some("g2".into()), ..Place::default() };
        let features = [
            Listed { slug: "s<1>".into(), title: "Login <form>".into(), dir: "/a".into() },
            Listed { slug: "s2".into(), title: "Elsewhere".into(), dir: "/zz".into() },
        ];
        let html = side(&at, Some("g2"), &Ok(vec![first, second]), &features).html.into_string();
        // A feature opens in its own workspace, else in the open one.
        assert!(html.contains("href=\"/p/p/g1/feature/s%3C1%3E\""), "{html}");
        assert!(html.contains("Login &lt;form&gt;"), "{html}");
        assert!(html.contains("href=\"/p/p/g2/feature/s2\""), "{html}");
        assert_eq!(html.matches("Elsewhere").count(), 1, "{html}");
        assert!(html.starts_with("<nav id=\"side\""), "{html}");
        assert!(html.contains("&lt;b&gt;api&lt;/b&gt;"), "{html}");
        assert!(html.contains("&lt;claude&gt;"), "{html}");
        assert!(html.contains("dot blocked"), "{html}");
        assert!(html.contains("href=\"/p/p/g1/agent/p1\""), "{html}");
        assert!(html.contains("href=\"/p/p/g2\" aria-current=\"page\""), "{html}");
        assert!(html.contains("closed"), "{html}");
        let down = side(&at, None, &Err("<gone>".into()), &[]).html.into_string();
        assert!(down.contains("&lt;gone&gt;"), "{down}");
    }

    #[test]
    fn the_run_tab_shows_its_workspaces_commands_with_their_actions() {
        let dir = std::env::temp_dir().join(format!("gerdr-shell-run-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("api")).unwrap();
        let home = space("g1", "home", dir.to_str().unwrap());
        let standing = serde_json::json!({ "commands": [
            { "id": "c1", "repo": "api", "command": "make <run>", "on": true, "state": "running" },
            { "id": "c2", "repo": "api", "command": "worker", "on": false, "state": "ended", "code": 2 },
            { "id": "c3", "repo": "other", "command": "x", "on": true, "state": "idle" },
            { "id": "c4", "repo": "api", "command": "beat", "on": true, "state": "elsewhere" },
        ]});
        let place = Place { project: "p".into(), workspace: Some("g1".into()), tab: None, ..Place::default() };
        let html = run_tab(&place, &home, &standing).into_string();
        assert!(html.contains("make &lt;run&gt;"), "{html}");
        assert!(html.contains("href=\"/p/p/g1/console/c1\""), "{html}");
        assert!(html.contains("@post('/p/p/run?what=restart&amp;only=c1')"), "{html}");
        assert!(html.contains("@post('/p/p/run?what=start&amp;only=c2')"), "{html}");
        assert!(html.contains("failed (2)"), "{html}");
        assert!(!html.contains(">x<"), "{html}");
        assert!(html.contains("running in a terminal"), "{html}");
        assert!(!html.contains("only=c4"), "{html}");
        let elsewhere = space("g2", "web", "/nowhere/web");
        let none = run_tab(&place, &elsewhere, &standing).into_string();
        assert!(none.contains("No run commands for this workspace"), "{none}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_goes_on_with_its_own_post_and_escape_closes_it() {
        let html = ask_html("Run <it>?", "body", "Trust and run", "@post('/x')").into_string();
        assert!(html.contains("Run &lt;it&gt;?"), "{html}");
        assert!(html.contains("data-on:click=\"@post('/x')\""), "{html}");
        assert!(html.contains("Escape"), "{html}");
        assert!(said_html("", "info").into_string() == "<div id=\"said\"></div>");
    }

    #[test]
    fn the_page_keeps_its_tabs_and_listens_on_its_own_place() {
        let at = Place { project: "my-app".into(), workspace: Some("g 1".into()), tab: Some(Tab::Console("c1".into())), ..Place::default() };
        let html = page(&at, "My <app>", vec![region("side", "s")]).into_string();
        assert!(html.contains("@get('/p/my-app/g%201/console/c1/events', {retry: 'always', retryMaxCount: Infinity})"), "{html}");
        assert!(html.contains("localStorage.getItem('gerdr.tabs.my-app/g%201')"), "{html}");
        assert!(html.contains("[...$tabs, 'console/c1']"), "{html}");
        assert!(html.contains("<title>My &lt;app&gt; · gerdr</title>"), "{html}");
        assert!(html.contains("src=\"/datastar.js\""), "{html}");
        let first = page(&Place { project: "my-app".into(), ..Place::default() }, "x", Vec::new()).into_string();
        assert!(first.contains("@get('/p/my-app/events', {retry") && !first.contains("[...$tabs"), "{first}");
        // A narrow screen goes to the phone's shell, which stays.
        assert!(first.contains("matchMedia('(max-width: 640px)')"), "{first}");
        let phone = Place { mobile: true, ..at.clone() };
        assert_eq!(phone.path(), "/m/my-app/g%201/console/c1");
        let html = page(&phone, "x", Vec::new()).into_string();
        assert!(html.contains("@get('/m/my-app/g%201/console/c1/events', {retry") && !html.contains("matchMedia"), "{html}");
        assert!(html.contains("<body class=\"mobile\"") && html.contains("href=\"/m/my-app\">‹ Workspaces"), "{html}");
    }

    #[test]
    fn a_wide_page_gets_the_prefix_keys_and_where_they_go_and_the_phone_none() {
        let at = Place { project: "my-app".into(), workspace: Some("g 1".into()), ..Place::default() };
        let html = page(&at, "x", Vec::new()).into_string();
        assert!(html.contains("src=\"/keys.js\"") && html.contains("data-keys=\"{&quot;keys&quot;:["), "{html}");
        assert!(html.contains("&quot;repos&quot;:&quot;/p/my-app/g%201/git/repos&quot;"), "{html}");
        // No workspace: nothing for Git, Settings or New feature to open in.
        let bare = page(&Place { project: "my-app".into(), ..Place::default() }, "x", Vec::new()).into_string();
        assert!(bare.contains("data-keys") && !bare.contains("data-go"), "{bare}");
        let phone = page(&Place { mobile: true, ..at }, "x", Vec::new()).into_string();
        assert!(!phone.contains("keys.js") && !phone.contains("data-keys") && !phone.contains("data-go"), "{phone}");
        let keys = serde_json::json!({ "prefix": { "label": "Ctrl+B" }, "keys": [{ "action": "repos", "label": "G" }] });
        assert_eq!(key_tip(&keys, "repos").as_deref(), Some("Ctrl+B G"));
        assert_eq!(key_tip(&keys, "features"), None);
    }

}
