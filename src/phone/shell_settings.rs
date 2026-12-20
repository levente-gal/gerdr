//! A project's Settings tab (ADR 0027): the project's name, folder and how it
//! runs, its Rename and Forget, the repositories its shared file lists that
//! aren't cloned yet, and its settings on the desktop panel's pages. The
//! settings are drawn from their own types (`settings::SettingsPage`);
//! settings.js asks what a press asks and posts it to
//! `/p/<project>/settings?do=…`.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::settings::{SettingRow, SettingsPage};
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
    let settings = super::settings::page(id);
    let to = |path: &[String]| {
        let mut p = place.with(Some(Tab::Settings));
        p.look = Look { page: Some(path.join("/")), ..Look::default() };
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
fn pages(d: &SettingsPage, page: &str, to: &dyn Fn(&[String]) -> String) -> Markup {
    let all = &d.pages;
    // A section named before dashes, as old links have it: "shared file".
    let dashed = |page: &str| match page.split_once('/') {
        Some((section, rest)) => format!("{}/{rest}", section.replace(' ', "-")),
        None => page.replace(' ', "-"),
    };
    let page = dashed(page);
    let page = page.as_str();
    let section = page.split('/').next().unwrap_or_default();
    let at = (all.iter().position(|x| dashed(&x.path.join("/")) == page))
        .or_else(|| all.iter().position(|x| dashed(&x.path.join("/")) == section))
        .unwrap_or(0);
    let Some(shown) = all.get(at) else {
        return html! { p.quiet { "Nothing to set." } };
    };
    let shown_section = shown.path.first();
    let errors = [d.error.as_deref(), shown.error.as_deref()];
    // `</script>` in a value can't end the script it is in.
    let data = serde_json::to_string(d).unwrap_or_default().replace("</", "<\\/");
    html! {
        div.set {
            nav aria-label="Settings pages" {
                @for (i, x) in all.iter().enumerate() {
                    @let under = x.path.len() > 1;
                    @let over = !under && x.path.first() == shown_section;
                    @let cls = if under { "under" } else if over { "over" } else { "" };
                    a class=[(!cls.is_empty()).then_some(cls)] href=(to(&x.path))
                        aria-current=[(i == at).then_some("page")] {
                        (x.title)
                        " " span.quiet.small { (x.tag) }
                    }
                }
                @let (key, tip) = super::shell::keyed(crate::projects::settings_panel::compare_chord(), None);
                button.compare type="button" data-compare data-chord=[key] title=[tip] { "Compare with the shared file" }
            }
            section {
                h2 { (shown.title) }
                @for why in errors.into_iter().flatten() { p.error.small { (why) } }
                @if let Some(note) = shown.note { p.quiet.small { (note) } }
                @if shown.rows.is_empty() { p.quiet.small { "Nothing to set." } }
                @for (i, r) in shown.rows.iter().enumerate() { (row(r, at, i, to)) }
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
fn row(r: &SettingRow, at: usize, i: usize, to: &dyn Fn(&[String]) -> String) -> Markup {
    let key = i.to_string();
    let quiet = |quiet: bool, value: &str| html! { span.quiet[quiet] { (value) } };
    let picks = |ask: &str, value: &str, q: bool, key: &str| {
        let label = format!("{ask}: {value}");
        button(at, key, "menu", "pick", Some(&label), None, quiet(q, value))
    };
    let more = |ask: &str| {
        let label = format!("More for {ask}");
        button(at, &key, "menu", "more", Some(&label), None, html! { "⋯" })
    };
    let mark = |m: Option<&str>| match m {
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
    match r {
        SettingRow::Stage { label, parts } => html! {
            div.stop {
                h3 { (label) }
                div.parts {
                    @for (k, x) in parts.iter().enumerate() {
                        div { div.caption { (x.name) } (picks(&x.ask, &x.value, x.quiet, &format!("{i}.{k}"))) }
                    }
                }
            }
        },
        SettingRow::Heading { label, mark: m } => html! { h3.sub { (label) (mark(m.as_deref())) } },
        SettingRow::Note { label } => html! { p.quiet.small { (label) } },
        SettingRow::Repo { label, value, mark: m, path } => html! {
            a.row href=(to(path)) {
                span.two { span { (label) } span.quiet.small { (value) } }
                (mark(Some(m))) span.chev { "›" }
            }
        },
        SettingRow::Head(s) => html! {
            div.head {
                div {
                    h3 { (s.label) (mark(Some(&s.mark))) }
                    @if !s.value.is_empty() { div.quiet.small { (s.value) } }
                }
                (button(at, &key, "menu", "add", Some(&format!("Add: {}", s.ask)), None, html! { "Add" }))
            }
        },
        SettingRow::Line(s) => html! {
            div.line {
                (button(at, &key, "edit", "text", None, None, html! {
                    @if !s.label.is_empty() { b { (s.label) } " " }
                    (s.value)
                }))
                (more(&s.ask))
            }
        },
        // What its menu has past picking it: to put it back, or the shared file's.
        SettingRow::Choice(s) => html! {
            div.one {
                div.label { (s.label) (mark(Some(&s.mark))) }
                div.seg role="group" aria-label=(s.ask) {
                    @for (k, c) in s.choices.iter().enumerate() {
                        (button(at, &key, &k.to_string(), "", None, Some(s.on == k), html! { (c) }))
                    }
                }
                @if s.menu.iter().any(|m| m.note) { (more(&s.ask)) }
                @if !s.value.is_empty() { div.quiet.small { (s.value) } }
            }
        },
        SettingRow::Value(s) => html! {
            div.one {
                div.label { (s.label) (mark(Some(&s.mark))) }
                @if s.menu.first().is_some_and(|m| m.edit.is_some()) {
                    (button(at, &key, "edit", "field", Some(&format!("{}: {}", s.ask, s.value)), None, quiet(s.quiet, &s.value)))
                    @if s.menu.len() > 1 { (more(&s.ask)) }
                } @else {
                    (picks(&s.ask, &s.value, s.quiet, &key))
                }
            }
        },
    }
}

/// `POST /p/<project>/settings?do=<what>`: settings.js's change, rename,
/// forget, clone or Undo, its JSON body passed to the old page's handler with the
/// project.
pub(super) fn act(project: &str, query: &str, body: &[u8]) -> super::Reply {
    let what = parse_query(query).remove("do").unwrap_or_default();
    let (Some(does), Some(mut args)) = (Does::of(&what), super::Args::of(body)) else {
        return super::Reply::error(400, "Bad request");
    };
    let reply = match does {
        Does::Settings => super::settings::change(project, args.rest()),
        Does::Rename => super::manage::rename(project, &args.text("name")),
        Does::Forget => super::manage::forget(project, args.flag("confirm"), &args.text("seen")),
        Does::Missing => {
            let (what, seen) = (args.text("what"), args.text("seen"));
            super::clone::act(project, &what, args.flag("confirm"), &seen)
        }
        Does::Button => super::toast_button(&args),
    };
    // A setting changed is no news of the flow's: its pages are drawn again now.
    super::flow_link::CHANGES.bump();
    reply
}

/// What a press of the Settings tab does (`do=`).
enum Does {
    Settings,
    Rename,
    Forget,
    Missing,
    Button,
}

impl Does {
    fn of(what: &str) -> Option<Self> {
        Some(match what {
            "settings" => Self::Settings,
            "project-rename" => Self::Rename,
            "project-forget" => Self::Forget,
            "missing" => Self::Missing,
            "button" => Self::Button,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::phone::encode;
    use crate::phone::settings::{Compared, Editing, Offer, SettingView, SheetPage};
    use crate::projects::settings_rows::Item;

    fn to(path: &[String]) -> String {
        format!("/s?page={}", encode(&path.join("/")))
    }

    fn page(path: &[&str], title: &str, rows: Vec<SettingRow>) -> SheetPage {
        SheetPage {
            path: path.iter().map(|p| (*p).to_owned()).collect(),
            title: title.into(),
            tag: "",
            rows,
            error: None,
            note: None,
        }
    }

    fn setting(label: &str, value: &str, mark: &str, choices: Vec<&'static str>, menu: Vec<Offer>) -> SettingView {
        SettingView {
            item: Item::Heading,
            label: label.into(),
            ask: label.into(),
            value: value.into(),
            quiet: true,
            mark: mark.into(),
            choices,
            on: 1,
            menu,
        }
    }

    fn read() -> SettingsPage {
        let offer = |label: &str, edit| Offer { label: label.into(), note: false, edit };
        let field = Editing { edit: Item::Heading, text: "opus".into(), hint: "" };
        SettingsPage {
            id: "p".into(),
            name: "P".into(),
            stamp: "1".into(),
            error: None,
            compare: Compared::default(),
            pages: vec![
                page(&["features"], "Features", vec![
                    SettingRow::Choice(setting("Sandbox", "", "", vec!["Off", "On <b>"], vec![])),
                    SettingRow::Value(setting("Model", "opus", "", vec![], vec![offer("Edit…", Some(field)), offer("Clear", None)])),
                ]),
                page(&["repositories"], "Repositories", vec![SettingRow::Repo {
                    label: "api".into(),
                    value: "main".into(),
                    mark: String::new(),
                    path: vec!["repositories".into(), "api".into()],
                }]),
                page(&["repositories", "api"], "api", vec![]),
                page(&["shared-file"], "Shared file", vec![
                    SettingRow::Value(setting("Ship", "pr", "safe to share", vec![], vec![])),
                ]),
            ],
        }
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
        let last = d.pages.len() - 1;
        d.pages[last].path = vec!["shared file".into()];
        let html = pages(&d, "shared file", &to).into_string();
        assert!(html.contains(r#"href="/s?page=shared%20file" aria-current="page""#), "{html}");
    }

    #[test]
    fn what_was_read_cannot_end_its_script() {
        let mut d = read();
        d.name = "</script><b>".into();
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
