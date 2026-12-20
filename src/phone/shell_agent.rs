//! An agent tab of the wide shell: an agent's chat as gerdr's chat view
//! draws it (its screen when it has no chat), the permission it asks for,
//! and `<gerdr-composer>` to write to it (ADR 0027). The page is drawn
//! from `AgentPage` (`super::pane`); what is sent goes to `super::agent`
//! and `super::answer_ask`.

use std::collections::HashMap;

use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use crate::chat::{
    DiffSide,
    btw::{SideState, WebSide},
    live::{Question, WebAsk},
    menu::Menu,
    view,
};
use super::{
    AgentPage, Reply, encode,
    chat::{ChatRow, Out},
    icons,
    shell::{DEPTHS, Look, Place, patch, said_html, text},
    shell_console::output_html,
};

/// Keys for an agent's menus and prompts: herdr's name, the label, and
/// the name a screen reader says.
const KEYS: [(&str, &str, &str); 9] = [
    ("esc", "Esc", "Escape"),
    ("1", "1", "1"),
    ("2", "2", "2"),
    ("3", "3", "3"),
    ("Up", "↑", "Up"),
    ("Down", "↓", "Down"),
    ("Enter", "⏎", "Enter"),
    ("backspace", "⌫", "Backspace"),
    // Opens a question Codex asked while it works on.
    ("shift+left", "Shift+←", "Shift Left"),
];

/// A menu's search: rows not holding what is typed hide.
const FILTER: &str = "el.closest('.menu-list').querySelectorAll('[data-name]')\
    .forEach(b => b.hidden = !b.dataset.name.includes(el.value.toLowerCase()))";

/// The agent tab of `place`, for `pane`.
pub(super) fn tab(place: &Place, pane: &str) -> Markup {
    match super::pane(&place.project, "", pane, DEPTHS[place.look.depth]) {
        Ok(page) => body(place, pane, &page),
        Err(why) => html! { p.error { (why) } },
    }
}

/// The tab, from what `super::pane` read of `pane`.
fn body(place: &Place, pane: &str, page: &AgentPage) -> Markup {
    let project = place.project.as_str();
    let action = format!("/p/{}/agent?pane={}", encode(project), encode(pane));
    let go = |what: &str, v: &str| format!("@post('{action}&do={}&v={}')", encode(what), encode(v));
    let has_chat = page.chat.is_some();
    let as_chat = has_chat && !place.look.screen;
    let here = place.path();
    let look = |look: Look| format!("{here}{}", look.query());
    let deeper = (!as_chat && page.more && place.look.depth + 1 < DEPTHS.len())
        .then(|| look(Look { depth: place.look.depth + 1, ..place.look.clone() }));
    let held = page.held;
    html! {
        div.agent-head {
            b { (page.label) }
            @if let Some(title) = &page.title { span.quiet { " · " (title) } }
            // How long it works, a second at a time between beats (shell.js).
            @if let Some(secs) = page.working {
                span #work data-secs=(secs) title="Working for" { span.sdot.blink {} " working " span.clock { (took(secs)) } }
            }
            @if has_chat {
                @if as_chat {
                    a.quiet-chip href=(look(Look { screen: true, depth: 0, ..Look::default() })) { "Show screen" }
                } @else {
                    a.quiet-chip href=(here) { "Show chat" }
                }
            }
        }
        // Reversed, it stays scrolled to the newest row: one child.
        div.agent-out {
            div {
                @if let Some(deeper) = &deeper { a.quiet.above href=(deeper) { "Show earlier output" } }
                @match page.chat.as_deref().filter(|_| as_chat) {
                    Some(items) => div.chat { (rows(items)) },
                    None => div.console { pre { (output_html(&page.text)) } },
                }
                @if let Some(secs) = page.working {
                    p.work-row.quiet data-secs=(secs) { span.sdot.blink {} " working · " (took(secs)) }
                }
            }
        }
        (sides(&page.sides))
        @if let Some(a) = &page.ask { (ask(&action, a)) }
        @if let Some(m) = &page.picker { (picker(&go, m)) }
        @for told in &page.told { p.error role="alert" { (told) } }
        @if let Some(back) = page.given_back.as_deref().filter(|b| !b.is_empty()) {
            gerdr-give-back data-text=(back) {
                p.error role="alert" { "Couldn't send the reply after the compact; it is back in the box" }
            }
        }
        @if let Some(next) = page.suggestion.as_deref().filter(|s| !s.is_empty()) {
            button.suggest type="button" data-text=(next) { span.quiet { "Suggested: " } (next) }
        }
        // What Send does now, read by the composer when it sends.
        span #agent-state hidden data-compact-first=[page.compact_first.then_some("")]
            data-held=[held.then_some("")] data-compact=[page.compact.then_some("")] {}
        // The page morphs all but this: what is being typed stays.
        gerdr-composer data-ignore-morph data-action=(action)
            data-draft=(format!("gerdr.draft.{}/{}", encode(project), encode(pane)))
            data-files=(format!("/p/{}/file", encode(project)))
            data-commands=(format!("/api/commands?p={}&s=&pane={}", encode(project), encode(pane))) {
            div.files hidden {}
            ul.slash hidden {}
            form.say {
                @let (key, tip) = chord(view::ATTACH_KEYS);
                button.attach.quiet-chip type="button" aria-label="Attach files" data-chord=[key]
                    title=[tip.map(|k| format!("Attach files ({k})"))] { "+" }
                input.attach-file type="file" multiple hidden;
                textarea rows="2" aria-label="Reply to the agent" placeholder="Reply to the agent" {}
                // Its look follows #agent-state: Compact and send past the
                // limit, Take back while a reply waits (shell.css).
                div.send-split {
                    button.go.send type="submit" {
                        (icons::icon("send"))
                        span.label-send { "Send" }
                        span.label-compact { "Compact and send" }
                        span.label-held { "Take back" }
                    }
                    details.menu.send-how {
                        summary aria-label="Send how" { (icons::icon("chevron-down")) }
                        div.menu-list {
                            button type="button" data-send-how="send" { "Send" }
                            button type="button" data-send-how="compact" { "Compact and send" }
                        }
                    }
                }
            }
            p.error role="alert" hidden {}
        }
        (controls(&go, page, held))
    }
}

