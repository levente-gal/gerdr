//! What a gerdr with a window adds to `review`.

use super::*;
use crate::{
    Gerdr,
    features::{CardNote, PanelOutcome},
    ui::{menu::MenuAction, text_field::TextField},
};

impl Gerdr {
    /// Decide finding `id` of feature `slug`'s AI review: Fix, Dismiss
    /// with a reason, or back to undecided. Saves the record; tells the
    /// user why when it can't (the feature isn't at AI review, no such
    /// finding, an empty reason). Once no finding holds up, AI review is
    /// marked done on the code as it is.
    pub fn decide_finding(&mut self, project: &str, slug: &str, id: &str, decision: Decision) {
        let decide = PanelOutcome::DecideFinding(id.to_owned(), decision);
        self.press_planned(project, slug, &decide, "");
    }

    /// Mark every undecided finding of feature `slug`'s AI review to fix.
    pub(crate) fn fix_all_findings(&mut self, project: &str, slug: &str) {
        self.press_planned(project, slug, &PanelOutcome::FixAllFindings, "");
    }

    /// Have the flow make `change` to feature `slug`'s AI review: what it
    /// answers, its default when it didn't (why is said).
    fn review_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ReviewChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::Review { change })
    }

    /// Set the user's comment on finding `id`; empty deletes it. Whether it
    /// was set: why not is said.
    pub(crate) fn note_finding(&mut self, project: &str, slug: &str, id: &str, text: &str) -> bool {
        // Left as it was: nothing to save or log.
        let review = self.feature(project, slug).and_then(|f| f.review.as_ref());
        if review
            .and_then(|r| r.finding(id))
            .is_some_and(|f| f.note == text.trim())
        {
            return true;
        }
        let (id, note) = (id.to_owned(), text.to_owned());
        self.review_change::<bool>(project, slug, ReviewChange::Note { id, note })
    }

    /// Delete the user's comment on finding `id`: the toast can bring it back
    /// (checklist C4).
    pub(crate) fn delete_finding_comment(&mut self, project: &str, slug: &str, id: &str) {
        let delete = PanelOutcome::DeleteFindingComment(id.to_owned());
        self.press_planned(project, slug, &delete, "");
    }

    /// Delete item `id` of the user's own from feature `slug`'s AI review: it
    /// goes for good, not dismissed. The toast can bring it back (checklist C4).
    pub(crate) fn delete_own_finding(&mut self, project: &str, slug: &str, id: &str) {
        let delete = PanelOutcome::DeleteOwnFinding(id.to_owned());
        self.press_planned(project, slug, &delete, "");
    }

    /// Undo `delete_own_finding`. Past AI review `change_review` refuses, and
    /// says why: its findings are settled.
    pub(crate) fn restore_own_finding(
        &mut self,
        project: &str,
        slug: &str,
        at: usize,
        finding: review_import::Finding,
    ) {
        let selected = self.selected_review_card();
        let finding = Box::new(finding);
        let done =
            self.review_change::<bool>(project, slug, ReviewChange::RestoreOwn { at, finding });
        if done {
            self.feature_findings_changed(project, slug);
            self.reselect_review_card(selected);
        }
    }

    /// Change the comments the user left in feature `slug`'s diff with
    /// `change`: what it made of them, if it changed any. They go to the open
    /// diff if it is that feature's, else to their file; a failure to save says
    /// so. The page shows the change at once, with no wait for the next probe.
    fn change_diff_notes<R>(
        &mut self,
        project: &str,
        slug: &str,
        change: impl FnOnce(&mut Vec<review::Comment>) -> Option<R>,
    ) -> Option<R> {
        let selected = self.selected_review_card();
        let env = self.worktree_env();
        let open = self
            .wd_mut()
            .filter(|wd| (wd.feature()).is_some_and(|fe| fe.project == project && fe.slug == slug));
        let (done, own) = if let Some(wd) = open {
            let mut own = wd.diff.review.without_findings().comments;
            let done = change(&mut own)?;
            wd.diff.review.comments.clone_from(&own);
            wd.diff.review_dirty = true;
            wd.place_findings(env);
            self.feature_save_review();
            (done, own)
        } else {
            // The flow daemon writes them, change by change.
            let path = store::dir(None, project, slug).join(COMMENTS);
            let was = review::load_file(&path).comments;
            let mut now = was.clone();
            let done = change(&mut now)?;
            for change in crate::features::stages::doc_review::comment_changes(&was, &now) {
                if !self.code_comment_act(project, slug, change) {
                    return None;
                }
            }
            (done, now)
        };
        self.notes_are(project, slug, own);
        self.reselect_review_card(selected);
        self.probe_feature(project, slug);
        Some(done)
    }

    /// Delete comment `c` the user left in feature `slug`'s diff: the toast
    /// can bring it back (checklist C4).
    pub(crate) fn delete_diff_note(&mut self, project: &str, slug: &str, c: &review::Comment) {
        let at = self.change_diff_notes(project, slug, |own| {
            let at = own.iter().position(|x| x == c)?;
            own.remove(at);
            Some(at)
        });
        let Some(at) = at else {
            return self.show_warning("That comment is gone already".into());
        };
        let undo = MenuAction::RestoreDiffNote {
            project: project.to_owned(),
            slug: slug.to_owned(),
            at,
            comment: Box::new(c.clone()),
        };
        self.toast_with(
            "Comment deleted".to_owned(),
            Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
    }

    /// Undo `delete_diff_note`.
    pub(crate) fn restore_diff_note(
        &mut self,
        project: &str,
        slug: &str,
        at: usize,
        comment: review::Comment,
    ) {
        self.change_diff_notes(project, slug, |own| {
            let at = at.min(own.len());
            own.insert(at, comment);
            Some(())
        });
    }

    /// Make comment `c` the user left in feature `slug`'s diff say `text`.
    pub(crate) fn edit_diff_note(
        &mut self,
        project: &str,
        slug: &str,
        c: &review::Comment,
        text: &str,
    ) {
        let text = text.trim().to_owned();
        let done = self.change_diff_notes(project, slug, |own| {
            own.iter_mut().find(|x| *x == c).map(|x| x.text = text)
        });
        match done {
            Some(()) => self.show_success("Comment saved, to go to Build with the fixes".into()),
            None => self.show_warning("That comment is gone already".into()),
        }
    }

    /// Show comment `c` the user left in feature `slug`'s diff.
    pub(crate) fn show_diff_note(&mut self, project: &str, slug: &str, c: review::Comment) {
        self.open_feature_diff(project, slug, None);
        let sent = self.sent_notes(project, slug);
        if let Some(fe) = (self.wd_mut().and_then(|wd| wd.feature_mut()))
            .filter(|fe| fe.project == project && fe.slug == slug)
        {
            fe.sent_notes = sent;
            // Its diff is being read: the cursor goes there once it is. One
            // that went to Build is found by id, as a finding is.
            match c.flag {
                Some(flag) => fe.focus = Some(flag.id),
                None => fe.focus_note = Some(c),
            }
        }
        // On the page it may have been read already.
        let env = self.worktree_env();
        if let Some(wd) = self.inline_wd_mut().filter(|wd| wd.read) {
            wd.place_findings(env);
        }
    }

    /// Write or edit the user's comment on finding `id`, on its card on the
    /// page: the keyboard goes to it there.
    pub(crate) fn write_finding_comment(&mut self, project: &str, slug: &str, id: &str) {
        let of = crate::feature::review_items::ItemOf::Finding;
        let Some(f) = (self.item_to_ask(project, slug, of, id)).and_then(|f| f.into_finding())
        else {
            return;
        };
        if let Err(why) = review_import::note_editable(&f.id, f.state) {
            return self.show_warning(why);
        }
        let field = TextField::multiline(&f.note);
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        let on = CardNote::Item {
            of: crate::feature::review_items::ItemOf::Finding,
            id: id.to_owned(),
            accept: false,
            saved: !f.note.is_empty(),
        };
        panel.open_note(on, field);
        self.stop_key_repeat();
        self.select_panel_finding(id);
    }

    /// Reword finding `id`'s fix.
    pub(crate) fn edit_finding(&mut self, project: &str, slug: &str, id: &str, fix: &str) {
        let (id_, fix) = (id.to_owned(), fix.to_owned());
        let done = self.review_change::<bool>(project, slug, ReviewChange::Edit { id: id_, fix });
        if !done {
            return;
        }
        let review = self.feature(project, slug).and_then(|f| f.review.as_ref());
        let left = review.map_or(1, |r| r.count(FindingState::Open));
        let text = format!("Finding {id} edited and marked to fix");
        match left {
            0 => self.flow_act::<()>(project, slug, crate::flow::Act::OfferFixes { text }),
            _ => self.show_success(text),
        }
    }

    /// Rewrite item `id` of the user's own.
    pub(crate) fn edit_own_finding(&mut self, project: &str, slug: &str, id: &str, text: &str) {
        let (id_, text) = (id.to_owned(), text.to_owned());
        let done =
            self.review_change::<bool>(project, slug, ReviewChange::EditOwn { id: id_, text });
        if done {
            self.show_success(format!("Comment {id} edited"));
        }
    }

    /// Add an item of the user's own to feature `slug`'s AI review, to go
    /// to Build with the findings to fix.
    pub(crate) fn add_finding_comment(&mut self, project: &str, slug: &str, text: &str) {
        // Past AI review, its findings are settled: with the user's others.
        let stage = self.feature(project, slug).and_then(Feature::current);
        if stage == Some(Stage::CodeReview) {
            return self.add_general_comment(project, slug, text);
        }
        let text = text.to_owned();
        let added = self.review_change::<Option<String>>(project, slug, ReviewChange::Add { text });
        if let Some(added) = added {
            if let Some(fe) = (self.wd_mut().and_then(|wd| wd.feature_mut()))
                .filter(|fe| fe.project == project && fe.slug == slug)
            {
                fe.focus = Some(added.clone());
            }
            self.feature_findings_changed(project, slug);
            // It lands at the top of the page's list.
            self.select_panel_finding(&added);
            self.show_success(format!(
                "Comment {added} added, to go to Build with the fixes"
            ));
        }
    }

    /// Send feature `slug`'s AI review findings the user wants fixed to
    /// its Build agent, through a fix plan, once none waits to be decided,
    /// with the comments they left in its diff; they are sent then, and the
    /// next review checks them.
    pub fn send_findings(&mut self, project: &str, slug: &str) {
        let send = crate::features::PanelOutcome::SendFixes;
        self.press_planned(project, slug, &send, "");
    }

    /// The same with no fix plan: the Build agent makes the fixes at once,
    /// what the user wrote with them as written.
    pub fn make_finding_fixes(&mut self, project: &str, slug: &str) {
        let make = crate::features::PanelOutcome::MakeFindingFixes;
        self.press_planned(project, slug, &make, "");
    }

    /// Feature `slug`'s findings went to its Build agent: from its diff,
    /// that closes, what it sent gone from it, back on the page; with
    /// `comments`, their cards go with them, with no wait for the probe.
    pub(crate) fn findings_sent(&mut self, project: &str, slug: &str, comments: bool) {
        if comments {
            self.notes_are(project, slug, Vec::new());
        }
        let open = (self.feature_of()).is_some_and(|fe| fe.project == project && fe.slug == slug);
        if open {
            if let Some(wd) = self.wd_mut() {
                wd.diff.review.comments.retain(|c| c.flag.is_some());
                wd.diff.review_dirty = false;
            }
            self.close_feature_diff(false);
        }
    }

    /// Feature `slug`'s Build agent was just sent work: its tab comes up only
    /// when the agent waits for the user to send its prompt. One told the
    /// work by itself runs behind the page, where the rail and the stage's
    /// card say so, and the user stays where they are.
    pub(crate) fn show_build_agent(&mut self, project: &str, slug: &str) {
        let Some(run) = (self.feature(project, slug)).and_then(|f| f.runs.get(&Stage::Build))
        else {
            return;
        };
        if !run.waits_to_send() {
            return;
        }
        if let Some(pane) = (run.pane.clone()).filter(|p| self.pane_there(p)) {
            self.focus_agent(&crate::agents::AgentKey::Herdr(pane));
        }
    }
}
