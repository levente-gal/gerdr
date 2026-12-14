//! The web shell's icons: the desktop's drawn shapes (`chrome/shapes.rs`)
//! as inline SVG lines in the text's colour, and the agents' logos served
//! at `/agent-logo/<agent>`, tinted by CSS as the desktop tints them.

use maud::{Markup, PreEscaped, html};

use crate::agents::icons::AgentIcon;

/// An icon by its shape's name, sized to the text it sits in; hidden from
/// screen readers, so what it's on needs its own label.
pub(super) fn icon(name: &str) -> Markup {
    let paths = match name {
        "folder" => "M3 6.5V18h18V8.5h-9L10 6.5z",
        "terminal" => "M4 6l5 6-5 6M11 18h9",
        "app" => "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
        "git-branch" => "M7 4v16M7 15c0-4 10-3 10-7M17 5.5a2.5 2.5 0 1 0 0 .01M7 19.5",
        "plus" => "M12 5v14M5 12h14",
        "sliders" => "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
        "cross" => "M7 7l10 10M17 7L7 17",
        "chevron-down" => "M7 10l5 5 5-5",
        "send" => "M12 19V5M5.5 11.5L12 5l6.5 6.5",
        "compact" => "M12 3v6M8.5 6L12 9l3.5-3M12 21v-6M8.5 18l3.5-3 3.5 3M5 12h14",
        "arrow-down" => "M12 5v14M5.5 12.5L12 19l6.5-6.5",
        "ellipsis" => "M5 12h.01M12 12h.01M19 12h.01",
        "ci" => "M12 3a9 9 0 1 0 .01 0M8 12.5l2.7 2.7L16 9.5",
        _ => "",
    };
    html! {
        svg.icon viewBox="0 0 24 24" aria-hidden="true" { path d=(paths) {} }
    }
}

/// GitHub's mark, filled in the text's colour.
pub(super) fn github() -> Markup {
    html! {
        svg.icon.filled viewBox="0 0 16 16" aria-hidden="true" {
            (PreEscaped(GITHUB_PATH))
        }
    }
}

const GITHUB_PATH: &str = r#"<path fill-rule="evenodd" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/>"#;

/// An agent's logo, in the text's colour; a generic agent shows none.
pub(super) fn agent(label: &str) -> Markup {
    let has = AgentIcon::from_agent(label).logo().is_some();
    html! {
        @if has {
            span.logo style=(format!("--logo: url('/agent-logo/{}')", super::encode(label))) aria-hidden="true" {}
        }
    }
}

/// `GET /agent-logo/<agent>`: its maker's logo, as SVG.
pub(super) fn logo(agent: &str) -> Option<&'static [u8]> {
    AgentIcon::from_agent(&super::decode(agent)).logo()
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_agents_have_a_logo_and_others_none() {
        assert!(super::logo("claude").is_some_and(|svg| svg.starts_with(b"<svg") || svg.windows(4).any(|w| w == b"<svg")));
        assert!(super::logo("Claude%20Code").is_some());
        assert!(super::logo("bash").is_none());
        let html = super::agent("bash").into_string();
        assert!(html.is_empty(), "{html}");
        let html = super::agent("codex").into_string();
        assert!(html.contains("/agent-logo/codex"), "{html}");
    }
}
