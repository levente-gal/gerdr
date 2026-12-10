//! What a gerdr with a window adds to `lock`.

use super::*;
use crate::{
    Gerdr,
    features::{Busy, Done, Job},
    git::{repos::review::Review, worktrees::diff::DocOf},
    ui::confirm::Then,
};

impl Gerdr {
    /// `stage`'s agent pane of feature `slug`, if it is still there.
    fn live_stage_pane(&self, project: &str, slug: &str, stage: Stage) -> Option<String> {
        let run = self.feature(project, slug)?.runs.get(&stage)?;
        let pane = run.pane.clone()?;
        self.pane_there(&pane).then_some(pane)
    }

    /// Reopen done `stage` of feature `slug`, unless a later stage locks
    /// it. The next stage's agent has written nothing then, or it would
    /// lock it, but it stops: that is asked first.
    pub(crate) fn reopen_stage(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if !feature.is_done(stage) {
            return self.show_warning(format!("{} isn't done", stage.label()));
        }
        if let Some(why) = self.view.stage_lock_warning(project, slug, stage) {
            return self.show_warning(why);
        }
        // A review reopened for new commits: its CI is its Verify, so one
        // whose checks fail isn't reviewed again. Read off the thread.
        if let Some(pull) = feature.pull().filter(|_| stage == Stage::Ship) {
            let reads = crate::feature::pr::ci_reads(feature);
            let busy = Busy {
                project: project.to_owned(),
                slug: slug.to_owned(),
                job: Job::PrHead,
                repo: None,
                what: format!("Reading the checks of #{}", pull.number),
            };
            let (project, slug) = (project.to_owned(), slug.to_owned());
            return self.feature_work(Some(busy), move |_| Done::ReopenChecked {
                refusal: crate::feature::pr::ci_refusals(&reads),
                project,
                slug,
                stage,
            });
        }
        self.reopen_checked(project, slug, stage);
    }

    /// `reopen_stage` past its checks of the pull requests' CI, refused
    /// for `refusal`.
    pub(crate) fn reopen_ci_read(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        refusal: Option<String>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        match refusal {
            Some(why) => self.show_warning(why),
            None => self.reopen_checked(project, slug, stage),
        }
    }

    /// `reopen_stage`, its checks done: ask first when the next stage's
    /// agent runs.
    fn reopen_checked(&mut self, project: &str, slug: &str, stage: Stage) {
        let running = stage
            .next()
            .filter(|next| self.live_stage_pane(project, slug, *next).is_some());
        let Some(next) = running else {
            return self.reopen_stage_now(project, slug, stage);
        };
        let (title, body) = reopen_words(stage, next);
        let then = Then::ReopenStage {
            project: project.to_owned(),
            slug: slug.to_owned(),
            stage,
        };
        self.ask(title, body, "Reopen", then);
    }

    /// Reopen done `stage` of feature `slug`, the next stage's agent
    /// stopped: it starts afresh once it is reached again.
    pub(crate) fn reopen_stage_now(&mut self, project: &str, slug: &str, stage: Stage) {
        self.flow_act::<()>(project, slug, crate::flow::Act::Reopen { stage });
    }

    /// Ask before starting current `stage` of feature `slug` over.
    pub(crate) fn ask_start_over(&mut self, project: &str, slug: &str, stage: Stage) {
        let live = self.live_stage_pane(project, slug, stage).is_some();
        let (title, body) = match self.view.start_over_ask(project, slug, stage, live) {
            Ok(asked) => asked,
            Err(why) => return self.show_warning(why),
        };
        let then = Then::StartOverStage {
            project: project.to_owned(),
            slug: slug.to_owned(),
            stage,
        };
        self.ask(title, body, "Start over", then);
    }

    /// Start current `stage` of feature `slug` over: what it wrote moved
    /// to the archive folder, first as it can fail; its agent stopped; what
    /// it recorded forgotten; what shows its file gone. The stage before it
    /// can be reopened again.
    pub(crate) fn start_over_now(&mut self, project: &str, slug: &str, stage: Stage) {
        let done = self.flow_act::<bool>(project, slug, crate::flow::Act::StartOver { stage });
        if done && stage == Stage::CodeReview {
            self.code_reviews
                .remove(&(project.to_owned(), slug.to_owned()));
            let open = self
                .feature_of()
                .is_some_and(|fe| fe.project == project && fe.slug == slug);
            if open {
                self.close_feature_diff(false);
            }
        }
    }

    /// `stage`'s file of feature `slug` went to the archive folder: its
    /// tabs here close, and those of other workspaces, with no comments
    /// left to save, say it is gone when they show.
    pub(crate) fn forget_doc_tabs(&mut self, project: &str, slug: &str, stage: Stage) {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file.stage() == stage;
        let tabs = self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs);
        for wd in tabs.filter_map(|tab| tab.review_mut()).map(|r| &mut r.wd) {
            if wd.doc().is_some_and(is_it) {
                wd.diff.review = Review::default();
                wd.diff.review_dirty = false;
                wd.saved.clear();
            }
        }
        let Some(ws) = self.workspace() else {
            return;
        };
        let here: Vec<usize> = (ws.tabs.iter().enumerate())
            .filter(|(_, tab)| {
                let doc = tab.review().and_then(|r| r.wd.doc());
                doc.is_some_and(is_it)
            })
            .map(|(idx, _)| idx)
            .collect();
        for idx in here.into_iter().rev() {
            self.close_tab_now(idx);
        }
    }
}
