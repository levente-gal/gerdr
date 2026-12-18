//! A feature's tab in the wide shell: its rail, the page of the stage it
//! shows, as the desktop's feature tab has them, and its history. What it
//! shows is the old web page's (`/api/feature`), drawn here with maud.
//! Its buttons are pressed by `feature.js`, which asks what they ask.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::shell::{Look, Place, Tab, text};
use crate::git::worktrees::diff;
use super::{encode, parse_query};
use crate::sys::clock::ago;

/// The width of a rail node, as the old page and its CSS have it.
const NODE_W: i64 = 82;
/// The most history lines drawn: hundreds would be drawn again each push.
const HISTORY_SHOWN: usize = 50;

/// Where a feature tab's links go: an agent's tab, a file of its folder.
pub(super) struct Links<'a> {
    pub(super) agent: &'a dyn Fn(&str) -> String,
    pub(super) doc: &'a dyn Fn(&str) -> String,
    pub(super) project: &'a str,
    pub(super) slug: &'a str,
    /// Its Code review's path.
    pub(super) review: String,
}

/// The body of feature `slug`'s tab at `place`.
pub(super) fn tab(place: &Place, slug: &str) -> Markup {
    let reply = super::feature_page(&place.project, slug, place.look.stage);
    tab_of(place, slug, &reply, &|name| super::doc(&place.project, slug, name))
}

/// The body of feature `slug`'s tab at `place`, from its page as `reply`
/// has it; `read_doc` reads a file of its folder.
pub(super) fn tab_of(place: &Place, slug: &str, reply: &super::Reply, read_doc: &dyn Fn(&str) -> super::Reply) -> Markup {
    let f: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    if reply.status != 200 {
        return html! { p.error { "Couldn't read the feature: " (text(&f["error"])) } };
    }
    let to = |look: Look| {
        let mut p = place.with(Some(Tab::Feature(slug.to_owned())));
        p.look = look;
        format!("{}{}", p.path(), p.look.query())
    };
    let at = |stage: Option<usize>| to(Look { stage, ..Look::default() });
    let agent = |pane: &str| place.with(Some(Tab::Agent(pane.to_owned()))).path();
    let doc = |name: &str| to(Look { stage: place.look.stage, doc: Some(name.to_owned()), ..Look::default() });
    let code = |file: Option<&str>| {
        to(Look { stage: place.look.stage, code: true, file: file.map(str::to_owned), ..Look::default() })
    };
    let links = Links { agent: &agent, doc: &doc, project: &place.project, slug, review: code(None) };
    if place.look.code {
        let back = at(place.look.stage);
        return html! {
            div.feature data-project=(place.project) data-slug=(slug) {
                (super::shell_review::page(&place.project, slug, place.look.file.as_deref(), &back, &code))
            }
        };
    }
    if let Some(name) = &place.look.doc {
        return html! {
            div.feature data-project=(place.project) data-slug=(slug) {
                (doc_page(&f, name, &read_doc(name), &at(place.look.stage), &links))
            }
        };
    }
    let body = match f.get("starting").filter(|s| s.is_object()) {
        Some(st) => starting(st),
        None => page(&f, &at, &links),
    };
    html! {
        div.feature data-project=(place.project) data-slug=(slug)
            data-stage=[place.look.stage] {
            (body)
        }
    }
}

