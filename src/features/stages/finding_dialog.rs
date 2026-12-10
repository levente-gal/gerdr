//! The dialog asking for a review item's text, from AI review's page or its
//! diff: why a finding is dismissed, its fix, or a comment of the user's own;
//! from Plan review's page, the same of a suggestion in its own words (why it
//! is rejected, its change, one of the user's own); on Manual test's page, a
//! comment of theirs on no criterion. Esc closes it and keeps what was typed
//! for the next opening on the same thing; nothing here loses anything, since
//! a dismissed finding or rejected suggestion can be reopened.
//!
//! It also asks for the checks only a feature runs (`Ask::Checks`), and for a
//! squash's commit message (`Ask::Squash`): the Ship
//! sheet of a feature that squashes, with its steps above the field, and a
//! worktree squashed from the worktrees popup. Git runs once it is sent,
//! off the event loop: no editor opens.

use std::collections::HashMap;

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point, Size},
};

use crate::{
    Gerdr,
    chrome::{self, FINDING_DIALOG_ACTION, FindingDialogHit, FindingDialogView, FindingFieldView},
    feature::{
        Stage, Status,
        plan_review::Suggestion,
        review_import::{self, Decision, Finding, FindingState},
        review_items::{self, ItemOf, Standing, Words, words},
    },
    ui::text_field::{Edit, TextField},
};

/// What the dialog asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ask {
    /// Why a finding is dismissed, a suggestion rejected.
    Dismiss,
    /// A finding's fix, a suggestion's change.
    Edit,
    /// What an item of the user's own says.
    EditOwn,
    /// A new item of the user's own.
    Add,
    /// What a comment the user left in the diff says.
    EditDiffNote,
    /// What a comment of the user's own on the manual test says.
    EditComment,
    /// The checks only a feature runs, a line each (see `own_checks`).
    Checks,
    /// A squash's commit message: what it squashes is `FindingDialog::squash`.
    Squash,
}

/// What a commit message is asked for (`Ask::Squash`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Squash {
    /// Shipping the dialog's feature, its squash committed with it.
    Ship,
    /// Squashing worktree `path`'s branch into its main worktree.
    Worktree { path: std::path::PathBuf },
}

/// What was typed and left: by project, slug, what was asked, and the item
/// by its kind and id (`r1-2` is in both kinds).
pub type Drafts = HashMap<DraftKey, Vec<String>>;

/// What a draft is kept by (see `Drafts`).
pub type DraftKey = (String, String, Ask, ItemOf, String);

/// The dialog's state, while it is open.
#[derive(Debug)]
pub struct FindingDialog {
    pub project: String,
    pub slug: String,
    pub ask: Ask,
    /// Which kind of item it is on: its words, and its draft, are that
    /// kind's.
    pub of: ItemOf,
    /// The finding it is on; empty for a new item.
    pub id: String,
    /// The finding's title; for a new item, what it is for.
    pub about: String,
    pub fields: Vec<TextField>,
    /// What the fields held when opened: what is typed beyond is a draft.
    pub from: Vec<String>,
    pub focus: usize,
    pub error: Option<String>,
    pub hover: Option<FindingDialogHit>,
    /// Saving it marks the finding to fix too.
    pub marks_fix: bool,
    /// The comment in the diff it edits (`Ask::EditDiffNote`).
    pub note: Option<crate::git::repos::review::Comment>,
    /// Its title, when it isn't about an item (`Ask::Squash`).
    pub heading: Option<String>,
    /// What the message is for (`Ask::Squash`).
    pub squash: Option<Squash>,
    /// A comment added from the criteria strip: whether a screenshot of the
    /// page it shows goes with it. None where there is no page to take.
    pub shot: Option<bool>,
    /// A comment added on an area selected on the app's page: where, and
    /// its screenshot. It is input as what is typed is: a draft keeps it.
    pub(crate) pick: Option<Box<crate::features::stages::criteria_strip::Pick>>,
}

/// A finding of the user's own, or a comment in the diff, with nothing typed.
const FINDING_SAY_WHAT: &str = "Say what to fix.";

/// What a Manual test issue's field is called: one of the user's own,
/// apart from the criteria.
const ISSUE: &str = "Issue";

/// An item a dialog or a card's comment is on, as it was when asked.
#[derive(Clone, Debug)]
pub(crate) enum Asked {
    Finding(Finding),
    Suggestion(Suggestion),
}

impl Asked {
    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Finding(f) => &f.title,
            Self::Suggestion(s) => &s.title,
        }
    }

    pub(crate) fn standing(&self) -> Standing {
        match self {
            Self::Finding(f) => f.state,
            Self::Suggestion(s) => s.standing(),
        }
    }

    pub(crate) fn note(&self) -> &str {
        match self {
            Self::Finding(f) => &f.note,
            Self::Suggestion(s) => &s.note,
        }
    }

    pub(crate) fn into_finding(self) -> Option<Finding> {
        match self {
            Self::Finding(f) => Some(f),
            Self::Suggestion(_) => None,
        }
    }

    pub(crate) fn into_suggestion(self) -> Option<Suggestion> {
        match self {
            Self::Suggestion(s) => Some(s),
            Self::Finding(_) => None,
        }
    }
}

/// What the dialog asks gerdr to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingDialogOutcome {
    /// Closed, what was typed kept as a draft for the next opening.
    Cancel,
    /// Closed, what was typed thrown away (Ctrl+Shift+Del).
    Discard,
    Save,
}

