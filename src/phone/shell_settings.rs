//! A project's Settings tab (ADR 0027): the project's name, folder and how it
//! runs, its Rename and Forget, the repositories its shared file lists that
//! aren't cloned yet, and its settings on the desktop panel's pages. The
//! old settings page's JSON is drawn here; settings.js asks what a press
//! asks and posts it to `/p/<project>/settings?do=…`.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::shell::{Look, Place, Tab, text};
use super::parse_query;

/// The body of the Settings tab at `place`, on page `place.look.page`.
pub(super) fn tab(place: &Place) -> Markup {
    let id = &place.project;
    let read = |reply: super::Reply| -> Result<Value, String> {
        let v: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        match reply.status {
            200 => Ok(v),
            _ => Err(text(&v["error"]).to_owned()),
        }
    };
    let project = read(super::manage::page(id));
    let settings = read(super::settings::page(id));
    let to = |path: &[Value]| {
        let page: Vec<&str> = path.iter().map(|p| p.as_str().unwrap_or_default()).collect();
        let mut p = place.with(Some(Tab::Settings));
        p.look = Look { page: Some(page.join("/")), ..Look::default() };
        format!("{}{}", p.path(), p.look.query())
    };
    html! {
        div.settings data-project=(id) {
            @match &project {
                Ok(p) => (head(p)),
                Err(why) => p.error { "Couldn't read the project: " (why) },
            }
            @match &settings {
                Ok(d) => (pages(d, place.look.page.as_deref().unwrap_or_default(), &to)),
                Err(why) => p.error { "Couldn't read its settings: " (why) },
            }
        }
    }
}

/// The project's folder, how it stands, its Rename and Forget, and what of
/// it isn't cloned yet.
fn head(p: &Value) -> Markup {
    let state = [
        Some(if p["running"] == true { "Running" } else { "Stopped" }),
        (p["window"] == true).then_some("open in a gerdr window"),
    ];
    let state: Vec<&str> = state.into_iter().flatten().collect();
    html! {
        div.project-head {
            div {
                @if let Some(folder) = p["folder"].as_str() { p.quiet.small { (folder) } }
                p.pstatus { (state.join(" · ")) }
            }
            div.buttons {
                button type="button" data-project="rename" data-name=(text(&p["name"])) { "Rename…" }
                button.danger type="button" data-project="forget" { "Forget…" }
            }
        }
        @if let Some(why) = p["error"].as_str() { p.error.small { (why) } }
        (missing(&p["missing"]))
    }
}

/// A team project's repositories not cloned yet, and how the scripts that
/// cloned and set up the last ones went.
fn missing(m: &Value) -> Markup {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let (cloning, repos) = (list(&m["cloning"]), list(&m["repos"]));
    let running = cloning.iter().any(|c| c["state"] == "running");
    let state = |c: &Value| match text(&c["state"]) {
        "running" => "Cloning…".to_owned(),
        "done" => "Cloned and set up".to_owned(),
        "stopped" => "Stopped".to_owned(),
        "timed_out" => "Stopped after 30 minutes".to_owned(),
        _ => match c["code"].as_i64() {
            Some(code) => format!("Failed with exit code {code}"),
            None => "Ended before it finished".to_owned(),
        },
    };
    html! {
        @if let Some(why) = m["error"].as_str() {
            p.error.small { "Couldn't read its shared file: " (why) }
        }
        @if !cloning.is_empty() {
            h2 { "Cloning " span.count { (cloning.len()) } }
            @for c in &cloning {
                details.repo-file data-preserve-attr="open" {
                    summary.row {
                        span.path { (text(&c["folder"])) }
                        span.small.t-error[c["state"] == "failed"] { (state(c)) }
                    }
                    div.term-box.short { pre.term { (text(&c["log"])) } }
                }
            }
            div.buttons {
                @if running { button type="button" data-missing="stop" { "Stop…" } }
                @else { button type="button" data-missing="dismiss" { "Dismiss" } }
            }
        }
        @if !repos.is_empty() {
            h2 { "Missing repositories " span.count { (repos.len()) } }
            p.quiet.small { "The project's shared file lists these, but they aren't in its folder yet." }
            div.group {
                @for r in &repos {
                    @let setup: Vec<&str> = (r["setup"].as_array().into_iter().flatten())
                        .filter_map(Value::as_str).collect();
                    div.row {
                        span.two {
                            span { b { (text(&r["folder"])) } }
                            span.quiet.small {
                                (text(&r["url"]))
                                @if !setup.is_empty() { " · then " (setup.join("; ")) }
                            }
                        }
                    }
                }
            }
            @if !running {
                div.buttons { button.primary type="button" data-missing="clone" { "Clone and set up…" } }
            }
        }
    }
}

