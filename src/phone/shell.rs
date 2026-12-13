//! The wide shell at `/p/<project>` (ADR 0027): its HTML is built here
//! with maud, and its regions are pushed over SSE when what they show
//! changes, for Datastar to morph in.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    time::Duration,
};

use maud::{DOCTYPE, Markup, html};
use serde_json::Value;

use super::{EVENTS_HEAD, Reply, decode, encode, flow_link, parse_query};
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

/// A part of the page pushed on its own: the id of its outer element, and
/// its HTML.
pub(super) struct Region {
    pub(super) id: &'static str,
    pub(super) html: Markup,
}

/// What a shell path names: `<project>` or `<project>/<workspace>`.
pub(super) fn place(path: &str) -> Option<(String, Option<String>)> {
    let mut parts = path.split('/');
    let project = parts.next().filter(|p| !p.is_empty())?;
    let workspace = parts.next();
    if parts.next().is_some() || workspace == Some("") {
        return None;
    }
    Some((decode(project), workspace.map(decode)))
}

/// `GET /p/<project>[/<workspace>]`: the page, with its regions as they are
/// now; with no workspace named, its first.
pub(super) fn get(id: &str, workspace: Option<&str>) -> Reply {
    let store = projects::Store::load().0;
    let Some(project) = store.project(id) else {
        return Reply::error(404, "No such project");
    };
    let html = page(&project.id, &project.name, workspace, regions(id, workspace));
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// `POST /p/<project>/run?what=…`, from a page Datastar drives (the caller
/// checked that): its answer, as patches of the page's `#said` and `#ask`.
pub(super) fn act(target: &str, _body: &[u8]) -> Reply {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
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

fn text(value: &Value) -> &str {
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
fn said_html(text: &str, level: &str) -> Markup {
    html! {
        div #said {
            @if !text.is_empty() {
                p class=(format!("said {level}")) role="status" { (text) }
            }
        }
    }
}

fn page(id: &str, name: &str, workspace: Option<&str>, regions: Vec<Region>) -> Markup {
    let mut events = format!("/p/{}", encode(id));
    if let Some(w) = workspace {
        events.push_str(&format!("/{}", encode(w)));
    }
    let events = format!("@get('{events}/events')");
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
            }
            body data-init=(events) {
                header {
                    a.quiet-chip href="/" { "‹ gerdr" }
                    h1 { (name) }
                    (said_html("", "info"))
                }
                @for region in regions { (region.html) }
                div #ask {}
            }
        }
    }
}

/// The regions of project `id`'s page with `workspace` open (else its
/// first), read from the flow daemon.
pub(super) fn regions(id: &str, workspace: Option<&str>) -> Vec<Region> {
    let spaces = flow_link::with_view(|view| {
        view.mirror.workspaces.get(id).cloned().unwrap_or_default()
    });
    let open = match &spaces {
        Ok(spaces) => match workspace {
            Some(w) => spaces.iter().find(|s| s.id == w),
            None => spaces.first(),
        },
        Err(_) => None,
    };
    let run = open.map(|space| {
        let standing = flow_link::run_commands(id, Ask::Standing);
        (space, standing)
    });
    vec![
        side(id, open.map(|s| s.id.as_str()), &spaces),
        tabs(),
        body(id, workspace.is_some(), run),
    ]
}

