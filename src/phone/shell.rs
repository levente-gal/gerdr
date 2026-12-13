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

use super::{EVENTS_HEAD, Reply, encode, flow_link};
use crate::{
    feature::Status,
    projects,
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

/// `GET /p/<project>`: the page, with its regions as they are now.
pub(super) fn get(id: &str) -> Reply {
    let store = projects::Store::load().0;
    let Some(project) = store.project(id) else {
        return Reply::error(404, "No such project");
    };
    let html = page(&project.id, &project.name, regions(id));
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// `POST /p/...`, from a page Datastar drives (the caller checked that).
pub(super) fn act(_target: &str, _body: &[u8]) -> Reply {
    Reply::error(404, "Not found")
}

fn page(id: &str, name: &str, regions: Vec<Region>) -> Markup {
    let events = format!("@get('/p/{}/events')", encode(id));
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
                }
                @for region in regions { (region.html) }
            }
        }
    }
}

/// The regions of project `id`'s page, read from the flow view.
pub(super) fn regions(id: &str) -> Vec<Region> {
    let features = flow_link::with_view(|view| {
        let all = view.features.all.get(id).map(Vec::as_slice).unwrap_or_default();
        (all.iter())
            .filter(|f| f.status == Status::Open)
            .map(|f| (f.title.clone(), f.current().map(|s| s.label())))
            .collect::<Vec<_>>()
    });
    vec![side(&features), tabs(), body()]
}

// shortcut: the sidebar lists the project's open features until W1 puts
// its workspaces there.
fn side(features: &Result<Vec<(String, Option<&'static str>)>, String>) -> Region {
    let html = html! {
        nav #side aria-label="Workspaces" {
            @match features {
                Ok(features) if features.is_empty() => p.quiet { "No open features" },
                Ok(features) => ul {
                    @for (title, stage) in features {
                        li { (title) @if let Some(stage) = stage { " " span.quiet { (stage) } } }
                    }
                },
                Err(why) => p.error { "The flow daemon can't be reached: " (why) },
            }
        }
    };
    Region { id: "side", html }
}

fn tabs() -> Region {
    let html = html! {
        nav #tabs aria-label="Tabs" { span.tab.on { "Run" } }
    };
    Region { id: "tabs", html }
}

fn body() -> Region {
    let html = html! {
        main #body { p.quiet { "The run commands come here." } }
    };
    Region { id: "body", html }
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

    #[test]
    fn text_from_features_is_escaped() {
        let side = side(&Ok(vec![("<b>x</b>".into(), Some("Plan"))]));
        let html = side.html.into_string();
        assert!(html.contains("&lt;b&gt;x&lt;/b&gt;"), "{html}");
        assert!(html.starts_with("<nav id=\"side\""), "{html}");
        let down = side_html(&Err("<gone>".into()));
        assert!(down.contains("&lt;gone&gt;"), "{down}");
    }

    fn side_html(features: &Result<Vec<(String, Option<&'static str>)>, String>) -> String {
        side(features).html.into_string()
    }

    #[test]
    fn the_page_listens_on_its_own_project() {
        let html = page("my-app", "My <app>", vec![region("side", "s")]).into_string();
        assert!(html.contains("data-init=\"@get('/p/my-app/events')\""), "{html}");
        assert!(html.contains("<title>My &lt;app&gt; · gerdr</title>"), "{html}");
        assert!(html.contains("src=\"/datastar.js\""), "{html}");
    }
}
