//! The web's home page and Add a project (ADR 0027), drawn on the server.
//! Home stays as simple as the old page's: gerdr's hooks card, the
//! projects (each opens its shell at `/p/<id>`), the open features, those
//! waiting for you first, the agents in workspaces of no feature, and the
//! notifications card. home.js asks what a press asks and posts it to
//! `/home?do=…`.

use std::collections::HashMap;

use maud::{DOCTYPE, Markup, html};
use serde_json::Value;

use super::shell::{HEAR, KEEP_HEARD, Region, listen, said_html, text};
use super::feature_tab::{FeatureCard, HomeAgent, HomeList, ProjectAgents};
use super::{Reply, encode, flow_link, parse_query};

/// Where the shell opens each workspace's agents: an agent's pane, to its
/// workspace's id.
#[derive(Default)]
struct Spaces {
    by_pane: HashMap<(String, String), String>,
    /// Each project's first workspace.
    first: HashMap<String, String>,
}

impl Spaces {
    fn read() -> Self {
        let read = flow_link::with_view(|view| {
            let mut s = Spaces::default();
            for (project, spaces) in &view.mirror.workspaces {
                if let Some(space) = spaces.first() {
                    s.first.insert(project.clone(), space.id.clone());
                }
                for space in spaces {
                    for a in &space.agents {
                        s.by_pane.insert((project.clone(), a.pane.clone()), space.id.clone());
                    }
                }
            }
            s
        });
        read.unwrap_or_default()
    }

    /// A feature's page; with `pane`, that agent's tab on it.
    fn feature(project: &str, slug: &str, pane: Option<&str>) -> String {
        let page = format!("/p/{}/feature/{}", encode(project), encode(slug));
        match pane {
            Some(pane) => format!("{page}/agent/{}", encode(pane)),
            None => page,
        }
    }

    /// An agent's tab, in its workspace: one on a feature's folder sends
    /// it on to the feature's page (`shell::get`).
    fn agent(&self, project: &str, pane: &str) -> String {
        match self.by_pane.get(&(project.to_owned(), pane.to_owned())) {
            Some(ws) => format!("/p/{}/{}/agent/{}", encode(project), encode(ws), encode(pane)),
            None => format!("/p/{}", encode(project)),
        }
    }
}

impl Spaces {
    /// Where `/go?{query}` opens: `pane`, that agent's tab; `p` and `s`,
    /// that feature's tab (at its `doc`); `p` and `run`, that command's
    /// console; `p` alone, the project's Settings page.
    fn go(&self, query: &str) -> String {
        let q = parse_query(query);
        let arg = |k: &str| q.get(k).cloned().unwrap_or_default();
        let (pane, p, s) = (arg("pane"), arg("p"), arg("s"));
        if !pane.is_empty() {
            let owner = self.by_pane.keys().find(|(_, at)| *at == pane);
            return owner.map_or_else(|| "/".to_owned(), |(project, _)| self.agent(project, &pane));
        }
        if p.is_empty() {
            return "/".to_owned();
        }
        if s.is_empty() {
            let run = arg("run");
            return match self.first.get(&p) {
                _ if run.is_empty() => format!("/p/{}/settings", encode(&p)),
                Some(ws) => format!("/p/{}/{}/console/{}", encode(&p), encode(ws), encode(&run)),
                None => format!("/p/{}", encode(&p)),
            };
        }
        let at = Spaces::feature(&p, &s, None);
        match arg("doc") {
            doc if !doc.is_empty() => format!("{at}?doc={}", encode(&doc)),
            _ => at,
        }
    }
}

/// `GET /go?…`: a notification's or a toast's link, sent on to its tab,
/// whose workspace is found now.
pub(super) fn go(query: &str) -> Reply {
    sent_to(&Spaces::read().go(query))
}

/// A page sending its browser on to `to` at once, in its place.
pub(super) fn sent_to(to: &str) -> Reply {
    let html = html! {
        (DOCTYPE)
        html { head { meta charset="utf-8"; meta http-equiv="refresh" content=(format!("0;url={to}")); }
            body { a href=(to) { "Open" } } }
    };
    Reply::ok("text/html; charset=utf-8", html.into_string())
}

/// A reply's JSON, or why there is none.
pub(super) fn read(reply: Reply) -> Result<Value, String> {
    let v: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    match reply.status {
        200 => Ok(v),
        _ => Err(text(&v["error"]).to_owned()),
    }
}

