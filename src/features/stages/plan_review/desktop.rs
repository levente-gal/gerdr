//! What a gerdr with a window adds to `plan_review`.

use super::*;
use crate::{
    Gerdr,
    features::CardNote,
    ui::{confirm::Then, menu::MenuAction, text_field::TextField},
};

impl Gerdr {
    /// Have the flow make `change` to feature `slug`'s suggestions: what it
    /// answers, its default when it didn't (why is said).
    fn plan_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: PlanChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::PlanReview { change })
    }

    /// Suggestion `id` of feature `slug`, as it is now.
    pub(crate) fn suggestion_of(&self, project: &str, slug: &str, id: &str) -> Option<&Suggestion> {
        self.feature(project, slug)?
            .plan_review
            .as_ref()?
            .suggestion(id)
    }

    /// Decide suggestion `id`, log it, save and say so, offering what comes
    /// next once nothing is left to decide; why not when it can't be.
    /// Whether it was.
    pub(crate) fn decide_suggestion_said(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        decision: Decision,
    ) -> bool {
        let was = (self.suggestion_of(project, slug, id)).map_or(State::Open, |s| s.state);
        let decides = was == State::Open && decision != Decision::Clear;
        // The card moves among the decided: the keys go on to what is left,
        // found before the list changes.
        let next = match decides {
            true => self.after_decided_card(ItemOf::Suggestion, id),
            false => self.selected_review_card(),
        };
        let done = decided_text(id, was, &decision);
        let logged = match &decision {
            Decision::Reject(why) => format!("{done}: {}", why.trim()),
            _ => done.clone(),
        };
        let decided = self.plan_change::<bool>(
            project,
            slug,
            PlanChange::Decide {
                id: id.to_owned(),
                decision,
                logged,
            },
        );
        if decided {
            match decides {
                true => self.go_to_decided_card(next),
                false => self.reselect_review_card(next),
            }
            // Undo while others are left to decide: once none is, the toast
            // offers the final plan instead.
            let left = (self.feature(project, slug))
                .and_then(|f| f.plan_review.as_ref())
                .map_or(0, |r| r.open());
            let undo = (decides && left > 0).then(|| MenuAction::ReopenItem {
                project: project.to_owned(),
                slug: slug.to_owned(),
                of: ItemOf::Suggestion,
                id: id.to_owned(),
            });
            self.after_suggestion_decision(project, slug, done, undo);
        }
        decided
    }

    /// Reject suggestion `id` for `why`, from the dialog asking it: the
    /// keyboard goes on to the next card left to decide.
    pub(crate) fn reject_suggestion(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        why: &str,
    ) -> bool {
        self.decide_suggestion_said(project, slug, id, Decision::Reject(why.to_owned()))
    }

    /// What comes of a change to feature `slug`'s suggestions, said in
    /// `done`, with `undo` on its toast; once nothing is left to decide, the
    /// final plan is offered instead. An offer has its own button, so only
    /// the toast that says `done` can undo (as AI review's `after_decision`).
    fn after_suggestion_decision(
        &mut self,
        project: &str,
        slug: &str,
        done: String,
        undo: Option<MenuAction>,
    ) {
        let Some(review) = self
            .feature(project, slug)
            .and_then(|f| f.plan_review.as_ref())
        else {
            return;
        };
        if review.open() == 0 && !review.suggestions.is_empty() && undo.is_none() {
            let text = all_decided_text(review);
            return self.offer_final_plan(project, slug, text);
        }
        let button = undo.map(|undo| ("Undo".to_owned(), undo));
        self.toast_with(done, Level::Success, button);
    }

    /// Say `text`, with a button for what comes next now that nothing of
    /// feature `slug`'s suggestions is left to decide: write the final plan,
    /// or with nothing accepted go on with the plan as it is. Nothing starts
    /// by itself.
    fn offer_final_plan(&mut self, project: &str, slug: &str, text: String) {
        let accepted = (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref())
            .is_some_and(PlanReview::any_accepted);
        let label = match accepted {
            true => "Write final plan",
            false => "Use the plan as it is",
        };
        let then = MenuAction::WriteFinalPlan(project.to_owned(), slug.to_owned());
        self.toast_with(text, Level::Success, Some((label.to_owned(), then)));
    }

    /// Accept every open suggestion of feature `slug` but the questions
    /// still to answer and those a later run left out; its toast's Undo
    /// opens them again.
    pub(crate) fn accept_all_suggestions(&mut self, project: &str, slug: &str) {
        let accepted =
            self.plan_change::<Option<Vec<String>>>(project, slug, PlanChange::AcceptAll);
        let Some((review, accepted)) = (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref())
            .zip(accepted)
        else {
            return;
        };
        let mut text = format!("{} accepted", plural(accepted.len(), "suggestion"));
        if let waiting @ 1.. = review.waiting_answer() {
            text = format!("{text}; {}", waiting_text(waiting));
        }
        // The page offers what comes next: this toast only undoes.
        let undo = MenuAction::ReopenSuggestions {
            project: project.to_owned(),
            slug: slug.to_owned(),
            ids: accepted,
        };
        self.toast_with(text, Level::Success, Some(("Undo".to_owned(), undo)));
    }

    /// Undo `accept_all_suggestions`: open again those of `ids` still
    /// accepted.
    pub(crate) fn reopen_suggestions(&mut self, project: &str, slug: &str, ids: &[String]) {
        let ids = ids.to_vec();
        let n = self.plan_change::<Option<usize>>(project, slug, PlanChange::ReopenAll { ids });
        if let Some(n) = n {
            self.show_success(format!("{} open again", plural(n, "suggestion")));
        }
    }

    /// Set suggestion `id`'s note, a question's answer; empty deletes it.
    /// Whether it was set: why not is said.
    pub(crate) fn note_suggestion(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        note: &str,
    ) -> bool {
        // Left as it was: nothing to save or log.
        let s = self.suggestion_of(project, slug, id);
        if s.is_some_and(|s| s.note == note.trim()) {
            return true;
        }
        let answered =
            s.is_some_and(|s| s.kind == plan_review::Kind::Question && s.state == State::Accepted);
        if note.trim().is_empty() && answered {
            self.show_warning(
                "An accepted question keeps its answer: take the decision back first".into(),
            );
            return false;
        }
        let (id, note) = (id.to_owned(), note.to_owned());
        self.plan_change::<bool>(project, slug, PlanChange::Note { id, note })
    }

    /// Keep what the user wrote on suggestion `id`'s card, and accept it
    /// when they wrote it to (`accept`: a question answered to accept it).
    pub(crate) fn keep_suggestion_note(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        note: &str,
        accept: bool,
    ) {
        // An answer to an open question is what accepting it asks for:
        // answered, it is decided, not left counted to decide.
        let question = (self.suggestion_of(project, slug, id))
            .is_some_and(|s| s.kind == plan_review::Kind::Question && s.state == State::Open);
        let accept = accept || (question && !note.trim().is_empty());
        if self.note_suggestion(project, slug, id, note) && accept {
            self.decide_suggestion_said(project, slug, id, Decision::Accept);
        }
    }

    /// Delete the user's comment on suggestion `id`: the toast can bring it
    /// back (checklist C4).
    pub(crate) fn delete_suggestion_comment(&mut self, project: &str, slug: &str, id: &str) {
        let note = (self.suggestion_of(project, slug, id)).map(|s| s.note.clone());
        let Some(note) = note.filter(|note| !note.is_empty()) else {
            return;
        };
        if !self.note_suggestion(project, slug, id, "") {
            return;
        }
        let undo = MenuAction::RestoreItemComment {
            project: project.to_owned(),
            slug: slug.to_owned(),
            of: ItemOf::Suggestion,
            id: id.to_owned(),
            note,
        };
        let what = match self.suggestion_of(project, slug, id) {
            Some(s) if s.kind == plan_review::Kind::Question => "Answer",
            _ => "Comment",
        };
        self.toast_with(
            format!("{what} on {id} deleted"),
            Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
    }

    /// Undo `delete_suggestion_comment`: refused, and why, once the
    /// suggestions can't be decided any more.
    pub(crate) fn restore_suggestion_comment(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        note: &str,
    ) {
        let why = self.feature(project, slug).map(why_not_restore);
        if let Some(why) = why.flatten() {
            return self.show_warning(format!("Can't put the comment on {id} back: {why}"));
        }
        self.note_suggestion(project, slug, id, note);
    }

    /// Add the user's own suggestion saying `text`, and select it; say why
    /// when it can't be. Whether it was added.
    pub(crate) fn add_suggestion(&mut self, project: &str, slug: &str, text: &str) -> bool {
        let text = text.to_owned();
        let added = self.plan_change::<Option<String>>(project, slug, PlanChange::Add { text });
        let done = added.is_some();
        if let Some(added) = added {
            // It lands at the top of the page's list.
            self.select_panel_item(ItemOf::Suggestion, &added);
            self.show_success(format!(
                "Suggestion {added} added, to go into the final plan"
            ));
        }
        done
    }

    /// Reword suggestion `id`'s change, accepting it unless it is a question
    /// still to answer. Whether it was.
    pub(crate) fn edit_suggestion_change(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        text: &str,
    ) -> bool {
        let (id_, text) = (id.to_owned(), text.to_owned());
        let change = PlanChange::EditChange { id: id_, text };
        let done = self.plan_change::<bool>(project, slug, change);
        let Some(review) = (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref())
            .filter(|_| done)
        else {
            return done;
        };
        let accepted = review
            .suggestion(id)
            .is_some_and(|s| s.state == State::Accepted);
        let text = match accepted {
            true => format!("Suggestion {id} edited and accepted"),
            false => format!("Suggestion {id} edited"),
        };
        match review.open() {
            0 => self.offer_final_plan(project, slug, text),
            _ => self.show_success(text),
        }
        true
    }

    /// Rewrite suggestion `id` of the user's own. Whether it was.
    pub(crate) fn edit_own_suggestion(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        text: &str,
    ) -> bool {
        let (id_, text) = (id.to_owned(), text.to_owned());
        let done = self.plan_change::<bool>(project, slug, PlanChange::EditOwn { id: id_, text });
        if done {
            self.show_success(format!("Suggestion {id} edited"));
        }
        done
    }

    /// Delete suggestion `id` of the user's own: it goes for good, not
    /// rejected. The toast can bring it back (checklist C4).
    fn delete_own_suggestion_said(&mut self, project: &str, slug: &str, id: &str) {
        let selected = self.selected_review_card();
        let id_ = id.to_owned();
        let gone = self.plan_change::<Option<(usize, Suggestion)>>(
            project,
            slug,
            PlanChange::DeleteOwn { id: id_ },
        );
        let Some((at, suggestion)) = gone else {
            return;
        };
        self.reselect_review_card(selected);
        let undo = MenuAction::RestoreSuggestion {
            project: project.to_owned(),
            slug: slug.to_owned(),
            at,
            suggestion: Box::new(suggestion),
        };
        self.after_suggestion_decision(
            project,
            slug,
            format!("Suggestion {id} deleted"),
            Some(undo),
        );
    }

    /// Undo removing one of the user's own suggestions: refused, and why,
    /// once the suggestions can't be decided any more.
    pub(crate) fn restore_suggestion(
        &mut self,
        project: &str,
        slug: &str,
        at: usize,
        suggestion: Suggestion,
    ) {
        let id = suggestion.id.clone();
        let why = self.feature(project, slug).map(why_not_restore);
        if let Some(why) = why.flatten() {
            return self.show_warning(format!("Can't put {id} back: {why}"));
        }
        let selected = self.selected_review_card();
        let suggestion = Box::new(suggestion);
        let done = self.plan_change::<bool>(project, slug, PlanChange::Restore { at, suggestion });
        if done {
            self.reselect_review_card(selected);
        }
    }

    /// Where citation `i` of suggestion `id` of feature `slug` is; else why
    /// it can't be opened.
    pub(crate) fn suggestion_citation(
        &self,
        project: &str,
        slug: &str,
        id: &str,
        i: usize,
    ) -> Result<CitationPlace, String> {
        let feature = self.feature(project, slug).ok_or("That feature is gone")?;
        let citation = (feature.plan_review.as_ref())
            .and_then(|r| r.suggestion(id))
            .and_then(|s| s.evidence.get(i))
            .ok_or("This suggestion cites no code")?;
        let (root, file) = citation_place(feature, citation)?;
        Ok(CitationPlace {
            root,
            file,
            line: citation.line,
        })
    }

    /// Open `place`, a citation of feature `slug`'s plan review, in Zed: in
    /// the feature's own workspace, as its diff's Zed is.
    pub(crate) fn open_citation(&mut self, project: &str, slug: &str, place: CitationPlace) {
        let w = (self.feature_workspace(project, slug)).unwrap_or(self.active_workspace);
        self.open_line_in_zed(w, &place.root, &place.file, place.line);
    }

    /// Open citation `i` of suggestion `id` in Zed, or say why not.
    pub(crate) fn open_suggestion_code(&mut self, project: &str, slug: &str, id: &str, i: usize) {
        match self.suggestion_citation(project, slug, id, i) {
            Ok(place) => self.open_citation(project, slug, place),
            Err(why) => self.show_warning(why),
        }
    }

    /// Do `act` to suggestion `id` of feature `slug`, from its card or its
    /// keys.
    pub(crate) fn apply_suggestion(&mut self, project: &str, slug: &str, id: &str, act: ItemAct) {
        match act {
            ItemAct::Decide(decision) => {
                let decision = Decision::from_item(decision);
                // A question is accepted by answering it: the field opens.
                let unanswered =
                    (self.suggestion_of(project, slug, id)).is_some_and(Suggestion::unanswered);
                if decision == Decision::Accept && unanswered {
                    return self.write_suggestion_comment(project, slug, id, true);
                }
                self.decide_suggestion_said(project, slug, id, decision);
            }
            ItemAct::AskRefuse => self.ask_reject_suggestion(project, slug, id),
            ItemAct::Edit => self.ask_edit_suggestion(project, slug, id),
            ItemAct::Comment => self.write_suggestion_comment(project, slug, id, false),
            // A question with no answer: accepted once its answer is saved.
            ItemAct::Answer => self.write_suggestion_comment(project, slug, id, true),
            ItemAct::DeleteComment => self.delete_suggestion_comment(project, slug, id),
            ItemAct::DeleteOwn => self.delete_own_suggestion_said(project, slug, id),
            ItemAct::OpenCode => self.open_suggestion_code(project, slug, id, 0),
            ItemAct::Show => self.show_in_plan(project, slug, id),
        }
    }

    /// Write or edit the user's comment on suggestion `id`, a question's
    /// answer, on its card on the page: the keyboard goes to it there.
    /// `accept`: saving it accepts the suggestion too.
    fn write_suggestion_comment(&mut self, project: &str, slug: &str, id: &str, accept: bool) {
        let Some(s) = self.item_to_ask(project, slug, ItemOf::Suggestion, id) else {
            return;
        };
        if let Err(why) =
            crate::feature::review_items::note_editable(ItemOf::Suggestion, id, s.standing())
        {
            return self.show_warning(why);
        }
        let field = TextField::multiline(s.note());
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        let on = CardNote::Item {
            of: ItemOf::Suggestion,
            id: id.to_owned(),
            accept,
            saved: !s.note().is_empty(),
        };
        panel.open_note(on, field);
        self.stop_key_repeat();
        self.select_panel_item(ItemOf::Suggestion, id);
    }

    /// Skip Plan review: at once when nothing would be lost, else after
    /// asking (an agent at work, decisions made).
    pub(crate) fn ask_skip_plan_review(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let decided = feature
            .plan_review
            .as_ref()
            .is_some_and(|r| (r.suggestions.iter()).any(|s| s.state != plan_review::State::Open));
        let live = !self.view.plan_review_panes(project, slug).is_empty();
        if !decided && !live {
            return self.flow_act::<()>(project, slug, crate::flow::Act::SkipPlanReview);
        }
        let mut body = String::from("Build reads the plan as it was approved.");
        if decided {
            body.push_str(" Your decisions stay in the feature's record but aren't used.");
        }
        if live {
            body.push_str(" Its agent stops.");
        }
        let then = Then::SkipPlanReview {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.ask("Skip Plan review?".to_owned(), body, "Skip", then);
    }

    /// Go back from the final plan to the decisions, after asking when its
    /// agent is at work.
    pub(crate) fn ask_change_decisions(&mut self, project: &str, slug: &str) {
        let Some(run) = self.feature(project, slug).and_then(|f| f.runs.get(&STAGE)) else {
            return self.flow_act::<()>(project, slug, crate::flow::Act::ChangeDecisions);
        };
        let live = (run.pane.as_deref()).is_some_and(|p| self.pane_there(p));
        if !live {
            return self.flow_act::<()>(project, slug, crate::flow::Act::ChangeDecisions);
        }
        let then = Then::ChangeDecisions {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        self.ask(
            "Change the decisions?".to_owned(),
            "The final plan moves to the archive folder and its agent stops.".to_owned(),
            "Change decisions",
            then,
        );
    }
}