impl FindingDialog {
    /// What its item's kind is called and says.
    fn words(&self) -> &'static Words {
        words(self.of)
    }

    /// Why it can't be saved, as a sentence.
    fn problem(&self) -> Option<&'static str> {
        let empty = self.fields.first().is_none_or(|f| f.trim().is_empty());
        let w = self.words();
        match self.ask {
            Ask::Dismiss if empty => Some(w.say_why),
            Ask::Add | Ask::EditOwn if empty => Some(w.say_what),
            Ask::EditDiffNote if empty => Some(FINDING_SAY_WHAT),
            Ask::EditComment if empty => Some("Say what should change."),
            Ask::Squash if empty => Some("Type a commit message first."),
            _ => None,
        }
    }

    /// Save, or say why it can't be.
    fn save(&mut self) -> Option<FindingDialogOutcome> {
        self.error = self.problem().map(str::to_owned);
        self.error.is_none().then_some(FindingDialogOutcome::Save)
    }

    fn step(&mut self, back: bool) {
        let n = self.fields.len().max(1);
        self.focus = (self.focus + if back { n - 1 } else { 1 }) % n;
    }

    /// Handle a key: `sym` is the key's own symbol, `typed` what it types.
    fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        size: Size<i32, Logical>,
    ) -> Option<FindingDialogOutcome> {
        let others = mods.alt || mods.logo;
        let enter = matches!(sym, Keysym::Return | Keysym::KP_Enter);
        match sym {
            // Closed, what was typed kept for the next opening.
            Keysym::Escape => return Some(FindingDialogOutcome::Cancel),
            Keysym::Delete | Keysym::KP_Delete if crate::ui::text_field::discard_key(mods) => {
                return Some(FindingDialogOutcome::Discard);
            }
            _ if enter && mods.shift && !mods.ctrl && !others => {
                if let Some(field) = self.fields.get_mut(self.focus) {
                    field.newline();
                    self.error = None;
                }
            }
            _ if enter && !mods.shift && !others => return self.save(),
            // `chrome::FINDING_DIALOG_SHOT_KEY`, as the strip's screenshot key.
            Keysym::c if mods.alt && !mods.ctrl && !mods.shift && self.shot.is_some() => {
                self.shot = self.shot.map(|on| !on);
            }
            Keysym::Tab if !mods.shift => self.step(false),
            Keysym::ISO_Left_Tab | Keysym::Tab => self.step(true),
            Keysym::Up | Keysym::KP_Up | Keysym::Down | Keysym::KP_Down
                if !(mods.ctrl || others) =>
            {
                let up = matches!(sym, Keysym::Up | Keysym::KP_Up);
                if let Some(field) = self.fields.get_mut(self.focus)
                    && let Some(at) = chrome::finding_field_step(&field.line(), up, size)
                {
                    field.click(at, mods.shift, 1);
                }
            }
            _ => {
                if let Some(field) = self.fields.get_mut(self.focus)
                    && field.key(mods, sym, typed) == Edit::Changed
                {
                    self.error = None;
                }
            }
        }
        None
    }

    fn view(&self) -> FindingDialogView {
        let w = self.words();
        let id = &self.id;
        let save = if self.marks_fix { w.save_want } else { "Save" };
        let (title, labels, action): (String, [(&str, &str, i32); 1], &str) = match self.ask {
            Ask::Dismiss => (
                format!("{} {id}", w.refuse_verb),
                [("Why?", w.why_hint, 4)],
                w.refuse_verb,
            ),
            Ask::Edit => (
                format!("{} {id}", w.edit_title),
                [(w.edit_label, "What should change", 6)],
                save,
            ),
            Ask::EditOwn => (
                format!("Edit {id}"),
                [(w.own_label, w.own_placeholder, 6)],
                save,
            ),
            Ask::EditDiffNote => (
                format!("Edit your comment on {id}"),
                [("Comment", "What should change", 6)],
                "Save",
            ),
            // Manual test's own is an issue, under its own heading.
            Ask::Add => match &self.heading {
                Some(heading) => (heading.clone(), [(ISSUE, w.own_placeholder, 6)], "Save"),
                None => (
                    w.add_title.to_owned(),
                    [(w.own_label, w.own_placeholder, 6)],
                    "Save",
                ),
            },
            Ask::EditComment => (
                format!("Edit issue {id}"),
                [(ISSUE, "What should change", 6)],
                "Save",
            ),
            Ask::Checks => (
                self.heading.clone().unwrap_or_default(),
                [("Checks", "api: cargo test", 6)],
                "Save",
            ),
            Ask::Squash => (
                self.heading.clone().unwrap_or_default(),
                [("Commit message", "What the commit says", 6)],
                match self.squash {
                    Some(Squash::Ship) => "Ship",
                    _ => "Squash",
                },
            ),
        };
        let fields = (self.fields.iter().zip(&labels))
            .map(|(field, (label, placeholder, rows))| FindingFieldView {
                label,
                line: field.line(),
                placeholder,
                rows: *rows,
            })
            .collect();
        let mut keys = Vec::new();
        if self.fields.len() > 1 {
            keys.push(("Tab", "next"));
        }
        keys.push(("Shift+Enter", "new line"));
        // Esc never throws what was typed away: it waits as a draft.
        match self.texts() == self.from && self.pick.is_none() {
            true => keys.push(("Esc", "close")),
            false => {
                keys.push((crate::ui::text_field::DISCARD_KEY, "discard"));
                keys.push(("Esc", "keep draft"));
            }
        }
        let about = match &self.pick {
            Some(pick) => format!(
                "{}\n{} \u{b7} screenshot of the area",
                self.about,
                pick.place.line()
            ),
            None => self.about.clone(),
        };
        FindingDialogView {
            title,
            about,
            fields,
            focus: self.focus,
            action,
            cancel: self.cancel_label(),
            error: self.error.clone(),
            hover: self.hover,
            keys,
            shot: self.shot,
        }
    }

    /// A comment being written has Save and Discard, as a comment written
    /// inline on a card or a line has; what decides an item has Cancel.
    fn cancel_label(&self) -> &'static str {
        match self.ask {
            Ask::Add | Ask::EditComment | Ask::EditDiffNote => "Discard",
            _ => "Cancel",
        }
    }

    fn draft_key(&self) -> DraftKey {
        (
            self.project.clone(),
            self.slug.clone(),
            self.ask,
            self.of,
            self.id.clone(),
        )
    }

    fn texts(&self) -> Vec<String> {
        self.fields.iter().map(|f| f.line().text).collect()
    }
}

