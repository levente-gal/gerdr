//! The criteria strip: a feature's acceptance criteria over its sandbox's app,
//! to try one by one and mark passed or failed there, without going back to
//! the feature tab between tries.
//!
//! It shows on a web pane of a feature's workspace at a page of the sandbox
//! (the project's `sandbox_url`, else one on this machine, as the sandbox's
//! app opens), while the feature is at Manual test and its brief has
//! criteria. The criterion it shows starts at the first not tried; Pass marks
//! it and moves on to the next not passed, Fail… opens a note on the strip,
//! written as on the criterion's card on the page (the same note: the page and
//! the strip show one result). Screenshot adds what the page shows to the
//! note, a PNG in the feature's data folder (`manual::SHOTS_DIR`) that the
//! failures sent to Build name. Page shows the criterion on Manual test's
//! page.
//!
//! The strip folds to a chip in the pane's corner, and stays folded or not
//! (`state.json`). It takes what lands on it; the keys only once given them,
//! by the prefix and Shift+C, a click on its note field or Fail…, and back to
//! the app by Esc, the same chord, or a press on the app. With the keys:
//! Space or Enter passes, F fails, Del clears, Up / Down (or Ctrl+PgUp /
//! Ctrl+PgDn) step through the criteria, Alt+C takes a screenshot, Ctrl+O shows the
//! page, Alt+Down folds it. Writing a note, Enter saves it; Esc never does:
//! it leaves the criterion as it was, what is written kept as a draft for its
//! next note (Ctrl+Shift+Del discards it), Shift+Enter breaks
//! the line, as on the card, and Alt+C adds a screenshot.
//!
//! The user's own comments are rows of it too, after the criteria: Done and
//! Not done (Space, F) as on the page, Edit… opens the comment dialog. Add
//! comment… (C) adds one from any row. Deleting one is on the page.
//! Screenshot (Alt+C) on an open comment adds what the page shows to it, as
//! to a failure's note; one done takes none. A comment added here shows on
//! the strip at once, and its dialog can take the screenshot with it.
//!
//! Select on page (S) lets the user select an area of the app's page, by a
//! drag or a click on an element, through gerdr's extension in its browser:
//! the keys and the pointer go to the page, where Esc stops it. The comment
//! dialog then opens with the selection, and the comment keeps where on the
//! page it was (`manual::Place`) and a screenshot of the area. While it
//! waits, the button reads Cancel selecting.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use xkeysym::Keysym;

use crate::{
    chrome,
    chrome::StripHit,
    feature::{
        manual::{self, Criterion, Verdict},
        store,
    },
    features::{
        PanelOutcome, criterion_buttons,
        stages::manual_test::{Outcome, Row},
    },
    keys::ModifiersState,
    ui::{
        key_table::{self, Binding},
        text_field::TextField,
    },
};

/// The buttons on the strip for row `i`, as `strip_buttons` lists them:
/// those of its card, but deleting a comment, which the page does; a
/// screenshot for an open comment; and then adding one.
/// `selecting`: a selection on the page waits, which the button stops.
fn strip_buttons(i: usize, row: &Row, selecting: bool) -> Vec<(chrome::PageButton, StripKey)> {
    let mut out: Vec<_> = (criterion_buttons(i, row).into_iter())
        .filter_map(|(b, o)| match o {
            PanelOutcome::Manual(Outcome::DeleteComment(_)) => None,
            PanelOutcome::Manual(o) => Some((b, StripKey::Do(o))),
            _ => None,
        })
        .collect();
    let quiet = |label: &str| chrome::PageButton {
        label: label.to_owned(),
        style: chrome::ButtonStyle::Quiet,
    };
    if row.comment && row.found == Some(Verdict::Fail) {
        out.push((quiet("Screenshot"), StripKey::Shot));
    }
    let select = match selecting {
        true => "Cancel selecting",
        false => "Select on page",
    };
    out.push((quiet(select), StripKey::Select));
    out.push((quiet("Add issue\u{2026}"), StripKey::AddComment));
    out
}

