//! The scrollback viewer's share of gerdr (see `scrollback`): opening it
//! over a terminal pane with all herdr keeps of the pane's output, placing
//! it, and taking the keys and the pointer while it is open.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    ai_work::panel,
    chrome::Rect,
    feature::setup,
    geometry::Rectangle,
    panes::{
        herdr,
        scrollback::{self, Key, Scrollback},
    },
    ui::key_table,
};

/// A pane smaller than this either way has the viewer over the whole app
/// area instead, to have room to read in.
const MIN_WIDTH: i32 = 420;
const MIN_HEIGHT: i32 = 240;
/// How far the viewer stands in from its pane's edges, so its own show.
const INSET: i32 = 4;
/// How often a log shown is looked at for what it gained.
const FOLLOW: Duration = Duration::from_millis(250);

/// The keys F1 lists that are no rows of `scrollback::KEYS`: the caret's
/// and the pages' (`Scrollback::motion`), before them.
const MOTION_KEYS: &[(&str, &str)] = &[
    ("Arrows / H J K L", "Move the caret"),
    (
        "W / B / E",
        "Go to the next word, the word before, the word's end",
    ),
    (
        "0 / ^ / $",
        "Go to the line's start, its first character, its end",
    ),
    ("G / Home", "Go to the top"),
    ("Shift+G / End", "Go to the bottom"),
    ("PgUp / PgDn", "Go a page up or down"),
    ("Space", "Go a page down"),
    ("Ctrl+U / Ctrl+D", "Go half a page up or down"),
    ("Shift+Arrows", "Select as the caret goes"),
];

/// What else F1 lists, after the keys: `*` and `#` (`scrollback_key`)
/// and the pointer's ways.
const MORE_KEYS: &[(&str, &str)] = &[
    (
        "* / #",
        "Find the selection or the word at the caret, on or back",
    ),
    (
        "Drag / Shift+Click",
        "Select with the pointer, or reach the selection there",
    ),
    ("Double Click / Triple Click", "Select a word, or a line"),
];

/// Every key the viewer takes, and the pointer's ways, as F1 lists them.
fn keys_sheet() -> Vec<(String, String)> {
    let listed = |rows: &[(&str, &str)]| {
        (rows.iter())
            .map(|(k, w)| ((*k).to_owned(), (*w).to_owned()))
            .collect::<Vec<_>>()
    };
    let mut sheet = listed(MOTION_KEYS);
    sheet.extend(key_table::joined(key_table::f1_rows(scrollback::KEYS)));
    sheet.extend(listed(MORE_KEYS));
    sheet
}

/// The viewer's key hints, each a key it takes and what it does: the
/// search's while it is open, and while its field has the keyboard only
/// those; `v`'s while it is on; the selection's while there is one. Esc
/// says what it does now (see `Scrollback::key`). F1 and Esc are the
/// last two, kept when the footer is too narrow for all.
fn hints(viewer: &Scrollback) -> Vec<(String, String)> {
    if viewer.keys_open() {
        let hints = key_table::hints(scrollback::SHEET_KEYS, &(), |_| "close keys".to_owned());
        return key_table::joined(hints);
    }
    let ctx = viewer.key_ctx(true);
    let label = |key: &Key| {
        match key {
            Key::Find { back: false } => "next",
            Key::Find { back: true } => "previous",
            Key::ToggleFind if ctx.find == Some(true) => "to the text",
            Key::ToggleFind => "to the search",
            Key::Copy | Key::Yank => "copy",
            Key::CopyClose => "copy and close",
            Key::Close => "close",
            Key::Visual(_) => "select",
            Key::SelectAll => "select all",
            Key::OpenFind => "find",
            Key::Reload => "reload",
            Key::Keys => "keys",
            Key::ClearFind => "clear",
            Key::CloseFind => "close search",
            Key::ClearSelection if ctx.visual => "stop selecting",
            Key::ClearSelection => "clear",
        }
        .to_owned()
    };
    // Esc and Q, both closing, are one choice: "Esc / Q".
    key_table::joined(key_table::hints(scrollback::KEYS, &ctx, label))
}

/// What the viewer shows of log `path`, and how long the file is: a log
/// not there yet is empty, as its setup makes it once it starts.
fn read_log(path: &Path) -> std::io::Result<(String, u64)> {
    match std::fs::read(path) {
        Ok(raw) => Ok((setup::shown_log(&raw), raw.len() as u64)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok((String::new(), 0)),
        Err(err) => Err(err),
    }
}

/// A pane's output as read off the event loop: its text, how many rows up
/// from the bottom its view stands, and its colours (see `read_styled`).
type PaneRead = Result<(String, u64, String), String>;

/// All herdr at `socket` keeps of pane `pane_id`'s output, and its colours.
/// A Claude Code pane keeps none, as it draws on the alternate screen: the
/// end of its chat's transcript is put above its screen, plain.
fn read_pane(socket: PathBuf, pane_id: &str) -> PaneRead {
    let mut herdr = herdr::Herdr::on_socket(socket);
    let (text, from_bottom) = herdr.pane_scrollback(pane_id)?;
    if herdr.pane_scrollback_rows(pane_id) == Ok(0)
        && let Some(chat) =
            crate::agents::integrations::claude::find::claude_chat(&mut herdr, pane_id)
    {
        return Ok((panel::chat_and_screen(&chat, &text), 0, String::new()));
    }
    let styled = read_styled(&mut herdr, pane_id, &text);
    Ok((text, from_bottom, styled))
}

/// The end of pane `pane_id`'s output as its terminal drew it, as
/// many lines as `text` (all of it, read plainly) has at most, for the
/// viewer's colours: none, the text drawn plainly, when herdr can't
/// give it. Refused that many, it is asked for the 1000 it is known
/// to give.
fn read_styled(herdr: &mut herdr::Herdr, pane_id: &str, text: &str) -> String {
    let lines = text.lines().count().max(1);
    let read = herdr
        .pane_styled(pane_id, lines)
        .or_else(|err| match lines > 1000 {
            true => herdr.pane_styled(pane_id, 1000),
            false => Err(err),
        });
    read.unwrap_or_else(|err| {
        tracing::debug!("colours of the scrollback of {pane_id}: {err}");
        String::new()
    })
}

/// `rect` less `by` on every side.
fn inset(rect: Rect, by: i32) -> Rect {
    Rectangle::new(
        (rect.loc.x + by, rect.loc.y + by).into(),
        ((rect.size.w - 2 * by).max(1), (rect.size.h - 2 * by).max(1)).into(),
    )
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ScrollbackPopup;