impl crate::state::Overlays {
    /// The finding dialog's focused field, for pastes.
    pub(crate) fn finding_dialog_field_mut(&mut self) -> Option<&mut TextField> {
        let dialog = self.finding.as_mut()?;
        dialog.fields.get_mut(dialog.focus)
    }

    pub fn finding_dialog_view(&self) -> Option<FindingDialogView> {
        self.finding.as_ref().map(FindingDialog::view)
    }

    pub(crate) fn new_feature_view(
        &self,
        projects: &crate::projects::Store,
    ) -> Option<crate::features::NewFeatureView> {
        let dialog = self.new_feature.as_ref()?;
        let project = projects
            .project(&dialog.project)
            .map_or_else(|| dialog.project.clone(), |p| p.name.clone());
        Some(crate::features::new_feature_view(dialog, project))
    }
}

impl Gerdr {
    /// Open the dialog asking `ask` of item `id` of kind `of` with fields
    /// holding `from`, or what was last left typed there.
    #[allow(clippy::too_many_arguments)]
    fn open_finding_dialog(
        &mut self,
        project: &str,
        slug: &str,
        ask: Ask,
        of: ItemOf,
        id: &str,
        about: String,
        from: Vec<String>,
        marks_fix: bool,
    ) {
        let key = (project.to_owned(), slug.to_owned(), ask, of, id.to_owned());
        let shown = (self.ui.overlays.finding_drafts.get(&key))
            .filter(|draft| draft.len() == from.len())
            .unwrap_or(&from);
        let fields = shown
            .iter()
            .map(|text| TextField::multiline(text))
            .collect();
        self.ui.overlays.context_menu = None;
        self.stop_key_repeat();
        self.ui.overlays.finding = Some(FindingDialog {
            project: project.to_owned(),
            slug: slug.to_owned(),
            ask,
            of,
            id: id.to_owned(),
            about,
            fields,
            from,
            focus: 0,
            error: None,
            hover: None,
            marks_fix,
            note: None,
            heading: None,
            squash: None,
            shot: None,
            pick: self.ui.overlays.pick_drafts.get(&key).cloned(),
        });
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Item `id` of kind `of` of `slug`, while its stage is current and its
    /// items can be decided (for a suggestion, `plan_review::
    /// decidable`); else says why not.
    pub(crate) fn item_to_ask(
        &mut self,
        project: &str,
        slug: &str,
        of: ItemOf,
        id: &str,
    ) -> Option<Asked> {
        let feature = self.feature(project, slug)?;
        let title = feature.title.clone();
        let found = match of {
            ItemOf::Finding => {
                if feature.status != Status::Open || feature.current() != Some(Stage::AiReview) {
                    self.show_warning(format!("\u{201c}{title}\u{201d} isn't at AI review"));
                    return None;
                }
                let found = feature.review.as_ref().and_then(|r| r.finding(id));
                found.cloned().map(Asked::Finding)
            }
            ItemOf::Suggestion => match crate::features::stages::plan_review::decidable(feature) {
                Ok(review) => review.suggestion(id).cloned().map(Asked::Suggestion),
                Err(why) => {
                    self.show_warning(why);
                    return None;
                }
            },
        };
        if found.is_none() {
            self.show_warning(format!("There's no {} {id}", words(of).item));
        }
        found
    }

    /// Ask why finding `id` is dismissed.
    pub fn ask_dismiss_finding(&mut self, project: &str, slug: &str, id: &str) {
        self.ask_refuse_item(project, slug, ItemOf::Finding, id);
    }

    /// Ask why suggestion `id` is rejected.
    pub(crate) fn ask_reject_suggestion(&mut self, project: &str, slug: &str, id: &str) {
        self.ask_refuse_item(project, slug, ItemOf::Suggestion, id);
    }

    /// Ask why item `id` of kind `of` is refused: a finding dismissed, a
    /// suggestion rejected.
    fn ask_refuse_item(&mut self, project: &str, slug: &str, of: ItemOf, id: &str) {
        if let Some(item) = self.item_to_ask(project, slug, of, id) {
            let from = vec![String::new()];
            let about = item.title().to_owned();
            self.open_finding_dialog(project, slug, Ask::Dismiss, of, id, about, from, false);
        }
    }

    /// Ask for finding `id`'s fix; for an item of the user's own, for what it
    /// says.
    pub fn ask_edit_finding(&mut self, project: &str, slug: &str, id: &str) {
        let Some(f) =
            (self.item_to_ask(project, slug, ItemOf::Finding, id)).and_then(Asked::into_finding)
        else {
            return;
        };
        if let Err(why) = review_import::editable(&f) {
            return self.show_warning(why);
        }
        let marks_fix = f.state == FindingState::Open;
        if f.yours {
            let text = match f.body.is_empty() {
                true => f.title.clone(),
                false => format!("{}\n{}", f.title, f.body),
            };
            let about = words(ItemOf::Finding).own_goes.to_owned();
            self.open_finding_dialog(
                project,
                slug,
                Ask::EditOwn,
                ItemOf::Finding,
                id,
                about,
                vec![text],
                marks_fix,
            );
        } else {
            let from = vec![f.fix_text().to_owned()];
            self.open_finding_dialog(
                project,
                slug,
                Ask::Edit,
                ItemOf::Finding,
                id,
                f.title,
                from,
                marks_fix,
            );
        }
    }

    /// Ask for suggestion `id`'s change in the user's words; for one of
    /// their own, for what it says. Saving accepts an open one, unless it is
    /// a question still to answer.
    pub(crate) fn ask_edit_suggestion(&mut self, project: &str, slug: &str, id: &str) {
        let of = ItemOf::Suggestion;
        let Some(s) = (self.item_to_ask(project, slug, of, id)).and_then(Asked::into_suggestion)
        else {
            return;
        };
        if let Err(why) = review_items::editable(of, id, s.standing()) {
            return self.show_warning(why);
        }
        let marks_fix = s.standing() == Standing::Open && !s.unanswered();
        let (ask, about, text) = match s.source {
            crate::feature::plan_review::Source::You => {
                let text = match s.change.is_empty() {
                    true => s.title.clone(),
                    false => format!("{}\n{}", s.title, s.change),
                };
                (Ask::EditOwn, words(of).own_goes.to_owned(), text)
            }
            crate::feature::plan_review::Source::Reviewer => {
                (Ask::Edit, s.title.clone(), s.change_text().to_owned())
            }
        };
        self.open_finding_dialog(project, slug, ask, of, id, about, vec![text], marks_fix);
    }

    /// Ask what comment `c` the user left in the diff should say.
    pub fn ask_edit_diff_note(
        &mut self,
        project: &str,
        slug: &str,
        c: &crate::git::repos::review::Comment,
    ) {
        let about = "It goes to the Build agent with the fixes".to_owned();
        let id = crate::features::note_id(c);
        let from = vec![c.text.clone()];
        self.open_finding_dialog(
            project,
            slug,
            Ask::EditDiffNote,
            ItemOf::Finding,
            &id,
            about,
            from,
            false,
        );
        if let Some(dialog) = self.ui.overlays.finding.as_mut() {
            dialog.note = Some(c.clone());
        }
    }

    /// Ask what comment `id` of the user's own on feature `slug`'s manual
    /// test, saying `text`, should say.
    pub(crate) fn ask_edit_comment(&mut self, project: &str, slug: &str, id: &str, text: &str) {
        let about = "Changed, it is open again, to go to the Build agent".to_owned();
        let from = vec![text.to_owned()];
        self.open_finding_dialog(
            project,
            slug,
            Ask::EditComment,
            ItemOf::Finding,
            id,
            about,
            from,
            false,
        );
    }

    /// Ask for a comment of the user's own, to go with the fixes; at Plan
    /// review, for a suggestion of their own.
    pub fn ask_add_comment(&mut self, project: &str, slug: &str) {
        let stage = self
            .feature(project, slug)
            .and_then(crate::feature::Feature::current);
        let about = match stage {
            Some(Stage::PlanReview) => return self.ask_add_suggestion(project, slug),
            Some(Stage::CodeReview) => "It goes to the Build agent when you make or plan fixes",
            Some(Stage::ManualTest) => {
                "It goes to the Build agent with the failures, and stays open until you mark it done"
            }
            _ => "It goes to the Build agent with the fixes, and the next review checks it",
        };
        let from = vec![String::new()];
        self.open_finding_dialog(
            project,
            slug,
            Ask::Add,
            ItemOf::Finding,
            "",
            about.to_owned(),
            from,
            false,
        );
        let shot = (stage == Some(Stage::ManualTest) && self.strip_shows(project, slug))
            .then_some(self.criteria_strip.shot_too);
        if let Some(dialog) = self.ui.overlays.finding.as_mut() {
            // A selection is of Manual test's app: kept for it, it waits there
            // while a comment at another stage is written (they share a key).
            match stage == Some(Stage::ManualTest) {
                true => dialog.heading = Some("Add issue".to_owned()),
                false => dialog.pick = None,
            }
            // A kept selection's PNG is its screenshot.
            dialog.shot = shot.filter(|_| dialog.pick.is_none());
        }
    }

    /// Ask for a suggestion of the user's own, to go into the final plan.
    pub(crate) fn ask_add_suggestion(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if let Err(why) = crate::features::stages::plan_review::decidable(feature) {
            return self.show_warning(why);
        }
        let of = ItemOf::Suggestion;
        let about = words(of).own_goes.to_owned();
        let from = vec![String::new()];
        self.open_finding_dialog(project, slug, Ask::Add, of, "", about, from, false);
    }

    /// Ask for the commit message of a squash, `squash`, under `heading`
    /// and `about` (what else it does, a line each), filled with `message`
    /// or what was last left typed for it. Drafts are kept by `project`,
    /// `slug` and `id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ask_squash_message(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        heading: String,
        about: String,
        message: String,
        squash: Squash,
    ) {
        let of = ItemOf::Finding;
        let from = vec![message];
        self.open_finding_dialog(project, slug, Ask::Squash, of, id, about, from, false);
        if let Some(dialog) = self.ui.overlays.finding.as_mut() {
            dialog.heading = Some(heading);
            dialog.squash = Some(squash);
            // The caret at the subject's end: the field shows from the top.
            if let Some(field) = dialog.fields.first_mut() {
                let text = field.line().text;
                field.click(text.find('\n').unwrap_or(text.len()), false, 1);
            }
        }
    }