/// How long a screenshot is waited for before the page is said not to send
/// it.
const SHOT_WAIT: Duration = Duration::from_secs(10);

/// A feature, by its project and slug.
type Key = (String, String);

/// The criteria strip's state, across the features whose sandboxes show.
#[derive(Default)]
pub struct CriteriaStrip {
    /// The criterion each feature's strip shows, once stepped to.
    at: HashMap<Key, usize>,
    /// The note being written on each feature's strip.
    drafts: HashMap<Key, Draft>,
    /// Notes Esc put away unsaved, by feature: writing the same criterion's
    /// note again goes on with one. Esc never saves, nor throws one away.
    parked: HashMap<Key, Draft>,
    /// Its steps show.
    open: bool,
    /// The pane whose strip has the keys.
    keys: Option<u32>,
    /// What of it is under the pointer.
    pub hover: Option<StripHit>,
    /// The screenshot asked for, until it comes.
    shot: Option<ShotWait>,
    /// The selection asked of a page, until it comes or stops.
    select: Option<SelectWait>,
    /// A comment added from the strip takes a screenshot too: the comment
    /// dialog's checkbox, as last left.
    pub(crate) shot_too: bool,
}

/// A note being written on the strip.
struct Draft {
    /// The criterion it is about.
    criterion: Criterion,
    field: TextField,
    /// The screenshots taken for it, to go with it once saved.
    shots: Vec<String>,
    /// Whether the strip had the keys before: it keeps them after.
    had_keys: bool,
}

/// A screenshot asked of a pane's page.
struct ShotWait {
    pane: u32,
    feature: Key,
    criterion: Criterion,
    since: Instant,
}

/// A selection asked of a pane's page: it waits as long as the user takes.
struct SelectWait {
    pane: u32,
    feature: Key,
}

/// An area of the sandbox app's page the user selected, for the comment
/// dialog to add a comment with: where it is, and a PNG of it.
#[derive(Clone, Debug)]
pub(crate) struct Pick {
    pub place: manual::Place,
    pub png: Vec<u8>,
}

/// Where the strip shows: over `pane`, for feature `slug` of `project`.
struct Target {
    pane: u32,
    rect: chrome::Rect,
    project: String,
    slug: String,
}

impl Target {
    fn key(&self) -> Key {
        (self.project.clone(), self.slug.clone())
    }
}

/// `url`'s scheme, host and port, lowercase: `http://localhost:3000`.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    (!host.is_empty()).then(|| format!("{scheme}://{host}").to_lowercase())
}

/// Whether `url` is a page of a sandbox's app: of `set`, the page the
/// project's sandbox opens, or without one, of this machine's `localhost`,
/// where the sandbox's pages and ports open (`machine_sandbox` for one
/// elsewhere). `*.localhost` pages aren't (see `is_local_page`).
fn sandbox_page(url: &str, set: Option<&str>) -> bool {
    match set.and_then(origin) {
        Some(set) => origin(url).is_some_and(|at| at == set),
        None => crate::features::stages::gerdr_sandbox::is_local_page(url),
    }
}

/// Where the strip of `rows` starts: at the first not tried, else the first.
fn first_untried(rows: &[Row]) -> usize {
    rows.iter().position(|r| r.found.is_none()).unwrap_or(0)
}

/// The row `by` from `i` among `rows` not passed, going round: not tried,
/// failed, or a comment not done. None when no other row is.
fn step_open(rows: &[Row], i: usize, by: isize) -> Option<usize> {
    let n = rows.len() as isize;
    let open = |j: usize| rows[j].found != Some(Verdict::Pass);
    let mut at = i;
    for _ in 0..by.unsigned_abs() {
        at = (1..n)
            .map(|k| (at as isize + k * by.signum()).rem_euclid(n) as usize)
            .find(|&j| open(j))?;
    }
    (at != i).then_some(at)
}

/// "1 screenshot", "2 screenshots".
fn shots_text(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "1 screenshot".into(),
        n => format!("{n} screenshots"),
    }
}

