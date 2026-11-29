//! What the Cursor CLI's screen shows: its mode, and the menu it waits on
//! under a plan.

use crate::agents::integrations::{SidePanel, common::screen::CYCLE};

/// The version of its CLI that gerdr's reading of its screen was checked
/// on; `integrations::check_screens` says when the one installed differs.
pub(crate) const SCREEN_ON: &str = "2026.11.22";

// shortcut: its words are as Cursor 2026.11.22 drew them; recheck them when
// it updates.
/// Cursor's: its default says nothing.
pub(crate) fn cursor_shown(rows: &[&str]) -> Option<String> {
    let mut said = rows.iter().take(4);
    let said = said.find_map(|row| Some(row.split_once(CYCLE)?.0.trim().to_owned()));
    Some(said.unwrap_or_else(|| "Agent".into()))
}

/// The model its status row under its reply box says it is on
/// ("Composer 2.5 Fast · 11.2% · 2 files edited"), the row above its
/// folder's; `rows` its last ones not empty, trimmed, last first.
pub(crate) fn model_now<'a>(rows: &[&'a str]) -> Option<&'a str> {
    let folder = rows
        .iter()
        .position(|r| r.starts_with('/') || r.starts_with('~'))?;
    let row = rows.get(folder + 1)?;
    let model = row.split(" · ").next()?.trim();
    (!model.is_empty() && model.chars().next().is_some_and(char::is_alphanumeric)).then_some(model)
}

/// The menu Cursor waits on under a plan it suggests, where Enter starts
/// building it: its question, its choice to keep planning, and the key that
/// takes that choice (herdr's name). Probed: Cursor 2026.11.22's `p` opens a
/// box for how to revise the plan.
pub(crate) const PLAN_MENU: (&str, &str, &str) = ("Ready to build?", "No, propose changes", "p");

// shortcut: its side panel's marks are as Cursor CLI 2026.11.22 drew them (2026-11-25);
// recheck them when it updates.
/// Its `/btw` panel: "Press any key to dismiss" under it, a braille
/// spinner as it answers.
pub(crate) const SIDE_PANEL: SidePanel = SidePanel {
    footers: &["to dismiss"],
    frame: "",
    question_end: None,
    scroll_marks: &[],
    braille: true,
    stars: "",
    expand: None,
};

#[cfg(test)]
mod tests {
    #[test]
    fn its_model_is_on_the_row_over_its_folder() {
        let rows = [
            "/home/u/shop · main · #12",
            "Composer 2.5 Fast · 11.5% · 2 files edited",
            "▀▀▀▀",
            "→ Add a follow-up",
        ];
        assert_eq!(super::model_now(&rows), Some("Composer 2.5 Fast"));
        assert_eq!(super::model_now(&["→ Add a follow-up"]), None);
    }
}
