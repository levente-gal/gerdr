//! What a gerdr with a window adds to `plan_doc`.

use super::*;
use crate::{Gerdr, features::stages::review_cards::ItemAct};

impl Gerdr {
    /// Review feature `slug`'s suggestions where they apply in the plan:
    /// its Suggestions tab, the cursor on the first still to decide.
    pub(crate) fn review_in_plan(&mut self, project: &str, slug: &str) {
        let first = (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref()?.first_open())
            .map(|s| s.id.clone());
        self.open_suggestions(project, slug, first);
    }

    /// Show suggestion `id` of feature `slug` where it applies in the plan,
    /// the cursor on it.
    pub(crate) fn show_in_plan(&mut self, project: &str, slug: &str, id: &str) {
        self.open_suggestions(project, slug, Some(id.to_owned()));
    }

    /// Open (or show) feature `slug`'s Suggestions tab, the cursor going to
    /// `focus` if given.
    fn open_suggestions(&mut self, project: &str, slug: &str, focus: Option<String>) {
        self.open_doc_tab(project, slug, DocFile::Suggestions);
        self.suggestions_follow(Some((project, slug)), focus);
    }

    /// Bring what shows Plan review's suggestions in line with the record:
    /// as the record changes, and as the watch reads a rewrite in.
    pub(crate) fn plan_doc_follows(&mut self) {
        self.suggestions_follow(None, None);
    }

    /// The Suggestions tabs, of feature `only` or of any: by workspace and
    /// tab, with their feature.
    fn suggestion_tabs(&self, only: Option<(&str, &str)>) -> Vec<(usize, usize, String, String)> {
        let mut tabs = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                let Some(doc) = tab.review().and_then(|r| r.wd.doc()) else {
                    continue;
                };
                let wanted = only.is_none_or(|(p, s)| doc.project == p && doc.slug == s);
                if doc.file == DocFile::Suggestions && wanted {
                    tabs.push((w, t, doc.project.clone(), doc.slug.clone()));
                }
            }
        }
        tabs
    }

    /// Lay the suggestions again in the Suggestions tabs (of feature `only`,
    /// or of any) whose record changed, or, with `focus`, the cursor going
    /// to it. A comment being written there waits: they are laid once it is
    /// kept.
    fn suggestions_follow(&mut self, only: Option<(&str, &str)>, focus: Option<String>) {
        for (w, t, project, slug) in self.suggestion_tabs(only) {
            let fresh = SuggestionsOf::of(self.feature(&project, &slug), focus.clone());
            let Some(mode) = self.workspaces[w].tabs[t].review().map(|r| r.mode) else {
                continue;
            };
            let env = self.doc_env(mode);
            let Some(review) = self.workspaces[w].tabs[t].review_mut() else {
                continue;
            };
            let wd = &mut review.wd;
            let Some(doc) = wd.kind.doc_mut() else {
                continue;
            };
            if wd.diff.editing.is_some() || doc.suggestions.as_ref() == Some(&fresh) {
                continue;
            }
            doc.suggestions = Some(fresh);
            wd.place_suggestions(env);
        }
    }

    /// The feature whose Suggestions tab shows.
    fn shown_suggestions(&self) -> Option<(String, String)> {
        let doc = self.wd()?.doc()?;
        (doc.file == DocFile::Suggestions).then(|| (doc.project.clone(), doc.slug.clone()))
    }

    /// Suggestion `id`, flagged on the plan, decided: in the findings' words
    /// (Fix is accept, Dismiss reject, Reopen clear). Decided, the cursor
    /// goes on to the next still to decide.
    pub(crate) fn plan_doc_decide(&mut self, id: &str, decision: Decision) {
        let Some((project, slug)) = self.shown_suggestions() else {
            return;
        };
        let next = (!matches!(decision, Decision::Reopen))
            .then(|| self.wd()?.diff.next_undecided(id))
            .flatten();
        let before = self.suggestion_of(&project, &slug, id).cloned();
        self.apply_suggestion(&project, &slug, id, ItemAct::Decide(decision));
        // Refused, or a question's answer field opened: the cursor stays.
        if next.is_some() && self.suggestion_of(&project, &slug, id) != before.as_ref() {
            self.suggestions_follow(Some((&project, &slug)), next);
        }
    }

    /// The user's own suggestion `id`, flagged on the plan, deleted (with
    /// Undo).
    pub(crate) fn plan_doc_delete_own(&mut self, id: &str) {
        if let Some((project, slug)) = self.shown_suggestions() {
            self.apply_suggestion(&project, &slug, id, ItemAct::DeleteOwn);
        }
    }

    /// Suggestion `id`, flagged on the plan, reworded in its dialog: its
    /// change, or what one of the user's own says.
    pub(crate) fn plan_doc_edit(&mut self, id: &str) {
        if let Some((project, slug)) = self.shown_suggestions() {
            self.apply_suggestion(&project, &slug, id, ItemAct::Edit);
        }
    }

    /// The user's comment on suggestion `id`, written on the plan, kept: a
    /// question's answer. Emptied, it is deleted (with Undo).
    pub(crate) fn plan_doc_note(&mut self, id: &str, text: &str) {
        let Some((project, slug)) = self.shown_suggestions() else {
            return;
        };
        match text.is_empty() {
            true => self.apply_suggestion(&project, &slug, id, ItemAct::DeleteComment),
            false => {
                self.note_suggestion(&project, &slug, id, text);
                self.plan_doc_follows();
            }
        }
    }
}