/// `GET /`: the home page, with its list as it is now.
pub(super) fn get() -> Reply {
    let regions = regions();
    let html = page("gerdr", Some(&listen("/events")), None, html! { @for r in regions { (r.html) } });
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// The home page's one region, read now.
pub(super) fn regions() -> Vec<Region> {
    let html = list(
        &super::all_features(),
        &read(super::manage::list()),
        &read(super::hooks("look")).unwrap_or_default(),
        &Spaces::read(),
    );
    vec![Region { id: "home", html: html! { main #home .home { (html) } } }]
}

/// A page of the home's: `init`, its Datastar start; `back`, where its
/// back link goes and what it says.
pub(super) fn page(title: &str, init: Option<&str>, back: Option<(&str, &str)>, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                title { (title) }
                link rel="manifest" href="/manifest.webmanifest";
                link rel="icon" href="/icon.svg" type="image/svg+xml";
                link rel="apple-touch-icon" href="/icon-180.png";
                link rel="stylesheet" href="/theme.css";
                link rel="stylesheet" href="/shell.css";
                link rel="stylesheet" href="/feature.css";
                script type="module" src="/datastar.js" {}
                script type="module" src="/home.js" {}
            }
            body.home-page data-signals:heard=[init.map(|_| "''")] data-effect=[init.map(|_| KEEP_HEARD)]
                data-init=[init.map(|init| format!("{HEAR}{init}"))] {
                header {
                    (super::shell::home_mark())
                    @if let Some((href, label)) = back { a.quiet-chip href=(href) { "‹ " (label) } }
                    h1 { (title) }
                    (said_html("", "info"))
                }
                // Its stream sends it when it opens (shell.rs stream).
                (super::shell::back())
                (body)
                div #ask {}
            }
        }
    }
}

/// The home list from the features, projects and hooks read.
fn list(features: &Result<HomeList, String>, projects: &Result<Value, String>, hooks: &Value, spaces: &Spaces) -> Markup {
    let empty = Vec::new();
    let all = features.as_ref().map_or(&[][..], |d| &d.features);
    let agents = features.as_ref().map_or(&[][..], |d| &d.agents);
    let now = features.as_ref().map_or(0, |d| d.now);
    let (waiting, rest): (Vec<&FeatureCard>, Vec<&FeatureCard>) = all.iter().partition(|f| f.waits.is_some());
    let projects_listed = projects.as_ref().ok().and_then(|d| d["projects"].as_array()).unwrap_or(&empty);
    html! {
        @if let Err(why) = features { p.error { "Couldn't read the features: " (why) } }
        @if hooks["ask"] == true { (hooks_card(hooks)) }
        // What needs the user first, then where to go.
        (group("Waiting for you", &waiting, now))
        h2 { "Projects " span.count { (projects_listed.len()) } }
        @match projects {
            Err(why) => p.error { (why) },
            Ok(d) => {
                @if let Some(why) = d["error"].as_str() { p.error { (why) } }
                @if projects_listed.is_empty() { p.quiet { "No projects yet." } }
                div.group {
                    @for x in projects_listed {
                        @let id = text(&x["id"]);
                        @let mine = all.iter().filter(|f| f.project == id).count();
                        a.row href=(format!("/p/{}", encode(id))) {
                            span.two {
                                span { b { (text(&x["name"])) } }
                                span.quiet.small { (project_line(x["running"] == true, mine)) }
                            }
                            span.chev { "›" }
                        }
                    }
                }
            }
        }
        div.buttons {
            a.new-link href="/add" { "Add a project" }
            a.new-link href="/home-new" { "New project with a home repository" }
        }
        @if all.is_empty() && features.is_ok() { p.quiet { "No open features." } }
        (group("In progress", &rest, now))
        @for w in agents { (workspace_agents(w, spaces)) }
        div #push-card data-ignore-morph {}
        @if hooks["ask"] != true { (hooks_card(hooks)) }
    }
}

fn project_line(running: bool, features: usize) -> String {
    let state = if running { "running" } else { "stopped" };
    match features {
        0 => state.to_owned(),
        1 => format!("{state}, 1 feature"),
        n => format!("{state}, {n} features"),
    }
}

/// gerdr's live hooks, with no window to add them: asked once, then Undo.
fn hooks_card(h: &Value) -> Markup {
    let names = |k: &str| -> String {
        let all: Vec<&str> = (h[k].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
        all.join(", ")
    };
    let (missing, leaving) = (names("missing"), names("leaving"));
    let (added, took_out) = (names("added"), names("took_out"));
    html! {
        @if h["ask"] == true {
            div.card {
                div.small {
                    @if !missing.is_empty() {
                        "Agent chats can hear their agents at once, and show their questions here. gerdr adds its hooks to "
                        (missing) " for that."
                    }
                    @if !leaving.is_empty() {
                        @if !missing.is_empty() { " " }
                        "gerdr takes its old hooks out of " (leaving) "."
                    }
                }
                div.buttons {
                    button.primary data-hooks="add" {
                        @if missing.is_empty() { "Take them out" } @else { "Add hooks" }
                    }
                    button data-hooks="decline" { "No" }
                }
            }
        } @else if !(added.is_empty() && took_out.is_empty()) {
            p.hooks-note.quiet.small {
                @if !added.is_empty() { "gerdr added its hooks to " (added) ". " }
                @if !took_out.is_empty() { "gerdr took its old hooks out of " (took_out) ". " }
                button.quiet data-hooks="undo" { "Undo" }
            }
        }
    }
}

/// A group of feature cards, with its count; none, nothing.
fn group(name: &str, fs: &[&FeatureCard], now: u64) -> Markup {
    html! {
        @if !fs.is_empty() {
            h2 { (name) " " span.count { (fs.len()) } }
            @for f in fs {
                (card(f, now, &|pane| Spaces::feature(&f.project, &f.slug, pane), false, false))
            }
        }
    }
}

/// A feature's card, as the old list drew it: its line says what it waits
/// for; only agents at work or waiting show. `to`: where its name goes,
/// with no pane, and an agent's chip, with its pane. `compact`, the
/// sidebar's: no project, and a chip says only the agent's name. `on`: its
/// page is open.
pub(super) fn card(f: &FeatureCard, now: u64, to: &dyn Fn(Option<&str>) -> String, compact: bool, on: bool) -> Markup {
    use crate::features::phone_page::{card_tone_word, mark_word};
    let c = f.card.as_ref();
    let tone = c.map_or_else(
        || {
            let working = f.agents.iter().any(|a| a.status == "working");
            if f.waits.is_some() { "waits" } else if working { "working" } else { "idle" }
        },
        |c| card_tone_word(c.tone),
    );
    let marks: Vec<String> = match c {
        Some(c) => c.marks.iter().map(|m| mark_word(*m)).collect(),
        None => (f.stages.iter())
            .map(|s| (if s.done { "done" } else if s.now { "current" } else { "later" }).to_owned())
            .collect(),
    };
    let big = c.and_then(|c| c.big).or_else(|| f.stages.iter().position(|s| s.now));
    let running = c.map_or(tone == "working", |c| c.running);
    let line = c.map_or(f.stage, |c| c.line.as_str());
    let busy: Vec<_> = f.agents.iter().filter(|a| !matches!(a.status, "idle" | "unknown")).collect();
    // A block holding links, not a link holding links: its name's link
    // covers it (CSS), its chips over that.
    html! {
        div class=(format!("card tone-{tone}{}", if on { " on" } else { "" })) {
            div.top {
                a.name href=(to(None)) title=(f.title) aria-current=[on.then_some("page")] { (f.title) }
                span.ago { (crate::sys::clock::ago(now, f.updated)) }
            }
            @if !compact { div.meta { (f.project_name) } }
            div.status {
                span.dots {
                    @for (i, m) in marks.iter().enumerate() {
                        @let at = Some(i) == big;
                        span class=(format!("dot {m}{}{}", if at { " big" } else { "" }, if at && running { " blink" } else { "" }))
                            title=(f.stages.get(i).map_or("", |s| s.label)) {}
                    }
                }
                span.line title=(line) { (line) }
            }
            @if !busy.is_empty() {
                div.chips {
                    @for a in &busy {
                        @let said = format!("{}: {}", a.label, a.status);
                        a.chip-link href=(to(Some(a.pane.as_str()).filter(|p| !p.is_empty()))) title=(said) {
                            (chip(a.status, if compact { &a.label } else { &said }))
                        }
                    }
                }
            }
        }
    }
}

/// An agent: a dot that blinks while it works.
fn chip(status: &str, label: &str) -> Markup {
    let cls = match status {
        "waiting for you" => "waiting",
        s => s,
    };
    html! {
        span class=(format!("chip {cls}")) {
            span class=(if cls == "working" { "sdot blink" } else { "sdot" }) {}
            (label)
        }
    }
}

/// A project's agents in workspaces of no feature, one group per
/// workspace: those with an agent waiting first, and in each, those
/// waiting, then done, then at work.
fn workspace_agents(w: &ProjectAgents, spaces: &Spaces) -> Markup {
    let rank = |a: &HomeAgent| match a.status {
        "waiting for you" => 0,
        "done" => 1,
        "working" => 2,
        _ => 3,
    };
    let mut groups: Vec<(&str, Vec<&HomeAgent>)> = Vec::new();
    for a in &w.agents {
        let ws = a.workspace.as_deref().unwrap_or_default();
        match groups.iter_mut().find(|(k, _)| *k == ws) {
            Some((_, v)) => v.push(a),
            None => groups.push((ws, vec![a])),
        }
    }
    for (_, v) in &mut groups {
        v.sort_by_key(|a| rank(a));
    }
    groups.sort_by_key(|(_, v)| rank(v[0]));
    html! {
        h2 { "Agents in " (w.project_name) " " span.count { (w.agents.len()) } }
        @for (ws, agents) in &groups {
            h3 { (if ws.is_empty() { "No workspace" } else { ws }) " " span.count { (agents.len()) } }
            div.group {
                @for a in agents {
                    a.row href=(spaces.agent(&w.project, &a.pane)) {
                        span.two {
                            span { (a.name) }
                            @if let Some(t) = a.title.as_deref().filter(|t| !t.is_empty()) { span.quiet.small { (t) } }
                        }
                        (chip(a.status, a.status))
                    }
                }
            }
        }
    }
}

/// `GET /add?d=<folder>`: Add a project, from the folder `d` (the home
/// folder, if none): picked from the folders in it, or typed; or a
/// repository cloned into it.
pub(super) fn add(query: &str) -> Reply {
    let d = parse_query(query).remove("d").unwrap_or_default();
    let html = page("Add a project", None, Some(("/", "gerdr")), add_body(&read(super::manage::folders(&d))));
    Reply::ok("text/html; charset=utf-8", html.into_string())
}

fn add_body(d: &Result<Value, String>) -> Markup {
    let row = |path: &str, name: &str, hint: &str| {
        html! {
            a.row href=(format!("/add?d={}", encode(path))) {
                span { (name) }
                span.quiet.small { (hint) " " span.chev { "›" } }
            }
        }
    };
    html! {
        main.home {
            @match d {
                Err(why) => {
                    p.error { (why) }
                    p { a href="/add" { "The home folder" } }
                }
                Ok(d) => {
                    form #addf .form.card {
                        label { "Folder"
                            input name="folder" autocomplete="off" autocapitalize="off" spellcheck="false" value=(text(&d["shown"]));
                        }
                        label { "Name " span.quiet { "(optional)" }
                            input name="name" autocomplete="off" placeholder=(text(&d["name"]));
                        }
                        div.buttons {
                            button.primary { "Add project" }
                            button type="button" data-look { "Show folders" }
                        }
                    }
                    form #clonef .form.card {
                        label { "Clone a repository into " (text(&d["shown"]))
                            input name="url" autocomplete="off" autocapitalize="off" spellcheck="false"
                                placeholder="git@github.com:owner/repo.git, or owner/repo";
                        }
                        label { "Name " span.quiet { "(optional)" }
                            input name="name" autocomplete="off";
                        }
                        input type="hidden" name="into" value=(text(&d["path"]));
                        div.buttons { button.primary { "Clone" } }
                    }
                    h2 { "Folders in " (text(&d["shown"])) }
                    @let folders = d["folders"].as_array().cloned().unwrap_or_default();
                    div.group {
                        @if let Some(up) = d["up"].as_str() { (row(up, "‹ Up", "")) }
                        @for f in &folders {
                            (row(text(&f["path"]), text(&f["name"]), if f["repo"] == true { "repository" } else { "" }))
                        }
                    }
                    @if folders.is_empty() { p.quiet { "No folders in it." } }
                }
            }
        }
    }
}