/// What a key does on the strip with the keys: `STRIP_KEYS`' on a
/// criterion, `NOTE_KEYS`' while its note is written.
#[derive(Debug, PartialEq)]
enum StripKey {
    /// What the criterion's card does: pass, fail, clear.
    Do(Outcome),
    AddComment,
    /// Select an area of the page to comment on, or stop selecting.
    Select,
    /// Give the keys back to the app.
    Close,
    /// Show the criterion on Manual test's page.
    OnPage,
    /// Fold the strip to a chip.
    Fold,
    /// Step through passed criteria too, or skip them.
    Passed,
    /// Show the criterion this many from the one shown.
    Step(isize),
    /// List every key of the strip, on the feature tab.
    Keys,
    /// Add a screenshot of the page to the note.
    Shot,
    /// Save the note.
    Save,
    Newline,
    /// Put the note away unsaved, as a draft.
    Park,
    /// Throw the draft away.
    Discard,
}

/// The criterion the strip shows, as its keys read it.
struct StripCtx {
    i: usize,
    /// It is a comment of the user's own.
    comment: bool,
    /// It was tried.
    found: bool,
}

/// The kinds of row the strip shows, to look a key up on: a criterion
/// not tried, one tried, and a comment.
const STRIP_STATES: [StripCtx; 3] = [
    StripCtx {
        i: 0,
        comment: false,
        found: false,
    },
    StripCtx {
        i: 0,
        comment: false,
        found: true,
    },
    StripCtx {
        i: 0,
        comment: true,
        found: false,
    },
];

/// The strip's keys on a criterion; its footer and tooltips say them.
/// Aliases (no footer, no F1) keep the presses that worked before the table.
const STRIP_KEYS: &[Binding<StripCtx, StripKey>] = &[
    Binding {
        chord: "Space",
        does: |c| Some(StripKey::Do(Outcome::Toggle(c.i))),
        footer: true,
        f1: "pass it and go to the next, or take the pass back; an issue: done",
    },
    Binding {
        chord: "Enter",
        does: |c| Some(StripKey::Do(Outcome::Toggle(c.i))),
        footer: false,
        f1: "the same as Space",
    },
    Binding {
        chord: "F",
        does: |c| {
            Some(StripKey::Do(match c.comment {
                true => Outcome::Fail(c.i, String::new()),
                false => Outcome::Write(c.i),
            }))
        },
        footer: true,
        f1: "fail it, saying what went wrong; an issue: not done",
    },
    Binding {
        chord: "Del",
        does: |c| (c.found && !c.comment).then_some(StripKey::Do(Outcome::Clear(c.i))),
        footer: true,
        f1: "take its result back",
    },
    Binding {
        chord: "Up",
        does: |_| Some(StripKey::Step(-1)),
        footer: true,
        f1: "the previous criterion not passed; all, with the check button on",
    },
    Binding {
        chord: "Down",
        does: |_| Some(StripKey::Step(1)),
        footer: true,
        f1: "the next criterion not passed; all, with the check button on",
    },
    key_table::alias("Ctrl+PgUp", |_| Some(StripKey::Step(-1))),
    key_table::alias("Ctrl+PgDn", |_| Some(StripKey::Step(1))),
    Binding {
        chord: "C",
        does: |_| Some(StripKey::AddComment),
        footer: true,
        f1: "add an issue of your own",
    },
    Binding {
        chord: "S",
        does: |_| Some(StripKey::Select),
        footer: true,
        f1: "select an area of the app to add an issue on",
    },
    Binding {
        chord: "P",
        does: |_| Some(StripKey::Passed),
        footer: true,
        f1: "step through passed criteria too, or skip them",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(StripKey::Close),
        footer: true,
        f1: "give the keys back to the app",
    },
    Binding {
        chord: "Shift+Esc",
        does: |_| Some(StripKey::Close),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Ctrl+Esc",
        does: |_| Some(StripKey::Close),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Alt+Esc",
        does: |_| Some(StripKey::Close),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "F1",
        does: |_| Some(StripKey::Keys),
        footer: true,
        f1: "list these keys, on the feature tab",
    },
    Binding {
        chord: "Ctrl+O",
        does: |_| Some(StripKey::OnPage),
        footer: true,
        f1: "show it on Manual test's page",
    },
    Binding {
        chord: "Ctrl+Super+O",
        does: |_| Some(StripKey::OnPage),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Alt+Down",
        does: |_| Some(StripKey::Fold),
        footer: true,
        f1: "fold the strip to a chip",
    },
    Binding {
        chord: "Alt+Shift+Down",
        does: |_| Some(StripKey::Fold),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Alt+C",
        does: |_| Some(StripKey::Shot),
        footer: true,
        f1: "add a screenshot of the page to the note, or to an open issue",
    },
    Binding {
        chord: "Alt+Super+C",
        does: |_| Some(StripKey::Shot),
        footer: false,
        f1: "",
    },
];

