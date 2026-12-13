//! An agent tab of the wide shell: an agent's chat as gerdr's chat view
//! draws it (its screen when it has no chat), the permission it asks for,
//! and `<gerdr-composer>` to write to it (ADR 0027). The page is read as
//! the agent page reads it, `/api/pane`; what is sent goes the same ways.

use std::collections::HashMap;

use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::{
    Reply, encode,
    shell::{Place, patch, said_html, text},
    shell_console::output_html,
};

/// How many lines of its screen an agent tab reads, as the agent page did
/// first.
const SCREEN_LINES: &str = "400";

/// The agent tab of `place`, for `pane`.
pub(super) fn tab(place: &Place, pane: &str) -> Markup {
    let reply = super::pane(&place.project, "", pane, SCREEN_LINES);
    let page: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    if reply.status != 200 {
        let why = page["error"].as_str().unwrap_or("Couldn't read the agent");
        return html! { p.error { (why) } };
    }
    body(&place.project, pane, &page)
}

/// The tab, from what `/api/pane` said of `pane`.
fn body(project: &str, pane: &str, page: &Value) -> Markup {
    let action = format!("/p/{}/agent?pane={}", encode(project), encode(pane));
    html! {
        div.agent-head {
            b { (text(&page["label"])) }
            @if let Some(title) = page["title"].as_str() { span.quiet { " · " (title) } }
        }
        // Reversed, it stays scrolled to the newest row: one child.
        div.agent-out {
            div {
                @match page["chat"].as_array() {
                    Some(items) => div.chat { (rows(items)) },
                    None => div.console { pre { (output_html(text(&page["text"]))) } },
                }
                @if let Some(secs) = page["working"].as_u64() {
                    p.work-row.quiet { span.sdot.blink {} " working · " (took(secs)) }
                }
            }
        }
        @if !page["ask"].is_null() { (ask(&action, &page["ask"])) }
        // The page morphs all but this: what is being typed stays.
        gerdr-composer data-ignore-morph data-action=(action) data-draft=(format!("gerdr.draft.{}/{}", encode(project), encode(pane))) {
            form.say {
                textarea rows="2" aria-label="Reply to the agent" placeholder="Reply to the agent" {}
                button.go type="submit" { "Send" }
            }
            p.error role="alert" hidden {}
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

/// The permission an agent asks for, with its answers; its questions are
/// answered in gerdr's window or its terminal.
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
    html! {
        div.ask-card {
            @if ask["questions"].as_array().is_some_and(|q| !q.is_empty()) {
                p { b { "Questions" } " · answer them in gerdr's window, or:" }
                div.buttons { button type="button" data-on:click=(go("reply=pass")) { "Answer in terminal" } }
            } @else if let Some(plan) = ask["plan"].as_str() {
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

/// `POST /p/<project>/agent?pane=…`: with `ask`, an answer to it (from a
/// button of the page, answered with `#said`); else the composer's line,
/// `{"text": …}`, answered as `/api/agent` answers.
pub(super) fn act(project: &str, query: &HashMap<String, String>, body: &[u8]) -> Reply {
    let arg = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let pane = arg("pane");
    if pane.is_empty() {
        return Reply::error(400, "No agent named");
    }
    let Some(ask) = query.get("ask") else {
        let Ok(said) = serde_json::from_slice::<Value>(body) else {
            return Reply::error(400, "Bad request");
        };
        let line = json!({ "p": project, "s": "", "pane": pane, "text": text(&said["text"]) });
        return super::act("/api/agent", line.to_string().as_bytes(), "", "");
    };
    let reply = match (arg("reply"), arg("choice").parse::<u64>()) {
        (_, Ok(n)) => json!({ "choice": n }),
        (r @ ("allow" | "deny" | "pass"), _) => json!(r),
        _ => return Reply::error(400, "No answer named"),
    };
    let answer = json!({ "p": project, "s": "", "pane": pane, "ask": ask, "reply": reply });
    let went = super::act("/api/answer", answer.to_string().as_bytes(), "", "");
    let went: Value = serde_json::from_slice(&went.body).unwrap_or_default();
    let said = match went["error"].as_str() {
        Some(why) => said_html(why, "error"),
        None => said_html("", "info"),
    };
    let mut out = Vec::new();
    // Writing to a Vec can't fail.
    let _ = patch(&mut out, &said.into_string());
    Reply::ok("text/event-stream", out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let html = body("my app", "w:1", &page).into_string();
        assert!(html.contains("&lt;claude&gt;") && html.contains(" · fix it"), "{html}");
        assert!(html.contains("do &lt;it&gt;") && html.contains("<p>done</p>"), "{html}");
        assert!(html.contains("ls &lt;x&gt;") && html.contains("class=\"step failed\""), "{html}");
        assert!(html.contains("data-preserve-attr=\"open\""), "{html}");
        assert!(html.contains("new &lt;line&gt;"), "{html}");
        assert!(html.contains("working · 1m 15s"), "{html}");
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
        let html = body("p", "x", &page).into_string();
        assert!(html.contains("<div class=\"console\"><pre>") && html.contains(">ok</span>"), "{html}");
        assert!(html.contains("Yes &lt;once&gt;") && html.contains("choice=2"), "{html}");
        assert!(!html.contains("working"), "{html}");
        let questions = json!({ "label": "c", "chat": [], "ask": { "ask": "q", "questions": [{}] } });
        let html = body("p", "x", &questions).into_string();
        assert!(html.contains("No messages yet.") && html.contains("reply=pass"), "{html}");
    }

    #[test]
    fn an_answer_names_its_agent_and_its_reply() {
        let query = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(act("p", &query(&[]), b"").status, 400);
        assert_eq!(act("p", &query(&[("pane", "x"), ("ask", "a")]), b"").status, 400);
        assert_eq!(act("p", &query(&[("pane", "x")]), b"not json").status, 400);
        assert_eq!(took(5), "5s");
        assert_eq!(step_took(1500).as_deref(), Some("1.5 s"));
    }
}