    /// Ask for the checks only feature `slug` runs, under `about`, its field
    /// holding `text`.
    pub(crate) fn ask_checks(&mut self, project: &str, slug: &str, about: String, text: String) {
        let (of, from) = (ItemOf::Finding, vec![text]);
        self.open_finding_dialog(project, slug, Ask::Checks, of, "", about, from, false);
        if let Some(dialog) = self.ui.overlays.finding.as_mut() {
            dialog.heading = Some("This feature's checks".to_owned());
        }
    }

    /// Keep `message` of a squash that failed (`ask_squash_message`'s
    /// `project`, `slug` and `id`) as its draft: the next try starts from it.
    pub(crate) fn keep_squash_draft(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        message: String,
    ) {
        let key = (
            project.to_owned(),
            slug.to_owned(),
            Ask::Squash,
            ItemOf::Finding,
            id.to_owned(),
        );
        self.ui.overlays.finding_drafts.insert(key, vec![message]);
    }

    /// A key while the dialog has the keyboard.
    pub fn finding_dialog_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<FindingDialogOutcome> {
        let size = self.output_size();
        self.ui
            .overlays
            .finding
            .as_mut()?
            .key(mods, sym, typed, size)
    }

    /// Do what the dialog asked: close it keeping what was typed, or save
    /// it and close.
    pub fn apply_finding_dialog(&mut self, outcome: FindingDialogOutcome) {
        let Some(mut dialog) = self.ui.overlays.finding.take() else {
            return;
        };
        let (key, texts) = (dialog.draft_key(), dialog.texts());
        let mut pick = dialog.pick.take();
        self.refresh_pointer_focus();
        // A kept one the dialog didn't show stays kept.
        if pick.is_some() {
            self.ui.overlays.pick_drafts.remove(&key);
        }
        if outcome == FindingDialogOutcome::Cancel {
            if texts == dialog.from && pick.is_none() {
                self.ui.overlays.finding_drafts.remove(&key);
            } else {
                if let Some(pick) = pick {
                    self.ui.overlays.pick_drafts.insert(key.clone(), pick);
                }
                self.ui.overlays.finding_drafts.insert(key, texts);
            }
            return;
        }
        if outcome == FindingDialogOutcome::Discard {
            self.ui.overlays.finding_drafts.remove(&key);
            return;
        }
        self.ui.overlays.finding_drafts.remove(&key);
        let (project, slug, id) = (&dialog.project, &dialog.slug, &dialog.id);
        let first = texts.first().map_or("", String::as_str).to_owned();
        let first = first.as_str();
        let stage = self
            .feature(project, slug)
            .and_then(crate::feature::Feature::current);
        let kept = match (dialog.ask, dialog.of) {
            (Ask::Dismiss, ItemOf::Suggestion) => self.reject_suggestion(project, slug, id, first),
            (Ask::Edit, ItemOf::Suggestion) => {
                self.edit_suggestion_change(project, slug, id, first)
            }
            (Ask::EditOwn, ItemOf::Suggestion) => {
                self.edit_own_suggestion(project, slug, id, first)
            }
            (Ask::Add, ItemOf::Suggestion) => self.add_suggestion(project, slug, first),
            (Ask::Dismiss, _) => {
                let why = Decision::Dismiss(first.to_owned());
                self.decide_finding(project, slug, id, why);
                self.feature_findings_changed(project, slug);
                true
            }
            (Ask::Edit, _) => {
                self.edit_finding(project, slug, id, first);
                true
            }
            (Ask::EditOwn, _) => {
                self.edit_own_finding(project, slug, id, first);
                true
            }
            (Ask::EditDiffNote, _) => {
                if let Some(note) = &dialog.note {
                    self.edit_diff_note(project, slug, note, first);
                }
                true
            }
            (Ask::Add, _) if stage == Some(Stage::ManualTest) => {
                let added = self.add_manual_comment(project, slug, first);
                if let (Some(id), Some(pick)) = (&added, pick.take()) {
                    self.keep_pick(project, slug, id, *pick);
                }
                if let Some(shot) = dialog.shot {
                    self.criteria_strip.shot_too = shot;
                    if added.is_some() && shot {
                        self.strip_shot(project, slug);
                    }
                }
                added.is_some()
            }
            (Ask::Add, _) => {
                self.add_finding_comment(project, slug, first);
                true
            }
            (Ask::EditComment, _) => self.edit_manual_comment(project, slug, id, first),
            (Ask::Checks, _) => self.save_own_checks(project, slug, first),
            (Ask::Squash, _) => {
                let msg = first.trim();
                match &dialog.squash {
                    Some(Squash::Ship) => self.ship_feature(project, slug, Some(msg)),
                    Some(Squash::Worktree { path }) => self.squash_worktree(path, msg),
                    None => {}
                }
                true
            }
        };
        // Not taken: what was typed waits for the next opening.
        if !kept {
            if let Some(pick) = pick {
                self.ui.overlays.pick_drafts.insert(key.clone(), pick);
            }
            self.ui.overlays.finding_drafts.insert(key, texts);
        }
    }

