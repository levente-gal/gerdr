//! Manual test: a feature's acceptance criteria (from its brief), a row
//! each of a sheet of text on the stage's page in the feature tab, to try by
//! hand and mark passed or failed, a failure with a note saying what went
//! wrong, written on its row. Each row folds to its line or opens to its
//! steps; they start folded, one folds as it passes, and what is open and
//! read is kept in `state.json` (`manual::Folds`). Page search finds in
//! them as on any page (`page_search`), opening the one its match gone to
//! is in. The results save as they are given (`Feature::manual`, see
//! `feature::manual`) and stay as the code changes. Plan fixes starts a fix
//! round on the failures found so far (see `feature_fix`): the user goes on
//! trying the rest while the Build agent fixes them, the feature stays on
//! Manual test, and Verify runs again on the fixes (`Feature::carry`). A
//! failure whose fix is made says so, to try again. Mark passed marks Manual
//! test done once every criterion passed and Verify holds on the code as it
//! is now. Once done the cards stay on the page, to read: reopening the stage
//! is what changes them.
//!
//! The user's own comments, on no criterion, are rows of the same sheet after
//! the criteria (`manual::Comment`): added and edited in the comment dialog
//! (`finding_dialog`), sent with the failures, made done or not done as a
//! criterion is passed or failed, and deleted with an Undo.
//!
//! The cards' keys are in `features`, with the rest of the tab's. This holds
//! what they do, and the note being written.

#[cfg(feature = "desktop")]
mod desktop;

use crate::{
    feature::{
        self, Feature, Stage, Status, artifacts,
        manual::{self, Criterion, Verdict},
        review_items::ItemOf,
        store,
    },
    features::{CardNote, plural},
    ui::{
        key_table::{self, Binding},
        text_field::TextField,
    },
};

/// What Enter says with no note written.
const NO_NOTE: &str = "Not failed: say what went wrong first";

/// What the Manual test page's criteria ask gerdr to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Mark criterion `i` passed, or clear it when it is.
    Toggle(usize),
    /// Start writing what went wrong with criterion `i`.
    Write(usize),
    /// Mark criterion `i` failed, with this note.
    Fail(usize, String),
    /// Clear criterion `i`'s result.
    Clear(usize),
    /// Mark Manual test done.
    MarkPassed,
    /// Send the failures and comments to the Build agent, through a plan.
    SendFailures,
    /// The same with no plan: the Build agent makes them at once.
    MakeFixes,
    /// Edit comment `i` (counted as the criteria are) in the comment dialog.
    EditComment(usize),
    /// Delete comment `i`.
    DeleteComment(usize),
}

impl Outcome {
    /// The criterion it is about, if one.
    pub(crate) fn criterion(&self) -> Option<usize> {
        match self {
            Self::Toggle(i)
            | Self::Write(i)
            | Self::Fail(i, _)
            | Self::Clear(i)
            | Self::EditComment(i)
            | Self::DeleteComment(i) => Some(*i),
            Self::MarkPassed | Self::SendFailures | Self::MakeFixes => None,
        }
    }
}

/// A criterion as its card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `AC-1`…
    pub id: String,
    /// What it checks, in a few words.
    pub title: String,
    /// Its Given/When/Then.
    pub text: String,
    /// What the user found, on the code as it is now.
    pub found: Option<Verdict>,
    /// What went wrong, for a failure.
    pub note: String,
    /// The failure went to the Build agent.
    pub sent: bool,
    /// Sent, its fix plan is still made or waits for the user: it says "in
    /// fix plan", not "being fixed" (`review_import::sent_word`).
    pub planning: bool,
    /// The Build agent made the fix of the failure: to try again.
    pub made: bool,
    /// It was tried on other code than the feature's now.
    pub earlier: bool,
    /// Untested as the fix round of this number changed it after it passed
    /// (see `ManualTest::retest`).
    pub retest: Option<u32>,
    /// It shows its steps, as the user left it (see `manual::Folds`).
    pub open: bool,
    /// The user read it: opened it, or marked it.
    pub seen: bool,
    /// The screenshots of a failure: by file name, and where they are once
    /// `ManualTest::criterion_rows` says (see `manual::SHOTS_DIR`).
    pub shots: Vec<std::path::PathBuf>,
    /// Where on the app's page a comment was written, as its card says it
    /// (`manual::Place::line`); empty for none.
    pub place: String,
    /// It is a comment of the user's own: its text is what should change,
    /// passed means done.
    pub comment: bool,
}