fn side(id: &str, open: Option<&str>, spaces: &Result<Vec<Space>, String>) -> Region {
    let html = html! {
        nav #side aria-label="Workspaces" {
            @match spaces {
                Ok(spaces) if spaces.is_empty() => p.quiet { "No workspaces" },
                Ok(spaces) => ul {
                    @for space in spaces {
                        li.space.on[Some(space.id.as_str()) == open].closed[!space.open] {
                            a href=(format!("/p/{}/{}", encode(id), encode(&space.id)))
                                aria-current=[(Some(space.id.as_str()) == open).then_some("page")] {
                                (space.label)
                            }
                            @if !space.open { " " span.quiet { "closed" } }
                            @let (status, ci) = super::shell_git::of(id, &space.dir);
                            (space_git(status.as_ref(), ci.as_ref()))
                            @if !space.agents.is_empty() {
                                ul.agents {
                                    @for agent in &space.agents {
                                        li { span class=(format!("dot {}", status_word(agent.status))) title=(status_word(agent.status)) {} " " (agent.label) }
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

fn tabs() -> Region {
    let html = html! {
        nav #tabs aria-label="Tabs" { span.tab.on aria-current="page" { "Run" } }
    };
    Region { id: "tabs", html }
}

/// The Run tab: the commands of the open workspace's repositories, with how
/// each does. `named`: the page named its workspace.
fn body(id: &str, named: bool, run: Option<(&Space, Result<Value, String>)>) -> Region {
    let html = html! {
        main #body {
            @match run {
                None if named => p.quiet { "No such workspace" },
                None => p.quiet { "No workspace" },
                Some((_, Err(why))) => p.error { "Couldn't read the run commands: " (why) },
                Some((space, Ok(standing))) => (run_tab(id, space, &standing)),
            }
        }
    };
    Region { id: "body", html }
}

fn run_tab(id: &str, space: &Space, standing: &Value) -> Markup {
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
    let post = |what: &str, only: &str| {
        format!("@post('/p/{}/run?what={what}&only={}')", encode(id), encode(only))
    };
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
                        code { (text(&c["command"])) }
                        @if c["on"] == false { span.quiet { " off" } }
                        span class=(format!("state {class}")) { (word) }
                        @if matches!(text(&c["state"]), "running" | "starting") {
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
fn state_word(command: &Value) -> (String, &'static str) {
    match text(&command["state"]) {
        "starting" => ("starting".into(), "wait"),
        "running" => ("running".into(), "ok"),
        "stopped" => ("stopped".into(), "quiet"),
        "ended" => match command["code"].as_i64() {
            Some(0) | None => ("ended".into(), "quiet"),
            Some(code) => (format!("failed ({code})"), "bad"),
        },
        _ => ("not started".into(), "quiet"),
    }
}

/// Write the shell's event stream to `out`: its head and every region at
/// once, then, each time the flow view changes, the regions whose HTML
/// changed, and a beat after `beat` with no change, while `still` says to
/// go on and `out` takes it.
pub(super) fn stream(
    out: &mut impl Write,
    changes: &flow_link::Changes,
    beat: Duration,
    mut still: impl FnMut() -> bool,
    mut render: impl FnMut() -> Vec<Region>,
) -> std::io::Result<()> {
    if !still() {
        return Ok(());
    }
    let mut sent = HashMap::new();
    let mut seen = changes.now();
    out.write_all(EVENTS_HEAD.as_bytes())?;
    push(out, &mut sent, render())?;
    out.flush()?;
    loop {
        let n = changes.wait_past(seen, beat);
        if !still() {
            return Ok(());
        }
        if n > seen {
            seen = n;
            push(out, &mut sent, render())?;
        } else {
            out.write_all(b": beat\n\n")?;
        }
        out.flush()?;
    }
}

/// Each region of `regions` whose HTML isn't the one last sent, as a
/// Datastar patch.
fn push(
    out: &mut impl Write,
    sent: &mut HashMap<&'static str, u64>,
    regions: Vec<Region>,
) -> std::io::Result<()> {
    for region in regions {
        let html = region.html.into_string();
        let mut hasher = DefaultHasher::new();
        html.hash(&mut hasher);
        let hash = hasher.finish();
        if sent.insert(region.id, hash) != Some(hash) {
            patch(out, &html)?;
        }
    }
    Ok(())
}

/// `html` as a `datastar-patch-elements` event, morphed in by its id.
fn patch(out: &mut impl Write, html: &str) -> std::io::Result<()> {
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
        stream(&mut out, &changes, Duration::from_millis(1), still, render).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.starts_with(EVENTS_HEAD));
        assert_eq!(out.matches("id=\"a\"").count(), 1, "{out}");
        assert_eq!(out.matches("id=\"b\"").count(), 2, "{out}");
        assert!(out.contains(">two</div>"), "{out}");
    }

    #[test]
    fn a_stream_refused_says_nothing() {
        let changes = flow_link::Changes::new();
        let mut out = Vec::new();
        stream(&mut out, &changes, Duration::from_millis(1), || false, Vec::new).unwrap();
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
    fn shell_paths_name_a_project_and_maybe_a_workspace() {
        assert_eq!(place("my%20app"), Some(("my app".into(), None)));
        assert_eq!(place("a/g1"), Some(("a".into(), Some("g1".into()))));
        assert_eq!(place("a/"), None);
        assert_eq!(place("a/b/c"), None);
        assert_eq!(place(""), None);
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
        let html = side("p", Some("g2"), &Ok(vec![first, second])).html.into_string();
        assert!(html.starts_with("<nav id=\"side\""), "{html}");
        assert!(html.contains("&lt;b&gt;api&lt;/b&gt;"), "{html}");
        assert!(html.contains("&lt;claude&gt;"), "{html}");
        assert!(html.contains("dot blocked"), "{html}");
        assert!(html.contains("href=\"/p/p/g2\" aria-current=\"page\""), "{html}");
        assert!(html.contains("closed"), "{html}");
        let down = side("p", None, &Err("<gone>".into())).html.into_string();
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
        ]});
        let html = run_tab("p", &home, &standing).into_string();
        assert!(html.contains("make &lt;run&gt;"), "{html}");
        assert!(html.contains("@post('/p/p/run?what=restart&amp;only=c1')"), "{html}");
        assert!(html.contains("@post('/p/p/run?what=start&amp;only=c2')"), "{html}");
        assert!(html.contains("failed (2)"), "{html}");
        assert!(!html.contains(">x<"), "{html}");
        let elsewhere = space("g2", "web", "/nowhere/web");
        let none = run_tab("p", &elsewhere, &standing).into_string();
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
    fn the_page_listens_on_its_own_project_and_workspace() {
        let html = page("my-app", "My <app>", Some("g 1"), vec![region("side", "s")]).into_string();
        assert!(html.contains("data-init=\"@get('/p/my-app/g%201/events')\""), "{html}");
        assert!(html.contains("<title>My &lt;app&gt; · gerdr</title>"), "{html}");
        assert!(html.contains("src=\"/datastar.js\""), "{html}");
        let first = page("my-app", "x", None, Vec::new()).into_string();
        assert!(first.contains("@get('/p/my-app/events')"), "{first}");
    }
}
