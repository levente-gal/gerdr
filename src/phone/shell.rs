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
    projects::{
        self,
        run_commands::{CommandState, RunNow, RunStanding},
    },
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
pub(super) const SIDE_JS: &str = include_str!("../../assets/web/side.js");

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
/// `<project>/<workspace>/<tab>`, a tab past Run; a feature's page,
/// `<project>/feature/<slug>[/<tab>]`; or a page of the project's,
/// `<project>/git`, `/settings` or `/new`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Place {
    pub(super) project: String,
    pub(super) workspace: Option<String>,
    /// The feature whose page this is: its tab comes first, then the tabs
    /// of its own workspace, the one on its folder.
    pub(super) feature: Option<String>,
    /// The tab open past Run. None, the Run tab. Git, Settings and New
    /// are pages of the project's, with no tabs.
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
        match (&self.tab, &self.feature, &self.workspace) {
            (Some(Tab::Git), ..) => path.push_str("/git"),
            (Some(Tab::Settings), ..) => path.push_str("/settings"),
            (Some(Tab::New), ..) => path.push_str("/new"),
            (tab, Some(slug), _) => {
                path.push_str(&format!("/feature/{}", encode(slug)));
                match tab {
                    Some(Tab::Feature(_)) | None => {}
                    Some(tab) => path.push_str(&format!("/{}", tab.key())),
                }
            }
            (tab, None, Some(w)) => {
                path.push_str(&format!("/{}", encode(w)));
                if let Some(tab) = tab {
                    path.push_str(&format!("/{}", tab.key()));
                }
            }
            (_, None, None) => {}
        }
        path
    }

    /// This place with `tab` open; none, the Run tab, on a feature's page
    /// its tab.
    pub(super) fn with(&self, tab: Option<Tab>) -> Place {
        Place { tab, ..self.clone() }.settled()
    }

    /// This place as its tab has it: a feature's tab is its page, and Git,
    /// Settings and New are the project's pages, in no workspace.
    fn settled(mut self) -> Place {
        match &self.tab {
            Some(Tab::Git | Tab::Settings | Tab::New) => {
                self.workspace = None;
                self.feature = None;
            }
            Some(Tab::Feature(slug)) => self.feature = Some(slug.clone()),
            None => self.tab = self.feature.clone().map(Tab::Feature),
            _ => {}
        }
        if self.feature.is_some() {
            self.workspace = None;
        }
        self
    }

    /// Whether this is a page of the project's: Git, Settings, New feature.
    pub(super) fn project_page(&self) -> bool {
        matches!(self.tab, Some(Tab::Git | Tab::Settings | Tab::New))
    }

    /// Whether this is the phone's list of the project's workspaces.
    fn listing(&self) -> bool {
        self.workspace.is_none() && self.feature.is_none() && !self.project_page()
    }
}

pub(super) fn place(path: &str) -> Option<Place> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    // A workspace's tab: only a console or an agent past its Run; an older
    // page's feature, Git or Settings tab names their pages now.
    let (workspace, feature, tab) = match parts[1..] {
        [] => (None, None, None),
        ["git"] => (None, None, Some(Tab::Git)),
        ["settings"] => (None, None, Some(Tab::Settings)),
        ["new"] => (None, None, Some(Tab::New)),
        ["feature", slug] => (None, Some(slug), Some(Tab::Feature(decode(slug)))),
        // Its Run tab, gone: its page.
        ["feature", slug, "run"] => (None, Some(slug), Some(Tab::Feature(decode(slug)))),
        ["feature", slug, kind, id] => match Tab::of(kind, id)? {
            tab @ (Tab::Console(_) | Tab::Agent(_)) => (None, Some(slug), Some(tab)),
            _ => return None,
        },
        [w] => (Some(w), None, None),
        [w, kind, id] => (Some(w), None, Some(Tab::of(kind, id)?)),
        _ => return None,
    };
    let place = Place {
        project: decode(parts[0]),
        workspace: workspace.map(decode),
        feature: feature.map(decode),
        tab,
        look: Look::default(),
        client: String::new(),
        mobile: false,
    };
    Some(place.settled())
}

