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

#[cfg(feature = "desktop")]
mod desktop;

use std::collections::HashMap;

use xkeysym::Keysym;

use crate::{
    chrome::{self, FindingDialogHit, FindingDialogView, FindingFieldView},
    feature::{
        plan_review::Suggestion,
        review_import::Finding,
        review_items::{ItemOf, Standing, Words, words},
    },
    geometry::{Logical, Size},
    keys::ModifiersState,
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

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct FindingPopup;

/// The finding dialog's fields of lines: each scrolls by rows, and its
/// caret goes by them.
struct FindingField;
