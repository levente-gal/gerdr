//! A done stage is closed: it can be read, and reopened only while the
//! stage after it has made nothing from it. Once that one has its file, its
//! run or its record, the earlier one is locked until the later one starts
//! over, which moves what it wrote to the archive folder and forgets what it
//! recorded (see `Feature::locked_by`, `artifacts::archive_stage`).
//!
//! The panel and the tabs go by the latest probe (`page::Docs`), a few
//! seconds old; what changes something here reads the files first.

use crate::{
    Gerdr,
    feature::{self, Feature, Stage, Status, artifacts, store},
    features::{Busy, Done, Job, lock_why},
    git::repos::review::Review,
    git::worktrees::diff::DocOf,
    ui::confirm::Then,
    ui::toast::Level,
};

/// What refusing to change locked `stage` of `feature` says: why, and what
/// frees it. The later stage `by` reopens first when it is done, else it
/// starts over.
/// Why `stage` of a pull request's review can't change: its author did
/// it, and the review starts after it (`Feature::stages`).
pub(crate) fn authors_stage(feature: &Feature, stage: Stage) -> Option<String> {
    let pull = feature.pull()?;
    (!feature.stages().contains(&stage)).then(|| {
        format!(
            "{} is done in #{} itself: its review starts at Verify",
            stage.label(),
            pull.number
        )
    })
}

/// `authors_stage`, for starting `stage`'s agent with what `extra` tells
/// it: the fixes a review asks for are a Build agent's work, though Build
/// was its author's.
pub(crate) fn authors_agent(
    feature: &Feature,
    stage: Stage,
    extra: &[(&str, String)],
) -> Option<String> {
    let fixes = stage == Stage::Build && extra.iter().any(|(key, _)| *key == "fixes");
    authors_stage(feature, stage).filter(|_| !fixes)
}

pub(crate) fn locked_warning(feature: &Feature, stage: Stage, by: Stage) -> String {
    let what = match feature.is_done(by) {
        true => "reopen",
        false => "start",
    };
    let over = if feature.is_done(by) { "" } else { " over" };
    format!(
        "{} is locked: {}; {what} {}{over} first",
        stage.label(),
        lock_why(feature, by),
        by.label(),
    )
}

/// What the dialog before starting `stage` over says goes, `live`: its
/// agent's tab is there.
fn start_over_body(stage: Stage, live: bool) -> String {
    let file = artifacts::name(stage).unwrap_or("Its file");
    let mut body = match stage {
        Stage::Discover | Stage::Plan => format!("{file} moves to the archive folder."),
        Stage::PlanReview => format!(
            "Its suggestions and decisions are forgotten and {file} and {} move to the archive folder.",
            feature::plan_review::FILE
        ),
        Stage::Build => format!("{file} moves to the archive folder. Its commits stay."),
        Stage::Verify => format!(
            "Its run is forgotten and {} moves to the archive folder.",
            feature::verify::EVIDENCE
        ),
        Stage::AiReview => {
            format!(
                "Its findings and decisions are forgotten and {file} moves to the archive folder."
            )
        }
        Stage::CodeReview => {
            "Its viewed files are forgotten and its comments move to the archive folder.".to_owned()
        }
        Stage::ManualTest => "Its test results are forgotten.".to_owned(),
        Stage::Ship => "gerdr forgets its pull requests; they stay open on GitHub.".to_owned(),
    };
    if live {
        body.push_str(" Its agent stops.");
    }
    body
}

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

/// Why current `stage` of `feature` can't start over now; `busy`: whether
/// work runs for it.
fn start_over_refused(
    feature: Option<&Feature>,
    stage: Stage,
    busy: impl FnOnce() -> bool,
) -> Option<String> {
    let Some(feature) = feature else {
        return Some("That feature is gone".into());
    };
    if feature.status != Status::Open {
        return Some("The feature is closed".into());
    }
    if feature.current() != Some(stage) {
        return Some(format!("{} isn't the current stage", stage.label()));
    }
    // What runs would write its result into the stage started over.
    busy().then(|| format!("{} has work running: wait for it", feature.title))
}