/// The settings' pages: their list, and page `page` (a path, `sandbox` or
/// `repositories/api`) with its rows. A page that went shows its section;
/// none, the first. What was read goes with them for settings.js.
fn pages(d: &Value, page: &str, to: &dyn Fn(&[Value]) -> String) -> Markup {
    let all = d["pages"].as_array().cloned().unwrap_or_default();
    let path = |x: &Value| -> Vec<Value> { x["path"].as_array().cloned().unwrap_or_default() };
    let joined = |x: &Value| -> String {
        let parts: Vec<&str> = (x["path"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
        parts.join("/")
    };
    // A section named before dashes, as old links have it: "shared file".
    let dashed = |page: &str| match page.split_once('/') {
        Some((section, rest)) => format!("{}/{rest}", section.replace(' ', "-")),
        None => page.replace(' ', "-"),
    };
    let page = dashed(page);
    let page = page.as_str();
    let section = page.split('/').next().unwrap_or_default();
    let at = (all.iter().position(|x| dashed(&joined(x)) == page))
        .or_else(|| all.iter().position(|x| dashed(&joined(x)) == section))
        .unwrap_or(0);
    let Some(shown) = all.get(at) else {
        return html! { p.quiet { "Nothing to set." } };
    };
    let shown_section = path(shown).first().cloned().unwrap_or_default();
    let errors = [d["error"].as_str(), shown["error"].as_str()];
    // `</script>` in a value can't end the script it is in.
    let data = d.to_string().replace("</", "<\\/");
    html! {
        div.set {
            nav aria-label="Settings pages" {
                @for (i, x) in all.iter().enumerate() {
                    @let under = path(x).len() > 1;
                    @let over = !under && path(x).first() == Some(&shown_section);
                    @let cls = if under { "under" } else if over { "over" } else { "" };
                    a class=[(!cls.is_empty()).then_some(cls)] href=(to(&path(x)))
                        aria-current=[(i == at).then_some("page")] {
                        (text(&x["title"]))
                        @if let Some(tag) = x["tag"].as_str() { " " span.quiet.small { (tag) } }
                    }
                }
                @let (key, tip) = super::shell::keyed(crate::projects::settings_panel::compare_chord(), None);
                button.compare type="button" data-compare data-chord=[key] title=[tip] { "Compare with the shared file" }
            }
            section {
                h2 { (text(&shown["title"])) }
                @for why in errors.into_iter().flatten() { p.error.small { (why) } }
                @if let Some(note) = shown["note"].as_str() { p.quiet.small { (note) } }
                @let rows = shown["rows"].as_array().cloned().unwrap_or_default();
                @if rows.is_empty() { p.quiet.small { "Nothing to set." } }
                @for (i, r) in rows.iter().enumerate() { (row(r, at, i, to)) }
            }
        }
        script #set-data type="application/json" data-at=(at) { (PreEscaped(data)) }
    }
}

/// A button of a setting's: `key` its place on page `at`, `how` how it sets
/// it (`menu`, `edit`, or the place of a choice).
fn button(at: usize, key: &str, how: &str, cls: &str, label: Option<&str>, pressed: Option<bool>, inner: Markup) -> Markup {
    html! {
        button class=(cls) type="button" data-setting=(format!("{at}.{key}")) data-how=(how)
            aria-label=[label] aria-pressed=[pressed.map(|p| p.to_string())] { (inner) }
    }
}

/// A row of a settings page, as the old page drew it.
fn row(r: &Value, at: usize, i: usize, to: &dyn Fn(&[Value]) -> String) -> Markup {
    let key = i.to_string();
    let ask = text(&r["ask"]);
    let value = text(&r["value"]);
    let quiet = |x: &Value| html! { span.quiet[x["quiet"] == true] { (text(&x["value"])) } };
    let picks = |x: &Value, key: &str| {
        let label = format!("{}: {}", text(&x["ask"]), text(&x["value"]));
        button(at, key, "menu", "pick", Some(&label), None, quiet(x))
    };
    let more = || {
        let label = format!("More for {ask}");
        button(at, &key, "menu", "more", Some(&label), None, html! { "⋯" })
    };
    let mark = || match r["mark"].as_str() {
        Some(m) => {
            let same = [
                "never shared",
                "same as shared",
                "safe to share",
                "from shared file",
            ];
            let differs = !same.contains(&m);
            html! { " " span.mark.differs[differs] { (m) } }
        }
        None => html! {},
    };
    let menu = r["menu"].as_array().cloned().unwrap_or_default();
    // What its menu has past picking it: to put it back, or the shared file's.
    let shares = r["mark"].is_string() && menu.iter().any(|m| m["note"] == true);
    match text(&r["kind"]) {
        "stage" => html! {
            div.stop {
                h3 { (text(&r["label"])) }
                div.parts {
                    @for (k, x) in (r["parts"].as_array().into_iter().flatten()).enumerate() {
                        div { div.caption { (text(&x["name"])) } (picks(x, &format!("{i}.{k}"))) }
                    }
                }
            }
        },
        "heading" => html! { h3.sub { (text(&r["label"])) (mark()) } },
        "note" => html! { p.quiet.small { (text(&r["label"])) } },
        "repo" => html! {
            a.row href=(to(r["path"].as_array().map(Vec::as_slice).unwrap_or_default())) {
                span.two { span { (text(&r["label"])) } span.quiet.small { (value) } }
                (mark()) span.chev { "›" }
            }
        },
        "head" => html! {
            div.head {
                div {
                    h3 { (text(&r["label"])) (mark()) }
                    @if !value.is_empty() { div.quiet.small { (value) } }
                }
                (button(at, &key, "menu", "add", Some(&format!("Add: {ask}")), None, html! { "Add" }))
            }
        },
        "line" => html! {
            div.line {
                (button(at, &key, "edit", "text", None, None, html! {
                    @if let Some(l) = r["label"].as_str().filter(|l| !l.is_empty()) { b { (l) } " " }
                    (value)
                }))
                (more())
            }
        },
        "choice" => html! {
            div.one {
                div.label { (text(&r["label"])) (mark()) }
                div.seg role="group" aria-label=(ask) {
                    @for (k, c) in (r["choices"].as_array().into_iter().flatten()).enumerate() {
                        (button(at, &key, &k.to_string(), "", None, Some(r["on"] == k), html! { (text(c)) }))
                    }
                }
                @if shares { (more()) }
                @if !value.is_empty() { div.quiet.small { (value) } }
            }
        },
        _ => html! {
            div.one {
                div.label { (text(&r["label"])) (mark()) }
                @if menu.first().is_some_and(|m| !m["edit"].is_null()) {
                    (button(at, &key, "edit", "field", Some(&format!("{ask}: {value}")), None, quiet(r)))
                    @if menu.len() > 1 { (more()) }
                } @else {
                    (picks(r, &key))
                }
            }
        },
    }
}

/// `POST /p/<project>/settings?do=<what>`: settings.js's change, rename,
/// forget, clone or Undo, its JSON body passed to the old page's handler with the
/// project.
pub(super) fn act(project: &str, query: &str, body: &[u8]) -> super::Reply {
    const DOES: [&str; 5] = ["settings", "project-rename", "project-forget", "missing", "button"];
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
    // A setting changed is no news of the flow's: its pages are drawn again now.
    super::flow_link::CHANGES.bump();
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::phone::encode;

    fn to(path: &[Value]) -> String {
        let parts: Vec<&str> = path.iter().filter_map(Value::as_str).collect();
        format!("/s?page={}", encode(&parts.join("/")))
    }

    fn read() -> Value {
        json!({
            "id": "p", "name": "P", "stamp": "1", "error": null,
            "pages": [
                { "path": ["features"], "title": "Features", "tag": null, "rows": [
                    { "kind": "choice", "label": "Sandbox", "ask": "Sandbox", "choices": ["Off", "On <b>"],
                      "on": 1, "menu": [], "value": "" },
                    { "kind": "value", "label": "Model", "ask": "Model", "value": "opus", "quiet": true,
                      "menu": [{ "label": "Edit…", "edit": { "x": 1 }, "text": "opus" }, { "label": "Clear" }] },
                ] },
                { "path": ["repositories"], "title": "Repositories", "tag": "2", "rows": [
                    { "kind": "repo", "label": "api", "value": "main", "path": ["repositories", "api"] },
                ] },
                { "path": ["repositories", "api"], "title": "api", "tag": null, "rows": [] },
                { "path": ["shared-file"], "title": "Shared file", "tag": null, "rows": [
                    { "kind": "value", "label": "Ship", "ask": "Ship", "value": "pr", "mark": "safe to share", "menu": [] },
                ] },
            ],
        })
    }

    #[test]
    fn a_page_shows_its_rows_and_lights_its_link() {
        let html = pages(&read(), "", &to).into_string();
        assert!(html.contains(r#"aria-current="page">Features"#), "{html}");
        assert!(html.contains(r#"data-setting="0.0" data-how="1" aria-pressed="true">On &lt;b&gt;"#), "{html}");
        assert!(html.contains(r#"class="field" type="button" data-setting="0.1" data-how="edit" aria-label="Model: opus""#), "{html}");
        assert!(html.contains(r#"class="more""#), "{html}");
        assert!(html.contains(r#"<script id="set-data" type="application/json" data-at="0">"#), "{html}");
        // Compare's key, as the desktop settings have it, on hover only.
        assert!(html.contains(r#"title="Ctrl+Alt+S">Compare with the shared file"#), "{html}");
    }

    #[test]
    fn a_repository_page_lights_its_section_and_one_that_went_shows_the_section() {
        let html = pages(&read(), "repositories/api", &to).into_string();
        assert!(html.contains(r#"class="under" href="/s?page=repositories%2Fapi" aria-current="page""#), "{html}");
        assert!(html.contains(r#"class="over" href="/s?page=repositories""#), "{html}");
        assert!(html.contains(r#"<a href="/s?page=features">"#), "{html}");
        assert!(html.contains("Nothing to set."), "{html}");
        let gone = pages(&read(), "repositories/web", &to).into_string();
        assert!(gone.contains(r#"href="/s?page=repositories" aria-current="page""#), "{gone}");
    }

    #[test]
    fn an_old_link_with_a_space_opens_its_section_and_safe_to_share_does_not_differ() {
        let html = pages(&read(), "shared file", &to).into_string();
        assert!(html.contains(r#"href="/s?page=shared-file" aria-current="page""#), "{html}");
        assert!(html.contains(r#"<span class="mark">safe to share</span>"#), "{html}");
        // A section still named with its space opens from its own link.
        let mut d = read();
        let last = d["pages"].as_array().unwrap().len() - 1;
        d["pages"][last]["path"] = json!(["shared file"]);
        let html = pages(&d, "shared file", &to).into_string();
        assert!(html.contains(r#"href="/s?page=shared%20file" aria-current="page""#), "{html}");
    }

    #[test]
    fn what_was_read_cannot_end_its_script() {
        let mut d = read();
        d["name"] = json!("</script><b>");
        let html = pages(&d, "", &to).into_string();
        assert!(!html.contains("</script><b>"), "{html}");
        assert!(html.contains(r#"<\/script><b>"#), "{html}");
    }

    #[test]
    fn missing_repositories_offer_a_clone_and_a_running_one_stop() {
        let m = json!({ "cloning": [], "repos": [{ "folder": "api", "url": "u", "setup": ["make"] }] });
        let html = missing(&m).into_string();
        assert!(html.contains("u · then make"), "{html}");
        assert!(html.contains(r#"data-missing="clone""#), "{html}");
        let m = json!({ "cloning": [{ "folder": "api", "state": "running", "log": "<x>" }], "repos": [] });
        let html = missing(&m).into_string();
        assert!(html.contains("Cloning…") && html.contains("&lt;x&gt;"), "{html}");
        assert!(html.contains(r#"data-missing="stop""#), "{html}");
    }

    #[test]
    fn only_its_own_presses_are_passed_on() {
        assert_eq!(act("p", "do=run", b"{}").status, 400);
        assert_eq!(act("p", "do=settings", b"[]").status, 400);
    }
}