/// The key `state.json` keeps feature `slug`'s folds under.
fn folds_key(project: &str, slug: &str) -> String {
    format!("{project}/{slug}")
}

/// The cards' rows: `criteria` as `test` has them, the feature's code being
/// `patch`'s (`None`: unknown, or not to tell).
fn rows(
    test: Option<&manual::ManualTest>,
    criteria: &[Criterion],
    patch: Option<&str>,
    folds: Option<&manual::Folds>,
) -> Vec<Row> {
    criteria
        .iter()
        .map(|c| {
            let check = manual::check(test, c);
            Row {
                id: c.id.clone(),
                title: c.title.clone(),
                text: c.text.clone(),
                found: check.map(|k| k.state),
                note: check
                    .filter(|k| k.state == Verdict::Fail)
                    .map_or_else(String::new, |k| k.note.clone()),
                sent: check.is_some_and(|k| k.state == Verdict::Fail && k.sent),
                made: check.is_some_and(manual::Check::fix_made),
                earlier: (test.zip(check))
                    .zip(patch)
                    .is_some_and(|((t, k), p)| manual::tried_on(t, k) != p),
                retest: (test.filter(|_| check.is_none()))
                    .and_then(|t| t.retest.get(&c.id).copied()),
                open: folds.is_some_and(|f| f.open.contains(&c.text)),
                seen: folds.is_some_and(|f| f.seen.contains(&c.text)) || check.is_some(),
                shots: (check.filter(|k| k.state == Verdict::Fail).into_iter())
                    .flat_map(|k| k.shots.iter().map(Into::into))
                    .collect(),
                comment: c.comment,
                planning: false,
                place: (c.comment)
                    .then(|| manual::place_of(test, &c.id).map(manual::Place::line))
                    .flatten()
                    .unwrap_or_default(),
            }
        })
        .collect()
}

/// How far the manual test of `criteria` went, in words: "2 of 3
/// criteria passed · 1 failed", "1 of 3 criteria passed · 1 failure
/// being fixed" (or "in fix plan"), "… · 1 fix made: try again", "… · 1
/// comment open"; with some sent, the rest the next fixes send: "… · 1 to
/// fix".
pub(crate) fn counts_text(n: manual::Counts) -> String {
    let total = n.total() - n.comments();
    let what = if total == 1 { "criterion" } else { "criteria" };
    let mut parts = Vec::new();
    if total > 0 || n.comments() == 0 {
        parts.push(format!(
            "{} of {total} {what} passed",
            n.passed - n.comments_done
        ));
    }
    let failed = n.failed - n.comments_open;
    // What is sent or made counts failures and comments alike.
    let sent_what = match (failed, n.comments_open) {
        (_, 0) => "failure",
        (0, _) => "issue",
        _ => "",
    };
    if n.made > 0 {
        parts.push(format!("{} made: try again", fixes(n.made)));
    }
    let being = n.sent - n.made;
    if being > 0 {
        let word = crate::feature::review_import::sent_word(false, n.planning);
        parts.push(match sent_what {
            _ if n.sent < n.failed => format!("{being} {word}"),
            "" => format!("{being} {word}"),
            what => format!("{} {word}", plural(being, what)),
        });
    }
    // What the next fixes send: by kind while none went yet.
    if n.sent == 0 {
        if failed > 0 {
            parts.push(format!("{failed} failed"));
        }
        if n.comments_open > 0 {
            parts.push(format!("{} open", plural(n.comments_open, "issue")));
        }
    } else if n.failed > n.sent {
        parts.push(format!("{} to fix", n.failed - n.sent));
    }
    let looks = n.comments_untested;
    if looks > 0 {
        parts.push(format!("{} to look at", plural(looks, "issue")));
    }
    // Only comments, all done.
    if parts.is_empty() {
        parts.push(format!("{} done", plural(n.comments_done, "issue")));
    }
    parts.join(" \u{b7} ")
}

/// "1 fix", "2 fixes".
fn fixes(n: usize) -> String {
    match n {
        1 => "1 fix".into(),
        n => format!("{n} fixes"),
    }
}

/// The counts in a few words, for the bar over the cards: "3 passed · 1
/// failed · 2 untested", and how many fixes wait to be tried.
pub(crate) fn strip_text(n: manual::Counts) -> String {
    let mut text = format!(
        "{} passed \u{b7} {} failed \u{b7} {} untested",
        n.passed - n.comments_done,
        n.failed - n.comments_open,
        n.untested - n.comments_untested
    );
    let open = n.comments_open + n.comments_untested;
    if open > 0 {
        text.push_str(&format!(" \u{b7} {} open", plural(open, "issue")));
    }
    if n.made > 0 {
        text.push_str(&format!(" \u{b7} {} made", fixes(n.made)));
    }
    if n.sent > 0 && n.failed > n.sent {
        text.push_str(&format!(" \u{b7} {} to fix", n.failed - n.sent));
    }
    text
}