/// The strip's keys while a note is written on it; the rest go to its
/// field.
const NOTE_KEYS: &[Binding<(), StripKey>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(StripKey::Save),
        footer: true,
        f1: "save the note",
    },
    Binding {
        chord: "Shift+Enter",
        does: |_| Some(StripKey::Newline),
        footer: true,
        f1: "start a new line",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(StripKey::Park),
        footer: true,
        f1: "leave it unsaved, kept as a draft for its next note",
    },
    Binding {
        chord: crate::ui::text_field::DISCARD_KEY,
        does: |_| Some(StripKey::Discard),
        footer: true,
        f1: "discard it",
    },
    Binding {
        chord: "Alt+C",
        does: |_| Some(StripKey::Shot),
        footer: true,
        f1: "add a screenshot of the page to the note",
    },
    Binding {
        chord: "Alt+Super+C",
        does: |_| Some(StripKey::Shot),
        footer: false,
        f1: "",
    },
];

/// The chord of `table`'s first key doing what `want` picks, as one of
/// `ctxs` has it; empty for none. Tooltips say the keys by it.
fn chord_of<C>(
    table: &[Binding<C, StripKey>],
    ctxs: &[C],
    want: impl Fn(&StripKey) -> bool,
) -> &'static str {
    (ctxs.iter())
        .find_map(|ctx| {
            (table.iter())
                .find(|b| (b.does)(ctx).is_some_and(|k| want(&k)))
                .map(|b| b.chord)
        })
        .unwrap_or("")
}

/// The chord of the strip's key doing `key` on some criterion.
fn strip_chord(key: &StripKey) -> &'static str {
    chord_of(STRIP_KEYS, &STRIP_STATES, |k| k == key)
}

/// What a button of a criterion's strip says it does, and its key.
fn button_tip(outcome: &Outcome, label: &str) -> (&'static str, &'static str) {
    let text = match outcome {
        Outcome::Toggle(_) if label == "Done" => "Mark the issue done",
        Outcome::Fail(..) => "Mark the issue not done: it goes to Build",
        Outcome::EditComment(_) => "Edit the issue",
        Outcome::Toggle(_) if label == "Pass" => "Mark it passed, and go to the next",
        Outcome::Toggle(_) => "Take the pass back",
        Outcome::Write(_) if label.starts_with("Edit") => "Edit what went wrong",
        // On a fix made: it goes with the next fixes.
        Outcome::Write(_) if label.starts_with("Still") || label.starts_with("Not done") => {
            "Say what is still wrong: it goes with the next fixes"
        }
        Outcome::Write(_) => "Mark it failed and say what went wrong",
        Outcome::Clear(_) => "Take the failure back",
        _ => return ("", ""),
    };
    let same = |k: &StripKey| matches!(k, StripKey::Do(o) if std::mem::discriminant(o) == std::mem::discriminant(outcome));
    (text, chord_of(STRIP_KEYS, &STRIP_STATES, same))
}

/// Write `png` as a screenshot of criterion or comment `id` of feature
/// `slug`, in its data folder (`manual::SHOTS_DIR`); its file's name, or
/// what to tell the user when it can't be written.
fn save_manual_shot(project: &str, slug: &str, id: &str, png: &[u8]) -> Result<String, String> {
    let dir = store::dir(None, project, slug).join(manual::SHOTS_DIR);
    let taken: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => (entries.flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    let name = manual::shot_name(id, &taken);
    let written = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(&name), png));
    if let Err(err) = written {
        tracing::warn!("saving screenshot {}: {err}", dir.join(&name).display());
        return Err(format!("gerdr couldn't save the screenshot: {err}"));
    }
    tracing::info!("screenshot {name} of {project}/{slug} saved");
    Ok(name)
}

