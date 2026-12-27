//! What Claude Code's screen shows: its mode under its reply box, and what
//! it suggests saying next in it.

use crate::{agents::integrations::SidePanel, panes::scrollback::Styled};

/// The version of its CLI that gerdr's reading of its screen was checked
/// on; `integrations::check_screens` says when the one installed differs.
pub(crate) const SCREEN_ON: &str = "2.1.358";

// shortcut: its words and marks are as Claude Code 2.1.332 drew them
// (rechecked on 2.1.337 and 2.1.358);
// recheck them when it updates.
/// The mode Claude Code's `rows` (as `chat::mode::shown` gives them) show.
pub(crate) fn mode_shown(rows: &[&str]) -> Option<String> {
    rows.iter().take(3).find_map(|row| {
        [
            ("plan mode on", "Plan"),
            ("accept edits on", "Edits"),
            ("auto mode on", "Auto"),
            ("manual mode on", "Manual"),
            ("bypass permissions on", "Bypass"),
        ]
        .into_iter()
        .find_map(|(says, mode)| row.contains(says).then(|| mode.to_owned()))
    })
}

/// What Claude Code suggests saying next, as its screen shows it: the
/// last `❯` line, its reply box, holding dim text only (what the user
/// types there is plain).
pub(crate) fn suggestion(rows: &[(String, Styled)]) -> Option<String> {
    let (text, styles) = rows.iter().rev().find(|(text, _)| text.starts_with('❯'))?;
    let chars: Vec<char> = text.chars().collect();
    let start = (chars.iter())
        .take_while(|c| **c == '❯' || c.is_whitespace())
        .count();
    let dim = |i: usize| (styles.iter()).any(|(at, style)| at.contains(&i) && style.dim);
    let words: String = chars[start..]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_owned();
    let ghost = (start..chars.len()).all(|i| chars[i].is_whitespace() || dim(i));
    // Its placeholder in a new chat, `Try "fix typecheck errors"`, is an
    // example, not a suggestion.
    let example = words.starts_with("Try \"") && words.ends_with('"');
    (ghost && !example && !words.is_empty()).then_some(words)
}

// shortcut: its side panel's marks are as Claude Code 2.1.332 drew them (2026-11-25,
// rechecked on 2.1.337 2026-12-05: it lists the earlier questions above;
// 2.1.358 2026-12-27: "c to copy · f to fork · esc to close");
// recheck them when it updates.
/// Its `/btw` panel: "Esc to close" under it, its star spinning as it
/// answers, `↑`/`↓` at the rows past which it scrolls.
pub(crate) const SIDE_PANEL: SidePanel = SidePanel {
    footers: &["to close", "to scroll"],
    frame: "",
    question_end: None,
    scroll_marks: &['↑', '↓'],
    braille: false,
    stars: "✻✽✶✢✳·*",
    expand: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suggestion_is_the_dim_text_of_the_reply_line_only() {
        let read = |ansi: &str| suggestion(&crate::panes::scrollback::parse_ansi(ansi));
        // As Claude Code 2.1.332 drew it under herdr: the chat's own `❯`
        // lines above, then its reply box.
        let rule = "\x1b[0m\x1b[38;2;138;138;138m────\x1b[0m\r\n";
        let screen = format!(
            "❯ Create hello.txt\r\n● Done.\r\n{rule}❯\u{a0}\x1b[0m\x1b[2mcommit this\x1b[0m\r\n{rule}  \x1b[0m\x1b[38;2;150;108;30m⏵⏵ auto mode on\x1b[0m\n"
        );
        assert_eq!(read(&screen).as_deref(), Some("commit this"));
        // Typed by the user: plain. Nothing in the box: none.
        assert_eq!(read("❯\u{a0}com\r\n"), None);
        assert_eq!(read("❯\u{a0}\r\n"), None);
        assert_eq!(read("❯ \x1b[2mcom\x1b[0mmit\r\n"), None);
        // A new chat's placeholder: an example, not a suggestion.
        assert_eq!(
            read("❯\u{a0}\x1b[2mTry \"fix typecheck errors\"\x1b[0m\r\n"),
            None
        );
    }
}