/// The row under the reply box, as on gerdr's chat: its modes, how full
/// its context is, Compact and how Send sends, its model and effort,
/// Auto-approve, and Keys for its screen's menus.
fn controls(go: &dyn Fn(&str, &str) -> String, page: &AgentPage, held: bool) -> Markup {
    let modes = &page.modes;
    let models: Vec<(&str, &str)> = page.models.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
    let efforts: Vec<(&str, &str)> = page.efforts.iter().map(|e| (*e, *e)).collect();
    let compact = page.compact && !held;
    let (compact_key, compact_tip) = chord(view::COMPACT_KEYS);
    let (model_key, model_tip) = chord(view::MODEL_KEYS);
    let (auto_key, auto_tip) = chord(view::AUTO_KEYS);
    let auto = page.auto_approve.as_deref();
    html! {
        div.modes-row {
            @if !modes.is_empty() {
                div.modes role="group" aria-label="Agent mode" {
                    @for m in modes {
                        @let at = page.mode.as_ref() == Some(m);
                        button type="button" aria-pressed=(at) data-on:click=[(!at).then(|| go("mode", m))] { (m) }
                    }
                }
            }
            @if held {
                span.context { "Sends after compacting" }
            } @else if let Some(context) = &page.context {
                span.context.over[page.context_over] { (context) }
            }
            @if compact {
                button.quiet-chip type="button" data-chord=[compact_key] title=[compact_tip]
                    data-on:click=(go("compact", "1")) { "Compact" }
            }
            @if !models.is_empty() {
                (list(go, "model", page.model.as_deref().unwrap_or("Model"), &models, page.model_id.as_deref().unwrap_or_default()))
            } @else if page.menu {
                button.quiet-chip type="button" data-chord=[model_key] title=[model_tip]
                    data-on:click=(go("menu", "1")) { (page.model.as_deref().unwrap_or("Model")) " ▾" }
            }
            @if !efforts.is_empty() {
                (list(go, "effort", page.effort.as_deref().unwrap_or("Effort"), &efforts, page.effort.as_deref().unwrap_or_default()))
            }
            @if let Some(auto) = auto {
                // A press turns it on from off, else off.
                button.quiet-chip.over[auto == "on"] type="button" data-chord=[auto_key] title=[auto_tip]
                    data-on:click=(go("auto_approve", if auto == "off" { "on" } else { "off" })) {
                    "Auto-approve " (if auto == "unknown" { "?" } else { auto })
                }
            }
            // In the row, so the phone's dock holds it too.
            details.keys data-preserve-attr="open" {
                summary.quiet-chip { "Keys" }
                @for (key, label, name) in KEYS {
                    button type="button" aria-label=(name) data-on:click=(go("key", key)) { (label) }
                }
            }
        }
    }
}

