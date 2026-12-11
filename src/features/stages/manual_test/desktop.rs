//! What a gerdr with a window adds to `manual_test`.

use super::*;
use crate::{Gerdr, chrome::TabArea, keys::ModifiersState};
use xkeysym::Keysym;

impl Gerdr {
    /// See `Features::criteria`.
    pub(crate) fn criteria(&self, project: &str, slug: &str) -> &[Criterion] {
        self.view.features.criteria(project, slug)
    }

    /// The patch-id of feature `slug`'s code as last read, if it was.
    fn manual_patch(&self, project: &str, slug: &str) -> Option<String> {
        self.feature_reading(project, slug).map(|r| r.patch.clone())
    }

    /// See `View::manual_counts`.
    pub(crate) fn manual_counts(&self, f: &Feature) -> Option<manual::Counts> {
        self.view.manual_counts(f)
    }

    /// See `View::criterion_rows`.
    pub(crate) fn criterion_rows(&self, f: &Feature) -> Vec<Row> {
        self.view.criterion_rows(&self.projects, f)
    }

    /// Change the folds of feature `slug`'s criteria by `change`, which
    /// says whether it changed them, and save that.
    fn change_folds(
        &mut self,
        project: &str,
        slug: &str,
        change: impl FnOnce(&mut manual::Folds, &[Criterion]) -> bool,
    ) {
        let criteria = self.view.features.criteria(project, slug).to_vec();
        if criteria.is_empty() {
            return;
        }
        let key = folds_key(project, slug);
        let folds = self.projects.criteria_folds.entry(key.clone()).or_default();
        // What the brief no longer says goes with the change.
        let pruned = folds.keep_only(&criteria);
        let changed = change(folds, &criteria);
        if folds.is_empty() {
            self.projects.criteria_folds.remove(&key);
        }
        if changed || pruned {
            self.projects.save();
        }
    }

    /// Open criterion `i` of the feature on the tab to show its steps, or
    /// fold it to its line.
    pub(crate) fn fold_criterion(&mut self, i: usize, open: bool) {
        let Some((project, slug)) = self.ui.overlays.feature_tab.tab_feature_names() else {
            return;
        };
        self.change_folds(&project, &slug, |folds, criteria| {
            criteria.get(i).is_some_and(|c| folds.set(&c.text, open))
        });
        self.select_criterion(i);
    }

    /// Open or fold the criteria `scope` names of the feature on the tab.
    pub(crate) fn fold_criteria(&mut self, scope: manual::FoldScope, open: bool) {
        let Some((project, slug)) = self.ui.overlays.feature_tab.tab_feature_names() else {
            return;
        };
        let rows = match self.feature(&project, &slug) {
            Some(f) => self.criterion_rows(f),
            None => return,
        };
        self.change_folds(&project, &slug, |folds, criteria| {
            let mut changed = false;
            for (c, row) in criteria.iter().zip(&rows) {
                let wanted = match scope {
                    manual::FoldScope::All => true,
                    manual::FoldScope::Done => row.found == Some(Verdict::Pass),
                    manual::FoldScope::Seen => row.seen,
                };
                if wanted && row.open != open {
                    // Opening many reads none of them.
                    changed |= match open {
                        true => folds.open.insert(c.text.clone()),
                        false => folds.open.remove(&c.text),
                    };
                }
            }
            changed
        });
        self.sync_feature_page();
        self.reveal_feature_finding();
    }

    /// Note the selected criterion as read, if it shows its steps.
    pub(crate) fn see_selected_criterion(&mut self) {
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_ref() else {
            return;
        };
        if panel.focus != TabArea::Findings || panel.keys || panel.expanded {
            return;
        }
        let (project, slug, i) = (panel.project.clone(), panel.slug.clone(), panel.finding);
        let Some(feature) = self.feature(&project, &slug) else {
            return;
        };
        if panel.page_stage(feature) != Stage::ManualTest {
            return;
        }
        let rows = self.criterion_rows(feature);
        let Some(row) = rows.get(i).filter(|r| r.open && !r.seen) else {
            return;
        };
        let text = row.text.clone();
        self.change_folds(&project, &slug, |folds, _| folds.see(&text));
    }

