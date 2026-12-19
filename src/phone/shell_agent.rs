//! An agent tab of the wide shell: an agent's chat as gerdr's chat view
//! draws it (its screen when it has no chat), the permission it asks for,
//! and `<gerdr-composer>` to write to it (ADR 0027). The page is read as
//! the agent page reads it, `/api/pane`; what is sent goes the same ways.

use std::collections::HashMap;

use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use crate::chat::view;
use super::{
    Reply, encode,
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
    let reply = super::pane(&place.project, "", pane, DEPTHS[place.look.depth]);
    let page: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    if reply.status != 200 {
        let why = page["error"].as_str().unwrap_or("Couldn't read the agent");
        return html! { p.error { (why) } };
    }
    body(place, pane, &page)
}

/// The tab, from what `/api/pane` said of `pane`.
fn body(place: &Place, pane: &str, page: &Value) -> Markup {
    let project = place.project.as_str();
    let action = format!("/p/{}/agent?pane={}", encode(project), encode(pane));
    let go = |what: &str, v: &str| format!("@post('{action}&do={}&v={}')", encode(what), encode(v));
    let has_chat = page["chat"].is_array();
    let as_chat = has_chat && !place.look.screen;
    let here = place.path();
    let look = |look: Look| format!("{here}{}", look.query());
    let deeper = (!as_chat && page["more"] == true && place.look.depth + 1 < DEPTHS.len())
        .then(|| look(Look { depth: place.look.depth + 1, ..place.look.clone() }));
    let held = page["held"] == true;
    html! {
        div.agent-head {
            b { (text(&page["label"])) }
            @if let Some(title) = page["title"].as_str() { span.quiet { " · " (title) } }
            // How long it works, a second at a time between beats (shell.js).
            @if let Some(secs) = page["working"].as_u64() {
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
                @match page["chat"].as_array().filter(|_| as_chat) {
                    Some(items) => div.chat { (rows(items)) },
                    None => div.console { pre { (output_html(text(&page["text"]))) } },
                }
                @if let Some(secs) = page["working"].as_u64() {
                    p.work-row.quiet data-secs=(secs) { span.sdot.blink {} " working · " (took(secs)) }
                }
            }
        }
        (sides(&page["sides"]))
        @if !page["ask"].is_null() { (ask(&action, &page["ask"])) }
        @if !page["picker"].is_null() { (picker(&go, &page["picker"])) }
        @for told in page["told"].as_array().into_iter().flatten() { p.error role="alert" { (text(told)) } }
        @if let Some(back) = page["given_back"].as_str().filter(|b| !b.is_empty()) {
            gerdr-give-back data-text=(back) {
                p.error role="alert" { "Couldn't send the reply after the compact; it is back in the box" }
            }
        }
        @if let Some(next) = page["suggestion"].as_str().filter(|s| !s.is_empty()) {
            button.suggest type="button" data-text=(next) { span.quiet { "Suggested: " } (next) }
        }
        // What Send does now, read by the composer when it sends.
        span #agent-state hidden data-compact-first=[(page["compact_first"] == true).then_some("")]
            data-held=[held.then_some("")] data-compact=[(page["compact"] == true).then_some("")] {}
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
fn controls(go: &dyn Fn(&str, &str) -> String, page: &Value, held: bool) -> Markup {
    let modes = page["modes"].as_array().map_or(&[][..], Vec::as_slice);
    let models: Vec<(&str, &str)> = (page["models"].as_array().into_iter().flatten())
        .map(|m| (text(&m["id"]), m["name"].as_str().unwrap_or_else(|| text(&m["id"]))))
        .collect();
    let efforts: Vec<(&str, &str)> =
        (page["efforts"].as_array().into_iter().flatten()).map(|e| (text(e), text(e))).collect();
    let compact = page["compact"] == true && !held;
    let (compact_key, compact_tip) = chord(view::COMPACT_KEYS);
    let (model_key, model_tip) = chord(view::MODEL_KEYS);
    let (auto_key, auto_tip) = chord(view::AUTO_KEYS);
    let auto = page["auto_approve"].as_str();
    html! {
        div.modes-row {
            @if !modes.is_empty() {
                div.modes role="group" aria-label="Agent mode" {
                    @for m in modes {
                        @let at = m == &page["mode"];
                        button type="button" aria-pressed=(at) data-on:click=[(!at).then(|| go("mode", text(m)))] { (text(m)) }
                    }
                }
            }
            @if held {
                span.context { "Sends after compacting" }
            } @else if let Some(context) = page["context"].as_str() {
                span.context.over[page["context_over"] == true] { (context) }
            }
            @if compact {
                button.quiet-chip type="button" data-chord=[compact_key] title=[compact_tip]
                    data-on:click=(go("compact", "1")) { "Compact" }
            }
            @if !models.is_empty() {
                (list(go, "model", page["model"].as_str().unwrap_or("Model"), &models, text(&page["model_id"])))
            } @else if page["menu"] == true {
                button.quiet-chip type="button" data-chord=[model_key] title=[model_tip]
                    data-on:click=(go("menu", "1")) { (page["model"].as_str().unwrap_or("Model")) " ▾" }
            }
            @if !efforts.is_empty() {
                (list(go, "effort", page["effort"].as_str().unwrap_or("Effort"), &efforts, text(&page["effort"])))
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
fn picker(go: &dyn Fn(&str, &str) -> String, m: &Value) -> Markup {
    let mut said = (m["ask"].as_array().into_iter().flatten()).map(text);
    html! {
        div.picker.ask-card {
            p { b { (said.next().filter(|t| !t.is_empty()).unwrap_or("Model")) } }
            @for more in said { p.quiet { (more) } }
            div.opts role="list" {
                @for r in m["rows"].as_array().into_iter().flatten() {
                    button.opt.at[r["at"] == true] type="button" aria-current=[(r["at"] == true).then_some("true")]
                        data-on:click=(go("pick", text(&r["label"]))) {
                        b { (text(&r["label"])) }
                        @if let Some(detail) = r["detail"].as_str().filter(|d| !d.is_empty()) { " " small.quiet { (detail) } }
                    }
                }
            }
            div.buttons {
                @if m["sideways"] == true {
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
fn sides(sides: &Value) -> Markup {
    let Some((last, earlier)) = sides.as_array().and_then(|s| s.split_last()) else {
        return html! {};
    };
    let one = |x: &Value| {
        let going = matches!(text(&x["state"]), "asked" | "answering");
        let answer = text(&x["html"]);
        html! {
            @if x["state"] == "failed" {
                p.quiet { "Side question: " (text(&x["why"])) }
            } @else if !answer.trim().is_empty() {
                div.doc { (PreEscaped(answer)) }
            } @else if going {
                p.quiet { "answering on the side" }
            }
        }
    };
    let n = earlier.len();
    html! {
        details.side.ask-card id=(format!("side-{}", last["at"])) open data-preserve-attr="open" {
            summary { b { "/btw" } " " (text(&last["question"])) }
            (one(last))
            @if n > 0 {
                details {
                    summary.quiet { (n) " earlier side question" @if n > 1 { "s" } }
                    @for x in earlier.iter().rev() {
                        p { b { "/btw" } " " (text(&x["question"])) }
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
fn ask(action: &str, ask: &Value) -> Markup {
    let id = text(&ask["ask"]);
    let go = |reply: &str| format!("@post('{action}&ask={}&{reply}')", encode(id));
    let choices = ask["choices"].as_array().filter(|c| !c.is_empty());
    let answers = html! {
        div.buttons {
            @match choices {
                Some(choices) => @for c in choices {
                    @let n = c["n"].as_u64().unwrap_or_default();
                    button type="button" class=[(c["kind"] == "allow_once").then_some("go")]
                        data-on:click=(go(&format!("choice={n}"))) { (text(&c["label"])) }
                },
                None => {
                    button type="button" data-on:click=(go("reply=deny")) { "Deny" }
                    button.go type="button" data-on:click=(go("reply=allow")) { "Allow" }
                }
            }
        }
    };
    if let Some(questions) = ask["questions"].as_array().filter(|q| !q.is_empty()) {
        return quiz(action, id, questions, &go("reply=pass"));
    }
    html! {
        div.ask-card {
            @if let Some(plan) = ask["plan"].as_str() {
                p { b { "Plan" } }
                // Drawn by gerdr from markdown, with no raw HTML.
                div.doc { (PreEscaped(plan)) }
                (answers)
            } @else {
                p { b { (text(&ask["tool"])) } " " code { (text(&ask["gist"])) } }
                details { summary.quiet { "What it would run" } pre.out { (text(&ask["input"])) } }
                (answers)
            }
        }
    }
}

/// The agent's questions on one card: each its options and an Other row
/// to type in. The page morphs all but it, so what is picked holds; a new
/// ask is a new card, as its id is new. The composer sends it.
fn quiz(action: &str, id: &str, questions: &[Value], pass: &str) -> Markup {
    html! {
        div.ask-card.quiz id=(format!("quiz-{}", encode(id))) data-ignore-morph data-action=(action) data-ask=(id) {
            @for (i, q) in questions.iter().enumerate() {
                @let kind = if q["multi"] == true { "checkbox" } else { "radio" };
                @let name = format!("q{i}");
                fieldset.q data-question=(text(&q["question"])) {
                    legend {
                        @if let Some(header) = q["header"].as_str() { b { (header) } " · " }
                        (text(&q["question"]))
                    }
                    @for o in q["options"].as_array().into_iter().flatten() {
                        label.opt {
                            input type=(kind) name=(name) value=(text(&o["label"]));
                            span {
                                b { (text(&o["label"])) }
                                @if let Some(about) = o["description"].as_str() { " " small.quiet { (about) } }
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

/// A chat's rows, as `chat_json` gives them.
fn rows(items: &[Value]) -> Markup {
    html! {
        @if items.is_empty() { p.quiet { "No messages yet." } }
        @for it in items { (row(it)) }
    }
}

fn row(it: &Value) -> Markup {
    let n = |key: &str| it[key].as_u64().unwrap_or_default();
    match text(&it["kind"]) {
        "user" => html! { div.msg.you { (text(&it["text"])) } },
        // Drawn by gerdr from markdown, with no raw HTML.
        "assistant" => html! { div.msg.agent.doc { (PreEscaped(text(&it["html"]))) } },
        "plan" => html! {
            div.msg.plan {
                p { b { "Plan" } @if let Some(path) = it["path"].as_str() { " " code { (path) } } }
                div.doc { (PreEscaped(text(&it["html"]))) }
            }
        },
        "thinking" => step(it, html! { span.quiet { "Thinking" } }, html! { pre.out { (text(&it["text"])) } }),
        "tool" => step(
            it,
            html! { b { (text(&it["name"])) } " " code { (text(&it["gist"])) } @if it["out"].is_null() { " " span.sdot.blink {} } },
            out(&it["out"]),
        ),
        "edit" => step(
            it,
            html! { b { "Edit" } " " code { (text(&it["path"])) } " " span.add { "+" (n("added")) } " " span.del { "−" (n("removed")) } },
            html! {
                pre.out.diff {
                    @for line in it["lines"].as_array().into_iter().flatten() {
                        @let (mark, words) = (text(&line[0]), text(&line[1]));
                        span class=[match mark { "+" => Some("add"), "-" => Some("del"), _ => None }] { (mark) (words) } "\n"
                    }
                    @if n("cut") > 0 { span.quiet { "… " (n("cut")) " more lines" } }
                }
            },
        ),
        "steps" => step(
            it,
            html! {
                (text(&it["text"]))
                @if let Some(running) = it["running"].as_str() { " " code { (running) } " " span.sdot.blink {} }
                @if n("failed") > 0 { " " span.del { "· " (n("failed")) " failed" } }
                @if let Some(took) = step_took(n("ms")) { " · " (took) }
            },
            html! { div.steps { (rows(it["items"].as_array().map_or(&[][..], Vec::as_slice))) } },
        ),
        "subagent" => step(
            it,
            html! { b { "Subagent" } " " (text(&it["title"])) span.quiet { " · " (n("steps")) " steps" } },
            html! {
                @if let Some(items) = it["items"].as_array().filter(|i| !i.is_empty()) { div.steps { (rows(items)) } }
                (out(&it["out"]))
            },
        ),
        _ => html! { p.note.quiet { (text(&it["text"])) } },
    }
}

/// A step: one line, its output folded under it. Its fold stays as the
/// user left it when the page is morphed.
fn step(it: &Value, head: Markup, body: Markup) -> Markup {
    let failed = it["out"]["failed"] == true || it["failed"].as_u64().is_some_and(|n| n > 0) || it["failed"] == true;
    let body = body.into_string();
    html! {
        details.step.failed[failed] data-id=(text(&it["id"])) data-preserve-attr="open" {
            summary { (head) }
            @if body.is_empty() { p.quiet { "No output yet." } } @else { (PreEscaped(body)) }
        }
    }
}

/// A step's output, its end only when long.
fn out(out: &Value) -> Markup {
    html! {
        @if !out.is_null() {
            pre.out.failed[out["failed"] == true] {
                @if let Some(cut) = out["cut"].as_u64().filter(|&c| c > 0) { span.quiet { "… " (cut) " characters before this\n" } }
                (text(&out["text"]))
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

/// What a button may set on an agent, as `/api/agent` takes it: `menu`
/// opens the agent's own model menu, typing its `/model`.
const SETS: [&str; 8] = ["mode", "model", "effort", "compact", "auto_approve", "pick", "key", "menu"];

/// `POST /p/<project>/agent?pane=…`: with `ask`, an answer to it, and
/// with `do`, a button's setting (both answered with `#said`); else what
/// the composer sends as JSON (`text`, `compact_send`, `take_back`, or a
/// quiz's `ask` and `answers`), answered as `/api/agent` answers.
pub(super) fn act(project: &str, query: &HashMap<String, String>, body: &[u8]) -> Reply {
    let arg = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let pane = arg("pane");
    if pane.is_empty() {
        return Reply::error(400, "No agent named");
    }
    let to = |target: &str, mut args: Value| {
        args["p"] = json!(project);
        args["s"] = json!("");
        args["pane"] = json!(pane);
        super::act(target, args.to_string().as_bytes(), "", "")
    };
    if let Some(what) = query.get("do") {
        let v = arg("v");
        let args = match what.as_str() {
            "menu" => json!({ "text": "/model" }),
            what if SETS.contains(&what) => json!({ what: v }),
            _ => return Reply::error(400, "Nothing to set"),
        };
        let went: Value = serde_json::from_slice(&to("/api/agent", args).body).unwrap_or_default();
        let done = match (what.as_str(), v) {
            ("compact", _) => "Compacting the agent's context",
            ("auto_approve", "on") => "Auto-approve on: the agent runs every tool without asking",
            ("auto_approve", _) => "Auto-approve off: the agent asks before tools",
            _ => "",
        };
        return said(went["error"].as_str(), done);
    }
    let Some(ask) = query.get("ask") else {
        let Ok(sent) = serde_json::from_slice::<Value>(body) else {
            return Reply::error(400, "Bad request");
        };
        if let Some(ask) = sent["ask"].as_str() {
            let answer = json!({ "ask": ask, "reply": "allow", "answers": sent["answers"] });
            return to("/api/answer", answer);
        }
        let mut args = json!({ "text": text(&sent["text"]) });
        for flag in ["compact_send", "take_back"] {
            if sent[flag] == "1" {
                args[flag] = json!("1");
            }
        }
        return to("/api/agent", args);
    };
    let reply = match (arg("reply"), arg("choice").parse::<u64>()) {
        (_, Ok(n)) => json!({ "choice": n }),
        (r @ ("allow" | "deny" | "pass"), _) => json!(r),
        _ => return Reply::error(400, "No answer named"),
    };
    let went = to("/api/answer", json!({ "ask": ask, "reply": reply }));
    let went: Value = serde_json::from_slice(&went.body).unwrap_or_default();
    said(went["error"].as_str(), "")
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
    use crate::phone::shell::Tab;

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

    #[test]
    fn the_row_under_the_box_sets_modes_models_and_auto_approve() {
        let page = json!({
            "label": "c", "chat": [], "modes": ["plan", "auto"], "mode": "plan",
            "models": [{ "id": "opus", "name": "Opus <4>" }, { "id": "haiku", "name": "Haiku" }],
            "model": "Opus", "model_id": "opus", "efforts": ["low", "high"], "effort": "high",
            "compact": true, "compact_first": true, "context": "80% full", "context_over": true,
            "auto_approve": "off", "suggestion": "run <tests>", "told": ["Typed <x>"],
            "sides": [{ "at": 1, "question": "old", "state": "done", "html": "<p>a</p>" },
                      { "at": 2, "question": "why <y>", "state": "answering", "html": "" }],
        });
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
        let held = json!({ "label": "c", "chat": [], "compact": true, "held": true });
        let html = body(&at("p", "x", Look::default()), "x", &held).into_string();
        assert!(html.contains("Sends after compacting") && html.contains("label-held"), "{html}");
        assert!(html.contains("data-held") && !html.contains("do=compact"), "{html}");
    }

    #[test]
    fn its_screen_shows_on_asking_and_reads_deeper() {
        let page = json!({ "label": "c", "chat": [{ "kind": "user", "text": "hi" }], "text": "screen <s>", "more": true });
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
        let page = json!({ "label": "c", "chat": [], "ask": { "ask": "q 1", "questions": [
            { "header": "Pick", "question": "Which <one>?", "options": [{ "label": "A", "description": "first" }] },
            { "question": "More?", "multi": true, "options": [{ "label": "B" }] },
        ] } });
        let html = body(&at("p", "x", Look::default()), "x", &page).into_string();
        assert!(html.contains("id=\"quiz-q%201\"") && html.contains("data-ignore-morph data-action"), "{html}");
        assert!(html.contains("data-question=\"Which &lt;one&gt;?\"") && html.contains("type=\"radio\" name=\"q0\" value=\"A\""), "{html}");
        assert!(html.contains("type=\"checkbox\" name=\"q1\"") && html.contains("data-quiz-submit"), "{html}");
        assert!(html.contains("reply=pass"), "{html}");
    }

    #[test]
    fn an_agent_tab_draws_its_chat_its_ask_and_a_composer() {
        let page = json!({
            "label": "<claude>", "title": "fix it", "working": 75,
            "chat": [
                { "kind": "user", "text": "do <it>" },
                { "kind": "assistant", "html": "<p>done</p>" },
                { "kind": "tool", "id": "t1", "name": "Bash", "gist": "ls <x>", "out": { "text": "a", "failed": true } },
                { "kind": "edit", "id": "e1", "path": "a.rs", "added": 1, "removed": 0, "lines": [["+", "new <line>"]] },
            ],
            "ask": { "ask": "a 1", "tool": "Bash", "gist": "rm x", "input": "rm x" },
        });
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
        let page = json!({
            "label": "codex", "text": "\x1b[32mok\x1b[0m\n",
            "ask": { "ask": "a", "choices": [{ "n": 2, "kind": "allow_once", "label": "Yes <once>" }] },
        });
        let html = body(&at("p", "x", Look::default()), "x", &page).into_string();
        assert!(html.contains("<div class=\"console\"><pre>") && html.contains(">ok</span>"), "{html}");
        assert!(html.contains("Yes &lt;once&gt;") && html.contains("choice=2"), "{html}");
        assert!(!html.contains("working"), "{html}");
        let questions = json!({ "label": "c", "chat": [], "ask": { "ask": "q", "questions": [{}] } });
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
