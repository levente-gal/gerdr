//! The stage flow of `features::stages::lock`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::lock::*;
use crate::{
    feature::{self, Stage, artifacts, store},
    ui::toast::Level,
};

impl crate::flow::engine::Engine {
    /// Reopen done `stage` of feature `slug`, the next stage's agent
    /// stopped: it starts afresh once it is reached again.
    pub(in crate::flow) fn reopen_stage_now(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(why) = self.stage_lock_warning(project, slug, stage) {
            return self.show_warning(why);
        }
        let next = stage.next();
        if let Some(pane) = next.and_then(|next| self.live_stage_pane(project, slug, next)) {
            self.close_herdr_pane(&pane);
        }
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if !feature.untick(stage, now) {
            return self.show_warning(format!("{} isn't done", stage.label()));
        }
        if let Some(next) = next {
            feature.forget_run(next);
            let key = (project.to_owned(), slug.to_owned(), next);
            self.watching.start_over(&key);
        }
        artifacts::forget_approved(&store::dir(None, project, slug), stage);
        self.save_feature(project, slug);
        // shortcut: no Undo (marking it done again picks its act from the
        // feature, `Gerdr::tick_current`); give it a `Button` once an act
        // does that pick in the daemon.
        let text = format!("{} reopened", stage.label());
        self.toast_with(text, Level::Success, None);
        self.probe_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
    }

    /// Start current `stage` of feature `slug` over: what it wrote moved
    /// to the archive folder, first as it can fail; its agent stopped; what
    /// it recorded forgotten; what shows its file gone. The stage before it
    /// can be reopened again.
    pub(in crate::flow) fn start_over_now(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> bool {
        // What runs of the stage goes with it, its terminals staying.
        if stage == Stage::Verify {
            self.halt_checks(project, slug, None);
        }
        if let Some(why) = self.start_over_refused(project, slug, stage) {
            self.show_warning(why);
            return false;
        }
        let dir = store::dir(None, project, slug);
        let moved = match artifacts::archive_stage(&dir, stage) {
            Ok(moved) => moved,
            Err(why) => {
                tracing::warn!("archiving {project}/{slug}'s {stage:?}: {why}");
                let text = format!("Couldn't start {} over: {why}", stage.label());
                self.show_error(text);
                return false;
            }
        };
        if let Some(pane) = self.live_stage_pane(project, slug, stage) {
            self.close_herdr_pane(&pane);
        }
        if stage == Stage::PlanReview {
            self.close_parked_reviewer(project, slug);
        }
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.start_over(stage, now);
        let key = (project.to_owned(), slug.to_owned(), stage);
        self.watching.start_over(&key);
        self.forget_doc_tabs(project, slug, stage);
        self.save_feature(project, slug);
        // The files' names are gerdr's own: what the user needs is that the
        // earlier work is kept.
        self.show_success(match moved.is_empty() {
            false => format!(
                "{} started over: what it made before is kept in the feature's archive",
                stage.label()
            ),
            true => format!("{} started over", stage.label()),
        });
        self.probe_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        true
    }

    /// `stage`'s agent pane of feature `slug`, if it is still there.
    fn live_stage_pane(&self, project: &str, slug: &str, stage: Stage) -> Option<String> {
        let run = self.feature(project, slug)?.runs.get(&stage)?;
        let pane = run.pane.clone()?;
        self.pane_there(project, &pane).then_some(pane)
    }

    /// Why current `stage` of feature `slug` can't start over now.
    fn start_over_refused(&self, project: &str, slug: &str, stage: Stage) -> Option<String> {
        let busy = || self.feature_busy(project, slug);
        start_over_refused(self.feature(project, slug), stage, busy)
    }
}