/// The key of a chat key table's one row (`chat::view`), as keys.js
/// presses it, and its label for the tooltip (checklist K7).
fn chord(table: &[crate::ui::key_table::Binding<(), ()>]) -> (Option<String>, Option<String>) {
    super::shell::keyed(table.first().map_or("", |b| b.chord), None)
}

/// gerdr's list of an agent's models or efforts, typed to it as its own
/// `/model` or `/effort` when one is picked.
fn list(go: &dyn Fn(&str, &str) -> String, what: &str, label: &str, rows: &[(&str, &str)], now: &str) -> Markup {
    html! {
        details.menu data-list=(what) data-preserve-attr="open" {
            @let (key, tip) = chord(if what == "model" { view::MODEL_KEYS } else { view::EFFORT_KEYS });
            summary.quiet-chip aria-label=(if what == "model" { "Model" } else { "Effort" })
                data-chord=[key] title=[tip] { (label) " ▾" }
            // shortcut: kept as first drawn so the search holds; a list
            // that changes meanwhile shows on the next page load.
            div.menu-list data-ignore-morph {
                input type="search" placeholder="Search" aria-label="Search" autocomplete="off" data-on:input=(FILTER);
                @for (id, name) in rows {
                    @let at = *id == now;
                    button type="button" data-name=(format!("{id} {name}").to_lowercase()) aria-current=[at.then_some("true")]
                        data-on:click=(format!("el.closest('details').open = false; {}", go(what, id))) {
                        (name) @if at { " (current)" }
                    }
                }
            }
        }
    }
}

/// The agent's own menu, as gerdr reads it off its screen: its rows to
/// press, and keys to move in it.
fn picker(go: &dyn Fn(&str, &str) -> String, m: &Menu) -> Markup {
    let mut said = m.ask.iter().map(|(text, _)| text.as_str());
    html! {
        div.picker.ask-card {
            p { b { (said.next().filter(|t| !t.is_empty()).unwrap_or("Model")) } }
            @for more in said { p.quiet { (more) } }
            div.opts role="list" {
                @for r in &m.choices {
                    button.opt.at[r.picked] type="button" aria-current=[r.picked.then_some("true")]
                        data-on:click=(go("pick", &r.label)) {
                        b { (r.label) }
                        @if !r.detail.is_empty() { " " small.quiet { (r.detail) } }
                    }
                }
            }
            div.buttons {
                @if m.sideways {
                    button type="button" aria-label="Less effort" data-on:click=(go("key", "Left")) { "←" }
                    button type="button" aria-label="More effort" data-on:click=(go("key", "Right")) { "→" }
                }
                button type="button" data-on:click=(go("key", "esc")) { "Close" }
            }
        }
    }
}

/// The side questions (`/btw …`) asked of the agent this run: the last
/// open, the earlier folded under it. Closing it hides it; a new one
/// opens again, as its id is new.
fn sides(sides: &[WebSide]) -> Markup {
    let Some((last, earlier)) = sides.split_last() else {
        return html! {};
    };
    let one = |x: &WebSide| {
        let going = matches!(x.state, SideState::Asked | SideState::Answering);
        let answer = &x.html;
        html! {
            @if let SideState::Failed(why) = &x.state {
                p.quiet { "Side question: " (why) }
            } @else if !answer.trim().is_empty() {
                div.doc { (PreEscaped(answer)) }
            } @else if going {
                p.quiet { "answering on the side" }
            }
        }
    };
    let n = earlier.len();
    html! {
        details.side.ask-card id=(format!("side-{}", last.at)) open data-preserve-attr="open" {
            summary { b { "/btw" } " " (last.question) }
            (one(last))
            @if n > 0 {
                details {
                    summary.quiet { (n) " earlier side question" @if n > 1 { "s" } }
                    @for x in earlier.iter().rev() {
                        p { b { "/btw" } " " (x.question) }
                        (one(x))
                    }
                }
            }
        }
    }
}