    /// A left click while the dialog is open.
    pub fn finding_dialog_click(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.finding_dialog_drawn().cloned() else {
            return;
        };
        let Some(view) = self.ui.overlays.finding_dialog_view() else {
            return;
        };
        let shift = self.keyboard().modifier_state().shift;
        let Some(dialog) = self.ui.overlays.finding.as_mut() else {
            return;
        };
        let outcome = match layout.hit(pos) {
            Some(FindingDialogHit::Button(FINDING_DIALOG_ACTION)) => dialog.save(),
            Some(FindingDialogHit::Button(_)) => Some(match dialog.cancel_label() {
                "Discard" => FindingDialogOutcome::Discard,
                _ => FindingDialogOutcome::Cancel,
            }),
            Some(FindingDialogHit::Shot) => {
                dialog.shot = dialog.shot.map(|on| !on);
                None
            }
            Some(FindingDialogHit::Field(i)) => {
                dialog.focus = i;
                if let Some(at) = chrome::finding_field_at(&view, i, &layout, pos)
                    && let Some(field) = dialog.fields.get_mut(i)
                {
                    field.click(at, shift, self.ui.mouse.press_count);
                    self.hold_field(self.ui.mouse.press_count);
                }
                None
            }
            // Off it, it stays: a click away never throws what was typed
            // away.
            None => None,
        };
        if let Some(outcome) = outcome {
            self.apply_finding_dialog(outcome);
        }
    }

