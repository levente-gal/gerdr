//! The stage flow of `features::stages::plan_review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::features::stages::plan_review::*;
use crate::{
    ai_work::SendKind,
    feature::{
        self, artifacts, patch,
        plan_review::{self, Decision, PlanReview, State},
        store,
    },
    features::{
        plural, prompts,
        stages::{agents::Stamp, code_check::Refusal},
    },
    ui::toast::Level,
};

impl crate::flow::engine::Engine {
    /// The code a plan review started from was read.
    pub(in crate::flow) fn plan_review_baseline(
        &mut self,
        project: &str,
        slug: &str,
        result: Result<String, String>,
    ) {
        let patch = match result {
            Ok(patch) => patch,
            Err(why) => {
                // Only less to go on: uncommitted changes still show.
                tracing::warn!("reading the code of feature {project}/{slug}: {why}");
                return self.show_warning(format!(
                    "Couldn't read the code before the review, so commits it makes won't show: {why}"
                ));
            }
        };
        let Some(review) = self
            .feature_mut(project, slug)
            .and_then(|f| f.plan_review.as_mut())
        else {
            return;
        };
        review.baseline = Some(patch);
        self.save_feature(project, slug);
    }

    /// The reviewer of feature `slug` was asked about the user's notes: its
    /// page says it waits for the answer until the next run is read.
    fn reviewer_asked(&mut self, project: &str, slug: &str) {
        if let Some(review) = (self.feature_mut(project, slug)).and_then(|f| f.plan_review.as_mut())
        {
            review.asked = true;
            self.save_feature(project, slug);
        }
    }

    /// Plan review is done with no final plan: Build reads the plan.
    fn finish_without_final(&mut self, project: &str, slug: &str, note: &str) {
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if f.current() != Some(STAGE) {
            return;
        }
        f.tick_said(now, "you", None, &format!("done: {note}"));
        if let Some(mark) = f.marks.get_mut(&STAGE) {
            note.clone_into(&mut mark.note);
        }
        let toast = crate::features::done_toast(f, STAGE);
        self.save_feature(project, slug);
        let key = (project.to_owned(), slug.to_owned(), STAGE);
        self.watching.start_over(&key);
        self.feature_cursor_to_current_of(project, slug);
        // Done by one press, with nothing asked: Undo reopens it, as Reopen does.
        let undo = crate::flow::button::Button::act(
            project,
            slug,
            crate::flow::Act::Reopen { stage: STAGE },
        );
        self.toast_with(toast, Level::Success, Some(("Undo".to_owned(), undo)));
    }
}

impl crate::flow::engine::Engine {
    /// Close the reviewer parked while the final plan was written.
    pub(in crate::flow) fn close_parked_reviewer(&mut self, project: &str, slug: &str) {
        let parked = self
            .feature(project, slug)
            .and_then(|f| f.plan_review.as_ref()?.reviewer.as_ref()?.pane.clone());
        if let Some(pane) = parked.filter(|p| self.pane_there(project, p)) {
            self.close_herdr_pane(&pane);
        }
    }
}

impl crate::flow::engine::Engine {
    /// A plan review's agent is starting: remember what the code is now, so
    /// that what it changes shows. Its prompt isn't sent yet, so nothing it
    /// does can be taken for the code it started from.
    pub(in crate::flow) fn plan_review_starts(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let review = feature.plan_review.get_or_insert_with(PlanReview::default);
        if review.writing || review.baseline.is_some() {
            return;
        }
        let feature = feature.clone();
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(None, move |_| Done::PlanReviewBaseline {
            result: patch::read(&feature).map(|r| r.patch),
            project,
            slug,
        });
    }
}

