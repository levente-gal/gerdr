//! A console tab of the wide shell: a run command's state, its actions and
//! the end of its output, which the flow daemon reads from its herdr pane
//! (ADR 0027). The output's colours become spans here, on the server.

use std::ops::Range;

use maud::{Markup, html};

use super::shell::{Place, post, state_word};
use crate::{
    panes::scrollback::{Style, parse_ansi},
    projects::run_commands::{RunConsole, RunNow},
};

/// The console tab of `place`, from what the flow daemon said of it.
pub(super) fn tab(place: &Place, console: Result<RunConsole, String>) -> Markup {
    let page = match console {
        Ok(page) => page,
        Err(why) => return html! { p.error { "Couldn't read the console: " (why) } },
    };
    let id = place.project.as_str();
    let c = &page.command;
    let cid = c.id.as_str();
    let (word, class) = state_word(c);
    html! {
        div.console-head {
            span.repo.quiet { (c.repo) }
            code { (c.command) }
            span class=(format!("state {class}")) { (word) }
            @if c.state == RunNow::Elsewhere {
            } @else if c.up() {
                button type="button" data-on:click=(post(id, "stop", cid)) { "Stop" }
                button type="button" data-on:click=(post(id, "restart", cid)) { "Restart" }
            } @else {
                button type="button" data-on:click=(post(id, "start", cid)) { "Start" }
            }
        }
        @if let Some(doing) = &page.doing { p.quiet { (doing) } }
        @if let Some(failed) = &page.failed { p.error { (failed) } }
        @match (&page.text, &page.gone) {
            (Some(output), _) => div.console { pre { (output_html(output)) } },
            (None, Some(why)) => p.quiet { (why) },
            (None, None) => p.quiet { "No output" },
        }
    }
}

/// `output`, with the escape sequences a terminal colours it by, as HTML:
/// its colours, bold and dim as spans, its web links as links.
pub(super) fn output_html(output: &str) -> Markup {
    let mut lines = parse_ansi(output);
    while lines.last().is_some_and(|(line, _)| line.trim().is_empty()) {
        lines.pop();
    }
    html! {
        @for (line, runs) in &lines {
            @let chars: Vec<char> = line.chars().collect();
            @for (range, style) in pieces(chars.len(), runs) {
                @match style {
                    Some(style) => span style=(css(style)) { (linked(&chars[range])) },
                    None => (linked(&chars[range])),
                }
            }
            "\n"
        }
    }
}

/// A line `len` characters long cut in pieces: those `runs` style, and
/// the plain ones between.
fn pieces(len: usize, runs: &[(Range<usize>, Style)]) -> Vec<(Range<usize>, Option<&Style>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (range, style) in runs {
        let (start, end) = (range.start.clamp(at, len), range.end.min(len));
        if at < start {
            out.push((at..start, None));
        }
        if start < end {
            out.push((start..end, Some(style)));
            at = end;
        }
    }
    if at < len {
        out.push((at..len, None));
    }
    out
}

/// `style` as CSS: its colour the theme's for the terminal's first 16.
fn css(style: &Style) -> String {
    let mut out = String::new();
    match style.fg {
        Some(crate::panes::scrollback::Ink::Index(i)) if i < 16 => {
            out.push_str(&format!("color:var(--ansi-{i});"));
        }
        Some(ink) => {
            let [r, g, b] = ink.rgb(&[[0; 3]; 16]);
            out.push_str(&format!("color:#{r:02x}{g:02x}{b:02x};"));
        }
        None => {}
    }
    if style.bold {
        out.push_str("font-weight:bold;");
    }
    if style.dim {
        out.push_str("opacity:.6;");
    }
    out
}

/// `chars` as text, its `http(s)://` links as links.
fn linked(chars: &[char]) -> Markup {
    let text: String = chars.iter().collect();
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = ["https://", "http://"].iter().filter_map(|p| rest.find(p)).min() {
        let tail = &rest[start..];
        let end = tail.find(|c: char| c.is_whitespace() || "\"'<>`".contains(c)).unwrap_or(tail.len());
        let link = tail[..end].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
        parts.push((&rest[..start], Some(link)));
        rest = &tail[link.len()..];
    }
    html! {
        @for (before, link) in parts {
            (before)
            @if let Some(link) = link {
                a href=(link) target="_blank" rel="noopener noreferrer" { (link) }
            }
        }
        (rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_keeps_its_colours_escapes_its_text_and_links_its_links() {
        let html = output_html("\x1b[31mred <b>\x1b[0m plain\n\x1b[1;38;5;196mx\x1b[0m see https://a.b/c?d=1&e=2.\n\n").into_string();
        assert!(html.contains("<span style=\"color:var(--ansi-1);\">red &lt;b&gt;</span> plain\n"), "{html}");
        assert!(html.contains("color:#ff0000;font-weight:bold;"), "{html}");
        assert!(html.contains("<a href=\"https://a.b/c?d=1&amp;e=2\" target=\"_blank\" rel=\"noopener noreferrer\">https://a.b/c?d=1&amp;e=2</a>."), "{html}");
        assert!(html.ends_with(".\n"), "{html}");
        let tricky = linked(&"javascript:alert(1) http://x\"onmouseover=1".chars().collect::<Vec<_>>()).into_string();
        assert!(tricky.starts_with("javascript:alert(1) <a href=\"http://x\""), "{tricky}");
        assert!(tricky.ends_with("&quot;onmouseover=1"), "{tricky}");
    }

    #[test]
    fn a_console_tab_shows_its_command_its_actions_and_why_there_is_no_output() {
        let place = Place { project: "p".into(), workspace: Some("w".into()), tab: None, ..Place::default() };
        let read = |v| serde_json::from_value::<RunConsole>(v).unwrap();
        let page = serde_json::json!({ "id": "c1", "repo": "api", "command": "make <up>", "on": true, "state": "running", "text": "hi\n" });
        let html = tab(&place, Ok(read(page))).into_string();
        assert!(html.contains("make &lt;up&gt;"), "{html}");
        assert!(html.contains("@post('/p/p/run?what=stop&amp;only=c1')"), "{html}");
        assert!(html.contains("<pre>hi\n</pre>"), "{html}");
        let gone = serde_json::json!({ "id": "c1", "repo": "api", "command": "make", "on": true, "state": "idle", "gone": "It wasn't started yet" });
        let html = tab(&place, Ok(read(gone))).into_string();
        assert!(html.contains("It wasn't started yet") && html.contains("what=start"), "{html}");
        assert!(tab(&place, Err("down".into())).into_string().contains("Couldn't read the console: down"));
    }
}