/// `POST /home?do=…` from home.js: only its own presses are passed on.
/// `push-look` and `push-key` read; the rest act.
pub(super) fn act(query: &str, body: &[u8], host: &str, from: &str) -> Reply {
    let what = parse_query(query).remove("do").unwrap_or_default();
    let args: Value = serde_json::from_slice(body).unwrap_or_default();
    match what.as_str() {
        "push-look" => match super::web_push::public_key() {
            Ok(key) => Reply::json(&serde_json::json!({ "key": key, "on": super::web_push::claim(text(&args["e"]), from) })),
            Err(why) => Reply::error(500, &why),
        },
        "folders" => super::manage::folders(text(&args["d"])),
        "push" => super::push(body, host, from),
        "push-test" => super::push_test(),
        what => {
            let (Some(does), Some(args)) = (Does::of(what), super::Args::of(body)) else {
                return Reply::error(400, "Bad request");
            };
            let reply = does.act(args);
            flow_link::CHANGES.bump();
            reply
        }
    }
}

/// What a press of the home page does (`do=`), past reading.
enum Does {
    Button,
    Hooks,
    ProjectAdd,
    ProjectClone,
    HomeLook,
    HomeStart,
    Home,
}

impl Does {
    fn of(what: &str) -> Option<Self> {
        Some(match what {
            "button" => Self::Button,
            "hooks" => Self::Hooks,
            "project-add" => Self::ProjectAdd,
            "project-clone" => Self::ProjectClone,
            "home-look" => Self::HomeLook,
            "home-start" => Self::HomeStart,
            "home" => Self::Home,
            _ => return None,
        })
    }