impl crate::flow::engine::Engine {
    /// Take what run `n` of feature `slug`'s Plan review left, its file at
    /// `stamp`, once its agent left the code as it was (`judge`): its
    /// suggestions are read in, or its final plan goes up for review.
    pub(in crate::flow) fn take_plan_review(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        stamp: Stamp,
        read: PlanRead,
    ) -> Result<(), Refusal> {
        let Some(feature) = self.feature(project, slug) else {
            return Ok(());
        };
        let title = feature.title.clone();
        let Some(raws) = read.raws else {
            self.stage_ready(project, slug, STAGE);
            return Ok(());
        };
        let raws = match raws {
            Ok(raws) => raws,
            Err(why) => {
                let text = format!("Couldn't read the suggestions of the plan review: {why}");
                let why = format!("couldn't read {}: {why}", plan_review::FILE);
                return Err(Refusal::new(why, text));
            }
        };
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return Ok(());
        };
        let review = f.plan_review.get_or_insert_with(PlanReview::default);
        let first = review.stamp.is_none();
        let got = plan_review::import(review, n, raws);
        take_places(review, &read.placed);
        review.stamp = Some(stamp);
        let reviewer = f.runs.get(&STAGE);
        let record = plan_review::RunRecord {
            n,
            at: now,
            agent: reviewer.map(|r| r.agent.clone()).unwrap_or_default(),
            model: reviewer.and_then(|r| r.model.clone()).unwrap_or_default(),
            raised: got.ids.clone(),
            new: got.new,
            again: got.again,
            dropped: got.dropped,
        };
        let review = f.plan_review.get_or_insert_with(PlanReview::default);
        // The same run's file rewritten, as after Ask reviewer: read again.
        let again = review.runs.iter().any(|r| r.n == n);
        plan_review::keep_run(review, record);
        let open = review.open();
        let not_found = review.not_found();
        let total = review.suggestions.len();
        let pane = f.runs.get_mut(&STAGE).and_then(|r| {
            r.nudge_owed();
            r.pane.clone()
        });
        f.log(
            now,
            format!(
                "Plan review run {n} read{}: {} new, {} raised again, {} left out",
                if again { " again" } else { "" },
                got.new,
                got.again,
                got.dropped
            ),
        );
        self.save_feature(project, slug);
        let summary = match (first, open, total) {
            (_, _, 0) => format!("Plan review of \u{201c}{title}\u{201d} found nothing to change"),
            (_, 0, _) => format!("Plan review of \u{201c}{title}\u{201d} read again: all decided"),
            _ => format!(
                "Plan review of \u{201c}{title}\u{201d}: {} to decide",
                plural(open, "suggestion")
            ),
        };
        if first {
            self.notify_feature(project, slug, pane, &summary);
        }
        self.show_success(summary);
        if not_found > 0 {
            self.show_warning(format!(
                "{} of the review not found in the code",
                plural(not_found, "citation")
            ));
        }
        Ok(())
    }

    /// Send the notes on the suggestions to the reviewer's chat, or to a
    /// fresh reviewer once its tab is gone.
    pub(in crate::flow) fn ask_reviewer(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(review) = deciding(&feature) else {
            return self.show_warning("The suggestions aren't up for discussion now".into());
        };
        // The live reviewer is told the notes, and what was rejected and why,
        // not to be raised again; a fresh one reads the rejected in its prompt
        // (`plan_review.rejected`), so only the notes go with it.
        let notes = plan_review::back_notes(review);
        if notes.is_empty() {
            return self.show_warning(
                "Nothing to ask: comment on a suggestion or reject one first".into(),
            );
        }
        let fresh = vec![("comments", plan_review::notes(review))];
        let Some(run) = feature.runs.get(&STAGE).cloned() else {
            if self.launch_stage_agent(project, slug, STAGE, &fresh) {
                self.reviewer_asked(project, slug);
            }
            return;
        };
        let alive = (run.pane.as_deref()).is_some_and(|p| self.pane_there(project, p));
        if !alive || run.unsent() {
            if self.launch_stage_agent(project, slug, STAGE, &fresh) {
                self.reviewer_asked(project, slug);
            }
            return;
        }
        let data = store::dir(None, project, slug);
        let back = run.sent_back + 1;
        let name = format!("plan-review-{}-back-{back}.md", run.n);
        let file = match crate::features::stages::agents::write_prompt(&data, &name, &notes) {
            Ok(file) => file,
            Err(why) => {
                tracing::warn!("asking the reviewer of {project}/{slug}: {why}");
                return self.show_error(why);
            }
        };
        let names = self.projects.names(&feature);
        let mut values = crate::features::stages::agents::vars(&feature, &names, &data, STAGE);
        self.projects.sandbox_var(&feature, &mut values);
        values.insert("comments.path".into(), file.display().to_string());
        let sent = prompts::render_builtin("plan-review-back", &values)
            .map_err(|e| e.to_string())
            .and_then(|line| {
                self.tell_stage_agent(project, slug, STAGE, SendKind::PlanReviewBack, line.trim())
            });
        if let Err(why) = sent {
            tracing::warn!("asking the reviewer of {project}/{slug}: {why}");
            return self.show_error(format!("Couldn't reach the reviewer: {why}"));
        }
        if let Some(f) = self.feature_mut(project, slug) {
            if let Some(r) = f.runs.get_mut(&STAGE) {
                r.sent_back = back;
            }
            f.log(feature::now(), "Notes sent to the Plan review agent");
            self.save_feature(project, slug);
        }
        self.reviewer_asked(project, slug);
        self.show_success(format!("Sent the notes to {}", run.agent));
    }

    /// The suggestions are decided: a fresh agent writes the final plan, or,
    /// with nothing accepted, the plan stands as it is. The reviewer's run
    /// is kept, for going back.
    pub(in crate::flow) fn write_final_plan(&mut self, project: &str, slug: &str) {
        self.drop_fix_toasts(project, slug);
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let Some(review) = deciding(feature) else {
            return self.show_warning("The suggestions aren't read yet".into());
        };
        let open = review.open();
        if open > 0 {
            let text = format!("{} still to decide", plural(open, "suggestion"));
            return self.show_warning(text);
        }
        if !review.any_accepted() {
            return self.finish_without_final(project, slug, "the plan stands as it is");
        }
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let parked = f.runs.get(&STAGE).cloned();
        f.forget_run(STAGE);
        if let Some(review) = f.plan_review.as_mut() {
            review.reviewer = parked.clone();
            review.writing = true;
        }
        f.log(feature::now(), "Suggestions decided: final plan to write");
        self.save_feature(project, slug);
        if !self.launch_stage_agent(project, slug, STAGE, &[]) {
            // Said why already. The decisions are still to act on.
            if let Some(f) = self.feature_mut(project, slug) {
                if let Some(run) = parked {
                    f.runs.insert(STAGE, run);
                }
                if let Some(review) = f.plan_review.as_mut() {
                    review.reviewer = None;
                    review.writing = false;
                }
                self.save_feature(project, slug);
            }
        }
    }

    /// Skip Plan review: what the agents wrote goes, so that Build can't
    /// take a final plan nobody approved.
    pub(in crate::flow) fn skip_plan_review_now(&mut self, project: &str, slug: &str) {
        let dir = store::dir(None, project, slug);
        if let Err(why) = artifacts::archive_final_plan(&dir) {
            tracing::warn!("archiving {project}/{slug}'s final plan: {why}");
            return self.show_error(format!("Couldn't skip Plan review: {why}"));
        }
        for pane in self.plan_review_panes(project, slug) {
            self.close_herdr_pane(&pane);
        }
        self.forget_doc_tabs(project, slug, STAGE);
        if let Some(f) = self.feature_mut(project, slug) {
            f.forget_run(STAGE);
            if let Some(review) = f.plan_review.as_mut() {
                review.reviewer = None;
                review.writing = false;
            }
        }
        self.finish_without_final(project, slug, "skipped");
    }

    /// Back to the decisions: the final plan moved to the archive, its agent
    /// closed, the reviewer's run back in place.
    pub(in crate::flow) fn change_decisions_now(&mut self, project: &str, slug: &str) {
        let writing = (self.feature(project, slug))
            .is_some_and(|f| f.plan_review.as_ref().is_some_and(|r| r.writing));
        if !writing {
            return self.show_warning("There is no final plan to go back from".into());
        }
        let dir = store::dir(None, project, slug);
        if let Err(why) = artifacts::archive_final_plan(&dir) {
            tracing::warn!("archiving {project}/{slug}'s final plan: {why}");
            return self.show_error(format!("Couldn't go back to the decisions: {why}"));
        }
        let writer = (self.feature(project, slug))
            .and_then(|f| f.runs.get(&STAGE)?.pane.clone())
            .filter(|pane| self.pane_there(project, pane));
        if let Some(pane) = writer {
            self.close_herdr_pane(&pane);
        }
        self.forget_doc_tabs(project, slug, STAGE);
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        f.forget_run(STAGE);
        if let Some(review) = f.plan_review.as_mut() {
            review.writing = false;
            if let Some(run) = review.reviewer.take() {
                f.runs.insert(STAGE, run);
            }
        }
        f.log(feature::now(), "Final plan set aside: decisions open again");
        self.save_feature(project, slug);
        let key = (project.to_owned(), slug.to_owned(), STAGE);
        self.watching.start_over(&key);
        self.show_success("Decisions open again; the final plan is in the archive folder".into());
    }
}

