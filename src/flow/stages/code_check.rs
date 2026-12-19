//! The stage flow of `features::stages::code_check`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::code_check::*;
use crate::{
    ai_work::SendKind,
    feature::{self, Feature, Stage, artifacts, review_import, store},
    features::{
        Done,
        stages::{agents::Stamp, plan_review},
    },
};
use std::time::Instant;

impl crate::flow::engine::Engine {
    /// Read the code of feature `slug` off the thread for run `n` of its
    /// `stage` agent, whose file has `stamp` (see `code_checked`). The
    /// caller began the check (`CodeCheck::begin` or `ask`).
    pub(in crate::flow) fn check_code(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        n: u32,
        stamp: Stamp,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let data = store::dir(None, project, slug);
        let reader = match stage {
            Stage::Plan => Reader::Plan,
            Stage::Build => Reader::Build,
            // AI review's file is `review.json` (`feature::agents::needs`).
            Stage::AiReview => Reader::Review(data.join(review_import::REVIEW)),
            Stage::PlanReview => Reader::PlanReview {
                path: data.join(feature::plan_review::FILE),
                plan: artifacts::path(&data, Stage::Plan),
                repos: plan_review::citable(&feature),
            },
            _ => {
                // No code check: let go of it, or it reads "checking" for good.
                tracing::warn!("no code check for {project}/{slug}'s {}", stage.label());
                let key = (project.to_owned(), slug.to_owned(), stage);
                if let Some(watch) = self.watching.watch_mut(&key) {
                    watch.check.landed(Instant::now());
                }
                return;
            }
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let there = self.machine_dirt(&project, &slug);
        self.feature_work(None, move |_| Done::Checked {
            result: reader.read(&feature, n).map(|mut read| {
                crate::machines::work::with_dirt(&feature, read.reading_mut(), &there);
                read
            }),
            project,
            slug,
            stage,
            n,
            stamp,
        });
    }
}

impl crate::flow::engine::Engine {
    /// The code of feature `slug` was read for run `n` of its `stage`
    /// agent, whose file had `stamp`: the file is taken if the agent kept
    /// to its stage's rule, else refused, said once until it changes.
    pub(in crate::flow) fn code_checked(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        n: u32,
        stamp: Stamp,
        result: Result<Read, String>,
    ) {
        let key = (project.to_owned(), slug.to_owned(), stage);
        let Some(watch) = self.watching.watch_mut(&key).filter(|w| w.n == n) else {
            return;
        };
        watch.check.landed(Instant::now());
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if !running(&feature, stage, n) {
            return;
        }
        let read = match result {
            Ok(read) => read,
            Err(why) => {
                let title = &feature.title;
                let label = stage.label();
                let refusal = Refusal {
                    error: true,
                    ..Refusal::new(
                        format!("couldn't read the code: {why}"),
                        format!(
                            "Couldn't check the {label} agent's code of \u{201c}{title}\u{201d}: {why}"
                        ),
                    )
                };
                return self.refuse_code((project, slug), &feature, stage, stamp, refusal);
            }
        };
        let taken = match judge(&feature, &read) {
            Ok(()) => self.take_code(project, slug, n, stamp, read),
            Err(refusal) => Err(refusal),
        };
        match taken {
            Ok(()) => {
                // Taking it may have ended the watch, or started another run.
                let watch = self.watching.watch_mut(&key).filter(|w| w.n == n);
                if let Some(watch) = watch {
                    watch.check.clear();
                }
            }
            Err(refusal) => self.refuse_code((project, slug), &feature, stage, stamp, refusal),
        }
    }

    /// Take the file `read` was read for: what each stage does with it.
    fn take_code(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        stamp: Stamp,
        read: Read,
    ) -> Result<(), Refusal> {
        match read {
            Read::Plan(_) => self.stage_ready(project, slug, Stage::Plan),
            Read::Build(reading) => self.build_done(project, slug, &reading.patch),
            Read::Review(read) => return self.take_review(project, slug, n, *read),
            Read::PlanReview(read) => return self.take_plan_review(project, slug, n, stamp, *read),
        }
        Ok(())
    }

    /// Refuse the file at `stamp` of `stage` of `feature`: said, logged and
    /// its agent told once until why changes.
    fn refuse_code(
        &mut self,
        (project, slug): (&str, &str),
        feature: &Feature,
        stage: Stage,
        stamp: Stamp,
        refusal: Refusal,
    ) {
        let key = (project.to_owned(), slug.to_owned(), stage);
        let Some(watch) = self.watching.watch_mut(&key) else {
            return;
        };
        let Refusal {
            why,
            mut text,
            tell,
            error,
        } = refusal;
        if !watch.check.refuse(stamp, why.clone()) {
            return;
        }
        let label = stage.label();
        tracing::warn!("feature {project}/{slug}: {label} not taken: {why}");
        if let Some(line) = tell {
            match self.tell_build_agent(feature, SendKind::BuildCheck, &line) {
                Ok(()) => text.push_str("; told the agent"),
                Err(err) => {
                    tracing::warn!("telling the {label} agent of {project}/{slug}: {err}");
                    text.push_str(&format!("; the agent couldn't be told ({err})"));
                }
            }
        }
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(feature::now(), format!("{label} not taken: {why}"));
            self.save_feature(project, slug);
        }
        if error {
            self.show_error(text);
        } else {
            self.show_warning(text);
        }
    }
}