/// What the footer says `key` does on `row` of the strip, whose buttons are
/// `buttons`: a button's label when one does it (K3), lowercase.
/// `passed`: the arrows step through passed criteria too.
fn strip_hint(
    key: &StripKey,
    row: &Row,
    buttons: &[(chrome::PageButton, StripKey)],
    passed: bool,
) -> String {
    let done = row.found == Some(Verdict::Pass);
    let words = match key {
        // Its button stands pressed: the key takes it back.
        StripKey::Do(Outcome::Toggle(_)) if done && row.comment => "reopen",
        StripKey::Do(Outcome::Toggle(_)) if done => "take back",
        StripKey::Do(Outcome::Clear(_)) => "take back",
        StripKey::Do(Outcome::Fail(..)) => "not done",
        StripKey::Step(_) => "step",
        StripKey::Passed if passed => "skip passed",
        StripKey::Passed => "show passed",
        StripKey::Close => "back",
        StripKey::OnPage => "page",
        StripKey::Fold => "fold",
        StripKey::Shot => "screenshot",
        StripKey::Keys => "keys",
        _ => {
            let label = (buttons.iter())
                .find(|(_, k)| k == key)
                .map(|(b, _)| b.label.as_str());
            return label.unwrap_or_default().to_lowercase();
        }
    };
    words.to_owned()
}

/// The strip's keys as the feature tab's F1 page lists them, under
/// Manual test's criteria: its own, then while a note is written.
pub(crate) fn f1_rows() -> Vec<(&'static str, String)> {
    let tables = [
        ("on the strip over the app", key_table::f1_rows(STRIP_KEYS)),
        ("writing a note on the strip", key_table::f1_rows(NOTE_KEYS)),
    ];
    let mut rows = Vec::new();
    for (on, table) in tables {
        rows.extend(table.into_iter().map(|(k, w)| (k, format!("{on}: {w}"))));
    }
    rows
}