impl crate::flow::engine::Engine {
    /// Make `change` to feature `slug`'s suggestions, log and save it: what
    /// it answers (true for a change that answers nothing), null when it
    /// can't be made, as when they can't be changed now (`decidable`), and
    /// why is said.
    pub(in crate::flow) fn change_plan_review(
        &mut self,
        project: &str,
        slug: &str,
        change: PlanChange,
    ) -> serde_json::Value {
        use crate::flow::acted::{self, answer};
        let changed = (|| {
            let f = (self.feature_mut(project, slug)).ok_or("That feature is gone")?;
            decidable(f).map(|_| ())?;
            let review = (f.plan_review.as_mut()).ok_or("The suggestions aren't read yet")?;
            let (what, out) = match change {
                PlanChange::Decide {
                    id,
                    decision,
                    logged,
                } => {
                    plan_review::decide(review, &id, decision)?;
                    (logged, answer::<acted::PlanDecide>(true))
                }
                PlanChange::AcceptAll => {
                    let accepted = plan_review::accept_all(review);
                    match (accepted.len(), review.waiting_answer()) {
                        (0, 0) => return Err("No suggestion left to decide".to_owned()),
                        (0, waiting) => return Err(waiting_text(waiting)),
                        (n, _) => (format!("Accepted all open: {n}"), answer::<acted::PlanAcceptAll>(Some(accepted))),
                    }
                }
                PlanChange::ReopenAll { ids } => {
                    let mut n = 0;
                    for id in &ids {
                        let accepted = review.suggestion(id).map(|s| s.state);
                        if accepted == Some(State::Accepted) {
                            plan_review::decide(review, id, Decision::Clear)?;
                            n += 1;
                        }
                    }
                    if n == 0 {
                        return Err("Nothing to undo: they were decided again since".to_owned());
                    }
                    (format!("Accept all open undone: {n}"), answer::<acted::PlanReopenAll>(Some(n)))
                }
                PlanChange::Note { id, note } => {
                    let what = plan_review::set_note(review, &id, &note)?;
                    (format!("Suggestion {id}: {what}"), answer::<acted::PlanNote>(true))
                }
                PlanChange::Add { text } => {
                    let added = plan_review::add_own(review, &text)?;
                    (format!("You added suggestion {added}"), answer::<acted::PlanAdd>(Some(added)))
                }
                PlanChange::EditChange { id, text } => {
                    let what = plan_review::edit_change(review, &id, &text)?;
                    (format!("Suggestion {id}: {what}"), answer::<acted::PlanEditChange>(true))
                }
                PlanChange::EditOwn { id, text } => {
                    let what = plan_review::edit_own(review, &id, &text)?;
                    (format!("Your suggestion {id}: {what}"), answer::<acted::PlanEditOwn>(true))
                }
                PlanChange::DeleteOwn { id } => {
                    let gone = plan_review::delete_own(review, &id)?;
                    (format!("You deleted suggestion {id}"), answer::<acted::PlanDeleteOwn>(Some(gone)))
                }
                PlanChange::Restore { at, suggestion } => {
                    let id = suggestion.id.clone();
                    if !plan_review::restore(review, at, *suggestion) {
                        return Err(format!("Can't put {id} back: its id is taken"));
                    }
                    (format!("You brought back suggestion {id}"), answer::<acted::PlanRestore>(true))
                }
            };
            f.log(feature::now(), what);
            Ok::<_, String>(out)
        })();
        match changed {
            Ok(out) => {
                self.save_feature(project, slug);
                out
            }
            Err(why) => {
                self.show_warning(why);
                serde_json::Value::Null
            }
        }
    }
}