/// What is left before every criterion passed: "AC-2 failed, AC-3 not
/// tried".
/// The criteria of `rows` not tried yet, in words: "AC-2 not tried".
fn untried_text(rows: &[Row]) -> String {
    (rows.iter())
        .filter(|r| r.found.is_none() && !r.comment)
        .map(|r| format!("{} not tried", r.id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn left_text(rows: &[Row]) -> String {
    rows.iter()
        .filter_map(|r| match (r.found, r.comment) {
            (Some(Verdict::Pass), _) => None,
            (Some(Verdict::Fail), false) => Some(format!("{} failed", r.id)),
            (Some(Verdict::Fail), true) => Some(format!("{} open", r.id)),
            (None, false) => Some(format!("{} not tried", r.id)),
            (None, true) => Some(format!("{} to look at", r.id)),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The acceptance criteria in the brief of feature `slug` of `project`,
/// read from disk: none when it has no brief, or none in it.
pub(crate) fn read_criteria(project: &str, slug: &str) -> Vec<Criterion> {
    criteria_in(&store::dir(None, project, slug))
}

/// The acceptance criteria in the brief in feature data folder `data`.
pub(crate) fn criteria_in(data: &std::path::Path) -> Vec<Criterion> {
    let Some(path) = artifacts::path(data, Stage::Discover) else {
        return Vec::new();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => manual::parse_criteria(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            Vec::new()
        }
    }
}

/// What a key does while a card's note is written (`NOTE_KEYS`): a
/// criterion's, or the user's comment on a review's item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteKey {
    Save,
    Newline,
    /// Put it away unsaved, as a draft for the card's next note.
    Park,
    /// Throw it away.
    Discard,
}

/// A note being written, as its keys read it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NoteCtx {
    /// Nothing is written.
    empty: bool,
    /// On a review's item: its kind, and whether saving it accepts it.
    item: Option<(ItemOf, bool)>,
}

impl NoteCtx {
    pub(crate) fn of(on: &CardNote, empty: bool) -> Self {
        let item = match on {
            CardNote::Item { of, accept, .. } => Some((*of, *accept)),
            CardNote::Criterion(_) => None,
        };
        Self { empty, item }
    }
}

/// The keys of a card's note being written; the rest go to its field.
pub(crate) const NOTE_KEYS: &[Binding<NoteCtx, NoteKey>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(NoteKey::Save),
        footer: true,
        f1: "save it; emptied, a comment goes",
    },
    Binding {
        chord: "Ctrl+Enter",
        does: |_| Some(NoteKey::Save),
        footer: false,
        f1: "save it, as Enter",
    },
    Binding {
        chord: "Alt+Enter",
        does: |_| Some(NoteKey::Save),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Ctrl+Shift+Enter",
        does: |_| Some(NoteKey::Save),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Shift+Enter",
        does: |_| Some(NoteKey::Newline),
        footer: true,
        f1: "start a new line",
    },
    Binding {
        chord: crate::ui::text_field::DISCARD_KEY,
        does: |c| (!c.empty).then_some(NoteKey::Discard),
        footer: true,
        f1: "discard it",
    },
    Binding {
        chord: crate::ui::text_field::DISCARD_KEY,
        does: |_| Some(NoteKey::Discard),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(NoteKey::Park),
        footer: true,
        f1: "leave it unsaved, kept as a draft for the card's next one",
    },
    Binding {
        chord: "Shift+Esc",
        does: |_| Some(NoteKey::Park),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Ctrl+Esc",
        does: |_| Some(NoteKey::Park),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Alt+Esc",
        does: |_| Some(NoteKey::Park),
        footer: false,
        f1: "",
    },
];

/// The footer's hints while the note `on` a card is written, `empty` or
/// not. Esc never saves: what is written waits as a draft.
pub(crate) fn note_hints(on: &CardNote, empty: bool) -> Vec<(String, String)> {
    let ctx = NoteCtx::of(on, empty);
    let saved = matches!(on, CardNote::Item { saved: true, .. });
    let label = |k: &NoteKey| match k {
        // Emptied, a saved comment goes, and with none Enter only closes
        // the field; a question's answer can accept it once saved.
        NoteKey::Save => match ctx.item {
            Some(_) if empty && saved => "delete".to_owned(),
            Some(_) if empty => "close".to_owned(),
            Some((of, true)) => crate::feature::review_items::words(of)
                .save_want
                .to_lowercase(),
            _ => "save".to_owned(),
        },
        NoteKey::Newline => "new line".to_owned(),
        NoteKey::Discard => "discard".to_owned(),
        NoteKey::Park if empty => "cancel".to_owned(),
        NoteKey::Park => "keep draft".to_owned(),
    };
    key_table::hints(NOTE_KEYS, &ctx, label)
        .into_iter()
        .map(|(k, w)| (k.to_owned(), w))
        .collect()
}

impl crate::features::Features {
    /// The criteria of feature `slug` of `project`, as last read.
    pub(crate) fn criteria(&self, project: &str, slug: &str) -> &[Criterion] {
        self.criteria
            .get(&(project.to_owned(), slug.to_owned()))
            .map_or(&[], Vec::as_slice)
    }
}

impl crate::features::FeatureTab {
    /// The project and slug of the feature on the tab.
    pub(crate) fn tab_feature_names(&self) -> Option<(String, String)> {
        let panel = self.panel.as_ref()?;
        Some((panel.project.clone(), panel.slug.clone()))
    }

    /// Whether the note of a criterion is being written.
    pub(crate) fn writing_criterion_note(&self) -> bool {
        (self.panel.as_ref()).is_some_and(|p| p.note.is_some())
    }

    /// Whether the feature tab shows feature `slug` of `project`.
    pub(crate) fn panel_on(&self, project: &str, slug: &str) -> bool {
        (self.panel.as_ref()).is_some_and(|p| p.project == project && p.slug == slug)
    }
}

/// A change the user makes to a feature's manual test, on its page or its
/// criteria strip: the flow makes it (`Engine::change_manual`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualChange {
    /// Fail criterion `id` saying `note`, or with none toggle it passed,
    /// tried on `patch` (here and in comments, empty: the code as the flow
    /// last read it).
    Mark {
        id: String,
        patch: String,
        note: Option<String>,
    },
    /// Take criterion `id`'s mark back: answers false, warning, when it
    /// has none.
    Clear {
        id: String,
    },
    /// Keep screenshots `shots` with failed criterion `id`: answers whether
    /// it is failed to keep them.
    AddShots {
        id: String,
        shots: Vec<String>,
    },
    /// Keep where on the page comment `id` is, and `shot` as its
    /// screenshot.
    Place {
        id: String,
        place: manual::Place,
        shot: Option<String>,
    },
    /// The failures and comments `asked` went to Build.
    Sent {
        asked: Vec<crate::feature::fix_round::Asked>,
    },
    /// Answers the new comment's id.
    AddComment {
        text: String,
        patch: String,
    },
    /// Answers what it said before, none when it is unchanged.
    EditComment {
        id: String,
        text: String,
        patch: String,
    },
    /// Answers what was taken out, to put back.
    DeleteComment {
        id: String,
    },
    /// Answers whether it went back.
    RestoreComment {
        removed: Box<manual::Removed>,
    },
}

impl crate::flow::engine::Engine {
    /// Mark feature `slug`'s manual test passed, from its page: refused,
    /// and why, while a criterion is left or its code isn't read clean.
    pub(crate) fn manual_passed(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let title = feature.title.clone();
        if feature.status != Status::Open || feature.current() != Some(Stage::ManualTest) {
            let why = match feature.current() {
                Some(stage) if feature.status == Status::Open => {
                    format!("Mark {} done first", stage.label())
                }
                _ => format!("\u{201c}{title}\u{201d} isn't open"),
            };
            return self.show_warning(why);
        }
        self.view.load_criteria(project, slug);
        let criteria = self.view.features.criteria(project, slug).to_vec();
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(reading) = self.feature_reading(project, slug).cloned() else {
            self.probe_feature(project, slug);
            return self.show_warning(format!(
                "Still reading the code of \u{201c}{title}\u{201d}; try again in a moment"
            ));
        };
        if !reading.dirty.is_empty() {
            return self.show_warning(format!(
                "Commit or drop the uncommitted changes in {} first",
                reading.dirty.join(", ")
            ));
        }
        let rows = rows(
            feature.manual.as_ref(),
            &criteria,
            Some(&reading.patch),
            None,
        );
        // On someone else's pull request what failed goes with the
        // review: only what wasn't tried holds it up.
        let left = match feature.posts_review() {
            true => untried_text(&rows),
            false => left_text(&rows),
        };
        if !left.is_empty() {
            return self.show_warning(format!("Not passed yet: {left}"));
        }
        // Fixes landed while it was tried: the stages after Build go over
        // them again first.
        if feature.unverified.is_some() {
            return self.back_to_verify(project, slug);
        }
        self.read_and_tick(project, slug, Stage::ManualTest);
    }

    /// Send feature `slug`'s failures and comments not sent yet to its Build
    /// agent: through a fix plan, or with none (`unplanned`), the plan gerdr
    /// writes of them waiting as an agent's would until it is told to make
    /// it (see `findings_go`).
    pub(crate) fn send_manual_fixes(&mut self, project: &str, slug: &str, unplanned: bool) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if feature.posts_review() {
            return self.show_warning(
                "On someone else's pull request, failures go to GitHub when you submit the review"
                    .into(),
            );
        }
        let title = feature.title.clone();
        self.view.load_criteria(project, slug);
        let criteria = self.view.features.criteria(project, slug).to_vec();
        let Some(test) = self.feature(project, slug).map(|f| f.manual.clone()) else {
            return;
        };
        let test = test.as_ref();
        let (n, text) = manual::failures_markdown(test, &criteria, &title);
        let asked = manual::asked(test, &criteria);
        let plan = manual::fixes_plan(test, &criteria, &title);
        if n == 0 {
            return self.show_warning(
                "Nothing to send: mark a criterion failed or add an issue first".into(),
            );
        }
        let comments = (criteria.iter())
            .filter(|c| c.comment && asked.iter().any(|a| a.id == c.id))
            .count();
        let what = match (n - comments, comments) {
            (_, 0) => "manual test failures",
            (0, _) => "manual test issues",
            _ => "manual test failures and issues",
        };
        let again = Some(crate::features::stages::fix::FixStart::ManualTest { unplanned });
        let asked_by = Stage::ManualTest;
        let started = match unplanned {
            false => self.send_to_build(project, slug, asked_by, what, text, again),
            true => self
                .fix_input(project, slug, what, &text, again)
                .is_some_and(|input| {
                    self.start_unplanned_fix_round(project, slug, asked_by, what, input, &plan)
                }),
        };
        if !started {
            return;
        }
        self.change_manual(project, slug, ManualChange::Sent { asked });
        tracing::info!("sent {n} {what} of {project}/{slug} to Build");
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
    }

    /// Criterion `id` of feature `slug`, as its brief and comments say now.
    fn criterion(&mut self, project: &str, slug: &str, id: &str) -> Option<Criterion> {
        self.view.load_criteria(project, slug);
        (self.view.features.criteria(project, slug).iter())
            .find(|c| c.id == id)
            .cloned()
    }

    /// Make `change` to feature `slug`'s manual test and save it: what it
    /// answers.
    pub(crate) fn change_manual(
        &mut self,
        project: &str,
        slug: &str,
        change: ManualChange,
    ) -> serde_json::Value {
        use serde_json::{Value, json};
        let mut change = change;
        // Sent with none (a web client reads no code): the code as last read.
        if let ManualChange::Mark { patch, .. }
        | ManualChange::AddComment { patch, .. }
        | ManualChange::EditComment { patch, .. } = &mut change
            && patch.is_empty()
        {
            match self.feature_reading(project, slug) {
                Some(reading) => patch.clone_from(&reading.patch),
                None => {
                    let title = (self.feature(project, slug)).map_or("", |f| f.title.as_str());
                    let text = format!(
                        "Still reading the code of \u{201c}{title}\u{201d}; try again in a moment"
                    );
                    self.show_warning(text);
                    self.probe_feature(project, slug);
                    return Value::Null;
                }
            }
        }
        let gone = |e: &mut Self, id: &str| {
            tracing::warn!("criterion {id} of {project}/{slug} gone: not changed");
            e.show_warning(format!("{id} changed in the brief: try again"));
            Value::Null
        };
        let criterion = match &change {
            ManualChange::Mark { id, .. } | ManualChange::AddShots { id, .. } => {
                match self.criterion(project, slug, id) {
                    Some(c) => Some(c),
                    None => return gone(self, id),
                }
            }
            _ => None,
        };
        let criteria = match &change {
            ManualChange::Sent { .. } => {
                self.view.load_criteria(project, slug);
                self.view.features.criteria(project, slug).to_vec()
            }
            _ => Vec::new(),
        };
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let test = &mut f.manual;
        let (out, comments) = match change {
            ManualChange::Mark { patch, note, .. } => {
                let c = criterion.as_ref().expect("looked up above");
                let passed =
                    manual::check(test.as_ref(), c).is_some_and(|k| k.state == Verdict::Pass);
                match note {
                    Some(note) => manual::set(test, c, &patch, Verdict::Fail, &note, now),
                    // A comment done is open again, not untried.
                    None if passed && c.comment => {
                        manual::set(test, c, &patch, Verdict::Fail, "", now)
                    }
                    None if passed => _ = manual::clear(test, &c.id),
                    None => manual::set(test, c, &patch, Verdict::Pass, "", now),
                }
                (Value::Null, false)
            }
            ManualChange::Clear { id } => {
                if !manual::clear(test, &id) {
                    // Cleared already, as another client may have: said, so
                    // the press stops there.
                    self.show_warning(format!("{id} has no mark to clear"));
                    return json!(false);
                }
                (Value::Null, false)
            }
            ManualChange::AddShots { shots, .. } => {
                let c = criterion.as_ref().expect("looked up above");
                if !manual::add_shots(test, c, &shots) {
                    return json!(false);
                }
                (json!(true), false)
            }
            ManualChange::Place { id, place, shot } => {
                if !manual::set_place(test, &id, place) {
                    tracing::warn!("comment {id} of {project}/{slug} gone: its place isn't kept");
                }
                let c = manual::comment_criteria(test.as_ref())
                    .into_iter()
                    .find(|c| c.id == id);
                if let (Some(name), Some(c)) = (shot, c)
                    && !manual::add_shots(test, &c, std::slice::from_ref(&name))
                {
                    tracing::warn!("screenshot {name} of {project}/{slug} kept on no comment {id}");
                }
                (Value::Null, false)
            }
            ManualChange::Sent { asked } => {
                let checks = manual::mark_sent(test, &criteria);
                let back = crate::feature::fix_round::GiveBack::Manual { checks };
                self.fix_round_gives_back(project, slug, back);
                self.fix_round_asked(project, slug, asked);
                (Value::Null, false)
            }
            ManualChange::AddComment { text, patch } => {
                (json!(manual::add_comment(test, &text, &patch, now)), true)
            }
            ManualChange::EditComment { id, text, patch } => {
                match manual::edit_comment(test, &id, &text, &patch, now) {
                    Some(was) => (json!(was), true),
                    None => return Value::Null,
                }
            }
            ManualChange::DeleteComment { id } => match manual::delete_comment(test, &id) {
                Some(removed) => (json!(removed), true),
                None => return Value::Null,
            },
            ManualChange::RestoreComment { removed } => {
                if !manual::restore_comment(test, *removed) {
                    return json!(false);
                }
                (json!(true), true)
            }
        };
        self.save_feature(project, slug);
        if comments {
            self.view.load_criteria(project, slug);
        }
        out
    }
}

impl crate::flow::view::View {
    /// Read the criteria of feature `slug` of `project` from its brief
    /// again, its comments after them: the page and the inbox show them.
    pub(crate) fn load_criteria(&mut self, project: &str, slug: &str) {
        let mut criteria = read_criteria(project, slug);
        let manual = self.feature(project, slug).and_then(|f| f.manual.as_ref());
        criteria.extend(manual::comment_criteria(manual));
        // Kept when none: read here, the mirror's (`criteria_of`) are older.
        let key = (project.to_owned(), slug.to_owned());
        self.features.criteria.insert(key, criteria);
    }

    /// The criteria of feature `slug` of `project`: as read here, else as
    /// the flow daemon read them (a client reading no brief of its own).
    pub(crate) fn criteria_of(&self, project: &str, slug: &str) -> &[Criterion] {
        let key = (project.to_owned(), slug.to_owned());
        match self.features.criteria.get(&key) {
            Some(read) => read,
            None => (self.mirror.criteria.iter())
                .find(|(k, _)| *k == key)
                .map_or(&[], |(_, c)| c.as_slice()),
        }
    }

    /// How far feature `f`'s manual test went; `None` when its brief has no
    /// criteria.
    pub(crate) fn manual_counts(&self, f: &Feature) -> Option<manual::Counts> {
        let criteria = self.criteria_of(&f.project, &f.slug);
        if criteria.is_empty() {
            return None;
        }
        let mut n = manual::counts(f.manual.as_ref(), criteria);
        n.planning = feature::fix_round::planning(f.fix_round.as_ref(), Stage::ManualTest);
        Some(n)
    }

    /// The cards of feature `f`'s criteria, telling the ones tried on other
    /// code than its own as last read; once Manual test is done, as recorded:
    /// its page says if the code changed. Folded as `projects` keeps them.
    pub(crate) fn criterion_rows(
        &self,
        projects: &crate::projects::Store,
        f: &Feature,
    ) -> Vec<Row> {
        let patch = match f.is_done(Stage::ManualTest) {
            true => None,
            false => (self.features.feature_reading(&f.project, &f.slug)).map(|r| r.patch.clone()),
        };
        let planning = feature::fix_round::planning(f.fix_round.as_ref(), Stage::ManualTest);
        let mut rows = rows(
            f.manual.as_ref(),
            self.criteria_of(&f.project, &f.slug),
            patch.as_deref(),
            projects.criteria_folds.get(&folds_key(&f.project, &f.slug)),
        );
        let shots = store::dir(None, &f.project, &f.slug).join(manual::SHOTS_DIR);
        for row in &mut rows {
            if row.sent {
                row.planning = planning;
            }
            for shot in &mut row.shots {
                *shot = shots.join(&*shot);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, found: Option<Verdict>) -> Row {
        Row {
            id: id.into(),
            title: "C".into(),
            text: "Given a, when b, then c".into(),
            found,
            note: String::new(),
            sent: false,
            made: false,
            earlier: false,
            retest: None,
            open: false,
            seen: false,
            shots: Vec::new(),
            comment: false,
            planning: false,
            place: String::new(),
        }
    }

    #[test]
    fn counts_read_as_words() {
        let n = |passed, failed, sent, untested| manual::Counts {
            passed,
            failed,
            sent,
            made: 0,
            untested,
            ..Default::default()
        };
        assert_eq!(
            counts_text(n(2, 1, 0, 0)),
            "2 of 3 criteria passed \u{b7} 1 failed"
        );
        assert_eq!(counts_text(n(0, 0, 0, 1)), "0 of 1 criterion passed");
        assert_eq!(
            counts_text(n(1, 1, 1, 1)),
            "1 of 3 criteria passed \u{b7} 1 failure being fixed"
        );
        let made = manual::Counts {
            made: 1,
            ..n(1, 2, 1, 0)
        };
        assert_eq!(
            counts_text(made),
            "1 of 3 criteria passed \u{b7} 1 fix made: try again \u{b7} 1 to fix"
        );
        // Some sent, the rest wait for the next fixes.
        assert_eq!(
            counts_text(n(0, 2, 1, 1)),
            "0 of 3 criteria passed \u{b7} 1 being fixed \u{b7} 1 to fix"
        );
        assert_eq!(
            strip_text(n(3, 1, 0, 2)),
            "3 passed \u{b7} 1 failed \u{b7} 2 untested"
        );
        assert_eq!(
            strip_text(made),
            "1 passed \u{b7} 2 failed \u{b7} 0 untested \u{b7} 1 fix made \u{b7} 1 to fix"
        );
        assert_eq!(
            left_text(&[
                row("AC-1", Some(Verdict::Pass)),
                row("AC-2", Some(Verdict::Fail)),
                row("AC-3", None),
            ]),
            "AC-2 failed, AC-3 not tried"
        );
    }

    #[test]
    fn comments_are_counted_apart_from_the_criteria() {
        let n = |passed, failed, sent, untested, done, open| manual::Counts {
            passed,
            failed,
            sent,
            untested,
            comments_done: done,
            comments_open: open,
            ..Default::default()
        };
        // Two criteria passed, a comment open.
        assert_eq!(
            counts_text(n(2, 1, 0, 0, 0, 1)),
            "2 of 2 criteria passed \u{b7} 1 issue open"
        );
        assert_eq!(
            counts_text(n(1, 2, 0, 0, 0, 1)),
            "1 of 2 criteria passed \u{b7} 1 failed \u{b7} 1 issue open"
        );
        assert_eq!(
            counts_text(n(2, 1, 1, 0, 0, 1)),
            "2 of 2 criteria passed \u{b7} 1 issue being fixed"
        );
        assert_eq!(
            counts_text(n(1, 2, 2, 0, 0, 1)),
            "1 of 2 criteria passed \u{b7} 2 being fixed"
        );
        // Only comments, all done.
        assert_eq!(counts_text(n(2, 0, 0, 0, 2, 0)), "2 issues done");
        assert_eq!(
            strip_text(n(2, 1, 0, 1, 1, 1)),
            "1 passed \u{b7} 0 failed \u{b7} 1 untested \u{b7} 1 issue open"
        );
        let mut c = row("C1", Some(Verdict::Fail));
        c.comment = true;
        let mut again = row("C2", None);
        again.comment = true;
        assert_eq!(
            left_text(&[row("AC-1", Some(Verdict::Pass)), c, again]),
            "C1 open, C2 to look at"
        );
    }

    #[test]
    fn only_a_criterions_own_outcomes_name_it() {
        assert_eq!(Outcome::Toggle(1).criterion(), Some(1));
        assert_eq!(Outcome::Write(2).criterion(), Some(2));
        assert_eq!(Outcome::Clear(3).criterion(), Some(3));
        assert_eq!(Outcome::MarkPassed.criterion(), None);
        assert_eq!(Outcome::SendFailures.criterion(), None);
    }

    #[test]
    fn a_notes_keys_are_one_table_its_footer_reads() {
        let item = |accept| CardNote::Item {
            of: ItemOf::Suggestion,
            id: "r1-1".into(),
            accept,
            saved: true,
        };
        let notes = [CardNote::Criterion(0), item(false), item(true)];
        let ctxs: Vec<NoteCtx> = (notes.iter())
            .flat_map(|on| [NoteCtx::of(on, true), NoteCtx::of(on, false)])
            .collect();
        key_table::check(NOTE_KEYS, &ctxs);
        let hints = |on: &CardNote, empty| -> Vec<String> {
            (note_hints(on, empty).into_iter())
                .map(|(k, w)| format!("{k} {w}"))
                .collect()
        };
        assert_eq!(
            hints(&notes[0], false),
            [
                "Enter save",
                "Shift+Enter new line",
                "Ctrl+Shift+Del discard",
                "Esc keep draft"
            ]
        );
        assert_eq!(
            hints(&notes[1], true),
            ["Enter delete", "Shift+Enter new line", "Esc cancel"]
        );
        assert_eq!(hints(&notes[2], false)[0], "Enter save and accept");
        // With no comment saved, an empty Enter deletes nothing: it closes.
        let unsaved = CardNote::Item {
            of: ItemOf::Suggestion,
            id: "r1-1".into(),
            accept: false,
            saved: false,
        };
        assert_eq!(hints(&unsaved, true)[0], "Enter close");
        // Ctrl+Enter saves too, and an empty draft discards all the same.
        let (mods, sym) = crate::keys::hint_key("Ctrl+Enter").unwrap();
        assert_eq!(
            key_table::press(NOTE_KEYS, &ctxs[0], &mods, sym),
            Some(NoteKey::Save)
        );
        for (chord, want) in [
            ("Alt+Enter", NoteKey::Save),
            ("Ctrl+Shift+Enter", NoteKey::Save),
            ("Ctrl+Esc", NoteKey::Park),
        ] {
            let (mods, sym) = crate::keys::hint_key(chord).unwrap();
            assert_eq!(
                key_table::press(NOTE_KEYS, &ctxs[0], &mods, sym),
                Some(want)
            );
        }
        let (mods, sym) = crate::keys::hint_key("Ctrl+Shift+Del").unwrap();
        assert_eq!(
            key_table::press(NOTE_KEYS, &ctxs[0], &mods, sym),
            Some(NoteKey::Discard)
        );
    }

    #[test]
    fn features_say_the_tab_and_its_criteria() {
        let mut features = crate::features::Features::default();
        let mut tab = crate::features::FeatureTab::default();
        assert!(features.criteria("p", "s").is_empty());
        assert_eq!(tab.tab_feature_names(), None);
        assert!(!tab.panel_on("p", "s") && !tab.writing_criterion_note());
        let criterion = Criterion {
            id: "AC-1".into(),
            title: "C".into(),
            text: "Given a, when b, then c".into(),
            comment: false,
        };
        features
            .criteria
            .insert(("p".into(), "s".into()), vec![criterion.clone()]);
        assert_eq!(features.criteria("p", "s"), [criterion]);
        assert!(features.criteria("p", "t").is_empty());
        tab.panel = Some(crate::features::FeaturePanel {
            project: "p".into(),
            slug: "s".into(),
            ..Default::default()
        });
        assert_eq!(tab.tab_feature_names(), Some(("p".into(), "s".into())));
        assert!(tab.panel_on("p", "s") && !tab.panel_on("p", "t"));
        assert!(!tab.writing_criterion_note());
        let note = (
            crate::features::CardNote::Criterion(0),
            TextField::default(),
        );
        tab.panel.as_mut().unwrap().note = Some(note);
        assert!(tab.writing_criterion_note());
    }
}