/// `GET <place>`, asked for at path `asked`: the page, with its regions as
/// they are now. An older address, or a feature's workspace, sends the
/// browser on to the page showing it now (`moved`); with no workspace
/// named, the first that is no feature's.
pub(super) fn get(place: &Place, asked: &str) -> Reply {
    let store = projects::Store::load().0;
    let Some(project) = store.project(&place.project) else {
        return Reply::error(404, "No such project");
    };
    let (spaces, features) = read_view(&place.project).unwrap_or_default();
    let mut place = moved(place.clone(), &spaces, &features);
    if place.path() != asked {
        return super::home_page::sent_to(&format!("{}{}", place.path(), place.look.query()));
    }
    // The phone lists the workspaces on a page of their own.
    if place.listing() && !place.mobile {
        place.workspace = (spaces.iter())
            .find(|s| !features.iter().any(|f| f.dir == s.dir))
            .map(|s| s.id.clone());
    }
    let html = page(&place, &project.name, regions(&place, &[]));
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// The project's workspaces and open features, as the flow view has them.
fn read_view(id: &str) -> Result<(Vec<Space>, Vec<Listed>), String> {
    flow_link::with_view(|view| {
        let spaces = view.mirror.workspaces.get(id).cloned().unwrap_or_default();
        let features = (view.features.all.get(id).into_iter().flatten())
            .filter(|f| f.status == crate::feature::Status::Open)
            .map(|f| Listed { slug: f.slug.clone(), title: f.title.clone(), dir: f.dir.clone() })
            .collect();
        (spaces, features)
    })
}

/// Where `place` shows now. A feature's workspace is its page's: the
/// workspace's Run, the feature's tab, and its other tabs the page's. An
/// agent of a feature's page in a workspace not the feature's is that
/// workspace's.
fn moved(mut place: Place, spaces: &[Space], features: &[Listed]) -> Place {
    let feature_of = |space: &Space| features.iter().find(|f| f.dir == space.dir);
    if let (Some(slug), Some(Tab::Agent(pane))) = (&place.feature, &place.tab) {
        let own = (features.iter().find(|f| f.slug == *slug))
            .and_then(|f| spaces.iter().find(|s| s.dir == f.dir));
        let holds = |s: &&Space| s.agents.iter().any(|a| a.pane == *pane);
        if !own.is_some_and(|s| holds(&s))
            && let Some(other) = spaces.iter().find(holds)
        {
            place.feature = None;
            place.workspace = Some(other.id.clone());
        }
    }
    let space = (place.workspace.as_ref()).and_then(|w| spaces.iter().find(|s| s.id == *w));
    if let Some(f) = space.and_then(feature_of) {
        place.workspace = None;
        place.feature = Some(f.slug.clone());
        if place.tab.is_none() {
            place.tab = Some(Tab::Feature(f.slug.clone()));
        }
    }
    place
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
        return super::file(&name, body);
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
pub(super) fn said_lines(lines: &[super::SaidLine]) -> Markup {
    use super::SaidButton;
    // Many at once, after a page was away: the last five.
    let lines = &lines[lines.len().saturating_sub(5)..];
    html! {
        div #said {
            @for l in lines {
                p class=(format!("said {}", l.level.unwrap_or("info"))) role="status" {
                    (l.text)
                    @match &l.button {
                        Some(SaidButton::Link { label, href }) => { " " a.button href=(href) { (label) } }
                        Some(SaidButton::Flow { label, flow }) => { " " button type="button" data-flow=(flow) { (label) } }
                        None => {}
                    }
                }
            }
        }
    }
}

/// The key of `place`'s workspace's open tabs in the browser's storage:
/// a feature's page keeps its own.
fn tabs_key(place: &Place) -> String {
    match &place.feature {
        Some(slug) => format!("gerdr.tabs.{}/feature/{}", encode(&place.project), encode(slug)),
        None => {
            let w = place.workspace.as_deref().unwrap_or_default();
            format!("gerdr.tabs.{}/{}", encode(&place.project), encode(w))
        }
    }
}

/// Whether `tab` is one a page keeps open past Run: a console or an agent.
/// Older pages kept a feature's, Git's and Settings' too: those are pages.
fn kept(tab: &Tab) -> bool {
    matches!(tab, Tab::Console(_) | Tab::Agent(_))
}

/// The page: it reads its workspace's open tabs from the browser's
/// storage, adds its own, and listens on its events with them.
fn page(place: &Place, name: &str, regions: Vec<Region>) -> Markup {
    let key = tabs_key(place);
    let own = match &place.tab {
        Some(tab) if kept(tab) => format!("$tabs = $tabs.includes('{0}') ? $tabs : [...$tabs, '{0}']; ", tab.key()),
        _ => String::new(),
    };
    // A narrow screen gets the phone's shell, from any link to the wide one.
    let narrow = match place.mobile {
        true => "",
        false => "matchMedia('(max-width: 640px)').matches && location.replace('/m' + location.pathname.slice(2) + location.search); ",
    };
    let init = format!(
        "{narrow}{HEAR}$gc = Math.random().toString(36).slice(2) + Date.now().toString(36); \
         $tabs = JSON.parse(localStorage.getItem('{key}') || '[]').filter(t => t.startsWith('console/') || t.startsWith('agent/')); {own}\
         localStorage.setItem('{key}', JSON.stringify($tabs)); {}",
        listen(&format!("{}/events{}", place.path(), place.look.query())),
    );
    // The phone's shell is touched, not typed: it gets no keys.
    let keys = (!place.mobile).then(|| web_keys().to_string());
    let at = |tab| place.with(Some(tab)).path();
    let go = (!place.mobile).then(|| {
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
                // Before the page shows: the sidebar's width and folds.
                script src="/side.js" data-project=(place.project) {}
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
                    @if place.mobile && !place.listing() {
                        a.quiet-chip.back href=(Place { workspace: None, feature: None, tab: None, ..place.clone() }.path()) { "‹ Workspaces" }
                    }
                    (project_chip(place, name))
                    @let on = |tab: Tab| (place.tab == Some(tab)).then_some("page");
                    a.quiet-chip.head-git href=(at(Tab::Git)) aria-current=[on(Tab::Git)]
                        title=(tab_tip(place, "Show the project's repositories", "repos")) {
                        (icons::icon("git-branch")) span.label { "Git" }
                    }
                    a.quiet-chip.head-settings href=(at(Tab::Settings)) aria-current=[on(Tab::Settings)]
                        title=(tab_tip(place, "Open the project's settings", "project-settings")) {
                        (icons::icon("sliders")) span.label { "Settings" }
                    }
                    span.grow {}
                    @if !place.mobile { button.quiet-chip type="button" data-keys-help title="Show the keys" { "Keys" } }
                }
                (back())
                (said_html("", "info"))
                @if !place.mobile {
                    // Dragged, or ←/→ while focused, it sets the sidebar's
                    // width; a double click puts it back (shell.js).
                    div #side-grip role="separator" aria-orientation="vertical" aria-label="Sidebar width"
                        tabindex="0" title="Drag to resize the sidebar, double-click to reset" {}
                }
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
    let (spaces, features) = match read_view(id) {
        Ok((spaces, features)) => (Ok(spaces), features),
        Err(why) => (Err(why), Vec::new()),
    };
    let feature = (place.feature.as_ref()).and_then(|slug| features.iter().find(|f| f.slug == *slug));
    // The workspace whose tabs show: a feature's own, on its folder.
    let open = match (&spaces, &place.workspace, feature) {
        (Ok(spaces), _, Some(f)) => spaces.iter().find(|s| s.dir == f.dir),
        (Ok(spaces), Some(w), None) if place.feature.is_none() => spaces.iter().find(|s| s.id == *w),
        _ => None,
    };
    let standing = open.map(|_| flow_link::ask(crate::flow::ask::RunStanding { project: id.to_owned() }).map_err(String::from));
    let commands = (standing.as_ref())
        .and_then(|s| s.as_ref().ok())
        .map(|s| s.commands.clone())
        .unwrap_or_default();
    let body = match (&place.tab, open.zip(standing)) {
        (Some(Tab::Git), _) if place.mobile => super::shell_repos::tab(id),
        (Some(Tab::Git), _) => super::git_tab::tab(id, id, &place.client),
        (Some(Tab::Settings), _) => super::shell_settings::tab(place),
        (Some(Tab::New), _) => super::shell_new::tab(place),
        (Some(Tab::Feature(slug)), _) => super::shell_feature::tab(place, slug),
        (_, None) => body_none(place),
        (Some(Tab::Console(c)), Some(_)) => super::shell_console::tab(
            place,
            flow_link::ask(crate::flow::ask::RunConsole { project: id.to_owned(), only: c.clone() }).map_err(String::from),
        ),
        (Some(Tab::Agent(pane)), Some(_)) => super::shell_agent::tab(place, pane),
        (None, Some((space, standing))) => body_run(place, space, standing),
    };
    let tabs: Vec<Tab> = tabs.iter().filter(|t| kept(t)).cloned().collect();
    let side = side(place, &spaces, &features, &super::project_cards(id));
    let tabs = tabs_region(place, &tabs, &commands, open, feature);
    let body = Region { id: "body", html: html! { main #body { (body) } } };
    match (place.mobile, place.listing()) {
        (false, _) => vec![side, tabs, body],
        (true, true) => vec![side],
        (true, false) => vec![tabs, body],
    }
}

/// An open feature of the project, as the shell lists it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Listed {
    pub(super) slug: String,
    pub(super) title: String,
    /// Its folder (`<root>/.features/<slug>`): the workspace on it is the
    /// feature's own, shown on its page and not with the workspaces.
    pub(super) dir: std::path::PathBuf,
}

/// The sidebar: the project's open features as cards (`cards`, as the
/// home has them), then its workspaces, each a block that folds, but those
/// of a feature. Folds are the browser's (side.js): a block's
/// `data-fold` names it, its `.fold-body` hides, its `.fold-only` shows.
fn side(place: &Place, spaces: &Result<Vec<Space>, String>, features: &[Listed], cards: &[super::feature_tab::FeatureCard]) -> Region {
    let id = place.project.as_str();
    let now = crate::sys::clock::now_secs();
    let page = |slug: &str, pane: Option<&str>| {
        let at = Place {
            project: id.to_owned(),
            feature: Some(slug.to_owned()),
            tab: Some(match pane {
                Some(pane) => Tab::Agent(pane.to_owned()),
                None => Tab::Feature(slug.to_owned()),
            }),
            mobile: place.mobile,
            ..Place::default()
        };
        at.path()
    };
    let new = place.with(Some(Tab::New)).path();
    let html = html! {
        nav #side aria-label="Features and workspaces" {
            section.features.block data-fold="features" {
                div.block-head {
                    (fold_button("features", "Features"))
                    h2 { "Features" }
                    span.count.fold-only { (cards.len()) }
                    span.grow {}
                    a.add href=(new) aria-current=[(place.tab == Some(Tab::New)).then_some("page")]
                        title=(tab_tip(place, "Start a new feature", "new-feature")) aria-label="New feature" {
                        (icons::icon("plus"))
                    }
                }
                div.fold-body {
                    @for f in cards {
                        @let slug = f.slug.as_str();
                        @let on = place.feature.as_deref() == Some(slug);
                        (super::home_page::card(f, now, &|pane| page(slug, pane), true, on))
                    }
                    @if cards.is_empty() { p.quiet.none { "No open features" } }
                }
            }
            @if let Some(why) = super::shell_git::problem(id) { p.error.small { (why) } }
            @match spaces {
                Ok(spaces) => {
                    @let shown: Vec<&Space> = spaces.iter().filter(|s| !features.iter().any(|f| f.dir == s.dir)).collect();
                    @if shown.is_empty() { p.quiet { "No workspaces" } }
                    ul.spaces {
                        @for space in shown { (space_block(place, space)) }
                    }
                },
                Err(why) => p.error { "The flow daemon can't be reached: " (why) },
            }
        }
    };
    Region { id: "side", html }
}

/// The chevron folding block `fold` of the sidebar, `what` by name.
fn fold_button(fold: &str, what: &str) -> Markup {
    html! {
        button.fold type="button" data-fold-toggle=(fold) aria-expanded="true" title=(format!("Fold {what}")) aria-label=(format!("Fold {what}")) {
            (icons::icon("chevron-down"))
        }
    }
}

/// A workspace in the sidebar: its folder and branch, then its agents,
/// each with its chat's title; folded, its agents' count.
fn space_block(place: &Place, space: &Space) -> Markup {
    let id = place.project.as_str();
    let on = place.workspace.as_deref() == Some(space.id.as_str()) && place.feature.is_none();
    let blocked = space.agents.iter().filter(|a| a.status == AgentStatus::Blocked).count();
    let fold = format!("ws:{}", space.id);
    let at = |tab: Option<Tab>| {
        Place { workspace: Some(space.id.clone()), feature: None, tab, mobile: place.mobile, project: id.to_owned(), ..Place::default() }
            .path()
    };
    let (status, ci) = super::shell_git::of(id, &space.dir);
    html! {
        li.space.block.on[on].closed[!space.open] data-fold=(fold) {
            div.block-head {
                (fold_button(&fold, &space.label))
                a.space-link href=(at(None)) aria-current=[on.then_some("page")] {
                    (icons::icon("folder"))
                    span.name { (space.label) }
                    @if !space.open { span.quiet.state { "closed" } }
                }
                @if !space.agents.is_empty() {
                    span.count.fold-only title=(agents_word(space.agents.len())) { (space.agents.len()) }
                }
                @if blocked > 0 { span.pill.turn title="Agents waiting for you" { (blocked) } }
            }
            div.fold-body {
                (space_git(status.as_ref(), ci.as_ref()))
                @if !space.agents.is_empty() {
                    ul.agents {
                        @for agent in &space.agents {
                            @let shown = on && place.tab == Some(Tab::Agent(agent.pane.clone()));
                            @let title = agent.title.as_deref().filter(|t| !t.is_empty());
                            li.agent.open[shown].blocked[agent.status == AgentStatus::Blocked] {
                                a href=(at(Some(Tab::Agent(agent.pane.clone()))))
                                    title=(title.map_or_else(|| "Open its tab".to_owned(), str::to_owned))
                                    aria-current=[shown.then_some("page")] {
                                    span class=(format!("dot {}", status_word(agent.status))) title=(status_word(agent.status)) {}
                                    span.two {
                                        span.line1 {
                                            (icons::agent(&agent.label))
                                            span.name { (agent.label) }
                                        }
                                        @if let Some(t) = title { span.title { (t) } }
                                    }
                                    @if agent.status == AgentStatus::Blocked { span.pill.turn { "your turn" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// "1 agent", "3 agents".
fn agents_word(n: usize) -> String {
    if n == 1 { "1 agent".to_owned() } else { format!("{n} agents") }
}

/// The most worktrees needing a look a workspace lists, as a window does.
const WORKTREE_LINES: usize = 3;

/// Where a workspace's repository stands: its branch with what it has to
/// push and pull and whether it has changes, the count of its other
/// worktrees, those of them that need a look; then its CI and pull
/// requests, a card opening the repository on GitHub, a line per group,
/// each a chip opening its page there.
fn space_git(status: Option<&GitStatus>, ci: Option<&RepoCi>) -> Markup {
    let short = |head: &Option<String>| head.as_deref().map_or("detached", |h| &h[..h.len().min(7)]).to_owned();
    let ci = ci.filter(|ci| !ci.rows.is_empty() || ci.other_prs > 0);
    html! {
        @if let Some(s) = status {
            div.space-git {
                @let branch = s.branch.clone().unwrap_or_else(|| short(&s.head));
                p.git {
                    (icons::icon("git-branch"))
                    span.branch.head title=(branch) { (branch) }
                    @if s.ahead > 0 { span.meta title="Commits to push" { "↑" (s.ahead) } }
                    @if s.behind > 0 { span.meta title="Commits to pull" { "↓" (s.behind) } }
                    @if s.dirty { span.changed title="Uncommitted changes" { "●" } }
                    @if !s.worktrees.is_empty() {
                        span.meta title="Other worktrees" { "+" (s.worktrees.len()) (if s.worktrees.len() == 1 { " worktree" } else { " worktrees" }) }
                    }
                }
                @let needing: Vec<_> = s.worktrees.iter().filter(|w| worktree_tag(w).is_some() || w.dirty).collect();
                @if !needing.is_empty() {
                    ul.worktrees {
                        @for w in needing.iter().take(WORKTREE_LINES) {
                            @let branch = w.branch.clone().unwrap_or_else(|| short(&w.head));
                            li {
                                span.branch title=(branch) { (branch) }
                                @if w.dirty { span.changed title="Uncommitted changes" { "●" } }
                                @if let Some(tag) = worktree_tag(w) { span.meta { (tag) } }
                            }
                        }
                        @if needing.len() > WORKTREE_LINES {
                            li.meta { "+" (needing.len() - WORKTREE_LINES) " more" }
                        }
                    }
                }
            }
        }
        @if let Some(ci) = ci {
            div.gh-card {
                @let repo = ci.web_url();
                a.open href=[repo.starts_with("https://").then_some(&repo)] target="_blank" rel="noopener noreferrer"
                    title=(format!("Open {} on GitHub", ci.slug)) aria-label=(format!("Open {} on GitHub", ci.slug)) {}
                @for (group, label) in [(Group::Branch, "CI"), (Group::Mine, "Mine"), (Group::Review, "Review")] {
                    @let rows: Vec<_> = ci.rows.iter().filter(|r| r.group == group).collect();
                    @if !rows.is_empty() {
                        p.ci {
                            (icons::github())
                            span.meta { (label) }
                            @for row in rows {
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
                @if ci.other_prs > 0 { p.meta { "+" (ci.other_prs) (if ci.other_prs == 1 { " PR" } else { " PRs" }) } }
            }
        }
    }
}

/// What sets a worktree apart in the sidebar, besides its changes (its
/// dot): gone, or merged and so safe to remove. Unmerged is the usual
/// state of a worktree at work, so it says nothing.
fn worktree_tag(w: &crate::git::Worktree) -> Option<&'static str> {
    if w.gone {
        Some("gone")
    } else if w.merged && !w.main {
        Some("merged")
    } else {
        None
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

/// The tab bar: on a feature's page its tab first, else Run, which
/// stays, while there is a workspace; then each tab open whose command or agent
/// is still there, which closes with its ×. A page of the project's has
/// none.
fn tabs_region(place: &Place, tabs: &[Tab], commands: &[CommandState], space: Option<&Space>, feature: Option<&Listed>) -> Region {
    let mut open: Vec<&Tab> = tabs.iter().collect();
    if let Some(tab) = place.tab.as_ref().filter(|t| kept(t))
        && !open.contains(&tab)
    {
        open.push(tab);
    }
    let key = tabs_key(place);
    // The tab a closed one gives way to: the feature's on its page.
    let first = place.feature.as_ref().map(|slug| Tab::Feature(slug.clone()));
    let close = |tab: &Tab| {
        let to = match place.tab.as_ref() == Some(tab) {
            true => place.with(first.clone()).path(),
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
        Tab::Console(c) => (commands.iter()).find(|x| x.id == *c).map(|x| x.command.clone()),
        Tab::Agent(p) => (space.into_iter().flat_map(|s| &s.agents))
            .find(|a| a.pane == *p)
            .map(|a| a.label.clone()),
        _ => None,
    };
    let on = |tab: Option<&Tab>| (place.tab.as_ref() == tab).then_some("page");
    let shown: Vec<(&Tab, String)> = match space {
        Some(_) => open.into_iter().filter_map(|t| name(t).map(|n| (t, n))).collect(),
        None => Vec::new(),
    };
    // Numbered as the keys go to them, from 1.
    let run = space.is_some() && first.is_none();
    let lead = usize::from(first.is_some()) + usize::from(run);
    let html = html! {
        nav #tabs aria-label="Tabs" {
            @if !place.project_page() {
                @if let Some(tab) = &first {
                    @let title = feature.map_or_else(|| place.feature.clone().unwrap_or_default(), |f| f.title.clone());
                    a.tab.feature.on[place.tab.as_ref() == Some(tab)] href=(place.with(Some(tab.clone())).path())
                        aria-current=[on(Some(tab))] title=(title) {
                        span.num { "1" } (short(&title))
                    }
                }
                @if run {
                    a.tab.run.on[place.tab.is_none()] href=(place.with(None).path()) aria-current=[on(None)] {
                        span.num { (lead) } "Run"
                    }
                }
                @for (i, (tab, full)) in shown.iter().enumerate() {
                    span.tab.on[place.tab.as_ref() == Some(*tab)] {
                        a href=(place.with(Some((*tab).clone())).path()) aria-current=[on(Some(*tab))] title=(full) {
                            @if i + lead < 9 { span.num { (i + lead + 1) } }
                            @if let Tab::Agent(_) = tab { (icons::agent(full)) }
                            (short(full))
                        }
                        button.close type="button" aria-label="Close the tab" title="Close the tab"
                            data-on:click=(close(tab)) { (icons::icon("cross")) }
                    }
                }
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

/// The body of a page with no workspace to show.
fn body_none(place: &Place) -> Markup {
    match (&place.feature, &place.workspace) {
        (Some(_), _) => html! { p.quiet { "This feature has no workspace of its own" } },
        (None, Some(_)) => html! { p.quiet { "No such workspace" } },
        (None, None) => html! { p.quiet { "No workspace" } },
    }
}

/// The Run tab: the commands of the open workspace's repositories, with how
/// each does.
fn body_run(place: &Place, space: &Space, standing: Result<RunStanding, String>) -> Markup {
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

fn run_tab(place: &Place, space: &Space, standing: &RunStanding) -> Markup {
    let id = place.project.as_str();
    let all = &standing.commands;
    // shortcut: a command is the workspace's by its repository's folder
    // name (the workspace is that folder, or holds it); one in a worktree
    // named otherwise shows none. Upgrade once the daemon knows each
    // workspace's repositories.
    let mine: Vec<&CommandState> = (all.iter())
        .filter(|c| {
            let repo = c.repo.as_str();
            space.dir.file_name().is_some_and(|n| n == repo) || space.dir.join(repo).is_dir()
        })
        .collect();
    let post = |what: &str, only: &str| post(id, what, only);
    html! {
        @if let Some(doing) = &standing.doing { p.quiet { (doing) } }
        @if let Some(failed) = &standing.failed { p.error { (failed) } }
        @if mine.is_empty() {
            p.quiet { "No run commands for this workspace" }
        } @else {
            div.buttons {
                button type="button" title="Stops every run command of the project"
                    data-on:click=(post("stop", "")) { "Stop all" }
            }
            // A repository's commands under its name, in the order given.
            @for repo in repos(&mine) {
                section.run-repo {
                    h3 { (repo) }
                    ul.runs {
                        @for c in mine.iter().filter(|c| c.repo == repo) {
                            @let cid = c.id.as_str();
                            @let (word, class) = state_word(c);
                            li {
                                a.command href=(place.with(Some(Tab::Console(cid.to_owned()))).path()) title="Open its console" {
                                    code { (c.command) }
                                }
                                @if !c.on { span.quiet { "off" } }
                                span class=(format!("state {class}")) { (word) }
                                // Said on every row: quiet, words only.
                                span.acts {
                                    @if c.state == RunNow::Elsewhere {
                                    } @else if c.up() {
                                        button.quiet type="button" data-on:click=(post("stop", cid)) { "Stop" }
                                        button.quiet type="button" data-on:click=(post("restart", cid)) { "Restart" }
                                    } @else {
                                        button.quiet type="button" data-on:click=(post("start", cid)) { "Start" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The repositories of `commands`, each once, in the order they come.
fn repos<'a>(commands: &[&'a CommandState]) -> Vec<&'a str> {
    let mut seen: Vec<&str> = Vec::new();
    for c in commands {
        let repo = c.repo.as_str();
        if !seen.contains(&repo) {
            seen.push(repo);
        }
    }
    seen
}

/// How a run command does, in words, and its style.
pub(super) fn state_word(command: &CommandState) -> (String, &'static str) {
    match command.state {
        RunNow::Starting => ("starting".into(), "wait"),
        RunNow::Running => ("running".into(), "ok"),
        // gerdr didn't start it: it can't stop it or show its output.
        RunNow::Elsewhere => ("running in a terminal".into(), "ok"),
        RunNow::Stopped => ("stopped".into(), "quiet"),
        RunNow::Ended => match command.code {
            Some(0) | None => ("ended".into(), "quiet"),
            Some(code) => (format!("failed ({code})"), "bad"),
        },
        RunNow::Idle => ("not started".into(), "quiet"),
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
fn said(out: &mut impl Write, said: &[(u64, super::SaidLine)]) -> std::io::Result<Option<u64>> {
    let Some((at, _)) = said.last() else { return Ok(None) };
    let lines: Vec<super::SaidLine> = said.iter().map(|(_, line)| line.clone()).collect();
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
        changes.say(super::super::SaidLine::plain("before"), 1);
        let mut out = Vec::new();
        let mut turns = 0;
        let still = || {
            turns += 1;
            if turns == 2 {
                let button = super::super::SaidButton::Link { label: "Open".into(), href: "/go?p=a&s=b".into() };
                let line = super::super::SaidLine { button: Some(button), ..super::super::SaidLine::new("Review <posted>", "success") };
                changes.say(line, 2);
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
            changes.say(super::super::SaidLine::plain(format!("line {n}")), n * 10);
        }
        // Said again when the link came back: heard already.
        changes.say(super::super::SaidLine::plain("line 7 again"), 70);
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
            ..Place::default()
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
    fn features_git_settings_and_new_have_pages_of_their_own() {
        let feature = |tab: Option<Tab>| Place { project: "a".into(), feature: Some("s 1".into()), tab, ..Place::default() };
        let front = feature(Some(Tab::Feature("s 1".into())));
        assert_eq!(place("a/feature/s%201"), Some(front.clone()));
        assert_eq!(front.path(), "/p/a/feature/s%201");
        // It has no Run tab: an older link to it is its page.
        assert_eq!(place("a/feature/s%201/run"), Some(front.clone()));
        assert_eq!(front.with(None), front);
        let agent = feature(Some(Tab::Agent("w:1".into())));
        assert_eq!(place("a/feature/s%201/agent/w%3A1"), Some(agent.clone()));
        assert_eq!(agent.path(), "/p/a/feature/s%201/agent/w%3A1");
        assert_eq!(agent.with(Some(Tab::Feature("s 1".into()))), front);
        assert_eq!(place("a/feature/s/git/repos"), None);
        for (path, tab) in [("git", Tab::Git), ("settings", Tab::Settings), ("new", Tab::New)] {
            let page = Place { project: "a".into(), tab: Some(tab.clone()), ..Place::default() };
            assert_eq!(place(&format!("a/{path}")), Some(page.clone()));
            assert_eq!(page.path(), format!("/p/a/{path}"));
            // From a workspace or a feature's page: the project's page.
            assert_eq!(agent.with(Some(tab.clone())), page);
            assert!(page.project_page() && !page.listing());
        }
        // An older page's tabs name the pages they are now.
        assert_eq!(place("a/g1/git/repos").unwrap().path(), "/p/a/git");
        assert_eq!(place("a/g1/settings/project").unwrap().path(), "/p/a/settings");
        assert_eq!(place("a/g1/new/feature").unwrap().path(), "/p/a/new");
        assert_eq!(place("a/g1/feature/s%201"), Some(front));
    }

    #[test]
    fn a_features_workspace_and_its_agents_go_to_its_page() {
        let agent = |pane: &str, label: &str| crate::flow::spaces::SpaceAgent {
            pane: pane.into(),
            label: label.into(),
            status: AgentStatus::Working,
            title: None,
        };
        let mut own = space("g2", "login", "/r/.features/login");
        own.agents.push(agent("p1", "claude"));
        let mut home = space("g1", "home", "/r");
        home.agents.push(agent("p2", "codex"));
        let spaces = [home, own];
        let features = [Listed { slug: "login".into(), title: "Login".into(), dir: "/r/.features/login".into() }];
        let at = |path: &str| moved(place(path).unwrap(), &spaces, &features).path();
        assert_eq!(at("a/g2"), "/p/a/feature/login");
        assert_eq!(at("a/g2/agent/p1"), "/p/a/feature/login/agent/p1");
        assert_eq!(at("a/g2/console/c1"), "/p/a/feature/login/console/c1");
        assert_eq!(at("a/g1/agent/p2"), "/p/a/g1/agent/p2");
        // An agent of the feature's that runs in another workspace: there.
        assert_eq!(at("a/feature/login/agent/p2"), "/p/a/g1/agent/p2");
        assert_eq!(at("a/feature/login/agent/p1"), "/p/a/feature/login/agent/p1");
        assert_eq!(at("a/feature/login/agent/gone"), "/p/a/feature/login/agent/gone");
    }

    #[test]
    fn the_tab_bar_keeps_run_and_each_tab_open_that_is_still_there() {
        let place = Place { project: "p".into(), workspace: Some("w".into()), tab: Some(Tab::Console("c2".into())), ..Place::default() };
        let command = |id: &str, command: &str| CommandState {
            id: id.into(),
            repo: "api".into(),
            command: command.into(),
            on: true,
            state: RunNow::Idle,
            code: None,
            pane: None,
        };
        let commands = [command("c1", "make <up>"), command("c2", "worker")];
        let mut w = space("w", "w", "/w");
        w.agents.push(crate::flow::spaces::SpaceAgent {
            pane: "p9".into(),
            label: "<claude>".into(),
            status: AgentStatus::Working,
            title: None,
        });
        let tabs = [
            Tab::Console("c1".into()),
            Tab::Console("gone".into()),
            Tab::Agent("p9".into()),
            Tab::Agent("left".into()),
        ];
        let html = tabs_region(&place, &tabs, &commands, Some(&w), None).html.into_string();
        assert!(html.contains("href=\"/p/p/w\"><span class=\"num\">1</span>Run</a>"), "{html}");
        assert!(html.contains("make &lt;up&gt;"), "{html}");
        assert!(html.contains("aria-current=\"page\" title=\"worker\"><span class=\"num\">4</span>worker</a>"), "{html}");
        assert!(html.contains("href=\"/p/p/w/agent/p9\" title=\"&lt;claude&gt;\""), "{html}");
        assert!(!html.contains("gone") && !html.contains("left"), "{html}");
        assert_eq!(short(&"x".repeat(40)).chars().count(), TAB_NAME);
        // Closing another tab stays; closing this one goes to Run.
        assert!(html.contains("t !== 'console/c1'") && html.contains("replace('/p/p/w/console/c2')"), "{html}");
        assert!(html.contains("t !== 'console/c2'") && html.contains("replace('/p/p/w')"), "{html}");
        // A feature's page: its tab first, no Run; a tab closed there goes
        // back to the feature's.
        let on = Place { project: "p".into(), feature: Some("s".into()), tab: Some(Tab::Agent("p9".into())), ..Place::default() };
        let f = Listed { slug: "s".into(), title: "Login <form>".into(), dir: "/w".into() };
        let html = tabs_region(&on, &[], &commands, Some(&w), Some(&f)).html.into_string();
        assert!(html.contains("href=\"/p/p/feature/s\" title=\"Login &lt;form&gt;\"><span class=\"num\">1</span>Login &lt;form&gt;</a>"), "{html}");
        assert!(!html.contains(">Run<") && html.contains("<span class=\"num\">2</span>"), "{html}");
        assert!(html.contains("replace('/p/p/feature/s')"), "{html}");
        // With no workspace of its own: its tab alone.
        let html = tabs_region(&on, &[], &commands, None, Some(&f)).html.into_string();
        assert!(!html.contains("Run") && html.contains("Login"), "{html}");
        // A page of the project's: none.
        let git = Place { project: "p".into(), tab: Some(Tab::Git), ..Place::default() };
        assert_eq!(tabs_region(&git, &tabs, &commands, None, None).html.into_string(), "<nav id=\"tabs\" aria-label=\"Tabs\"></nav>");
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
            worktrees: vec![worktree("feat/<x>", false), worktree("done/<y>", true)],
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
        // Only its CI is a card, opening the repository on GitHub; only
        // its own branch is the checked out one.
        assert!(html.contains(r#"<div class="gh-card"><a class="open" href="https://github.com/o/r""#), "{html}");
        assert!(!html.contains("git-card") && !html.contains("/git?"), "{html}");
        assert!(html.contains(r#"<span class="branch head" title="main">main</span>"#), "{html}");
        assert!(html.contains("↑2") && html.contains("+2 worktrees"), "{html}");
        // Only the merged worktree stands out, safe to remove, its name
        // escaped; the unmerged one at work says nothing.
        assert!(html.contains(r#"<span class="branch" title="done/&lt;y&gt;">"#) && html.contains(">merged<"), "{html}");
        assert!(!html.contains("feat/&lt;x&gt;") && !html.contains("unmerged"), "{html}");
        assert!(html.contains(r#"href="https://github.com/o/r/actions/runs/1""#), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("Review") && html.contains("#7") && html.contains("dot failed"), "{html}");
        assert!(html.contains("Fix &lt;it&gt;") && html.contains("+3 PRs"), "{html}");
        assert_eq!(space_git(None, None).into_string(), "");
    }

    #[test]
    fn the_sidebar_shows_feature_cards_then_workspaces_that_fold() {
        let mut first = space("g1", "<b>api</b>", "/a");
        first.agents.push(crate::flow::spaces::SpaceAgent {
            pane: "p1".into(),
            label: "<claude>".into(),
            status: AgentStatus::Blocked,
            title: Some("Fix <login>".into()),
        });
        let mut second = space("g2", "web", "/b");
        second.open = false;
        let own = space("g3", "login", "/r/.features/login");
        let features = [Listed { slug: "login".into(), title: "Login".into(), dir: "/r/.features/login".into() }];
        let card = super::super::feature_tab::FeatureCard::bare("login", "Login <form>");
        let mut card = card.working("building").agent("Build", "p7", "working");
        card.updated = 1;
        let cards = [card];
        let at = Place { project: "p".into(), workspace: Some("g2".into()), ..Place::default() };
        let html = side(&at, &Ok(vec![first, second, own]), &features, &cards).html.into_string();
        assert!(html.starts_with("<nav id=\"side\""), "{html}");
        // Its features: a card each, to its page and its agents' tabs there.
        assert!(html.contains("data-fold=\"features\""), "{html}");
        assert!(html.contains("<a class=\"name\" href=\"/p/p/feature/login\""), "{html}");
        assert!(html.contains("href=\"/p/p/feature/login/agent/p7\""), "{html}");
        assert!(html.contains("Login &lt;form&gt;") && html.contains("dot current big blink"), "{html}");
        assert!(html.contains("href=\"/p/p/new\""), "{html}");
        // The feature's own workspace isn't listed with the others.
        assert!(!html.contains(">login<"), "{html}");
        // A workspace: a block that folds, its agents with their titles.
        assert!(html.contains("data-fold=\"ws:g1\"") && html.contains("data-fold-toggle=\"ws:g1\""), "{html}");
        assert!(html.contains("&lt;b&gt;api&lt;/b&gt;") && html.contains("&lt;claude&gt;"), "{html}");
        assert!(html.contains("<span class=\"title\">Fix &lt;login&gt;</span>"), "{html}");
        assert!(html.contains("title=\"Fix &lt;login&gt;\""), "{html}");
        assert!(html.contains("<span class=\"count fold-only\" title=\"1 agent\">1</span>"), "{html}");
        assert!(html.contains("dot blocked") && html.contains("href=\"/p/p/g1/agent/p1\""), "{html}");
        assert!(html.contains("href=\"/p/p/g2\" aria-current=\"page\""), "{html}");
        assert!(html.contains("closed"), "{html}");
        // On the feature's page, its card is the one marked.
        let on = Place { project: "p".into(), feature: Some("login".into()), tab: Some(Tab::Feature("login".into())), ..Place::default() };
        let html = side(&on, &Ok(Vec::new()), &features, &cards).html.into_string();
        assert!(html.contains("<div class=\"card tone-working on\">") && html.contains("aria-current=\"page\""), "{html}");
        assert!(html.contains("No workspaces"), "{html}");
        let down = side(&at, &Err("<gone>".into()), &[], &[]).html.into_string();
        assert!(down.contains("&lt;gone&gt;") && down.contains("No open features"), "{down}");
    }

    #[test]
    fn the_run_tab_shows_its_workspaces_commands_with_their_actions() {
        let dir = std::env::temp_dir().join(format!("gerdr-shell-run-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("api")).unwrap();
        let home = space("g1", "home", dir.to_str().unwrap());
        let standing: RunStanding = serde_json::from_value(serde_json::json!({ "commands": [
            { "id": "c1", "repo": "api", "command": "make <run>", "on": true, "state": "running" },
            { "id": "c2", "repo": "api", "command": "worker", "on": false, "state": "ended", "code": 2 },
            { "id": "c3", "repo": "other", "command": "x", "on": true, "state": "idle" },
            { "id": "c4", "repo": "api", "command": "beat", "on": true, "state": "elsewhere" },
        ]}))
        .unwrap();
        let place = Place { project: "p".into(), workspace: Some("g1".into()), tab: None, ..Place::default() };
        let html = run_tab(&place, &home, &standing).into_string();
        assert!(html.contains("make &lt;run&gt;"), "{html}");
        // The repository's name once, over its commands.
        assert_eq!(html.matches("<h3>api</h3>").count(), 1, "{html}");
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
        assert!(!html.contains("side-grip"), "{html}");
        // Older pages kept a feature's, Git's and Settings' tabs: dropped.
        assert!(html.contains(".filter(t =&gt; t.startsWith('console/') || t.startsWith('agent/'))"), "{html}");
        let feature = Place { project: "a".into(), feature: Some("s".into()), tab: Some(Tab::Feature("s".into())), ..Place::default() };
        let html = page(&feature, "x", Vec::new()).into_string();
        assert!(html.contains("localStorage.getItem('gerdr.tabs.a/feature/s')") && !html.contains("[...$tabs"), "{html}");
    }

    #[test]
    fn a_wide_page_gets_the_prefix_keys_and_where_they_go_and_the_phone_none() {
        let at = Place { project: "my-app".into(), workspace: Some("g 1".into()), ..Place::default() };
        let html = page(&at, "x", Vec::new()).into_string();
        assert!(html.contains("src=\"/keys.js\"") && html.contains("data-keys=\"{&quot;keys&quot;:["), "{html}");
        assert!(html.contains("&quot;repos&quot;:&quot;/p/my-app/git&quot;"), "{html}");
        assert!(html.contains("&quot;new-feature&quot;:&quot;/p/my-app/new&quot;"), "{html}");
        // Git and Settings are the project's pages, from any page of it.
        let bare = page(&Place { project: "my-app".into(), ..Place::default() }, "x", Vec::new()).into_string();
        assert!(bare.contains("data-go") && bare.contains("href=\"/p/my-app/git\"") && bare.contains("href=\"/p/my-app/settings\""), "{bare}");
        let git = page(&Place { project: "my-app".into(), tab: Some(Tab::Git), ..Place::default() }, "x", Vec::new()).into_string();
        assert!(git.contains("href=\"/p/my-app/git\" aria-current=\"page\""), "{git}");
        assert!(git.contains("id=\"side-grip\"") && git.contains("src=\"/side.js\" data-project=\"my-app\""), "{git}");
        let phone = page(&Place { mobile: true, ..at }, "x", Vec::new()).into_string();
        assert!(!phone.contains("keys.js") && !phone.contains("data-keys") && !phone.contains("data-go"), "{phone}");
        let keys = serde_json::json!({ "prefix": { "label": "Ctrl+B" }, "keys": [{ "action": "repos", "label": "G" }] });
        assert_eq!(key_tip(&keys, "repos").as_deref(), Some("Ctrl+B G"));
        assert_eq!(key_tip(&keys, "features"), None);
    }

}