impl crate::flow::engine::Engine {
    /// Reopen done `stage` of feature `slug`, the next stage's agent
    /// stopped: it starts afresh once it is reached again.
    pub(crate) fn reopen_stage_now(&mut self, project: &str, slug: &str, stage: Stage) {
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
            self.jobs.agents.remove(&key);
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
    pub(crate) fn start_over_now(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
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
        self.jobs.agents.remove(&key);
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

impl crate::flow::engine::Engine {
    /// Whether `stage`'s chat of `feature` is locked, as its page says
    /// (`chat_locked`), read from what is on disk now.
    pub(crate) fn chat_locked_now(&self, feature: &Feature, stage: Stage) -> bool {
        let (project, slug) = (&feature.project, &feature.slug);
        let dirty = (self.feature_reading(project, slug)).is_some_and(|r| !r.dirty.is_empty());
        let author = authors_stage(feature, stage).is_some();
        !(stage == Stage::Build && dirty)
            && (author || self.stage_locked_by(project, slug, stage).is_some())
    }
}

impl crate::flow::view::View {
    /// What starting current `stage` of feature `slug` over asks first, its
    /// agent's tab there (`live`): its title and body; why not, if refused.
    pub(crate) fn start_over_ask(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
        live: bool,
    ) -> Result<(String, String), String> {
        let busy = || self.feature_busy(project, slug);
        if let Some(why) = start_over_refused(self.feature(project, slug), stage, busy) {
            return Err(why);
        }
        Ok((
            format!("Start {} over?", stage.label()),
            start_over_body(stage, live),
        ))
    }

    /// What refusing to change `stage` of feature `slug` says, when it is
    /// locked.
    pub(crate) fn stage_lock_warning(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> Option<String> {
        let feature = self.feature(project, slug)?;
        if let Some(why) = authors_stage(feature, stage) {
            return Some(why);
        }
        let by = self.stage_locked_by(project, slug, stage)?;
        Some(locked_warning(feature, stage, by))
    }

    /// The later stage that locks done `stage` of feature `slug`, from
    /// what is on disk now.
    fn stage_locked_by(&self, project: &str, slug: &str, stage: Stage) -> Option<Stage> {
        let feature = self.feature(project, slug)?;
        let outputs = artifacts::outputs(&store::dir(None, project, slug));
        feature.locked_by(stage, |s| outputs.contains(&s))
    }
}

/// What reopening done `stage` asks while `next`'s agent runs: its question
/// and body.
pub(crate) fn reopen_words(stage: Stage, next: Stage) -> (String, String) {
    (
        format!("Reopen {}?", stage.label()),
        format!(
            "{}'s agent is running and stops; it has written nothing yet.",
            next.label()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_says_why_and_what_frees_it() {
        // Discover done; Plan has its file but isn't done.
        let f = crate::features::tests::feature("login", Vec::new(), 1);
        assert_eq!(
            locked_warning(&f, Stage::Discover, Stage::Plan),
            "Discover is locked: Plan has plan.md; start Plan over first"
        );
        // Plan done as well: it reopens first.
        let f = crate::features::tests::feature("login", Vec::new(), 3);
        assert_eq!(
            locked_warning(&f, Stage::Discover, Stage::Plan),
            "Discover is locked: Plan is done; reopen Plan first"
        );
    }

    #[test]
    fn a_reviews_fixes_start_a_build_agent_though_build_was_its_authors() {
        let mut f = crate::features::tests::feature("pr-12", Vec::new(), 4);
        f.kind = feature::Kind::PrReview(vec![feature::pr::PullRef {
            number: 12,
            ..Default::default()
        }]);
        let why = "Build is done in #12 itself: its review starts at Verify";
        assert_eq!(authors_agent(&f, Stage::Build, &[]).as_deref(), Some(why));
        let fixes = [("fixes", "C1".to_owned())];
        assert_eq!(authors_agent(&f, Stage::Build, &fixes), None);
        assert!(authors_agent(&f, Stage::Plan, &fixes).is_some());
        // A feature of the user's own has no author's stage.
        let own = crate::features::tests::feature("login", Vec::new(), 4);
        assert_eq!(authors_agent(&own, Stage::Build, &[]), None);
    }

    #[test]
    fn starting_over_says_what_goes() {
        assert_eq!(
            start_over_body(Stage::Plan, false),
            "plan.md moves to the archive folder."
        );
        assert_eq!(
            start_over_body(Stage::Plan, true),
            "plan.md moves to the archive folder. Its agent stops."
        );
        assert!(start_over_body(Stage::Build, false).contains("Its commits stay"));
        assert!(start_over_body(Stage::Ship, false).contains("stay open on GitHub"));
        // It names each file the start over archives.
        for stage in Stage::ALL {
            let body = start_over_body(stage, false);
            for file in stage.facts().files() {
                assert!(body.contains(file), "{stage:?} doesn't name {file}: {body}");
            }
        }
    }
}