    fn act(self, mut args: super::Args) -> Reply {
        match self {
            Self::Button => super::toast_button(&args),
            Self::Hooks => super::hooks(&args.text("what")),
            Self::ProjectAdd => super::manage::add(&args.text("folder"), &args.text("name")),
            Self::ProjectClone => {
                let (url, into, name) = (args.text("url"), args.text("into"), args.text("name"));
                super::clone::project(&url, &into, &name)
            }
            Self::HomeLook => {
                let (name, folder, repos) = (args.text("name"), args.text("folder"), args.text("repos"));
                super::home::look(&name, &folder, &repos)
            }
            Self::HomeStart => {
                let project = args.text("p");
                super::home_start(&project, args)
            }
            Self::Home => {
                let (project, what, url) = (args.text("p"), args.text("what"), args.text("url"));
                super::home::act(&project, &what, &url, &super::bools(args.0.get("ticked")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn features() -> HomeList {
        use super::super::feature_tab::{StageDot, Waits};
        let mut waits = FeatureCard::bare("a", "Waits <a>")
            .agent("Claude", "w:9", "waiting for you")
            .agent("Grok", "", "idle");
        (waits.updated, waits.stage) = (3600, "Plan");
        waits.waits = Some(Waits { next: "review".into(), since: 3600 });
        waits.stages = vec![
            StageDot { label: "Discover", done: true, now: false },
            StageDot { label: "Plan", done: false, now: true },
        ];
        let mut busy = FeatureCard::bare("b", "Busy").working("building");
        (busy.updated, busy.stage) = (7100, "Build");
        let agent = |pane: &str, name: &str, title: &str, status| HomeAgent {
            pane: pane.into(),
            workspace: Some("g1".into()),
            name: name.into(),
            title: Some(title.into()),
            status,
        };
        HomeList {
            features: vec![waits, busy],
            agents: vec![ProjectAgents {
                project: "p".into(),
                project_name: "P".into(),
                agents: vec![agent("w:1", "claude", "", "working"), agent("w:2", "grok", "t<x>", "waiting for you")],
            }],
            now: 7200,
        }
    }

    fn projects() -> Value {
        json!({ "error": null, "projects": [
            { "id": "p", "name": "P<1>", "running": true },
            { "id": "q", "name": "Q", "running": false },
        ]})
    }

    fn spaces() -> Spaces {
        let mut s = Spaces::default();
        s.by_pane.insert(("p".into(), "w:2".into()), "g1".into());
        s
    }

    #[test]
    fn home_lists_projects_features_waiting_first_and_agents() {
        let html = list(&Ok(features()), &Ok(projects()), &Value::Null, &spaces()).into_string();
        assert!(html.contains(r#"<a class="row" href="/p/p">"#), "{html}");
        assert!(html.contains("<b>P&lt;1&gt;</b>"), "{html}");
        assert!(html.contains("running, 2 features"), "{html}");
        assert!(html.contains(">stopped<"), "{html}");
        let waiting = html.find("Waiting for you").unwrap();
        assert!(waiting < html.find("In progress").unwrap(), "{html}");
        // A card is a block: its name opens the feature's page, a chip
        // its agent's tab there.
        assert!(html.contains(r#"<div class="card tone-working"><div class="top"><a class="name" href="/p/p/feature/b""#), "{html}");
        assert!(html.contains(r#"href="/p/p/feature/a/agent/w%3A9" title="Claude: waiting for you""#), "{html}");
        assert!(html.contains("Waits &lt;a&gt;"), "{html}");
        assert!(html.contains("1h ago"), "{html}");
        // Only agents at work or waiting show on a card.
        assert!(html.contains("Claude: waiting for you"), "{html}");
        assert!(!html.contains("Grok: idle"), "{html}");
        assert!(html.contains(r#"class="dot current big blink""#), "{html}");
        // The agents of no feature: the one waiting first, each to its tab.
        assert!(html.find("grok").unwrap() < html.find(">claude<").unwrap(), "{html}");
        assert!(html.contains(r#"href="/p/p/g1/agent/w%3A2""#), "{html}");
        assert!(html.contains("t&lt;x&gt;"), "{html}");
    }

    #[test]
    fn go_finds_the_tab_of_a_pane_a_feature_a_doc_and_settings() {
        let mut s = spaces();
        s.first.insert("p".into(), "g1".into());
        assert_eq!(s.go("pane=w%3A2"), "/p/p/g1/agent/w%3A2");
        assert_eq!(s.go("pane=gone"), "/");
        assert_eq!(s.go("p=p&s=a"), "/p/p/feature/a");
        assert_eq!(s.go("p=p&s=a&doc=plan%20x.md"), "/p/p/feature/a?doc=plan%20x.md");
        assert_eq!(s.go("p=p"), "/p/p/settings");
        assert_eq!(s.go("p=q"), "/p/q/settings");
        assert_eq!(s.go("p=p&run=dev%201"), "/p/p/g1/console/dev%201");
        assert_eq!(s.go("p=q&run=x"), "/p/q");
        assert_eq!(s.go(""), "/");
    }

    #[test]
    fn nothing_read_says_so() {
        let html = list(&Err("down".into()), &Ok(json!({ "projects": [] })), &Value::Null, &Spaces::default()).into_string();
        assert!(html.contains("Couldn't read the features: down"), "{html}");
        assert!(html.contains("No projects yet."), "{html}");
        assert!(!html.contains("No open features."), "{html}");
    }

    #[test]
    fn hooks_are_asked_once_then_undone() {
        let html = hooks_card(&json!({ "ask": true, "missing": ["claude", "codex"], "added": [] })).into_string();
        assert!(html.contains("adds its hooks to claude, codex for that"), "{html}");
        assert!(html.contains(r#"data-hooks="decline""#), "{html}");
        let html = hooks_card(&json!({ "ask": false, "added": ["claude"] })).into_string();
        assert!(html.contains(r#"data-hooks="undo""#), "{html}");
        assert!(hooks_card(&json!({ "ask": false, "added": [] })).into_string().is_empty());
    }

    #[test]
    fn add_lists_the_folders_in_it() {
        let d = json!({ "shown": "~/src", "path": "/h/src", "name": "src", "up": "/h",
            "folders": [{ "path": "/h/src/a b", "name": "a b", "repo": true }] });
        let html = add_body(&Ok(d)).into_string();
        assert!(html.contains(r#"href="/add?d=%2Fh%2Fsrc%2Fa%20b""#), "{html}");
        assert!(html.contains("repository"), "{html}");
        assert!(html.contains(r#"href="/add?d=%2Fh""#), "{html}");
        assert!(html.contains(r#"name="into" value="/h/src""#), "{html}");
    }

    #[test]
    fn only_its_own_presses_are_passed_on() {
        assert_eq!(act("do=settings", b"{}", "h", "").status, 400);
        assert_eq!(act("", b"{}", "h", "").status, 400);
    }
}