    /// Give the keyboard to the criteria of the feature on the tab, at the
    /// first not tried yet, else the first.
    pub(crate) fn focus_criteria(&mut self, project: &str, slug: &str) {
        self.flow_act::<()>(project, slug, crate::flow::Act::LoadCriteria);
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let title = feature.title.clone();
        if self.view.features.criteria(project, slug).is_empty() {
            return self.show_warning(format!(
                "The brief of \u{201c}{title}\u{201d} has no acceptance criteria to try"
            ));
        }
        let first = (self.criterion_rows(feature).iter())
            .position(|r| r.found.is_none())
            .unwrap_or(0);
        self.select_criterion(first);
        self.probe_feature(project, slug);
    }

    /// Card `i` has the keyboard, and shows.
    pub(crate) fn select_criterion(&mut self, i: usize) {
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.select_card(i);
        }
        self.sync_feature_page();
        self.reveal_feature_finding();
    }

    /// Whether the page with the note being written shows, so its field does.
    fn criterion_note_shows(&self) -> bool {
        let Some(panel) = &self.ui.overlays.feature_tab.panel else {
            return false;
        };
        let Some(feature) = self.feature(&panel.project, &panel.slug) else {
            return false;
        };
        // A criterion's note is written wherever they can be marked.
        let (stage, writes) = match &panel.note {
            Some((CardNote::Item { of, .. }, _)) => {
                let stage = match of {
                    ItemOf::Finding => Stage::AiReview,
                    ItemOf::Suggestion => Stage::PlanReview,
                };
                (
                    stage,
                    feature.status == Status::Open && feature.current() == Some(stage),
                )
            }
            _ => (
                Stage::ManualTest,
                crate::features::marks_criteria(feature, Stage::ManualTest),
            ),
        };
        !panel.keys && !panel.expanded && panel.page_stage(feature) == stage && writes
    }

    /// A key while the note of a criterion is being written; false when none
    /// is, or its page has gone (the note is kept then), and the key is the
    /// tab's. Enter saves it; with nothing written, Enter says why not. Esc
    /// never saves: it leaves the card as it was, what is written kept as a
    /// draft for its next note, and Ctrl+Shift+Del discards that. Shift+Enter
    /// breaks the line.
    pub(crate) fn criterion_note_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> bool {
        if !self.ui.overlays.feature_tab.writing_criterion_note() {
            return false;
        }
        if !self.criterion_note_shows() {
            self.keep_criterion_note();
            return false;
        }
        let Some((on, field)) =
            (self.ui.overlays.feature_tab.panel.as_mut()).and_then(|p| p.note_mut())
        else {
            return false;
        };
        let finding = match on {
            CardNote::Item { of, id, .. } => Some((*of, id.clone())),
            CardNote::Criterion(_) => None,
        };
        let empty = field.trim().is_empty();
        match key_table::press(NOTE_KEYS, &NoteCtx::of(on, empty), mods, sym) {
            Some(NoteKey::Newline) => _ = field.newline(),
            Some(NoteKey::Save) if empty => match finding {
                // Emptied, it goes; nothing there, there is nothing to do.
                Some((of, id)) => {
                    let panel = self.ui.overlays.feature_tab.panel.as_mut();
                    let Some((project, slug)) = panel.map(|p| {
                        p.drop_note();
                        (p.project.clone(), p.slug.clone())
                    }) else {
                        return true;
                    };
                    match of {
                        ItemOf::Finding => self.delete_finding_comment(&project, &slug, &id),
                        ItemOf::Suggestion => self.delete_suggestion_comment(&project, &slug, &id),
                    }
                }
                // A comment says what to change already: Not done with no
                // note still sends it again.
                None => match self.note_on_comment() {
                    Some(i) => {
                        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                            panel.drop_note();
                        }
                        self.apply_manual_test(Outcome::Fail(i, String::new()));
                    }
                    None => self.show_warning(NO_NOTE.into()),
                },
            },
            Some(NoteKey::Save) => {
                self.keep_criterion_note();
            }
            // Esc never saves: what is written waits as a draft for the
            // card's next note.
            Some(NoteKey::Park) => {
                if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                    panel.park_note();
                }
            }
            Some(NoteKey::Discard) => {
                if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                    panel.discard_note();
                }
            }
            None => {
                field.key(mods, sym, typed);
            }
        }
        true
    }

    /// The comment whose note is being written, by its row: none for a
    /// criterion's.
    fn note_on_comment(&self) -> Option<usize> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let Some((CardNote::Criterion(i), _)) = &panel.note else {
            return None;
        };
        let criteria = self.view.features.criteria(&panel.project, &panel.slug);
        criteria.get(*i).filter(|c| c.comment).map(|_| *i)
    }

    /// See `Features::writing_criterion_note`.
    pub(crate) fn writing_criterion_note(&self) -> bool {
        self.ui.overlays.feature_tab.writing_criterion_note()
    }

    /// Stop writing a note, saving it if one was written: a note written is
    /// never thrown away. False when it could not be saved yet, and goes on
    /// being written.
    pub(crate) fn keep_criterion_note(&mut self) -> bool {
        let Some((on, field)) =
            (self.ui.overlays.feature_tab.panel.as_mut()).and_then(|p| p.take_note())
        else {
            return true;
        };
        let note = field.trim().to_owned();
        if !note.is_empty() {
            match on {
                CardNote::Criterion(i) => self.apply_manual_test(Outcome::Fail(i, note)),
                CardNote::Item { of, id, accept, .. } => {
                    let names = (self.ui.overlays.feature_tab.panel.as_ref())
                        .map(|p| (p.project.clone(), p.slug.clone()));
                    if let Some((project, slug)) = names {
                        match of {
                            ItemOf::Finding => {
                                self.note_finding(&project, &slug, &id, &note);
                            }
                            // A question answered to accept it is accepted.
                            ItemOf::Suggestion => {
                                self.keep_suggestion_note(&project, &slug, &id, &note, accept);
                            }
                        }
                    }
                }
            }
        }
        !self.ui.overlays.feature_tab.writing_criterion_note()
    }

    /// Do what the criteria of the feature on the tab asked.
    pub fn apply_manual_test(&mut self, outcome: Outcome) {
        let Some((project, slug)) = (self.ui.overlays.feature_tab.panel.as_ref())
            .map(|p| (p.project.clone(), p.slug.clone()))
        else {
            return;
        };
        self.apply_manual_test_on(&project, &slug, outcome);
    }

    /// Do what the criteria of feature `slug` of `project` asked, from its
    /// page or from the criteria strip over its sandbox's app.
    pub(crate) fn apply_manual_test_on(&mut self, project: &str, slug: &str, outcome: Outcome) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let on_page = self.ui.overlays.feature_tab.panel_on(&project, &slug);
        let Some(feature) = self.feature(&project, &slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let title = feature.title.clone();
        let marks = crate::features::marks_criteria(feature, Stage::ManualTest);
        let criteria = self.view.features.criteria(&project, &slug).to_vec();
        let reading = self.feature_reading(&project, &slug).cloned();
        let patch = reading.as_ref().map(|r| r.patch.clone());
        let reading_text =
            format!("Still reading the code of \u{201c}{title}\u{201d}; try again in a moment");
        if let Some(i) = outcome.criterion().filter(|_| on_page) {
            self.select_criterion(i);
        }
        match outcome {
            Outcome::Write(_) if !on_page => {}
            Outcome::Write(i) => {
                let Some(c) = criteria.get(i) else {
                    return;
                };
                let note = self.feature(&project, &slug).and_then(|f| {
                    let check = manual::check(f.manual.as_ref(), c)?;
                    Some(check.note.clone())
                });
                self.write_criterion_note(i, note.as_deref().unwrap_or(""));
            }
            Outcome::Toggle(i) | Outcome::Fail(i, _) => {
                let Some(c) = criteria.get(i) else {
                    return;
                };
                // Done, or gone back to Verify with its fixes, it still
                // takes marks: what fails waits for it to send.
                if !marks {
                    let why = match self.feature(&project, &slug).map(|f| f.status) {
                        Some(Status::Open) => "hasn't got to Manual test yet",
                        _ => "isn't open",
                    };
                    return self.show_warning(format!("\u{201c}{title}\u{201d} {why}"));
                }
                let Some(patch) = patch else {
                    // The note goes back in its field, not thrown away.
                    if let Outcome::Fail(_, note) = &outcome
                        && on_page
                    {
                        self.write_criterion_note(i, note);
                    }
                    return self.show_warning(reading_text);
                };
                let passed = (self.feature(&project, &slug))
                    .and_then(|f| manual::check(f.manual.as_ref(), c))
                    .is_some_and(|k| k.state == Verdict::Pass);
                let text = c.text.clone();
                // Marked, it was read; passed, it folds: what is left to try
                // is what stays open.
                let passes = !passed && matches!(outcome, Outcome::Toggle(_));
                let note = match outcome {
                    Outcome::Fail(_, note) => Some(note),
                    _ => None,
                };
                let id = c.id.clone();
                self.manual_change::<()>(&project, &slug, ManualChange::Mark { id, patch, note });
                self.change_folds(&project, &slug, |folds, _| {
                    let folded = passes && folds.open.remove(&text);
                    folds.see(&text) || folded
                });
            }
            Outcome::Clear(i) => {
                let Some(c) = criteria.get(i) else {
                    return;
                };
                let id = c.id.clone();
                self.manual_change::<()>(&project, &slug, ManualChange::Clear { id });
            }
            Outcome::MarkPassed => {
                self.flow_act::<()>(&project, &slug, crate::flow::Act::ManualPassed);
            }
            Outcome::SendFailures => {
                let act = crate::flow::Act::ManualFixesGo { unplanned: false };
                self.flow_act::<()>(&project, &slug, act);
            }
            Outcome::MakeFixes => {
                let act = crate::flow::Act::ManualFixesGo { unplanned: true };
                self.flow_act::<()>(&project, &slug, act);
            }
            Outcome::EditComment(i) => {
                let Some(c) = criteria.get(i).filter(|c| c.comment) else {
                    return;
                };
                self.ask_edit_manual_comment(&project, &slug, &c.id, &c.text);
            }
            Outcome::DeleteComment(i) => {
                let Some(c) = criteria.get(i).filter(|c| c.comment) else {
                    return;
                };
                self.delete_manual_comment(&project, &slug, &c.id.clone());
            }
        }
    }

    /// Whether comments can be added to feature `slug`'s manual test now; if
    /// not, says why.
    fn comments_open_to(&mut self, project: &str, slug: &str) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            self.show_warning("That feature is gone".into());
            return false;
        };
        // As criteria are marked: also while Verify and the reviews go over
        // its fixes, and once done. What is open waits for it to send.
        if !crate::features::marks_criteria(feature, Stage::ManualTest) {
            let title = feature.title.clone();
            let why = match feature.status {
                Status::Open => "hasn't got to Manual test yet",
                _ => "isn't open",
            };
            self.show_warning(format!("\u{201c}{title}\u{201d} {why}"));
            return false;
        }
        true
    }

    /// The patch-id of feature `slug`'s code as last read, to try a comment
    /// on; `None` says it is still being read.
    fn comment_patch(&mut self, project: &str, slug: &str) -> Option<String> {
        let patch = self.manual_patch(project, slug);
        if patch.is_none() {
            let title = self
                .feature(project, slug)
                .map_or(String::new(), |f| f.title.clone());
            self.probe_feature(project, slug);
            self.show_warning(format!(
                "Still reading the code of \u{201c}{title}\u{201d}; try again in a moment"
            ));
        }
        patch
    }

    /// Add a comment of the user's own saying `text` to feature `slug`'s
    /// manual test: open, to go to Build with the failures. Its id; none
    /// when it wasn't, as said, and the dialog keeps what was typed.
    pub(crate) fn add_manual_comment(
        &mut self,
        project: &str,
        slug: &str,
        text: &str,
    ) -> Option<String> {
        if !self.comments_open_to(project, slug) {
            return None;
        }
        let patch = self.comment_patch(project, slug)?;
        let text = text.trim().to_owned();
        let change = ManualChange::AddComment { text, patch };
        let id = self.manual_change::<Option<String>>(project, slug, change)?;
        self.comments_changed(project, slug);
        // It lands at the end of the sheet, selected, and shows on the strip.
        self.show_comment(project, slug, &id);
        self.show_success(format!(
            "Comment {id} added, to go to Build with the failures"
        ));
        Some(id)
    }

    /// Ask what comment `id` of feature `slug`'s manual test, saying `text`,
    /// should say.
    fn ask_edit_manual_comment(&mut self, project: &str, slug: &str, id: &str, text: &str) {
        if self.comments_open_to(project, slug) {
            self.ask_edit_comment(project, slug, id, text);
        }
    }

    /// Make comment `id` of feature `slug`'s manual test say `text`: open
    /// again, as it asks for something new. False when it wasn't, as said.
    pub(crate) fn edit_manual_comment(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        text: &str,
    ) -> bool {
        if !self.comments_open_to(project, slug) {
            return false;
        }
        let Some(patch) = self.comment_patch(project, slug) else {
            return false;
        };
        let change = ManualChange::EditComment {
            id: id.to_owned(),
            text: text.trim().to_owned(),
            patch,
        };
        let Some(was) = self.manual_change::<Option<String>>(project, slug, change) else {
            return true;
        };
        // It stays open or folded, and read, as it was.
        let key = folds_key(project, slug);
        if let Some(folds) = self.projects.criteria_folds.get_mut(&key) {
            let new = text.trim().to_owned();
            if folds.open.remove(&was) {
                folds.open.insert(new.clone());
            }
            if folds.seen.remove(&was) {
                folds.seen.insert(new);
            }
            self.projects.save();
        }
        self.comments_changed(project, slug);
        self.show_success(format!("Issue {id} changed: open again"));
        true
    }

    /// Delete comment `id` of feature `slug`'s manual test; the toast can
    /// bring it back (checklist C4).
    pub(crate) fn delete_manual_comment(&mut self, project: &str, slug: &str, id: &str) {
        if !self.comments_open_to(project, slug) {
            return;
        }
        let change = ManualChange::DeleteComment { id: id.to_owned() };
        let Some(removed) = self.manual_change::<Option<manual::Removed>>(project, slug, change)
        else {
            return self.show_warning(format!("There's no issue {id}"));
        };
        self.comments_changed(project, slug);
        let undo = crate::ui::menu::MenuAction::RestoreManualComment {
            project: project.to_owned(),
            slug: slug.to_owned(),
            removed: Box::new(removed),
        };
        self.toast_with(
            format!("Issue {id} deleted"),
            crate::ui::toast::Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
    }

    /// Undo `delete_manual_comment`.
    pub(crate) fn restore_manual_comment(
        &mut self,
        project: &str,
        slug: &str,
        removed: manual::Removed,
    ) {
        if !self.comments_open_to(project, slug) {
            return;
        }
        let id = removed.comment.id.clone();
        let removed = Box::new(removed);
        if !self.manual_change::<bool>(project, slug, ManualChange::RestoreComment { removed }) {
            return self.show_warning(format!("Issue {id} is there already"));
        }
        self.comments_changed(project, slug);
        self.show_comment(project, slug, &id);
        self.show_success(format!("Issue {id} is back"));
    }

    /// Comment `id` of feature `slug` is the one selected on its page and
    /// shown on its criteria strip.
    fn show_comment(&mut self, project: &str, slug: &str, id: &str) {
        let Some(at) = (self.view.features.criteria(project, slug).iter()).position(|c| c.id == id)
        else {
            return;
        };
        self.show_on_strip(project, slug, at);
        if self.ui.overlays.feature_tab.panel_on(project, slug) {
            self.select_criterion(at);
        }
    }

    /// Feature `slug`'s comments changed: saved, and its sheet reads them.
    fn comments_changed(&mut self, project: &str, slug: &str) {
        self.view.load_criteria(project, slug);
        self.sync_feature_page();
    }

    /// Have the flow make `change` to feature `slug`'s manual test: what it
    /// answers.
    pub(crate) fn manual_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ManualChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::Manual { change })
    }

    /// Start writing criterion `i`'s note, from `note`, on its card.
    fn write_criterion_note(&mut self, i: usize, note: &str) {
        let field = TextField::multiline(note);
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.open_note(CardNote::Criterion(i), field);
        }
        self.stop_key_repeat();
        self.select_criterion(i);
    }
}