/// A turn's time so far, as the desktop's chat clock says it.
fn took(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

/// The permission an agent asks for, with its answers; its questions on
/// a card to answer (see `quiz`).
fn ask(action: &str, ask: &WebAsk) -> Markup {
    let id = ask.ask.as_str();
    let go = |reply: &str| format!("@post('{action}&ask={}&{reply}')", encode(id));
    let choices = Some(&ask.choices).filter(|c| !c.is_empty());
    let answers = html! {
        div.buttons {
            @match choices {
                Some(choices) => @for c in choices {
                    button type="button" class=[(c.kind == "allow_once").then_some("go")]
                        data-on:click=(go(&format!("choice={}", c.n))) { (c.label) }
                },
                None => {
                    button type="button" data-on:click=(go("reply=deny")) { "Deny" }
                    button.go type="button" data-on:click=(go("reply=allow")) { "Allow" }
                }
            }
        }
    };
    if !ask.questions.is_empty() {
        return quiz(action, id, &ask.questions, &go("reply=pass"));
    }
    html! {
        div.ask-card {
            @if let Some(plan) = &ask.plan {
                p { b { "Plan" } }
                // Drawn by gerdr from markdown, with no raw HTML.
                div.doc { (PreEscaped(plan)) }
                (answers)
            } @else {
                p { b { (ask.tool) } " " code { (ask.gist) } }
                details { summary.quiet { "What it would run" } pre.out { (ask.input) } }
                (answers)
            }
        }
    }
}

/// The agent's questions on one card: each its options and an Other row
/// to type in. The page morphs all but it, so what is picked holds; a new
/// ask is a new card, as its id is new. The composer sends it.
fn quiz(action: &str, id: &str, questions: &[Question], pass: &str) -> Markup {
    html! {
        div.ask-card.quiz id=(format!("quiz-{}", encode(id))) data-ignore-morph data-action=(action) data-ask=(id) {
            @for (i, q) in questions.iter().enumerate() {
                @let kind = if q.multi { "checkbox" } else { "radio" };
                @let name = format!("q{i}");
                fieldset.q data-question=(q.question) {
                    legend {
                        // As the daemon always sent it: an empty header too.
                        b { (q.header) } " · "
                        (q.question)
                    }
                    @for o in &q.options {
                        label.opt {
                            input type=(kind) name=(name) value=(o.label);
                            span {
                                b { (o.label) }
                                " " small.quiet { (o.description) }
                            }
                        }
                    }
                    label.opt {
                        input type=(kind) name=(name) data-other aria-label="Other";
                        input.other type="text" placeholder="Other" aria-label="Other answer" autocomplete="off";
                    }
                }
            }
            div.buttons {
                button type="button" data-on:click=(pass) { "Answer in terminal" }
                button.go type="button" data-quiz-submit { "Submit" }
            }
            p.error role="alert" hidden {}
        }
    }
}

/// A chat's rows, as `chat_rows` gives them.
fn rows(items: &[ChatRow]) -> Markup {
    html! {
        @if items.is_empty() { p.quiet { "No messages yet." } }
        @for it in items { (row(it)) }
    }
}

fn row(it: &ChatRow) -> Markup {
    match it {
        ChatRow::User { text, .. } => html! { div.msg.you { (text) } },
        // Drawn by gerdr from markdown, with no raw HTML.
        ChatRow::Assistant { html, .. } => html! { div.msg.agent.doc { (PreEscaped(html)) } },
        ChatRow::Plan { path, html, .. } => html! {
            div.msg.plan {
                p { b { "Plan" } @if let Some(path) = path { " " code { (path) } } }
                div.doc { (PreEscaped(html)) }
            }
        },
        ChatRow::Thinking { id, text } => step(id, false, html! { span.quiet { "Thinking" } }, html! { pre.out { (text) } }),
        ChatRow::Tool { id, name, gist, out: o } => step(
            id,
            o.as_ref().is_some_and(|o| o.failed),
            html! { b { (name) } " " code { (gist) } @if o.is_none() { " " span.sdot.blink {} } },
            out(o.as_ref()),
        ),
        ChatRow::Edit { id, path, lines, cut, added, removed, failed } => step(
            id,
            *failed,
            html! { b { "Edit" } " " code { (path) } " " span.add { "+" (added) } " " span.del { "−" (removed) } },
            html! {
                pre.out.diff {
                    @for line in lines {
                        @let (mark, class) = match line.side {
                            DiffSide::Added => ("+", Some("add")),
                            DiffSide::Removed => ("-", Some("del")),
                            DiffSide::Context => (" ", None),
                        };
                        span class=[class] { (mark) (line.text) } "\n"
                    }
                    @if *cut > 0 { span.quiet { "… " (cut) " more lines" } }
                }
            },
        ),
        ChatRow::Steps { id, summary: s, items } => step(
            id,
            s.failed > 0,
            html! {
                (s.text)
                @if let Some(running) = &s.running { " " code { (running) } " " span.sdot.blink {} }
                @if s.failed > 0 { " " span.del { "· " (s.failed) " failed" } }
                @if let Some(took) = step_took(s.ms) { " · " (took) }
            },
            html! { div.steps { (rows(items)) } },
        ),
        ChatRow::Subagent { id, title, steps, out: o, items } => step(
            id,
            o.as_ref().is_some_and(|o| o.failed),
            html! { b { "Subagent" } " " (title) span.quiet { " · " (steps) " steps" } },
            html! {
                @if !items.is_empty() { div.steps { (rows(items)) } }
                (out(o.as_ref()))
            },
        ),
        ChatRow::Note { text, .. } => html! { p.note.quiet { (text) } },
    }
}

/// A step: one line, its output folded under it. Its fold stays as the
/// user left it when the page is morphed.
fn step(id: &str, failed: bool, head: Markup, body: Markup) -> Markup {
    let body = body.into_string();
    html! {
        details.step.failed[failed] data-id=(id) data-preserve-attr="open" {
            summary { (head) }
            @if body.is_empty() { p.quiet { "No output yet." } } @else { (PreEscaped(body)) }
        }
    }
}

/// A step's output, its end only when long.
fn out(out: Option<&Out>) -> Markup {
    html! {
        @if let Some(out) = out {
            pre.out.failed[out.failed] {
                @if out.cut > 0 { span.quiet { "… " (out.cut) " characters before this\n" } }
                (out.text)
            }
        }
    }
}

/// How long a steps line's tools took, once it is a second or more.
fn step_took(ms: u64) -> Option<String> {
    match ms {
        0..1000 => None,
        1000..60_000 => Some(format!("{:.1} s", ms as f64 / 1000.0)),
        _ => Some(format!("{} min {} s", ms / 60_000, ms % 60_000 / 1000)),
    }
}

/// What a button may set on an agent, as `super::agent` takes it: `menu`
/// opens the agent's own model menu, typing its `/model`.
const SETS: [&str; 8] = ["mode", "model", "effort", "compact", "auto_approve", "pick", "key", "menu"];

/// `POST /p/<project>/agent?pane=…`: with `ask`, an answer to it, and
/// with `do`, a button's setting (both answered with `#said`); else what
/// the composer sends as JSON (`text`, `compact_send`, `take_back`, or a
/// quiz's `ask` and `answers`), answered as `super::agent` answers.
pub(super) fn act(project: &str, query: &HashMap<String, String>, body: &[u8]) -> Reply {
    let arg = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let pane = arg("pane");
    if pane.is_empty() {
        return Reply::error(400, "No agent named");
    }
    // Its presses, with what the page sent: an answer to its ask, or else.
    let to = |answer: bool, args: Value| {
        let Value::Object(fields) = args else {
            return Reply::error(400, "Bad request");
        };
        match answer {
            true => super::answer_ask(project, "", pane, super::Args(fields)),
            false => super::agent(project, "", pane, super::Args(fields)),
        }
    };
    let why = |reply: Reply| Some(reply.why()).filter(|why| !why.is_empty());
    if let Some(what) = query.get("do") {
        let v = arg("v");
        let args = match what.as_str() {
            "menu" => json!({ "text": "/model" }),
            what if SETS.contains(&what) => json!({ what: v }),
            _ => return Reply::error(400, "Nothing to set"),
        };
        let why = why(to(false, args));
        let done = match (what.as_str(), v) {
            ("compact", _) => "Compacting the agent's context",
            ("auto_approve", "on") => "Auto-approve on: the agent runs every tool without asking",
            ("auto_approve", _) => "Auto-approve off: the agent asks before tools",
            _ => "",
        };
        return said(why.as_deref(), done);
    }
    let Some(ask) = query.get("ask") else {
        let Ok(sent) = serde_json::from_slice::<Value>(body) else {
            return Reply::error(400, "Bad request");
        };
        if let Some(ask) = sent["ask"].as_str() {
            let answer = json!({ "ask": ask, "reply": "allow", "answers": sent["answers"] });
            return to(true, answer);
        }
        let mut args = json!({ "text": text(&sent["text"]) });
        for flag in ["compact_send", "take_back"] {
            if sent[flag] == "1" {
                args[flag] = json!("1");
            }
        }
        return to(false, args);
    };
    let reply = match (arg("reply"), arg("choice").parse::<u64>()) {
        (_, Ok(n)) => json!({ "choice": n }),
        (r @ ("allow" | "deny" | "pass"), _) => json!(r),
        _ => return Reply::error(400, "No answer named"),
    };
    let why = why(to(true, json!({ "ask": ask, "reply": reply })));
    said(why.as_deref(), "")
}

/// `#said` patched over SSE: why something failed, or `done`.
fn said(error: Option<&str>, done: &str) -> Reply {
    let said = match error {
        Some(why) => said_html(why, "error"),
        None => said_html(done, "info"),
    };
    let mut out = Vec::new();
    // Writing to a Vec can't fail.
    let _ = patch(&mut out, &said.into_string());
    Reply::ok("text/event-stream", out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chat::{
            DiffLine,
            live::{QuestionOption, WebChoice},
        },
        features::stages::models::Offer,
        phone::shell::Tab,
    };

    fn at(project: &str, pane: &str, look: Look) -> Place {
        Place {
            project: project.into(),
            workspace: Some("w".into()),
            feature: None,
            tab: Some(Tab::Agent(pane.into())),
            look,
            client: String::new(),
            mobile: false,
        }
    }

    /// A page with a chat of no rows yet.
    fn chatting() -> AgentPage {
        AgentPage { label: "c".into(), chat: Some(Vec::new()), ..AgentPage::default() }
    }

    fn ask_of(id: &str) -> WebAsk {
        WebAsk {
            ask: id.into(),
            tool: String::new(),
            gist: String::new(),
            input: String::new(),
            questions: Vec::new(),
            plan: None,
            choices: Vec::new(),
        }
    }

    fn side(at: u64, question: &str, state: SideState, html: &str) -> WebSide {
        WebSide { question: question.into(), at, html: html.into(), state }
    }

    #[test]
    fn the_row_under_the_box_sets_modes_models_and_auto_approve() {
        let offer = |id: &str, name: &str| Offer { id: id.into(), name: name.into() };
        let page = AgentPage {
            modes: vec!["plan".into(), "auto".into()],
            mode: Some("plan".into()),
            models: vec![offer("opus", "Opus <4>"), offer("haiku", "Haiku")],
            model: Some("Opus".into()),
            model_id: Some("opus".into()),
            efforts: vec!["low", "high"],
            effort: Some("high".into()),
            compact: true,
            compact_first: true,
            context: Some("80% full".into()),
            context_over: true,
            auto_approve: Some("off".into()),
            suggestion: Some("run <tests>".into()),
            told: vec!["Typed <x>".into()],
            sides: vec![
                side(1, "old", SideState::Answered, "<p>a</p>"),
                side(2, "why <y>", SideState::Answering, ""),
            ],
            ..chatting()
        };
        let html = body(&at("p", "x", Look::default()), "x", &page).into_string();
        assert!(html.contains("aria-pressed=\"true\"") && html.contains("do=mode&amp;v=auto"), "{html}");
        assert!(!html.contains("do=mode&amp;v=plan"), "{html}");
        assert!(html.contains("Opus &lt;4&gt; (current)") && html.contains("do=model&amp;v=haiku"), "{html}");
        assert!(html.contains("do=effort&amp;v=low") && html.contains("data-list=\"effort\""), "{html}");
        assert!(html.contains("class=\"context over\"") && html.contains("do=compact&amp;v=1"), "{html}");
        assert!(html.contains("label-compact") && html.contains("data-compact-first"), "{html}");
        assert!(html.contains("do=auto_approve&amp;v=on") && html.contains("Auto-approve off"), "{html}");
        assert!(html.contains("data-text=\"run &lt;tests&gt;\"") && html.contains("Typed &lt;x&gt;"), "{html}");
        assert!(html.contains("id=\"side-2\"") && html.contains("why &lt;y&gt;") && html.contains("1 earlier side question<"), "{html}");
        assert!(html.contains("answering on the side") && html.contains("do=key&amp;v=esc"), "{html}");
        // The chat's keys, as gerdr's chat has them: in tooltips, for keys.js.
        for tip in ["title=\"Alt+Shift+C\"", "title=\"Alt+Shift+A\"", "title=\"Alt+Shift+E\"", "title=\"Alt+Shift+Y\"", "Attach files (Ctrl+O)"] {
            assert!(html.contains(tip), "{tip} {html}");
        }
        assert_eq!(html.matches("data-chord=").count(), 5, "{html}");
        let held = AgentPage { compact: true, held: true, ..chatting() };
        let html = body(&at("p", "x", Look::default()), "x", &held).into_string();
        assert!(html.contains("Sends after compacting") && html.contains("label-held"), "{html}");
        assert!(html.contains("data-held") && !html.contains("do=compact"), "{html}");
    }

    #[test]
    fn its_screen_shows_on_asking_and_reads_deeper() {
        let page = AgentPage {
            chat: Some(vec![ChatRow::User { id: "u".into(), text: "hi".into() }]),
            text: "screen <s>".into(),
            more: true,
            ..chatting()
        };
        let html = body(&at("p", "x", Look { screen: true, depth: 0, ..Look::default() }), "x", &page).into_string();
        assert!(html.contains("screen &lt;s&gt;") && !html.contains(">hi<"), "{html}");
        assert!(html.contains("href=\"/p/p/w/agent/x\"") && html.contains("Show chat"), "{html}");
        assert!(html.contains("href=\"/p/p/w/agent/x?view=screen&amp;depth=1\""), "{html}");
        let html = body(&at("p", "x", Look { screen: true, depth: 2, ..Look::default() }), "x", &page).into_string();
        assert!(!html.contains("Show earlier output"), "{html}");
        let query = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(Look::of(&query(&[("view", "screen"), ("depth", "9")])), Look { screen: true, depth: 2, ..Look::default() });
        assert_eq!(Look::of(&query(&[])).query(), "");
    }

    #[test]
    fn questions_come_on_a_card_to_answer() {
        let option = |label: &str, about: &str| QuestionOption { label: label.into(), description: about.into() };
        let questions = vec![
            Question { question: "Which <one>?".into(), header: "Pick".into(), options: vec![option("A", "first")], multi: false },
            Question { question: "More?".into(), header: String::new(), options: vec![option("B", "")], multi: true },
        ];
        let page = AgentPage { ask: Some(WebAsk { questions, ..ask_of("q 1") }), ..chatting() };
        let html = body(&at("p", "x", Look::default()), "x", &page).into_string();
        assert!(html.contains("id=\"quiz-q%201\"") && html.contains("data-ignore-morph data-action"), "{html}");
        assert!(html.contains("data-question=\"Which &lt;one&gt;?\"") && html.contains("type=\"radio\" name=\"q0\" value=\"A\""), "{html}");
        assert!(html.contains("type=\"checkbox\" name=\"q1\"") && html.contains("data-quiz-submit"), "{html}");
        assert!(html.contains("reply=pass"), "{html}");
    }

    #[test]
    fn an_agent_tab_draws_its_chat_its_ask_and_a_composer() {
        let page = AgentPage {
            label: "<claude>".into(),
            title: Some("fix it".into()),
            working: Some(75),
            chat: Some(vec![
                ChatRow::User { id: "u".into(), text: "do <it>".into() },
                ChatRow::Assistant { id: "a".into(), html: "<p>done</p>".into() },
                ChatRow::Tool {
                    id: "t1".into(),
                    name: "Bash".into(),
                    gist: "ls <x>".into(),
                    out: Some(Out { text: "a".into(), cut: 0, failed: true }),
                },
                ChatRow::Edit {
                    id: "e1".into(),
                    path: "a.rs".into(),
                    lines: vec![DiffLine { side: DiffSide::Added, text: "new <line>".into() }],
                    cut: 0,
                    added: 1,
                    removed: 0,
                    failed: false,
                },
            ]),
            ask: Some(WebAsk { tool: "Bash".into(), gist: "rm x".into(), input: "rm x".into(), ..ask_of("a 1") }),
            ..AgentPage::default()
        };
        let html = body(&at("my app", "w:1", Look::default()), "w:1", &page).into_string();
        assert!(html.contains("&lt;claude&gt;") && html.contains(" · fix it"), "{html}");
        assert!(html.contains("do &lt;it&gt;") && html.contains("<p>done</p>"), "{html}");
        assert!(html.contains("ls &lt;x&gt;") && html.contains("class=\"step failed\""), "{html}");
        assert!(html.contains("data-preserve-attr=\"open\""), "{html}");
        assert!(html.contains("new &lt;line&gt;"), "{html}");
        assert!(html.contains("working · 1m 15s"), "{html}");
        // Its head says how long it works, for shell.js to count on.
        assert!(html.contains(r#"<span id="work" data-secs="75" title="Working for">"#) && html.contains(r#"<span class="clock">1m 15s</span>"#), "{html}");
        assert!(html.contains("@post('/p/my%20app/agent?pane=w%3A1&amp;ask=a%201&amp;reply=allow')"), "{html}");
        assert!(html.contains("<gerdr-composer data-ignore-morph"), "{html}");
        assert!(html.contains("data-draft=\"gerdr.draft.my%20app/w%3A1\""), "{html}");
    }

    #[test]
    fn an_agent_with_no_chat_shows_its_screen_and_named_choices() {
        let choice = WebChoice { n: 2, label: "Yes <once>".into(), kind: "allow_once".into() };
        let page = AgentPage {
            label: "codex".into(),
            text: "\x1b[32mok\x1b[0m\n".into(),
            ask: Some(WebAsk { choices: vec![choice], ..ask_of("a") }),
            ..AgentPage::default()
        };
        let html = body(&at("p", "x", Look::default()), "x", &page).into_string();
        assert!(html.contains("<div class=\"console\"><pre>") && html.contains(">ok</span>"), "{html}");
        assert!(html.contains("Yes &lt;once&gt;") && html.contains("choice=2"), "{html}");
        assert!(!html.contains("working"), "{html}");
        let question = Question { question: String::new(), header: String::new(), options: Vec::new(), multi: false };
        let questions = AgentPage { ask: Some(WebAsk { questions: vec![question], ..ask_of("q") }), ..chatting() };
        let html = body(&at("p", "x", Look::default()), "x", &questions).into_string();
        assert!(html.contains("No messages yet.") && html.contains("reply=pass"), "{html}");
        assert!(html.contains("Show screen"), "{html}");
    }

    #[test]
    fn an_answer_names_its_agent_and_its_reply() {
        let query = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(act("p", &query(&[]), b"").status, 400);
        assert_eq!(act("p", &query(&[("pane", "x"), ("ask", "a")]), b"").status, 400);
        assert_eq!(act("p", &query(&[("pane", "x")]), b"not json").status, 400);
        assert_eq!(act("p", &query(&[("pane", "x"), ("do", "rm")]), b"").status, 400);
        assert_eq!(took(5), "5s");
        assert_eq!(step_took(1500).as_deref(), Some("1.5 s"));
    }
}