    /// The pointer dragged to `pos` from a press in the field with the
    /// keyboard: the selection reaches the char there, on its nearest row
    /// shown (held past them, `finding_dialog_past` scrolls).
    pub fn finding_dialog_drag(&mut self, pos: Point<f64, Logical>) {
        let (Some(view), Some(layout)) = (
            self.ui.overlays.finding_dialog_view(),
            self.finding_dialog_drawn().cloned(),
        ) else {
            self.ui.mouse.end(crate::ui::pointer::Grab::is_field);
            return;
        };
        let i = view.focus;
        if let Some(at) = chrome::finding_field_at(&view, i, &layout, pos)
            && let Some(field) = self.ui.overlays.finding_dialog_field_mut()
        {
            field.drag_to(at);
        }
    }

    /// How far the pointer at `pos` is past the shown rows of the field
    /// with the keyboard, in logical pixels: above them negative.
    pub fn finding_dialog_edge(&self, pos: Point<f64, Logical>) -> f64 {
        let (Some(view), Some(layout)) = (
            self.ui.overlays.finding_dialog_view(),
            self.finding_dialog_drawn(),
        ) else {
            return 0.0;
        };
        chrome::finding_field_edge(&view, view.focus, layout, pos)
    }

    /// A press in the field with the keyboard held past its shown rows:
    /// the selection goes `by` rows on (up negative), at the pointer's x.
    pub fn finding_dialog_past(&mut self, by: i64) {
        let (Some(view), Some(layout)) = (
            self.ui.overlays.finding_dialog_view(),
            self.finding_dialog_drawn(),
        ) else {
            return;
        };
        let at = chrome::finding_field_past(&view, view.focus, layout, by, self.ui.mouse.pos.x);
        if let (Some(at), Some(field)) = (at, self.ui.overlays.finding_dialog_field_mut()) {
            field.drag_to(at);
        }
    }

    /// Keep where each field's view starts as drawn, for the next frame
    /// (see `Line::scroll`).
    pub fn finding_dialog_keep_scroll(&mut self) {
        let Some(view) = self.ui.overlays.finding_dialog_view() else {
            return;
        };
        let size = self.output_size();
        let Some(dialog) = self.ui.overlays.finding.as_mut() else {
            return;
        };
        for (i, field) in dialog.fields.iter_mut().enumerate() {
            if let Some(at) = chrome::finding_field_first(&view, i, size) {
                field.set_scroll(at);
            }
        }
    }

    /// The pointer moved while the dialog is open.
    pub fn finding_dialog_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self
            .finding_dialog_drawn()
            .and_then(|layout| layout.hit(pos));
        if let Some(dialog) = self.ui.overlays.finding.as_mut() {
            dialog.hover = hit;
        }
    }

    /// The finding dialog as the last frame drew it, while it is open.
    fn finding_dialog_drawn(&self) -> Option<&chrome::FindingDialogLayout> {
        let drawn = self.chrome.drawn().finding_dialog.as_ref();
        drawn.filter(|_| self.ui.overlays.finding.is_some())
    }

    /// See `Overlays::finding_dialog_field_mut`.
    pub(crate) fn finding_dialog_field_mut(&mut self) -> Option<&mut TextField> {
        self.ui.overlays.finding_dialog_field_mut()
    }

    /// See `Overlays::finding_dialog_view`.
    pub fn finding_dialog_view(&self) -> Option<FindingDialogView> {
        self.ui.overlays.finding_dialog_view()
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct FindingPopup;

impl crate::overlay::Popup for FindingPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the finding dialog", true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.finding.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.finding_dialog_drawn()?.panel)
    }

    /// It places the caret in its fields itself (see `own_field`).
    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.finding_dialog_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.finding_dialog_drawn())
            .is_some_and(|l| l.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.finding_dialog_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.finding_dialog_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_finding_dialog(outcome)
        }))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_finding_dialog(FindingDialogOutcome::Cancel);
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.finding_dialog_field_mut()
    }

    fn own_field(&self) -> Option<&'static dyn crate::overlay::OwnField> {
        Some(&FindingField)
    }
}