/// A feature being made: its start's steps, and its Stop, or Retry and
/// Discard once a step failed.
fn starting(st: &Value) -> Markup {
    let step = |mark: &str| match mark {
        "done" => ("done", "✓", "done"),
        "running" => ("at", "●", "running"),
        "failed" => ("failed", "✗", "failed"),
        _ => ("todo", "·", "to do"),
    };
    html! {
        div.page-head {
            h2 { (text(&st["title"])) }
            div.quiet.small { (text(&st["sub"])) }
        }
        ul.ticks {
            @for x in list(&st["steps"]) {
                @let (cls, mark, word) = step(text(&x["mark"]));
                li class=(cls) {
                    span.tick.blink[text(&x["mark"]) == "running"] role="img" aria-label=(word) { (mark) }
                    span { (text(&x["text"])) }
                }
            }
        }
        @if let Some(state) = st["state"].as_str() {
            p.small.error[st["failed"] == true].quiet[st["failed"] != true] { (state) }
        }
        div.buttons {
            @for a in list(&st["acts"]) {
                @let a = text(a);
                button.primary[a == "Retry" || a == "Continue"] data-press=(a) { (a) }
            }
        }
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The feature's page: its rail, what it waits for, the stage's page, its
/// other agents and its history.
fn page(f: &Value, at: &dyn Fn(Option<usize>) -> String, links: &Links) -> Markup {
    let pg = &f["page"];
    let offer = &f["offer"];
    let elsewhere = offer["elsewhere"].as_str();
    let on_page: Vec<&str> = (list(&pg["sections"]).iter())
        .filter(|x| x["kind"] == "agent")
        .map(|x| text(&x["pane"]))
        .collect();
    let agents = list(&f["agents"]);
    let others: Vec<&Value> = agents.iter().filter(|a| !on_page.contains(&text(&a["pane"]))).collect();
    let agent_path = links.agent;
    html! {
        div.page-top {
            (rail(f, at))
            @if elsewhere.is_none() { (stage_menu(f)) }
        }
        (waits(f, at))
        (stage_page(f, at, links))
        @if !others.is_empty() {
            h2 { (if on_page.is_empty() { "Agents" } else { "Other agents" }) " " span.count { (others.len()) } }
            div.group {
                @for a in &others {
                    a.row href=(agent_path(text(&a["pane"]))) {
                        span { (text(&a["label"])) }
                        span.chip { (text(&a["status"])) }
                    }
                }
            }
        } @else if agents.is_empty() && (on_page.is_empty() || f["agentsError"].is_string()) {
            h2 { "Agents" }
            p.quiet.small { (f["agentsError"].as_str().unwrap_or("No agent running for it here.")) }
        }
        (history(list(&f["history"]), f["now"].as_u64().unwrap_or(0)))
    }
}

/// Each stage's mark, as gerdr's rail reads it; from the stages alone when
/// gerdr couldn't be asked.
fn marks(f: &Value) -> Vec<String> {
    match f["card"]["marks"].as_array() {
        Some(m) => m.iter().map(|x| text(x).to_owned()).collect(),
        None => (list(&f["stages"]).iter())
            .map(|s| match (s["done"] == true, s["now"] == true) {
                (true, _) => "done",
                (_, true) => "current",
                _ => "later",
            })
            .map(str::to_owned)
            .collect(),
    }
}

/// The rail: numbered nodes joined as the desktop joins them, the arch
/// back to Build, and each stage's short line and agent.
fn rail(f: &Value, at: &dyn Fn(Option<usize>) -> String) -> Markup {
    let fallback: Vec<Value>;
    let nodes = match f["offer"]["rail"]["nodes"].as_array() {
        Some(n) => n.as_slice(),
        None => {
            let m = marks(f);
            fallback = (list(&f["stages"]).iter().enumerate())
                .map(|(i, s)| serde_json::json!({ "label": s["label"], "line": "", "mark": m.get(i) }))
                .collect();
            &fallback
        }
    };
    let back = &f["offer"]["rail"]["back"];
    let back = back["to"].as_i64().zip(back["from"].as_i64());
    let mark = |i: i64| usize::try_from(i).ok().and_then(|i| nodes.get(i)).map_or("", |n| text(&n["mark"]));
    let ran = |i: i64| matches!(mark(i), "ran" | "paused");
    let selected = f["page"]["stage"].as_i64();
    let fixing = (0..nodes.len() as i64).find(|&i| mark(i) == "fixing");
    let pulse = fixing.or_else(|| (0..nodes.len() as i64).find(|&i| mark(i) == "current"));
    let joins = (0..nodes.len().saturating_sub(1) as i64).map(|i| {
        // A stage with work sent back to it was passed all the same.
        let done = matches!(mark(i), "done" | "stale") || !matches!(mark(i + 1), "later" | "");
        let once = back.is_some_and(|(to, _)| i >= to)
            || ran(i)
            || (ran(i + 1) && back.is_none_or(|(to, _)| i + 1 != to));
        let cls = if !done { "" } else if once { "once" } else { "done" };
        let left = 12 + i * NODE_W + NODE_W / 2 + 18;
        (cls, format!("left:{left}px;width:{}px", NODE_W - 36))
    });
    html! {
        div.rail-wrap {
            div.rail {
                @for (cls, style) in joins { span class=(format!("join {cls}")) style=(style) {} }
                @if let Some((to, from)) = back {
                    @let held = [to, from].iter().any(|&i| mark(i) == "waiting") && mark(to) != "fixing";
                    span.back.held[held] style=(format!("left:{}px;width:{}px", 12 + to * NODE_W + NODE_W / 2, (from - to) * NODE_W)) {}
                }
                @for (i, x) in nodes.iter().enumerate() {
                    @let m = text(&x["mark"]);
                    @let disc = if matches!(m, "done" | "stale" | "ran") { "✓".to_owned() } else { (i + 1).to_string() };
                    @let i = i as i64;
                    @let cls = format!("node {m}{}{}", if Some(i) == pulse { " pulse" } else { "" }, if Some(i) == selected { " selected" } else { "" });
                    a class=(cls) title=(x["word"].as_str().unwrap_or(m)) href=(at(Some(i as usize))) {
                        div.disc { (disc) }
                        div.label { (text(&x["label"])) }
                        @if !text(&x["line"]).is_empty() { div.nline { (text(&x["line"])) } }
                        @if !text(&x["agent"]).is_empty() { div.agent { (text(&x["agent"])) } }
                    }
                }
            }
        }
    }
}

/// The stage the feature is at: its card's big one, else the current.
fn at_stage(f: &Value) -> Option<usize> {
    match f["card"]["big"].as_u64() {
        Some(big) => Some(big as usize),
        None => list(&f["stages"]).iter().position(|s| s["now"] == true),
    }
}

/// What it waits for, from another stage's page: that stage, what to do
/// and since when, a click away.
fn waits(f: &Value, at: &dyn Fn(Option<usize>) -> String) -> Markup {
    let w = &f["waits"];
    let Some(i) = at_stage(f).filter(|_| w.is_object()) else {
        return html! {};
    };
    if f["page"]["stage"].as_u64() == Some(i as u64) {
        return html! {};
    }
    let since = ago(f["now"].as_u64().unwrap_or(0), w["since"].as_u64().unwrap_or(0));
    html! {
        a.waits href=(at(Some(i))) {
            span { b { (text(&f["stages"][i]["label"])) " waits" } " · " (text(&w["next"])) " · " (since) }
            span.chev { "›" }
        }
    }
}

/// The stage's rare buttons, in a ⋯ menu: its own, its worktrees' Restore
/// and Remove.
fn stage_menu(f: &Value) -> Markup {
    let menu = list(&f["offer"]["menu"]);
    let removal = &f["removal"];
    if menu.is_empty() && removal["restore"] != true && !removal["remove"].is_string() {
        return html! {};
    }
    html! {
        details.menu {
            summary aria-label="More" { "⋯" }
            div.menu-list {
                @for b in menu { (button(b, "")) }
                @if removal["restore"] == true { button data-removal="restore" { "Restore worktrees" } }
                @if let Some(remove) = removal["remove"].as_str() {
                    button.danger data-removal="remove" { (remove) "…" }
                }
            }
        }
    }
}

/// A button of gerdr's page, pressed by what it does (`feature.js`). One
/// that asks for text opens a field first; any other asks only what its
/// press plan asks. One off with a reason looks off but presses, as on the
/// desktop: gerdr says what is left.
fn button(b: &Value, cls: &str) -> Markup {
    let label = text(&b["label"]);
    let asks = b["asks"].as_str();
    let dots = if asks.is_some() && !label.ends_with('…') { "…" } else { "" };
    let held = b["off"] == true && b["why"].is_string();
    let classes = [
        (b["primary"] == true).then_some("primary"),
        b["tone"].as_str(),
        held.then_some("held"),
        (!cls.is_empty()).then_some(cls),
    ];
    let classes: Vec<&str> = classes.into_iter().flatten().collect();
    // Its key on hover only, never on it (checklist K7).
    let key = b["key"]["label"].as_str();
    let tip = match (held.then(|| text(&b["why"])), key) {
        (Some(why), Some(k)) => Some(format!("{why} ({k})")),
        (why, k) => why.or(k).map(str::to_owned),
    };
    html! {
        button class=(classes.join(" ")) data-press=(text(&b["id"]))
            data-asks=[asks] data-value=[asks.map(|_| text(&b["value"]))]
            data-chord=[key.map(|_| b["key"].to_string())]
            title=[tip] aria-disabled=[held.then_some("true")]
            disabled[b["off"] == true && !held] {
            (label) (dots)
        }
    }
}

/// A pick among others: the one taken lit, none of them primary.
fn pick(b: &Value) -> Markup {
    let lit = b["primary"] == true;
    let mut b = b.clone();
    b["primary"] = false.into();
    button(&b, if lit { "pick lit" } else { "pick" })
}

fn row(bs: &Value) -> Markup {
    let bs = list(bs);
    // A choice (Same or Fresh agent) is a row of picks, the taken one lit.
    let picks = bs.iter().any(|b| b["pick"] == true);
    html! {
        @if picks {
            div.buttons.picks { @for b in bs { (pick(b)) } }
        } @else if !bs.is_empty() {
            div.buttons { @for b in bs { (button(b, "")) } }
        }
    }
}

/// A line in its tone.
fn toned(l: &Value) -> Markup {
    html! {
        @if l.is_object() { span class=(format!("t-{}", text(&l["tone"]))) { (text(&l["text"])) } }
    }
}

/// A dot for a state, its word for those who don't see its colour.
fn dot(d: &Value) -> Markup {
    let Some(d) = d.as_str() else { return html! {} };
    let word = match d {
        "blocked" => "waiting",
        other => other,
    };
    let blink = if d == "working" { " blink" } else { "" };
    html! { span class=(format!("sdot d-{d}{blink}")) role="img" aria-label=(word) {} }
}

/// Things to do, ticked as they are done; those at work blink.
fn ticks(items: &Value, running: &Value) -> Markup {
    let runs = |i: usize| list(running).iter().any(|r| r.as_u64() == Some(i as u64));
    html! {
        ul.ticks {
            @for (i, it) in list(items).iter().enumerate() {
                @let done = it[0] == true;
                li.done[done].at[runs(i)] {
                    span.tick.blink[runs(i)] { @if done { "✓" } }
                    span { (text(&it[1])) }
                }
            }
        }
    }
}

fn meter(done: u64, total: u64, cls: &str) -> Markup {
    html! {
        @if total > 0 {
            div class=(format!("meter {cls}")) { span style=(format!("width:{}%", 100 * done / total)) {} }
        }
    }
}

/// `text` with terminal escapes taken out.
fn plain(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A doc as gerdr renders it (its HTML is gerdr's own); one that takes
/// line comments with them among its blocks, each with Edit and Delete.
fn doc(d: &Value, cls: &str, links: &Links) -> Markup {
    let Some(h) = d["html"].as_str() else {
        return html! { p.error.small { (text(&d["error"])) } };
    };
    let r = &d["review"];
    if !r.is_object() {
        return html! { article class=(cls) { (PreEscaped(h)) } };
    }
    let w = &r["words"];
    let name = text(&d["name"]);
    let boxes: Vec<_> = (list(&r["comments"]).iter())
        .map(|c| crate::text::markdown_html::Boxed {
            under: list(&c["under"]).iter().map(|u| text(u).to_owned()).collect(),
            last: c["last"].as_u64().map(|n| n as usize),
            html: line_comment(c, w).into_string(),
        })
        .collect();
    let placed = super::doc_boxed(links.project, links.slug, name, &boxes);
    html! {
        article class=(format!("{cls} takes")) data-doc=(name) data-add=(text(&w["add"]))
            data-field=(text(&w["field"])) data-delete-ask=(text(&w["deleteAsk"])) data-delete=(text(&w["delete"])) {
            (PreEscaped(placed.as_deref().unwrap_or(h)))
        }
    }
}

/// A line comment on a doc: where it is, what it says, Edit and Delete.
fn line_comment(c: &Value, w: &Value) -> Markup {
    let lines = match (c["first"].as_u64(), c["last"].as_u64()) {
        (Some(a), Some(b)) if a == b => format!("line {a}"),
        (Some(a), Some(b)) => format!("lines {a}–{b}"),
        _ => "on the file".to_owned(),
    };
    html! {
        div.line-comment data-was=(text(&c["text"])) {
            div.where { (lines) @if let Some(q) = c["quote"].as_str().filter(|q| !q.is_empty()) { " · " (q) } }
            div { (text(&c["text"])) }
            div.buttons {
                button data-comment-edit=(c["at"]) { (text(&w["edit"])) "…" }
                button data-comment-delete=(c["at"]) { (text(&w["delete"])) }
            }
        }
    }
}

/// File `name` of the feature's folder, as its own page: when it waits for
/// review, its review's buttons over it.
fn doc_page(f: &Value, name: &str, reply: &super::Reply, back: &str, links: &Links) -> Markup {
    let mut d: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    d["name"] = name.into();
    let w = &d["review"]["words"];
    html! {
        div.page-head {
            a.back-link href=(back) { "‹ " (f["page"]["label"].as_str().unwrap_or("Back")) }
            h2 { (name) }
        }
        @if reply.status != 200 {
            p.error { (text(&d["error"])) }
        } @else {
            @if let Some(why) = d["reviewError"].as_str() { p.error.small { (why) } }
            @if w.is_object() {
                // The keys of the desktop's review of a file.
                @let k = |hint| super::shell::keyed(hint, None);
                div.buttons.doc-acts data-doc=(name) {
                    @let (key, tip) = k(diff::APPROVE_KEY);
                    button.primary data-docact="approve" data-chord=[key] title=[tip] { (text(&w["approve"])) }
                    @let (key, tip) = k(diff::SEND_BACK_KEY);
                    button data-docact="back" data-field=(text(&w["sendBackField"])) data-chord=[key] title=[tip] { (text(&w["sendBack"])) "…" }
                    @let (key, tip) = k(crate::git::diff_view::button_chord(crate::chrome::ReposButton::CommentFile));
                    button data-docact="file" data-field=(text(&w["field"])) data-chord=[key] title=[tip] { (text(&w["file"])) "…" }
                    @if d["review"]["own"] == true {
                        @let (key, tip) = k(crate::git::repos::CLEAR_REVIEW_KEY);
                        button data-docact="clear" data-ask=(text(&w["clearAsk"])) data-chord=[key] title=[tip] { (text(&w["clear"])) "…" }
                    }
                }
            }
            (doc(&d, "doc", links))
        }
    }
}

/// A section of a stage's page, as the desktop has it.
fn section(x: &Value, links: &Links) -> Markup {
    let agent_path = links.agent;
    match text(&x["kind"]) {
        "agent" => {
            let pane = x["pane"].as_str().filter(|p| !p.is_empty());
            let head = html! {
                div.top {
                    (dot(&x["dot"]))
                    span.name { (x["name"].as_str().unwrap_or("Agent")) }
                    @if pane.is_some() { span.chev { "›" } }
                }
                div.meta { (text(&x["status"])) }
                @if let Some(why) = x["why"].as_str() { div.meta { (why) } }
                @let tail = list(&x["tail"]);
                @if !tail.is_empty() {
                    @let last: Vec<&str> = tail[tail.len().saturating_sub(4)..].iter().map(text).collect();
                    pre.tail { (plain(&last.join("\n"))) }
                }
            };
            let tone = if x["waits"] == true {
                " tone-waits"
            } else if x["dot"] == "working" {
                " tone-working"
            } else {
                ""
            };
            html! {
                div class=(format!("card agent{tone}")) {
                    @match (pane, x["answer"].as_str()) {
                        (Some(p), _) => a.open href=(agent_path(p)) { (head) },
                        (None, Some(doc)) => a.open href=((links.doc)(doc)) { (head) },
                        (None, None) => (head),
                    }
                    (row(&x["buttons"]))
                    @let picks = list(&x["picks"]);
                    @if !picks.is_empty() || x["model"].is_object() || x["effort"].is_object() {
                        div.buttons.picks {
                            @for b in picks { (pick(b)) }
                            @if x["model"].is_object() { (button(&x["model"], "pick")) }
                            @if x["effort"].is_object() { (button(&x["effort"], "pick")) }
                        }
                    }
                }
            }
        }
        "file" => html! {
            div.fileline.small { b { (text(&x["name"])) } " · " (toned(&x["state"])) }
            (row(&x["buttons"]))
        },
        "doc" => html! {
            details.fold.doc-fold open data-preserve-attr="open" {
                summary { h2 { (text(&x["name"])) } }
                (doc(x, "doc card", links))
            }
        },
        "lines" => html! {
            h3 { (text(&x["label"])) }
            ul.lines { @for l in list(&x["lines"]) { li { (toned(l)) } } }
            (row(&x["buttons"]))
        },
        "heading" => html! { h3 { (text(&x["text"])) } },
        "milestones" => {
            let (done, total) = (x["done"].as_u64().unwrap_or(0), x["total"].as_u64().unwrap_or(0));
            let head = html! {
                div.top { span.name { (text(&x["label"])) } span.count { (done) " of " (total) } }
                (meter(done, total, if done == total { "full" } else { "" }))
                @if x["state"].is_object() { div.meta { (toned(&x["state"])) } }
            };
            html! {
                @if list(&x["items"]).is_empty() {
                    div.card.milestones { (head) }
                } @else {
                    details.card.milestones data-preserve-attr="open" {
                        summary { (head) }
                        (ticks(&x["items"], &x["running"]))
                    }
                }
                (row(&x["buttons"]))
            }
        }
        "round" => {
            let fixes = list(&x["fixes"]);
            let made = fixes.iter().filter(|f| f[0] == true).count() as u64;
            html! {
                details.card.round data-preserve-attr="open" {
                    summary {
                        div.top { (dot(&x["dot"])) span.name { (text(&x["label"])) } (toned(&x["state"])) }
                        @if let Some(meta) = x["meta"].as_str() { div.meta { (meta) } }
                    }
                    @if !list(&x["asked"]).is_empty() {
                        h3 { (text(&x["askedCaption"])) }
                        ul.lines {
                            @for a in list(&x["asked"]) {
                                li {
                                    b { (text(&a["id"])) } " " (text(&a["title"]))
                                    @if a["now"].is_object() { " · " (toned(&a["now"])) }
                                    @if let Some(note) = a["note"].as_str() { div.quiet.small { (note) } }
                                }
                            }
                        }
                    }
                    @if !fixes.is_empty() {
                        h3 { "Fixes " span.count { (made) " of " (fixes.len()) } }
                        (meter(made, fixes.len() as u64, ""))
                        (ticks(&x["fixes"], &x["running"]))
                    }
                    @if !list(&x["changed"]).is_empty() {
                        h3 { "Changed" }
                        ul.lines.quiet { @for c in list(&x["changed"]) { li { (text(c)) } } }
                    }
                }
                (row(&x["buttons"]))
            }
        }
        "finding" => finding(x),
        "review" => {
            let total = x["total"].as_u64().unwrap_or(0);
            let pct = |n: u64| (100 * n.min(total)).checked_div(total).unwrap_or(0);
            let (decided, refused) = (x["decided"].as_u64().unwrap_or(0), x["refused"].as_u64().unwrap_or(0));
            html! {
                div.card {
                    div.top { span.name { (text(&x["label"])) } }
                    @if !list(&x["counts"]).is_empty() {
                        div.pills {
                            @for c in list(&x["counts"]) {
                                @let (word, open) = (text(&c[0]), c[2].as_u64().unwrap_or(0));
                                span class=(format!("pill {word}{}", if open == 0 { " faded" } else { "" })) {
                                    @if open > 0 { (open) " " (word) } @else { (word) " ✓" }
                                }
                            }
                        }
                    }
                    @if total > 0 {
                        div.meter {
                            span.wanted style=(format!("width:{}%", pct(decided.saturating_sub(refused)))) {}
                            span.refused style=(format!("width:{}%", pct(refused))) {}
                        }
                    }
                    div.meta { (text(&x["words"])) }
                    @for l in list(&x["notes"]) { div.small { (toned(l)) } }
                }
            }
        }
        "ship" => ship(x),
        "recap" => html! {
            div.card.recap {
                @if !list(&x["figures"]).is_empty() {
                    div.figures { @for fig in list(&x["figures"]) { div { b { (text(&fig[0])) } span { (text(&fig[1])) } } } }
                }
                @for t in list(&x["summary"]) { p { (text(t)) } }
                @if let Some(n) = x["summaryNote"].as_str() { div.meta { (n) } }
                @if !list(&x["stages"]).is_empty() {
                    ul.lines { @for s in list(&x["stages"]) { li { b { (text(&s[0])) } " · " (text(&s[1])) } } }
                }
                @for l in list(&x["lines"]) { div.small { (toned(l)) } }
            }
        },
        _ => html! {},
    }
}

/// A finding: an issue, a criterion, a suggestion, with what it says
/// folded under its title while it has more.
fn finding(x: &Value) -> Markup {
    let steps = list(&x["steps"]);
    let title = text(&x["title"]);
    // An issue of one line, its title cut to the desktop's width: the line
    // is the title.
    let only = (steps.len() == 1 && !steps[0][0].is_string()).then(|| text(&steps[0][1]));
    let whole = only.filter(|o| {
        title.ends_with('…') && o.starts_with(title.trim_end_matches('…').trim_end())
    });
    let title = whole.unwrap_or(title);
    let place = text(&x["place"]);
    let path = if place.contains('/') { place } else { "" };
    let dt = &x["detail"];
    let cites = list(&dt["evidence"]);
    let body = text(&x["body"]);
    let body = match cites.is_empty() {
        true => body.to_owned(),
        false => body.lines().filter(|l| !l.starts_with("Cited: ")).collect::<Vec<_>>().join("\n"),
    };
    let more = html! {
        @if !path.is_empty() { p.quiet.small { (path) } }
        @if whole.is_none() && !steps.is_empty() {
            dl.steps {
                @for st in steps {
                    div { @if let Some(w) = st[0].as_str() { dt { (w) } } dd { (text(&st[1])) } }
                }
            }
        }
        @if let Some(q) = dt["planQuote"].as_str() { blockquote.small { (q) } }
        @if !body.is_empty() { p { (body) } }
        @for ev in cites {
            div.evidence {
                div.where { (text(&ev["at"])) @if ev["found"] == false { " · not found in the code" } }
                pre { code { (PreEscaped(text(&ev["html"]))) } }
            }
        }
        @if let Some(fix) = x["fix"].as_str() { p { (fix) } }
        @if let Some(note) = x["note"].as_str() { p.quiet { (note) } }
        @if let Some(c) = x["comment"].as_str() { p { b { "Your comment:" } " " (c) } }
        @if !list(&x["preview"]).is_empty() {
            pre.tail { (plain(&list(&x["preview"]).iter().map(text).collect::<Vec<_>>().join("\n"))) }
        }
    };
    let has_more = !path.is_empty()
        || (whole.is_none() && !steps.is_empty())
        || dt["planQuote"].is_string()
        || !body.is_empty()
        || !cites.is_empty()
        || ["fix", "note", "comment"].iter().any(|k| x[*k].is_string())
        || !list(&x["preview"]).is_empty();
    let lead = match (x["dot"].is_string(), x["tag"].as_str()) {
        (true, _) => dot(&x["dot"]),
        (false, Some(tag)) => html! { span class=(format!("sev {tag}")) { (tag) } },
        _ => html! {},
    };
    let round = dt["round"].as_u64().map(|r| format!("round {r}"));
    let short_place = if path.is_empty() { place.to_owned() } else { path.rsplit('/').next().unwrap_or(path).to_owned() };
    let meta: Vec<String> = [Some(short_place), x["state"].as_str().map(str::to_owned), round, x["clock"].as_str().map(str::to_owned)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    let head = html! {
        div.top { (lead) span.name { (title) } @if x["made"] == true { span.t-ready.small { "made" } } }
        @if !meta.is_empty() { div.meta { (meta.join(" · ")) } }
    };
    // A comment's buttons edit what it says: they start from that.
    let said: Vec<Value> = (list(&x["commentButtons"]).iter())
        .map(|b| {
            let mut b = b.clone();
            if !b["value"].is_string() || b["value"] == "" {
                b["value"] = x["comment"].clone();
            }
            b
        })
        .collect();
    let mut cls = "card finding".to_owned();
    if x["faded"] == true {
        cls.push_str(" faded");
    }
    if let Some(stripe) = x["stripe"].as_str() {
        cls.push_str(&format!(" stripe-{stripe}"));
    }
    let open = x["collapsed"] != true && dt.is_object();
    let id = x["id"].as_str();
    html! {
        div class=(cls) {
            @if has_more {
                // Its id keeps how this browser folded it across pushes.
                details.in id=[id.map(|i| format!("card-{i}"))] open[open] data-preserve-attr="open" {
                    summary { (head) }
                    (more)
                }
            } @else {
                (head)
            }
            (row(&x["buttons"]))
            (row(&Value::Array(said)))
        }
    }
}

/// Ship: its card, its way (Pull request, Merge only or Nothing, the one
/// taken lit), its steps with their tick boxes and Undo, and its buttons.
fn ship(x: &Value) -> Markup {
    let c = &x["card"];
    let routes = list(&x["routes"]);
    let inner = html! {
        @if let Some(note) = x["note"].as_str() { div.meta { (note) } }
        @if !routes.is_empty() {
            div.buttons.picks {
                @for b in routes { (pick(b)) }
            }
        }
        @if !list(&x["steps"]).is_empty() {
            ul.ticks {
                @for st in list(&x["steps"]) {
                    li.done[st["done"] == true].off[st["off"] == true] {
                        @if let Some(id) = st["id"].as_str() {
                            button.tick.box data-press=(id) role="checkbox"
                                aria-checked=(if st["ticked"] == true { "true" } else { "false" })
                                aria-label=(text(&st["label"])) { @if st["ticked"] == true { "✓" } }
                        } @else {
                            span.tick.box[st["done"] != true] { @if st["done"] == true || st["ticked"] == true { "✓" } }
                        }
                        span {
                            (text(&st["label"]))
                            @if st["detail"].is_object() { div.small { (toned(&st["detail"])) } }
                            @if st["button"].is_object() { (row(&Value::Array(vec![st["button"].clone()]))) }
                        }
                    }
                }
            }
        }
        (row(&x["buttons"]))
    };
    html! {
        @if c.is_object() {
            div.card {
                div.top { (dot(&c["dot"])) span.name { (text(&x["head"])) } (toned(&c["state"])) }
                @if let Some(meta) = c["meta"].as_str() { div.meta { (meta) } }
                @for l in [&c["base"], &c["ci"]] { @if l.is_object() { div.small { (toned(l)) } } }
                (inner)
            }
        } @else {
            h3 { (text(&x["head"])) }
            (inner)
        }
    }
}

/// What settled findings are, by their lit button: Passed, Done, else
/// Decided.
fn settled_word(xs: &[&Value]) -> String {
    let mut words: Vec<&str> = Vec::new();
    for x in xs {
        let lit = list(&x["buttons"]).iter().find(|b| b["tone"] == "passed");
        let word = match lit.map(|b| text(&b["label"])) {
            Some("Pass") => "Passed",
            Some("Done") => "Done",
            _ => "Decided",
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    (words.iter().enumerate())
        .map(|(i, w)| if i > 0 { w.to_lowercase() } else { (*w).to_owned() })
        .collect::<Vec<_>>()
        .join(" or ")
}

fn fold(label: &str, n: usize, inner: Markup) -> Markup {
    html! {
        details.fold data-preserve-attr="open" {
            summary { h3 { (label) " " span.count { (n) } } }
            (inner)
        }
    }
}

/// A stage's page: what it is for, how it stands, its agents, its buttons,
/// its sections as the desktop's page has them (settled findings and
/// earlier rounds folded), its sandbox's pages and its latest files.
fn stage_page(f: &Value, at: &dyn Fn(Option<usize>) -> String, links: &Links) -> Markup {
    let pg = &f["page"];
    let offer = &f["offer"];
    let sections = list(&pg["sections"]);
    let (agents, rest): (Vec<&Value>, Vec<&Value>) = sections.iter().partition(|x| x["kind"] == "agent");
    // Adding an issue goes under the criteria it joins.
    let last = rest.iter().rposition(|x| x["steps"].is_array());
    let adds = |b: &Value| last.is_some() && b["id"] == "AddComment";
    let (add_here, buttons): (Vec<Value>, Vec<Value>) = list(&offer["buttons"]).iter().cloned().partition(|b| adds(b));
    let here = at_stage(f);
    let own = pg["own"] == true;
    // A heading is a lines section with no lines: one over nothing is left out.
    let heading = |x: Option<&&Value>| {
        x.is_some_and(|x| x["kind"] == "lines" && list(&x["lines"]).is_empty() && list(&x["buttons"]).is_empty())
    };
    let bare = |i: usize| {
        heading(rest.get(i)) && rest.get(i + 1).is_none_or(|n| matches!(text(&n["kind"]), "lines" | "heading"))
    };
    let mut body = Vec::new();
    let (mut settled, mut rounds, mut add_now): (Vec<&Value>, Vec<&Value>, bool) = (Vec::new(), Vec::new(), false);
    for (i, x) in rest.iter().enumerate() {
        if bare(i) {
            continue;
        }
        let kind = text(&x["kind"]);
        if heading(Some(x)) && text(&x["label"]) == "History" && rest.get(i + 1).is_some_and(|n| n["kind"] == "round") {
            body.push(html! { h3 { "Fix rounds" } });
        } else if kind == "finding" && x["faded"] == true {
            settled.push(x);
        } else if kind == "round" && i > 0 && rest[i - 1]["kind"] == "round" {
            rounds.push(x);
        } else {
            body.push(section(x, links));
        }
        if Some(i) == last {
            add_now = true;
        }
        if rest.get(i + 1).is_none_or(|n| n["kind"] != x["kind"]) {
            if !settled.is_empty() {
                let inner = html! { @for s in &settled { (section(s, links)) } };
                body.push(fold(&settled_word(&settled), settled.len(), inner));
            }
            if !rounds.is_empty() {
                // Named for what they are: "Fix round 17" folds under Earlier fix rounds.
                let label = text(&rounds[0]["label"]).trim_end_matches(|c: char| c.is_ascii_digit()).trim_end().to_lowercase();
                let inner = html! { @for r in &rounds { (section(r, links)) } };
                body.push(fold(&format!("Earlier {label}s"), rounds.len(), inner));
            }
            if add_now {
                body.push(row(&Value::Array(add_here.clone())));
            }
            (settled, rounds, add_now) = (Vec::new(), Vec::new(), false);
        }
    }
    let sb = &pg["sandbox"];
    html! {
        div.page-head {
            h2 { (text(&pg["label"])) }
            @if !own && let Some(i) = here {
                div.quiet.small { "The feature is at " a href=(at(Some(i))) { (text(&f["stages"][i]["label"])) } }
            }
            @if let Some(about) = pg["about"].as_str() { div.quiet.small { (about) } }
            @if pg["status"].is_object() { div.pstatus { (toned(&pg["status"])) } }
        }
        @for x in &agents { (section(x, links)) }
        (actions(offer, &Value::Array(buttons)))
        @if pg["review_code"] == true {
            div.buttons { a.button.primary href=(links.review) { "Review code" } }
        }
        @for b in body { (b) }
        @if !list(&sb["pages"]).is_empty() || sb["log"] == true {
            div.buttons {
                @for x in list(&sb["pages"]) {
                    a.button href=(text(&x["url"])) target="_blank" rel="noopener" { (text(&x["name"])) }
                }
                @if let Some(log) = sb["logName"].as_str().filter(|_| sb["log"] == true) {
                    a.button href=((links.doc)(log)) { "Show log" }
                }
            }
            @if !list(&sb["pages"]).is_empty() {
                p.quiet.small { "Pages are on this machine's addresses: from another device, put each port on your tailnet with " code { "tailscale serve" } ". Terminals and app windows open on the desktop." }
            }
        }
        @if !list(&pg["files"]).is_empty() {
            h2 { "Latest files" }
            div.group {
                @for d in list(&pg["files"]) {
                    @if d["html"].is_string() || d["error"].is_string() {
                        details.file-row id=(format!("file-{}", encode(text(&d["name"])))) open[d["open"] == true] data-preserve-attr="open" {
                            summary.row { span { (text(&d["name"])) } span.mark {} }
                            (doc(d, "doc", links))
                        }
                    } @else {
                        a.row href=((links.doc)(text(&d["name"]))) { span { (text(&d["name"])) } span.chev { "›" } }
                    }
                }
            }
        }
    }
}

/// The stage's buttons, and its Send back with a comment.
fn actions(offer: &Value, buttons: &Value) -> Markup {
    if let Some(why) = offer["error"].as_str() {
        return html! { p.quiet.small { "Actions need gerdr: " (why) } };
    }
    if let Some(who) = offer["elsewhere"].as_str() {
        return html! { p.quiet.small { (who) " writes it: act there." } };
    }
    let back = &offer["sendBack"];
    let lines = list(&back["comments"]);
    html! {
        (row(buttons))
        @if back.is_object() {
            details.sendback open[!lines.is_empty()] data-preserve-attr="open" id="sendback" {
                summary { "Send " (back["name"].as_str().unwrap_or("it")) " back with a comment" }
                @if let Some(why) = back["error"].as_str() {
                    p.error.small { (why) }
                } @else if !lines.is_empty() {
                    div.small.quiet { (lines.len()) " line comment" (if lines.len() > 1 { "s go" } else { " goes" }) " with it:" }
                    ul.lines.small {
                        @for c in lines {
                            li {
                                @if let Some(line) = c["line"].as_u64() { b { "line " (line) } " " span.quiet { (text(&c["quote"])) } br; }
                                (text(&c["text"]))
                            }
                        }
                    }
                }
                textarea #backText rows="1" aria-label="What should change" placeholder="What should change" data-ignore-morph {}
                button data-sendback data-lines=(lines.len()) { "Send back" }
            }
        }
    }
}

/// A feature's history, folded: its last event in sight, the rest behind it.
fn history(list_: &[Value], now: u64) -> Markup {
    let Some(first) = list_.first() else {
        return html! { h2 { "History" } p.quiet.small { "Nothing yet." } };
    };
    let when = |e: &Value| ago(now, e["at"].as_u64().unwrap_or(0));
    let earlier = list_.len().saturating_sub(HISTORY_SHOWN);
    html! {
        details.fold.history-fold id="history" data-preserve-attr="open" {
            summary {
                h2 { "History " span.count { (list_.len()) } }
                div.last.small { span.quiet { (when(first)) } " · " (text(&first["what"])) }
            }
            ul.history {
                @for e in list_.iter().take(HISTORY_SHOWN) { li { time { (when(e)) } (text(&e["what"])) } }
            }
            @if earlier > 0 { p.quiet.small { (earlier) " earlier not shown here" } }
        }
    }
}

/// `POST /p/<project>/feature?do=<what>`: feature.js's press, ship, send
/// back, remove, restore or toast button, its JSON body with the feature's
/// `s`, passed to the old page's handler with the project.
pub(super) fn act(project: &str, query: &str, body: &[u8]) -> super::Reply {
    const DOES: [&str; 9] =
        ["press", "ship", "send-back", "remove", "restore", "button", "doc-comment", "doc-approve", "code-review"];
    let what = parse_query(query).remove("do").unwrap_or_default();
    if !DOES.contains(&what.as_str()) {
        return super::Reply::error(400, "Bad request");
    }
    let Ok(Value::Object(mut args)) = serde_json::from_slice::<Value>(body) else {
        return super::Reply::error(400, "Bad request");
    };
    args.insert("p".into(), project.into());
    let body = Value::Object(args).to_string();
    let reply = super::act(&format!("/api/{what}"), body.as_bytes(), "", "");
    // A comment or a tick is no news of the flow's: its pages are drawn again now.
    super::flow_link::CHANGES.bump();
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_choice_shows_as_picks_the_taken_one_lit_not_primary() {
        let same = json!({ "label": "Same agent", "id": "FreshFixes(false)", "primary": true, "off": true, "pick": true });
        let fresh = json!({ "label": "Fresh agent", "id": "FreshFixes(true)", "primary": false, "off": false, "pick": true });
        let html = row(&json!([same, fresh])).into_string();
        assert!(html.starts_with(r#"<div class="buttons picks">"#), "{html}");
        assert!(html.contains(r#"class="pick lit""#) && !html.contains("primary"), "{html}");
        // Plain buttons stay a plain row.
        let plain = row(&json!([{ "label": "Fix all open", "id": "x", "primary": true }])).into_string();
        assert!(plain.starts_with(r#"<div class="buttons"><button class="primary""#), "{plain}");
    }

    fn agent_path(p: &str) -> String {
        format!("/agent/{p}")
    }

    fn doc_path(d: &str) -> String {
        format!("/doc/{d}")
    }

    fn links() -> Links<'static> {
        Links { agent: &agent_path, doc: &doc_path, project: "p", slug: "s", review: "/review".into() }
    }

    #[test]
    fn its_rail_lights_the_stage_shown_and_links_each_stage() {
        let f = json!({
            "page": { "stage": 1 },
            "offer": { "rail": { "nodes": [
                { "label": "Discover", "mark": "done" },
                { "label": "Plan <x>", "mark": "current", "line": "writing" },
            ], "back": null } },
        });
        let html = rail(&f, &|s| format!("/f?stage={}", s.unwrap())).into_string();
        assert!(html.contains(r#"class="node done" title="done" href="/f?stage=0""#), "{html}");
        assert!(html.contains(r#"class="node current pulse selected""#), "{html}");
        assert!(html.contains("Plan &lt;x&gt;"), "{html}");
        assert!(html.contains(r#"<div class="disc">✓</div>"#), "{html}");
        assert!(html.contains(r#"<div class="disc">2</div>"#), "{html}");
        assert_eq!(html.matches("class=\"join").count(), 1);
    }

    #[test]
    fn a_button_says_what_it_asks_and_why_it_is_held() {
        let asks = button(&json!({ "id": "Back", "label": "Send back", "asks": "What should change?" }), "");
        let asks = asks.into_string();
        assert!(asks.contains(r#"data-press="Back""#), "{asks}");
        assert!(asks.contains(r#"data-asks="What should change?" data-value="""#), "{asks}");
        assert!(asks.contains("Send back…"), "{asks}");
        let held = button(&json!({ "id": "Pass", "label": "Mark passed", "off": true, "why": "2 left" }), "");
        let held = held.into_string();
        assert!(held.contains(r#"class="held""#), "{held}");
        assert!(held.contains(r#"title="2 left" aria-disabled="true""#), "{held}");
        assert!(!held.contains("disabled>"), "{held}");
        let off = button(&json!({ "id": "X", "label": "X", "off": true }), "").into_string();
        assert!(off.contains(" disabled"), "{off}");
        // Its key in its tooltip and for keys.js, never in its label.
        let key = json!({ "code": "Enter", "ctrl": true, "alt": false, "shift": false, "label": "Ctrl+Enter" });
        let keyed = button(&json!({ "id": "Go", "label": "Approve", "key": key }), "").into_string();
        assert!(keyed.contains(r#"title="Ctrl+Enter""#) && keyed.contains("data-chord=\"{&quot;"), "{keyed}");
        assert!(keyed.contains(">Approve</button>"), "{keyed}");
        let held = json!({ "id": "P", "label": "Mark passed", "off": true, "why": "2 left", "key": key });
        assert!(button(&held, "").into_string().contains(r#"title="2 left (Ctrl+Enter)""#));
    }

    #[test]
    fn settled_findings_fold_under_the_open_ones() {
        let f = json!({
            "stages": [{ "label": "Verify", "now": true }],
            "page": { "label": "Verify", "own": true, "sections": [
                { "kind": "finding", "title": "Open one", "id": "a" },
                { "kind": "finding", "title": "Passed one", "faded": true,
                  "buttons": [{ "id": "P", "label": "Pass", "tone": "passed" }] },
            ] },
            "offer": { "buttons": [] },
        });
        let html = stage_page(&f, &|_| String::new(), &links()).into_string();
        let open = html.find("Open one").unwrap();
        let fold = html.find("Passed <span class=\"count\">1</span>").expect(&html);
        assert!(open < fold && fold < html.find("Passed one").unwrap(), "{html}");
    }

    #[test]
    fn an_agent_card_opens_its_agent_tab_and_shows_its_tail_plain() {
        let x = json!({ "kind": "agent", "name": "Builder", "pane": "w1:p2", "status": "working",
            "dot": "working", "tail": ["a", "\u{1b}[31mred\u{1b}[0m <b>"] });
        let html = section(&x, &links()).into_string();
        assert!(html.contains(r#"<a class="open" href="/agent/w1:p2">"#), "{html}");
        assert!(html.contains("red &lt;b&gt;"), "{html}");
        assert!(html.contains("card agent tone-working"), "{html}");
    }

    #[test]
    fn a_doc_waiting_for_review_takes_comments_and_an_answer_links_its_doc() {
        let d = json!({ "name": "plan.md", "html": "<p data-sourcepos=\"1:1-1:3\">Hi</p>",
            "review": { "words": { "add": "Add", "field": "Comment", "edit": "Edit", "delete": "Delete",
                "deleteAsk": "Delete it?" },
                "comments": [{ "at": 2, "first": 1, "last": 1, "quote": "Hi", "text": "why <so>?", "under": ["1:1-1:3"] }] } });
        // No file to read in a test: its HTML as sent, marked to take comments.
        let html = doc(&d, "doc", &links()).into_string();
        assert!(html.contains(r#"<article class="doc takes" data-doc="plan.md" data-add="Add""#), "{html}");
        let c = line_comment(&d["review"]["comments"][0], &d["review"]["words"]).into_string();
        assert!(c.contains(r#"data-was="why &lt;so&gt;?""#), "{c}");
        assert!(c.contains("line 1 · Hi"), "{c}");
        assert!(c.contains(r#"<button data-comment-edit="2">Edit…</button>"#), "{c}");
        let x = json!({ "kind": "agent", "name": "Planner", "answer": "plan.md", "status": "done" });
        let card = section(&x, &links()).into_string();
        assert!(card.contains(r#"<a class="open" href="/doc/plan.md">"#), "{card}");
    }

    #[test]
    fn history_shows_its_last_event_folded_over_the_rest() {
        let html = history(&[json!({ "at": 99, "what": "Built <it>" }), json!({ "at": 10, "what": "Planned" })], 100).into_string();
        assert!(html.contains("History <span class=\"count\">2</span>"), "{html}");
        assert!(html.contains("just now</span> · Built &lt;it&gt;"), "{html}");
        assert_eq!(history(&[], 0).into_string(), "<h2>History</h2><p class=\"quiet small\">Nothing yet.</p>");
    }

    #[test]
    fn only_its_own_acts_go_through() {
        assert_eq!(act("p", "do=settings", b"{}").status, 400);
        assert_eq!(act("p", "do=press", b"nope").status, 400);
    }
}
