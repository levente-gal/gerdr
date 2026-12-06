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

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    reexports::calloop::timer::{TimeoutAction, Timer},
    utils::{Logical, Point},
};

use crate::{
    Gerdr, chrome,
    chrome::{CriteriaStripView, StripHit, StripTag},
    feature::{
        Stage,
        manual::{self, Criterion, Verdict},
        store,
    },
    features::stages::manual_test::{Outcome, Row},
    features::{PanelOutcome, criterion_buttons, criterion_details, marks_criteria},
    ui::key_table::{self, Binding},
    ui::text_field::TextField,
    ui::tooltip::Tooltip,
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

impl Gerdr {
    /// Where the strip shows now, if it does: on the shown tab's web pane at
    /// a sandbox's page (the focused one first), in a feature's workspace at
    /// Manual test with criteria.
    fn criteria_target(&self) -> Option<Target> {
        let tab = self.tab()?;
        if tab.is_feature() {
            return None;
        }
        let project = self.project.clone()?;
        let feature = self.workspace_feature(self.active_workspace)?;
        if !marks_criteria(feature, Stage::ManualTest)
            || self
                .engine
                .features
                .criteria(&project, &feature.slug)
                .is_empty()
        {
            return None;
        }
        let set =
            (self.engine.projects.project(&project)).and_then(|p| p.workflow.sandbox_url.clone());
        let sandbox = |id: u32| {
            (tab.panes.iter())
                .find(|p| p.id == id)
                .and_then(|p| p.app_command.as_deref())
                .is_some_and(|url| crate::is_web_link(url) && sandbox_page(url, set.as_deref()))
        };
        let rects = tab.shown_rects(self.content_rect());
        let focused = tab.focused_id();
        let (pane, rect) = (rects.iter())
            .find(|(id, _)| Some(*id) == focused && sandbox(*id))
            .or_else(|| rects.iter().find(|(id, _)| sandbox(*id)))
            .copied()?;
        Some(Target {
            pane,
            rect,
            project,
            slug: feature.slug.clone(),
        })
    }

    /// Whether the strip shows over a page of feature `slug` of `project`.
    pub(crate) fn strip_shows(&self, project: &str, slug: &str) -> bool {
        (self.criteria_target()).is_some_and(|t| t.project == project && t.slug == slug)
    }

    /// The strip of feature `slug` of `project` shows its row `i`, the next
    /// time it shows.
    pub(crate) fn show_on_strip(&mut self, project: &str, slug: &str, i: usize) {
        let key = (project.to_owned(), slug.to_owned());
        self.criteria_strip.at.insert(key, i);
    }

    /// Take a screenshot of the page under feature `slug`'s strip, for the
    /// row it shows (a comment just added, by `show_on_strip`).
    pub(crate) fn strip_shot(&mut self, project: &str, slug: &str) {
        match self.criteria_target() {
            Some(t) if t.project == project && t.slug == slug => self.criterion_shot(&t),
            _ => self.show_warning("The app's page is gone: no screenshot taken".into()),
        }
    }

    /// The rows of the strip's feature, and the one it shows.
    fn strip_rows(&self, target: &Target) -> Option<(Vec<Row>, usize)> {
        let feature = self.feature(&target.project, &target.slug)?;
        let rows = self.criterion_rows(feature);
        if rows.is_empty() {
            return None;
        }
        let at = (self.criteria_strip.at.get(&target.key()).copied())
            .unwrap_or_else(|| first_untried(&rows))
            .min(rows.len() - 1);
        Some((rows, at))
    }

    /// What the strip shows, if it does.
    pub(crate) fn criteria_strip_view(&self) -> Option<CriteriaStripView> {
        let target = self.criteria_target()?;
        let (rows, i) = self.strip_rows(&target)?;
        let row = &rows[i];
        let strip = &self.criteria_strip;
        let draft = (strip.drafts.get(&target.key())).filter(|d| d.criterion.id == row.id);
        let saved = row.shots.len();
        let waiting = (strip.shot.as_ref()).is_some_and(|w| w.feature == target.key());
        let shots = match waiting {
            true => "taking a screenshot\u{2026}".to_owned(),
            false => shots_text(draft.map_or(saved, |d| saved + d.shots.len())),
        };
        let sends = self
            .feature(&target.project, &target.slug)
            .is_some_and(|f| !f.posts_review());
        let state = match (row.made, row.sent) {
            (true, _) => "fix made: try again",
            (false, true) => crate::feature::review_import::sent_word(false, row.planning),
            // The next fixes send it (`manual::unsent`).
            (false, false) if sends && row.found == Some(Verdict::Fail) => "to fix",
            (false, false) => "",
        };
        let keys = self.criteria_strip_has_keys();
        let selecting = self.strip_selecting(&target);
        let hints = match (keys, draft.is_some()) {
            (false, _) => Vec::new(),
            (true, true) => key_table::joined(key_table::hints(NOTE_KEYS, &(), |k| {
                note_hint(k).to_owned()
            })),
            (true, false) => {
                let ctx = StripCtx {
                    i,
                    comment: row.comment,
                    found: row.found.is_some(),
                };
                let buttons = strip_buttons(i, row, selecting);
                let passed = self.engine.projects.criteria_passed;
                key_table::joined(key_table::hints(STRIP_KEYS, &ctx, |k| {
                    strip_hint(k, row, &buttons, passed)
                }))
            }
        };
        Some(CriteriaStripView {
            pane: target.rect,
            folded: self.engine.projects.criteria_folded && draft.is_none(),
            open: strip.open || keys,
            place: format!("{} \u{b7} {}/{}", row.id, i + 1, rows.len()),
            title: row.title.clone(),
            tag: match row.found {
                None => StripTag::NotRun,
                Some(Verdict::Pass) => StripTag::Passed,
                Some(Verdict::Fail) => StripTag::Failed,
            },
            state: state.to_owned(),
            // A one-line comment's text is its title: not said twice.
            steps: criterion_details(row)
                .lines()
                .filter(|l| !l.is_empty() && *l != row.title)
                .map(str::to_owned)
                .collect(),
            note: row.note.clone(),
            field: draft.map(|d| d.field.line()),
            shots,
            buttons: (strip_buttons(i, row, selecting).into_iter())
                .map(|(button, _)| (button.label, button.style))
                .collect(),
            steps_through: rows.len() > 1,
            passed: self.engine.projects.criteria_passed,
            hover: strip.hover,
            keys,
            hints,
        })
    }

    /// Whether a selection on a page waits for `target`'s feature.
    fn strip_selecting(&self, target: &Target) -> bool {
        (self.criteria_strip.select.as_ref()).is_some_and(|w| w.feature == target.key())
    }

    /// The strip as the last frame drew it, while it shows.
    fn criteria_strip_drawn(&self) -> Option<&chrome::StripLayout> {
        let drawn = self.chrome.drawn().criteria_strip.as_ref();
        drawn.filter(|_| self.criteria_strip_view().is_some())
    }

    /// What of the strip is at `pos`, if it is there.
    pub(crate) fn criteria_strip_hit(&self, pos: Point<f64, Logical>) -> Option<StripHit> {
        self.criteria_strip_drawn()?.hit(pos)
    }

    /// Whether the strip has the keys: given them, over the pane it was
    /// given them on.
    pub(crate) fn criteria_strip_has_keys(&self) -> bool {
        let Some(pane) = self.criteria_strip.keys else {
            return false;
        };
        self.criteria_target().is_some_and(|t| t.pane == pane)
    }

    /// The keys go back to the app from the strip, if it had them. A note
    /// being written stays, to go on with.
    pub(crate) fn drop_criteria_keys(&mut self) {
        self.criteria_strip.keys = None;
    }

    /// Give the strip the keys, unfolded, or give them back to the app.
    pub(crate) fn toggle_criteria_keys(&mut self) {
        if self.criteria_strip_has_keys() {
            return self.drop_criteria_keys();
        }
        let Some(target) = self.criteria_target() else {
            return self.show_warning(
                "No sandbox app with criteria to try shows here: open it from Manual test".into(),
            );
        };
        self.set_criteria_folded(false);
        self.criteria_strip.keys = Some(target.pane);
        self.stop_key_repeat();
    }

    /// Fold the strip to its chip, or unfold it; kept in `state.json`.
    fn set_criteria_folded(&mut self, folded: bool) {
        if self.engine.projects.criteria_folded != folded {
            self.engine.projects.criteria_folded = folded;
            self.engine.projects.save();
        }
        if folded {
            self.drop_criteria_keys();
        }
    }

    /// The note being written on the strip shown, while one is.
    pub(crate) fn criteria_field_mut(&mut self) -> Option<&mut TextField> {
        let key = self.criteria_target()?.key();
        Some(&mut self.criteria_strip.drafts.get_mut(&key)?.field)
    }

    /// The pointer moved to `pos` over the strip: what is under it lights up,
    /// with its tooltip.
    pub(crate) fn criteria_strip_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let layout = self.criteria_strip_drawn()?.clone();
        let hit = layout.hit(pos);
        self.criteria_strip.hover = hit;
        let hit = hit?;
        let rect = layout.rect_of(hit)?;
        let (text, key): (String, &str) = match hit {
            StripHit::Prev | StripHit::Next => {
                let next = hit == StripHit::Next;
                let text = match (next, self.engine.projects.criteria_passed) {
                    (false, true) => "Previous criterion",
                    (true, true) => "Next criterion",
                    (false, false) => "Previous criterion not passed",
                    (true, false) => "Next criterion not passed",
                };
                (
                    text.into(),
                    strip_chord(&StripKey::Step(if next { 1 } else { -1 })),
                )
            }
            StripHit::Passed => (
                match self.engine.projects.criteria_passed {
                    true => "Skip passed criteria",
                    false => "Step through passed criteria too",
                }
                .into(),
                strip_chord(&StripKey::Passed),
            ),
            StripHit::Title => ("Show its steps, or hide them".into(), ""),
            StripHit::Page => (
                "Show it on Manual test's page".into(),
                strip_chord(&StripKey::OnPage),
            ),
            StripHit::Fold => (
                "Fold the criteria to a chip".into(),
                strip_chord(&StripKey::Fold),
            ),
            StripHit::Chip => ("Unfold the criteria".into(), ""),
            StripHit::Shot => (
                "Add a screenshot of the page to the note".into(),
                strip_chord(&StripKey::Shot),
            ),
            StripHit::Done => (
                "Save the note".into(),
                chord_of(NOTE_KEYS, &[()], |k| *k == StripKey::Save),
            ),
            StripHit::Button(b) => {
                let target = self.criteria_target()?;
                let (rows, i) = self.strip_rows(&target)?;
                let selecting = self.strip_selecting(&target);
                let (button, does) = strip_buttons(i, &rows[i], selecting).into_iter().nth(b)?;
                match does {
                    StripKey::Do(outcome) => {
                        let (text, key) = button_tip(&outcome, &button.label);
                        (text.into(), key)
                    }
                    StripKey::Shot => (
                        "Add a screenshot of the page to the issue".into(),
                        strip_chord(&StripKey::Shot),
                    ),
                    StripKey::Select if selecting => {
                        ("Stop selecting".into(), strip_chord(&StripKey::Select))
                    }
                    StripKey::Select => (
                        "Select an area of the app to add an issue on".into(),
                        strip_chord(&StripKey::Select),
                    ),
                    _ => (
                        "Add an issue of your own: what should change".into(),
                        strip_chord(&StripKey::AddComment),
                    ),
                }
            }
            StripHit::Field | StripHit::Panel | StripHit::Hint(_) => return None,
        };
        if text.is_empty() {
            return None;
        }
        let mut tip = Tooltip::new(&text, rect);
        tip.key = (!key.is_empty()).then(|| key.to_owned());
        Some(tip)
    }

    /// A left click at `pos` on the strip.
    pub(crate) fn criteria_strip_click(&mut self, pos: Point<f64, Logical>) {
        let Some(hit) = self.criteria_strip_hit(pos) else {
            return;
        };
        // A key hint presses its key.
        if let StripHit::Hint(i) = hit {
            let keys = (self.criteria_strip_view()).and_then(|v| v.hints.get(i).cloned());
            if let Some((keys, _)) = keys {
                self.press_hint(crate::overlay::Overlay::Criteria, &keys, pos);
            }
            return;
        }
        self.criteria_strip_press(hit);
    }

    /// What `hit` on the strip does when pressed.
    fn criteria_strip_press(&mut self, hit: StripHit) {
        let Some(target) = self.criteria_target() else {
            return;
        };
        match hit {
            StripHit::Prev => self.step_criterion(&target, -1),
            StripHit::Next => self.step_criterion(&target, 1),
            StripHit::Title => self.criteria_strip.open = !self.criteria_strip.open,
            StripHit::Button(b) => {
                let Some((rows, i)) = self.strip_rows(&target) else {
                    return;
                };
                let selecting = self.strip_selecting(&target);
                let outcome = match strip_buttons(i, &rows[i], selecting).into_iter().nth(b) {
                    Some((_, StripKey::Do(outcome))) => outcome,
                    Some((_, StripKey::AddComment)) => {
                        if self.keep_strip_note(&target) {
                            self.ask_add_comment(&target.project, &target.slug);
                        }
                        return;
                    }
                    Some((_, StripKey::Shot)) => return self.criterion_shot(&target),
                    Some((_, StripKey::Select)) => {
                        if self.keep_strip_note(&target) {
                            self.strip_select(&target);
                        }
                        return;
                    }
                    _ => return,
                };
                // A note being written is saved before what changes the
                // criterion's result; Fail… goes on with it.
                if !matches!(outcome, Outcome::Write(_)) && !self.keep_strip_note(&target) {
                    return;
                }
                self.strip_outcome(&target, outcome);
            }
            StripHit::Page => {
                if self.keep_strip_note(&target) {
                    self.criterion_on_page(&target);
                }
            }
            StripHit::Fold => {
                if self.keep_strip_note(&target) {
                    self.set_criteria_folded(true);
                }
            }
            StripHit::Chip => self.set_criteria_folded(false),
            StripHit::Passed => self.toggle_criteria_passed(),
            // The caret goes where the click is (see `press_field`).
            StripHit::Field => self.criteria_strip.keys = Some(target.pane),
            StripHit::Shot => self.criterion_shot(&target),
            StripHit::Done => _ = self.keep_strip_note(&target),
            StripHit::Panel | StripHit::Hint(_) => {}
        }
    }

    /// Show criterion `by` from the one shown, going round; a note being
    /// written is saved first.
    fn step_criterion(&mut self, target: &Target, by: isize) {
        if !self.keep_strip_note(target) {
            return;
        }
        let Some((rows, i)) = self.strip_rows(target) else {
            return;
        };
        let n = rows.len() as isize;
        let to = (!self.engine.projects.criteria_passed)
            .then(|| step_open(&rows, i, by))
            .flatten()
            .unwrap_or_else(|| (i as isize + by).rem_euclid(n) as usize);
        self.criteria_strip.at.insert(target.key(), to);
    }

    /// The strip's arrows step through passed criteria too, or skip them
    /// again; kept in `state.json`.
    fn toggle_criteria_passed(&mut self) {
        self.engine.projects.criteria_passed = !self.engine.projects.criteria_passed;
        self.engine.projects.save();
    }

    /// Show the criterion shown on Manual test's page.
    fn criterion_on_page(&mut self, target: &Target) {
        let Some((_, i)) = self.strip_rows(target) else {
            return;
        };
        self.drop_criteria_keys();
        self.open_feature_at(&target.project, &target.slug, Stage::ManualTest);
        if (self.ui.overlays.feature_tab.panel.as_ref())
            .is_some_and(|p| p.project == target.project && p.slug == target.slug)
        {
            self.select_criterion(i);
        }
    }

    /// List every key on the feature tab (its F1 page), where the strip's
    /// are under Manual test's criteria.
    fn strip_keys_page(&mut self, target: &Target) {
        self.drop_criteria_keys();
        self.open_feature_at(&target.project, &target.slug, Stage::ManualTest);
        if let Some(panel) = (self.ui.overlays.feature_tab).on_mut(&target.project, &target.slug) {
            panel.show_keys();
        }
    }

    /// Whether the strip's feature can be changed here: one another machine
    /// writes is taken over first, which a press then waits for.
    fn strip_writes(&mut self, target: &Target) -> bool {
        if self.feature_writer(&target.project, &target.slug).is_some() {
            self.take_feature(&target.project, &target.slug, None);
            return false;
        }
        if self
            .feature_reading(&target.project, &target.slug)
            .is_none()
        {
            let title = (self.feature(&target.project, &target.slug)).map(|f| f.title.clone());
            self.engine.probe_feature(&target.project, &target.slug);
            self.show_warning(format!(
                "Still reading the code of \u{201c}{}\u{201d}; try again in a moment",
                title.unwrap_or_default()
            ));
            return false;
        }
        true
    }

    /// Do what a criterion's button on the strip asked.
    fn strip_outcome(&mut self, target: &Target, outcome: Outcome) {
        let key = target.key();
        match outcome {
            Outcome::Write(i) => {
                let Some(c) = self
                    .engine
                    .features
                    .criteria(&target.project, &target.slug)
                    .get(i)
                    .cloned()
                else {
                    return;
                };
                if !self.strip_writes(target) {
                    return;
                }
                self.write_strip_note(target, c);
            }
            Outcome::Toggle(i) => {
                if !self.strip_writes(target) {
                    return;
                }
                self.apply_manual_test_on(&target.project, &target.slug, Outcome::Toggle(i));
                // Passed, the next not passed is up: not tried or failed.
                if let Some((rows, _)) = self.strip_rows(target)
                    && rows.get(i).is_some_and(|r| r.found == Some(Verdict::Pass))
                    && let Some(next) = step_open(&rows, i, 1)
                {
                    self.criteria_strip.at.insert(key, next);
                }
            }
            Outcome::Clear(i) => {
                if self.strip_writes(target) {
                    self.apply_manual_test_on(&target.project, &target.slug, Outcome::Clear(i));
                }
            }
            // A comment's Not done; editing it opens its dialog.
            outcome @ (Outcome::Fail(..) | Outcome::EditComment(_)) => {
                if self.strip_writes(target) {
                    self.apply_manual_test_on(&target.project, &target.slug, outcome);
                }
            }
            Outcome::MarkPassed
            | Outcome::SendFailures
            | Outcome::MakeFixes
            | Outcome::DeleteComment(_) => {}
        }
    }

    /// Start writing the note of criterion `c` on the strip, from what went
    /// wrong as saved; one being written goes on.
    fn write_strip_note(&mut self, target: &Target, c: Criterion) {
        let key = target.key();
        if (self.criteria_strip.drafts.get(&key)).is_some_and(|d| d.criterion == c) {
            self.criteria_strip.keys = Some(target.pane);
            return;
        }
        // One on another criterion is saved first, never dropped.
        if !self.keep_strip_note(target) {
            return;
        }
        if (self.criteria_strip.parked.get(&key)).is_some_and(|d| d.criterion == c)
            && let Some(mut draft) = self.criteria_strip.parked.remove(&key)
        {
            draft.had_keys = self.criteria_strip_has_keys();
            self.criteria_strip.drafts.insert(key, draft);
            self.criteria_strip.keys = Some(target.pane);
            self.stop_key_repeat();
            return;
        }
        let note = (self.feature(&target.project, &target.slug))
            .and_then(|f| manual::check(f.manual.as_ref(), &c))
            .filter(|k| k.state == Verdict::Fail)
            .map(|k| k.note.clone())
            .unwrap_or_default();
        let field = TextField::multiline(&note);
        let had_keys = self.criteria_strip_has_keys();
        self.criteria_strip.drafts.insert(
            key,
            Draft {
                criterion: c,
                field,
                shots: Vec::new(),
                had_keys,
            },
        );
        self.criteria_strip.keys = Some(target.pane);
        self.stop_key_repeat();
    }

    /// Esc on the strip's note: put away unsaved, for the next note on the
    /// same criterion; with nothing written or taken, it just closes.
    fn park_strip_note(&mut self, target: &Target) {
        let key = target.key();
        let Some(draft) = self.criteria_strip.drafts.remove(&key) else {
            return;
        };
        if !draft.had_keys {
            self.drop_criteria_keys();
        }
        if !draft.field.trim().is_empty() || !draft.shots.is_empty() {
            self.criteria_strip.parked.insert(key, draft);
        }
    }

    /// Stop writing the strip's note, saving it as the criterion's failure if
    /// one was written; false when it can't be yet, and goes on being
    /// written. With nothing written and no screenshot, the criterion stays
    /// as it was.
    fn keep_strip_note(&mut self, target: &Target) -> bool {
        let key = target.key();
        let Some(draft) = self.criteria_strip.drafts.get(&key) else {
            return true;
        };
        let note = draft.field.trim().to_owned();
        if note.is_empty() && !draft.shots.is_empty() {
            self.show_warning("Say what went wrong first: the screenshot goes with it".into());
            return false;
        }
        if !note.is_empty() && !self.strip_writes(target) {
            return false;
        }
        let Some(draft) = self.criteria_strip.drafts.remove(&key) else {
            return true;
        };
        if !draft.had_keys {
            self.drop_criteria_keys();
        }
        if note.is_empty() {
            return true;
        }
        let i = (self
            .engine
            .features
            .criteria(&target.project, &target.slug)
            .iter())
        .position(|c| *c == draft.criterion);
        let Some(i) = i else {
            // The brief changed under it: the note isn't lost.
            self.criteria_strip.drafts.insert(key, draft);
            self.show_warning("That criterion changed in the brief; copy the note over".into());
            return false;
        };
        self.apply_manual_test_on(&target.project, &target.slug, Outcome::Fail(i, note));
        if !draft.shots.is_empty() {
            let added = (self.feature_mut(&target.project, &target.slug))
                .is_some_and(|f| manual::add_shots(&mut f.manual, &draft.criterion, &draft.shots));
            if added {
                self.save_feature(&target.project, &target.slug);
            } else {
                tracing::warn!(
                    "screenshots of {} in {}/{} kept on no failure",
                    draft.criterion.id,
                    target.project,
                    target.slug
                );
            }
        }
        true
    }

    /// Ask the strip's page for a screenshot, for the note of the criterion
    /// shown: one is started if none is written. A comment says what is
    /// wrong itself: the screenshot goes to it, while it is open.
    fn criterion_shot(&mut self, target: &Target) {
        if self.criteria_strip.shot.is_some() {
            return self.show_warning("Still taking the last screenshot".into());
        }
        let Some((_, i)) = self.strip_rows(target) else {
            return;
        };
        let Some(c) = self
            .engine
            .features
            .criteria(&target.project, &target.slug)
            .get(i)
            .cloned()
        else {
            return;
        };
        let open = (self.feature(&target.project, &target.slug))
            .and_then(|f| manual::check(f.manual.as_ref(), &c))
            .is_some_and(|k| k.state == Verdict::Fail);
        if c.comment && !open {
            return self.show_warning(format!(
                "{} is done: press Not done to add a screenshot to it",
                c.id
            ));
        }
        if !self.strip_writes(target) {
            return;
        }
        if !self.capture_web_pane(target.pane) {
            return self.show_warning(
                "This page can't be captured: its browser runs without gerdr's extension".into(),
            );
        }
        if !c.comment {
            self.write_strip_note(target, c.clone());
        }
        let since = Instant::now();
        self.criteria_strip.shot = Some(ShotWait {
            pane: target.pane,
            feature: target.key(),
            criterion: c,
            since,
        });
        let wait = move |_, _: &mut (), gerdr: &mut Gerdr| {
            if (gerdr.criteria_strip.shot.as_ref()).is_some_and(|w| w.since == since) {
                gerdr.criteria_strip.shot = None;
                tracing::warn!("no screenshot came in {SHOT_WAIT:?}");
                gerdr.show_warning("The page sent no screenshot; try again".into());
            }
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(SHOT_WAIT), wait)
        {
            tracing::warn!("screenshot wait: {err}");
        }
    }

    /// What `pane`'s page showed came back, as a PNG or why there is none.
    /// One nobody waits for any more (it came after `SHOT_WAIT`, said then)
    /// is dropped.
    pub(crate) fn web_pane_shot(&mut self, pane: u32, shot: Result<Vec<u8>, String>) {
        let Some(wait) = (self.criteria_strip.shot.take()).filter(|w| w.pane == pane) else {
            return;
        };
        let png = match shot {
            Ok(png) => png,
            Err(why) => {
                tracing::warn!("screenshot of pane {pane}: {why}");
                return self.show_error(format!("The screenshot failed: {why}"));
            }
        };
        let (project, slug) = &wait.feature;
        let name = match save_manual_shot(project, slug, &wait.criterion.id, &png) {
            Ok(name) => name,
            Err(why) => return self.show_error(why),
        };
        let id = wait.criterion.id.clone();
        match self.criteria_strip.drafts.get_mut(&wait.feature) {
            Some(draft) if draft.criterion == wait.criterion => draft.shots.push(name),
            // Its note was saved meanwhile: it goes with the failure.
            _ => {
                let added = (self.feature_mut(project, slug))
                    .is_some_and(|f| manual::add_shots(&mut f.manual, &wait.criterion, &[name]));
                if !added {
                    return self.show_warning(format!(
                        "The screenshot of {id} is saved, but {id} isn't failed to keep it"
                    ));
                }
                let (project, slug) = (project.clone(), slug.clone());
                self.save_feature(&project, &slug);
            }
        }
        self.show_success(format!("Screenshot added to {id}"));
    }

    /// Select on page, pressed on the strip: let the user select an area of
    /// its page, by its browser's extension; or, while a selection waits,
    /// stop it.
    fn strip_select(&mut self, target: &Target) {
        if let Some(wait) = self.criteria_strip.select.take() {
            // The page says `cancelled`, which nobody waits for now.
            self.unselect_web_pane(wait.pane);
            if wait.feature == target.key() {
                return;
            }
        }
        if !self.strip_writes(target) {
            return;
        }
        if !self.select_web_pane(target.pane) {
            return self.show_warning(
                "This page can't be selected on: its browser runs without gerdr's extension".into(),
            );
        }
        self.criteria_strip.select = Some(SelectWait {
            pane: target.pane,
            feature: target.key(),
        });
        // Esc and the pointer go to the page while it selects.
        self.drop_criteria_keys();
        self.focus_pane(|_| Some(target.pane));
    }

    /// The user selected an area of `pane`'s page, at `url`: the comment
    /// dialog opens with it, and its PNG, `shot`, or says why there is none.
    pub(crate) fn page_selected(
        &mut self,
        pane: u32,
        url: String,
        rect: manual::Area,
        elements: Vec<manual::Picked>,
        shot: Result<Vec<u8>, String>,
    ) {
        // Nobody waits for one stopped here (Cancel selecting, its tab
        // closed) that the page sent before it heard: dropped (E7).
        let Some(wait) = (self.criteria_strip.select).take_if(|w| w.pane == pane) else {
            return tracing::warn!("a selection on pane {pane} came unasked: dropped");
        };
        let (project, slug) = wait.feature;
        let Some(feature) = self.feature(&project, &slug) else {
            return tracing::warn!("a selection for {project}/{slug}, gone: dropped");
        };
        let (title, dir) = (feature.title.clone(), feature.dir.clone());
        if !marks_criteria(feature, Stage::ManualTest) {
            tracing::warn!("a selection for {project}/{slug}, not at Manual test: dropped");
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} isn't at Manual test now: the selection isn't kept"
            ));
        }
        let png = match shot {
            Ok(png) => png,
            Err(why) => {
                tracing::warn!("the selection's screenshot on pane {pane}: {why}");
                return self.show_error(format!("The selection's screenshot failed: {why}"));
            }
        };
        let place = manual::Place {
            url,
            rect,
            elements,
        }
        .kept(&dir);
        // One open on something else keeps what it holds as its draft.
        if self.ui.overlays.finding.is_some() {
            self.apply_finding_dialog(
                crate::features::stages::finding_dialog::FindingDialogOutcome::Cancel,
            );
        }
        self.ask_add_comment(&project, &slug);
        if let Some(dialog) =
            (self.ui.overlays.finding.as_mut()).filter(|d| d.project == project && d.slug == slug)
        {
            dialog.pick = Some(Box::new(Pick { place, png }));
            // The area's PNG is its screenshot.
            dialog.shot = None;
        }
    }

    /// Selecting on `pane`'s page stopped with nothing selected, for
    /// `reason`: `cancelled` by the user, `navigated` away, or `error: …`.
    pub(crate) fn page_unselected(&mut self, pane: u32, reason: &str) {
        if (self.criteria_strip.select)
            .take_if(|w| w.pane == pane)
            .is_none()
        {
            return;
        }
        match reason {
            "cancelled" => {}
            "navigated" => self.show_warning("Selecting stopped: the page changed".into()),
            _ => {
                let why = reason.strip_prefix("error: ").unwrap_or(reason);
                tracing::warn!("selecting on pane {pane}: {why}");
                self.show_error(format!("Selecting failed: {why}"));
            }
        }
    }

    /// `pane`'s tab closed: a selection it was asked for won't come.
    pub(crate) fn page_closed(&mut self, pane: u32) {
        (self.criteria_strip.select).take_if(|w| w.pane == pane);
    }

    /// A selection waiting on a page stops once its feature left Manual test,
    /// or is gone from here: the page drops its overlay, and its `cancelled`
    /// finds nothing waiting (C6). Run with the stage agents' tick.
    pub(crate) fn select_tick(&mut self) {
        let Some(wait) = &self.criteria_strip.select else {
            return;
        };
        let (project, slug) = &wait.feature;
        let feature = self.feature(project, slug);
        if feature.is_some_and(|f| marks_criteria(f, Stage::ManualTest)) {
            return;
        }
        let title = feature.map(|f| f.title.clone());
        let Some(wait) = self.criteria_strip.select.take() else {
            return;
        };
        self.unselect_web_pane(wait.pane);
        let (project, slug) = wait.feature;
        tracing::info!(
            "selecting on pane {} stopped: {project}/{slug} left Manual test",
            wait.pane
        );
        if let Some(title) = title {
            self.show_warning(format!(
                "Selecting stopped: \u{201c}{title}\u{201d} isn't at Manual test now"
            ));
        }
    }

    /// Keep `pick` on comment `id` of feature `slug`, just added: where on
    /// the page it is, and its PNG as the comment's screenshot. One that
    /// can't be written is said, the place kept still.
    pub(crate) fn keep_pick(&mut self, project: &str, slug: &str, id: &str, pick: Pick) {
        let shot = save_manual_shot(project, slug, id, &pick.png);
        let c = (self.engine.features.criteria(project, slug).iter())
            .find(|c| c.id == id)
            .cloned();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if !manual::set_place(&mut f.manual, id, pick.place) {
            tracing::warn!("comment {id} of {project}/{slug} gone: its place isn't kept");
        }
        if let (Ok(name), Some(c)) = (&shot, &c)
            && !manual::add_shots(&mut f.manual, c, std::slice::from_ref(name))
        {
            tracing::warn!("screenshot {name} of {project}/{slug} kept on no comment {id}");
        }
        self.save_feature(project, slug);
        self.sync_feature_page();
        if let Err(why) = shot {
            self.show_error(why);
        }
    }

    /// A key while the strip has the keys.
    pub(crate) fn criteria_strip_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) {
        let Some(target) = self.criteria_target() else {
            return self.drop_criteria_keys();
        };
        if self.criteria_strip.drafts.contains_key(&target.key()) {
            match key_table::press(NOTE_KEYS, &(), mods, sym) {
                Some(StripKey::Save) => _ = self.keep_strip_note(&target),
                Some(StripKey::Newline) => {
                    if let Some(field) = self.criteria_field_mut() {
                        field.newline();
                    }
                }
                Some(StripKey::Park) => self.park_strip_note(&target),
                Some(StripKey::Discard) => {
                    self.criteria_strip.parked.remove(&target.key());
                    let draft = self.criteria_strip.drafts.remove(&target.key());
                    if draft.is_some_and(|d| !d.had_keys) {
                        self.drop_criteria_keys();
                    }
                }
                Some(StripKey::Shot) => self.criterion_shot(&target),
                _ => {
                    if let Some(field) = self.criteria_field_mut() {
                        field.key(mods, sym, typed);
                    }
                }
            }
            return;
        }
        let Some((rows, i)) = self.strip_rows(&target) else {
            return;
        };
        let ctx = StripCtx {
            i,
            comment: rows[i].comment,
            found: rows[i].found.is_some(),
        };
        match key_table::press(STRIP_KEYS, &ctx, mods, sym) {
            Some(StripKey::Do(outcome)) => self.strip_outcome(&target, outcome),
            Some(StripKey::AddComment) => self.ask_add_comment(&target.project, &target.slug),
            Some(StripKey::Close) => self.drop_criteria_keys(),
            Some(StripKey::OnPage) => self.criterion_on_page(&target),
            Some(StripKey::Fold) => self.set_criteria_folded(true),
            Some(StripKey::Passed) => self.toggle_criteria_passed(),
            Some(StripKey::Shot) => self.criterion_shot(&target),
            Some(StripKey::Select) => self.strip_select(&target),
            Some(StripKey::Step(by)) => self.step_criterion(&target, by),
            Some(StripKey::Keys) => self.strip_keys_page(&target),
            Some(_) | None => {}
        }
    }

    /// The sandbox's app of feature `slug` opened: the strip over it reads
    /// the feature's criteria and code.
    pub(crate) fn sandbox_shown(&mut self, project: &str, slug: &str) {
        self.engine.probe_feature(project, slug);
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct CriteriaPopup;

impl crate::overlay::Popup for CriteriaPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::tab("the criteria strip", true)
    }

    fn is_open(&self, g: &Gerdr) -> bool {
        g.criteria_strip_view().is_some()
    }

    /// Only once given the keys.
    fn has_keys(&self, g: &Gerdr) -> bool {
        g.criteria_strip_has_keys()
    }

    fn covers(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.criteria_strip_hit(pos).is_some()
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.criteria_strip_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        !matches!(g.criteria_strip_hit(pos), None | Some(StripHit::Panel))
    }

    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.criteria_strip_hover(pos)
    }

    fn unhover(&self, g: &mut Gerdr) {
        g.criteria_strip.hover = None;
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.criteria_strip_key(mods, sym, typed);
        None
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::criteria_strip_field(
            &g.criteria_strip_view()?,
            g.criteria_strip_drawn()?,
            g.scale(),
        )
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.criteria_field_mut()
    }

    /// Its note holds lines wrapped to it.
    fn field_wraps(&self, _g: &Gerdr) -> bool {
        true
    }
}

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