/// The finding dialog's fields of lines: each scrolls by rows, and its
/// caret goes by them.
struct FindingField;

impl crate::overlay::OwnField for FindingField {
    fn wheel(&self, g: &mut Gerdr, motion: crate::ui::scroll::Motion) -> bool {
        let Some(view) = g.finding_dialog_view() else {
            return false;
        };
        let Some(layout) = g.finding_dialog_drawn().cloned() else {
            return false;
        };
        let pos = g.ui.mouse.pos;
        let by = g.motion_rows(motion, chrome::field_line() as f64);
        let Some((i, (first, caret))) = chrome::finding_field_wheel(&view, &layout, pos, by) else {
            return false;
        };
        let dialog = g.ui.overlays.finding.as_mut();
        if let Some(field) = dialog.and_then(|dialog| dialog.fields.get_mut(i)) {
            let extend = !field.line().selection().is_empty();
            field.move_to(caret, extend);
            field.set_scroll(first);
        }
        g.ui.mouse.field_scroll_due = true;
        true
    }

    fn drag(&self, g: &mut Gerdr, pos: Point<f64, Logical>) {
        g.finding_dialog_drag(pos);
    }

    fn edge(&self, g: &Gerdr, pos: Point<f64, Logical>) -> f64 {
        g.finding_dialog_edge(pos)
    }

    fn past(&self, g: &mut Gerdr, by: i64) {
        g.finding_dialog_past(by);
    }