/// What the footer says `key` does while a note is written.
fn note_hint(key: &StripKey) -> &'static str {
    match key {
        StripKey::Save => "save",
        StripKey::Newline => "new line",
        StripKey::Park => "keep draft",
        StripKey::Discard => "discard",
        _ => "screenshot",
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct CriteriaPopup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_page_is_one_of_this_machine_or_the_set_one() {
        assert!(sandbox_page("http://localhost:3000/rows", None));
        assert!(sandbox_page("http://127.0.0.1:8080", None));
        assert!(sandbox_page("http://[::1]:8080/a", None));
        // Another app's pages, not the sandbox's.
        assert!(!sandbox_page("http://app.localhost:5173/", None));
        assert!(!sandbox_page("https://github.com/x/y", None));
        assert!(!sandbox_page("http://localhostile.com", None));
        let set = Some("http://app.test:8000/home");
        assert!(sandbox_page("http://APP.test:8000/rows?x=1", set));
        assert!(!sandbox_page("http://localhost:3000", set));
        assert!(!sandbox_page("not a page", None));
    }

    fn row(found: Option<Verdict>) -> Row {
        Row {
            id: "AC-1".into(),
            title: "T".into(),
            text: "Given a, when b, then c".into(),
            found,
            note: String::new(),
            sent: false,
            made: false,
            earlier: false,
            retest: None,
            shots: Vec::new(),
            comment: false,
            open: false,
            seen: false,
            planning: false,
            place: String::new(),
        }
    }

    #[test]
    fn an_open_comment_offers_a_screenshot_a_done_one_and_criteria_dont() {
        let shot = |r: &Row| (strip_buttons(0, r, false).iter()).any(|(_, k)| *k == StripKey::Shot);
        let comment = |found| Row {
            comment: true,
            ..row(found)
        };
        assert!(shot(&comment(Some(Verdict::Fail))));
        assert!(!shot(&comment(Some(Verdict::Pass))));
        assert!(!shot(&row(Some(Verdict::Fail))));
        let labels = |selecting| -> Vec<_> {
            (strip_buttons(0, &comment(Some(Verdict::Fail)), selecting).into_iter())
                .map(|(b, _)| b.label)
                .collect()
        };
        assert_eq!(
            labels(false),
            [
                "Edit\u{2026}",
                "Done",
                "Not done",
                "Screenshot",
                "Select on page",
                "Add issue\u{2026}"
            ]
        );
        assert_eq!(labels(true)[4], "Cancel selecting");
    }

    #[test]
    fn a_pass_moves_on_to_the_next_not_passed_going_round() {
        let (pass, fail) = (Some(Verdict::Pass), Some(Verdict::Fail));
        let rows = vec![row(None), row(pass), row(fail), row(None)];
        assert_eq!(first_untried(&rows), 0);
        assert_eq!(step_open(&rows, 0, 1), Some(2));
        assert_eq!(step_open(&rows, 3, 1), Some(0));
        let done = vec![row(pass), row(pass)];
        assert_eq!(step_open(&done, 0, 1), None);
        assert_eq!(first_untried(&done), 0);
    }

    #[test]
    fn stepping_skips_the_passed_going_round() {
        let (pass, fail) = (Some(Verdict::Pass), Some(Verdict::Fail));
        let rows = vec![row(None), row(pass), row(fail), row(pass)];
        assert_eq!(step_open(&rows, 0, 1), Some(2));
        assert_eq!(step_open(&rows, 2, 1), Some(0));
        assert_eq!(step_open(&rows, 0, -1), Some(2));
        // From a passed one, to the next not passed.
        assert_eq!(step_open(&rows, 1, 1), Some(2));
        assert_eq!(step_open(&rows, 3, -1), Some(2));
        // Only the one shown is left, or none: the arrows step through all.
        assert_eq!(step_open(&[row(None), row(pass)], 0, 1), None);
        assert_eq!(step_open(&[row(pass), row(pass)], 0, 1), None);
    }

    #[test]
    fn the_footer_says_the_buttons_words_and_what_a_pressed_one_does() {
        let hints = |r: &Row, passed| -> Vec<(String, String)> {
            let ctx = StripCtx {
                i: 0,
                comment: r.comment,
                found: r.found.is_some(),
            };
            let buttons = strip_buttons(0, r, false);
            key_table::joined(key_table::hints(STRIP_KEYS, &ctx, |k| {
                strip_hint(k, r, &buttons, passed)
            }))
        };
        let said = |h: &[(String, String)], keys: &str| {
            (h.iter()).find(|(k, _)| k == keys).map(|(_, w)| w.clone())
        };
        let untried = hints(&row(None), false);
        assert_eq!(said(&untried, "Space").as_deref(), Some("pass"));
        assert_eq!(said(&untried, "F").as_deref(), Some("fail\u{2026}"));
        assert_eq!(said(&untried, "Up / Down").as_deref(), Some("step"));
        assert_eq!(said(&untried, "P").as_deref(), Some("show passed"));
        assert_eq!(said(&untried, "C").as_deref(), Some("add issue\u{2026}"));
        assert_eq!(said(&untried, "Esc").as_deref(), Some("back"));
        assert_eq!(said(&untried, "Del"), None);
        let passed = hints(&row(Some(Verdict::Pass)), true);
        assert_eq!(said(&passed, "Space").as_deref(), Some("take back"));
        assert_eq!(said(&passed, "Del").as_deref(), Some("take back"));
        assert_eq!(said(&passed, "P").as_deref(), Some("skip passed"));
        let failed = hints(&row(Some(Verdict::Fail)), false);
        assert_eq!(said(&failed, "Space").as_deref(), Some("pass"));
        assert_eq!(said(&failed, "F").as_deref(), Some("edit note\u{2026}"));
        let issue = Row {
            comment: true,
            ..row(Some(Verdict::Fail))
        };
        let open = hints(&issue, false);
        assert_eq!(said(&open, "Space").as_deref(), Some("done"));
        assert_eq!(said(&open, "F").as_deref(), Some("not done"));
        // Every hint says something.
        assert!(untried.iter().chain(&open).all(|(_, w)| !w.is_empty()));
    }

    #[test]
    fn buttons_say_their_keys() {
        assert_eq!(button_tip(&Outcome::Toggle(0), "Pass").1, "Space");
        assert_eq!(button_tip(&Outcome::Write(0), "Fail\u{2026}").1, "F");
        assert_eq!(button_tip(&Outcome::Clear(0), "Fail").1, "Del");
        assert_eq!(shots_text(2), "2 screenshots");
    }

    #[test]
    fn the_strips_keys_are_one_table_its_tooltips_read() {
        key_table::check(STRIP_KEYS, &STRIP_STATES);
        key_table::check(NOTE_KEYS, &[()]);
        let press = |ctx: &StripCtx, chord: &str| {
            let (mods, sym) = crate::keys::hint_key(chord).unwrap();
            key_table::press(STRIP_KEYS, ctx, &mods, sym)
        };
        let [untried, tried, comment] = &STRIP_STATES;
        assert_eq!(
            press(tried, "Enter"),
            Some(StripKey::Do(Outcome::Toggle(0)))
        );
        assert_eq!(press(untried, "F"), Some(StripKey::Do(Outcome::Write(0))));
        assert_eq!(
            press(comment, "F"),
            Some(StripKey::Do(Outcome::Fail(0, String::new())))
        );
        // Del clears a criterion tried, not a comment or one not tried.
        assert_eq!(press(tried, "Del"), Some(StripKey::Do(Outcome::Clear(0))));
        assert_eq!(press(untried, "Del"), None);
        assert_eq!(press(comment, "Del"), None);
        // A press gives `f` and `c` as their own symbols, no Shift (K8).
        let bare = ModifiersState::default();
        assert!(key_table::press(STRIP_KEYS, untried, &bare, Keysym::c).is_some());
        // Presses that worked before the table still do.
        assert_eq!(press(untried, "Shift+Esc"), Some(StripKey::Close));
        assert_eq!(press(untried, "Alt+Shift+Down"), Some(StripKey::Fold));
        assert_eq!(press(untried, "Ctrl+Super+O"), Some(StripKey::OnPage));
        let alt = ModifiersState {
            alt: true,
            ..Default::default()
        };
        let kp = key_table::press(STRIP_KEYS, untried, &alt, Keysym::KP_Down);
        assert_eq!(kp, Some(StripKey::Fold));
        assert_eq!(strip_chord(&StripKey::AddComment), "C");
        assert_eq!(strip_chord(&StripKey::Select), "S");
        assert_eq!(
            key_table::press(STRIP_KEYS, untried, &bare, Keysym::s),
            Some(StripKey::Select)
        );
        assert_eq!(strip_chord(&StripKey::Fold), "Alt+Down");
        // F1 lists them on the feature tab's keys page, with the note's.
        assert_eq!(press(untried, "F1"), Some(StripKey::Keys));
        let listed = f1_rows();
        let on = |key: &str, start: &str| {
            (listed.iter()).any(|(k, w)| *k == key && w.starts_with(start))
        };
        assert!(on("P", "on the strip over the app: "));
        assert!(on("Alt+C", "writing a note on the strip: "));
        assert!(!(listed.iter()).any(|(k, _)| *k == "Ctrl+PgUp"), "an alias");
        // Up / Down step, as do Ctrl+PgUp / Ctrl+PgDn and the keypad's.
        assert_eq!(press(untried, "Down"), Some(StripKey::Step(1)));
        assert_eq!(press(tried, "Ctrl+PgUp"), Some(StripKey::Step(-1)));
        assert_eq!(
            key_table::press(STRIP_KEYS, untried, &bare, Keysym::KP_Up),
            Some(StripKey::Step(-1))
        );
        assert_eq!(
            chord_of(NOTE_KEYS, &[()], |k| *k == StripKey::Save),
            "Enter"
        );
    }
}