    fn keep_scroll(&self, g: &mut Gerdr) {
        g.finding_dialog_keep_scroll();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(ask: Ask, from: &[&str]) -> FindingDialog {
        FindingDialog {
            project: "p".into(),
            slug: "s".into(),
            ask,
            of: ItemOf::Finding,
            id: "r1-1".into(),
            about: "Off by one".into(),
            fields: from.iter().map(|t| TextField::multiline(t)).collect(),
            from: from.iter().map(|t| (*t).to_owned()).collect(),
            focus: 0,
            error: None,
            hover: None,
            marks_fix: true,
            note: None,
            heading: None,
            squash: None,
            shot: None,
            pick: None,
        }
    }

    fn press(
        d: &mut FindingDialog,
        mods: &ModifiersState,
        sym: Keysym,
    ) -> Option<FindingDialogOutcome> {
        d.key(mods, sym, sym, (1200, 800).into())
    }

    fn none() -> ModifiersState {
        ModifiersState::default()
    }

    #[test]
    fn an_empty_reason_or_comment_keeps_it_open_and_says_why() {
        for (ask, why) in [
            (Ask::Dismiss, "Say why you dismiss it."),
            (Ask::Add, "Say what to fix."),
            (Ask::EditOwn, "Say what to fix."),
        ] {
            let mut d = dialog(ask, &[" "]);
            assert_eq!(press(&mut d, &none(), Keysym::Return), None);
            assert_eq!(d.error.as_deref(), Some(why));
            // Typing clears it.
            assert_eq!(press(&mut d, &none(), Keysym::a), None);
            assert_eq!(d.error, None);
            assert_eq!(
                press(&mut d, &none(), Keysym::Return),
                Some(FindingDialogOutcome::Save)
            );
        }
    }

    #[test]
    fn alt_c_ticks_the_screenshot_only_where_it_is_offered() {
        let alt = ModifiersState {
            alt: true,
            ..ModifiersState::default()
        };
        let mut d = dialog(Ask::Add, &["x"]);
        assert_eq!(press(&mut d, &alt, Keysym::c), None);
        assert_eq!(d.shot, None);
        d.shot = Some(false);
        press(&mut d, &alt, Keysym::c);
        assert_eq!(d.shot, Some(true));
        press(&mut d, &alt, Keysym::c);
        assert_eq!((d.shot, d.texts()[0].as_str()), (Some(false), "x"));
    }

    #[test]
    fn an_edit_may_leave_its_fields_empty() {
        let mut d = dialog(Ask::Edit, &["", ""]);
        assert_eq!(
            press(&mut d, &none(), Keysym::Return),
            Some(FindingDialogOutcome::Save)
        );
    }

    #[test]
    fn enter_saves_shift_enter_breaks_the_line_and_tab_goes_round() {
        let shift = ModifiersState {
            shift: true,
            ..ModifiersState::default()
        };
        let ctrl = ModifiersState {
            ctrl: true,
            ..ModifiersState::default()
        };
        let mut d = dialog(Ask::Edit, &["fix", "note"]);
        assert_eq!(press(&mut d, &shift, Keysym::Return), None);
        assert_eq!(d.texts()[0], "fix\n");
        assert_eq!(press(&mut d, &none(), Keysym::Tab), None);
        assert_eq!(d.focus, 1);
        assert_eq!(press(&mut d, &shift, Keysym::ISO_Left_Tab), None);
        assert_eq!(d.focus, 0);
        assert_eq!(press(&mut d, &shift, Keysym::Tab), None);
        assert_eq!(d.focus, 1);
        assert_eq!(
            press(&mut d, &ctrl, Keysym::Return),
            Some(FindingDialogOutcome::Save)
        );
        assert_eq!(
            press(&mut d, &none(), Keysym::Escape),
            Some(FindingDialogOutcome::Cancel)
        );
    }

    fn suggestion(ask: Ask, from: &[&str]) -> FindingDialog {
        FindingDialog {
            of: ItemOf::Suggestion,
            ..dialog(ask, from)
        }
    }

    #[test]
    fn a_squash_asks_for_its_commit_message_under_the_ship_steps() {
        let mut d = dialog(Ask::Squash, &["Title\n\nSummary"]);
        d.heading = Some("Ship \u{201c}T\u{201d}?".into());
        d.about = "Squash into main\nPush main".into();
        d.squash = Some(Squash::Ship);
        let view = d.view();
        assert_eq!(view.title, "Ship \u{201c}T\u{201d}?");
        assert_eq!((view.action, view.cancel), ("Ship", "Cancel"));
        assert_eq!(view.fields[0].label, "Commit message");
        // Shift+Enter breaks the line; Enter ships.
        let shift = ModifiersState {
            shift: true,
            ..none()
        };
        assert_eq!(press(&mut d, &shift, Keysym::Return), None);
        assert_eq!(d.texts(), ["Title\n\nSummary\n"]);
        assert_eq!(
            press(&mut d, &none(), Keysym::Return),
            Some(FindingDialogOutcome::Save)
        );
        // Nothing to commit with: it says so instead.
        let mut empty = dialog(Ask::Squash, &["  "]);
        empty.squash = Some(Squash::Worktree { path: "/wt".into() });
        assert_eq!(empty.view().action, "Squash");
        assert_eq!(press(&mut empty, &none(), Keysym::Return), None);
        assert_eq!(empty.error.as_deref(), Some("Type a commit message first."));
    }

    #[test]
    fn a_suggestion_is_asked_in_its_own_words() {
        let mut d = suggestion(Ask::Dismiss, &[" "]);
        assert_eq!(press(&mut d, &none(), Keysym::Return), None);
        assert_eq!(d.error.as_deref(), Some("Say why you reject it."));
        let view = d.view();
        assert_eq!(
            (view.title.as_str(), view.action),
            ("Reject r1-1", "Reject")
        );
        let w = words(ItemOf::Suggestion);
        assert_eq!(view.fields[0].placeholder, w.why_hint);
        let view = suggestion(Ask::Edit, &["c"]).view();
        assert_eq!(view.action, "Save and accept");
        assert_eq!(view.fields[0].label, "Change");
        assert_eq!(view.title, "Edit change of r1-1");
        let mut own = suggestion(Ask::Add, &[""]);
        assert_eq!(own.view().title, "Add suggestion");
        assert_eq!(press(&mut own, &none(), Keysym::Return), None);
        assert_eq!(own.error.as_deref(), Some(w.say_what));
        // Nothing a suggestion's dialog says speaks of fixing.
        for ask in [Ask::Dismiss, Ask::Edit, Ask::EditOwn, Ask::Add] {
            let mut d = suggestion(ask, &[""]);
            d.save();
            let view = d.view();
            let fields = view.fields.iter().flat_map(|f| [f.label, f.placeholder]);
            let all = [&view.title, view.action, d.error.as_deref().unwrap_or("")];
            for text in all.into_iter().chain(fields) {
                let lower = text.to_lowercase();
                assert!(
                    !lower.contains("fix") && !lower.contains("dismiss"),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn drafts_of_a_finding_and_a_suggestion_with_one_id_are_kept_apart() {
        let finding = dialog(Ask::Dismiss, &["typed"]);
        let suggestion = suggestion(Ask::Dismiss, &["typed"]);
        assert_ne!(finding.draft_key(), suggestion.draft_key());
        let mut drafts = Drafts::new();
        drafts.insert(finding.draft_key(), finding.texts());
        assert!(!drafts.contains_key(&suggestion.draft_key()));
    }

    #[test]
    fn its_button_says_what_saving_does() {
        let mut d = dialog(Ask::Edit, &["a", "b"]);
        assert_eq!(d.view().action, "Save and fix");
        d.marks_fix = false;
        assert_eq!(d.view().action, "Save");
        assert_eq!(dialog(Ask::Dismiss, &[""]).view().action, "Dismiss");
        // A comment being written: Save and Discard, as inline.
        let add = dialog(Ask::Add, &[""]).view();
        assert_eq!((add.cancel, add.action), ("Discard", "Save"));
        assert_eq!(dialog(Ask::Dismiss, &[""]).view().cancel, "Cancel");
        assert_eq!(dialog(Ask::Edit, &["a"]).view().fields.len(), 1);
    }

    #[test]
    fn overlays_show_the_finding_dialog_and_its_focused_field() {
        let mut overlays = crate::state::Overlays::default();
        assert!(overlays.finding_dialog_view().is_none());
        assert!(overlays.finding_dialog_field_mut().is_none());
        assert!(
            overlays
                .new_feature_view(&crate::projects::Store::default())
                .is_none()
        );
        let mut open = dialog(Ask::Edit, &["one", "two"]);
        open.focus = 1;
        overlays.finding = Some(open);
        assert!(overlays.finding_dialog_view().is_some());
        let field = overlays.finding_dialog_field_mut().unwrap();
        assert_eq!(field.line().as_str(), "two");
    }
}
