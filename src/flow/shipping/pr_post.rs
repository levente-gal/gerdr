//! The stage flow of `features::shipping::pr_post`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::pr_post::*;
use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{
        Feature, Status, manual,
        pr_submit::{self, BODY_FILE, Event, From},
        store,
    },
    features::{Busy, Done, Job, stages::code_review::COMMENTS},
    git::repos::review,
};

impl crate::flow::engine::Engine {
    /// What a review of `f` would post now (see `Gerdr::submit_items`).
    fn items_to_submit(&mut self, f: &Feature) -> Vec<pr_submit::Item> {
        let data = store::dir(None, &f.project, &f.slug);
        let own = review::load_file(&data.join(COMMENTS));
        self.view.load_criteria(&f.project, &f.slug);
        let criteria = self.view.features.criteria(&f.project, &f.slug).to_vec();
        let unsent = manual::unsent(f.manual.as_ref(), &criteria);
        pr_submit::items(f, &own, &unsent)
    }

    /// Submit review `slug` as `event`, off the thread: its items on lines
    /// GitHub's diff shows, the rest in its text; GitHub refusing the lines,
    /// all in its text.
    pub(in crate::flow) fn submit_review(&mut self, project: &str, slug: &str, event: Event) {
        let Some(f) = self.feature(project, slug).cloned() else {
            return;
        };
        if f.status != Status::Open || f.writer.is_some() || self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} can't be submitted now",
                f.title
            ));
        }
        let Some(first) = f.pull().cloned() else {
            return;
        };
        let items = self.items_to_submit(&f);
        let f = &f;
        let data = store::dir(None, project, slug);
        let n = f.shipping.reviews.len() + 1;
        let text = std::fs::read_to_string(data.join(BODY_FILE)).unwrap_or_default();
        // One review per pull request: its own items; the first takes the
        // rest and the user's words, naming the others. GitHub takes only a
        // comment on one's own.
        let others: Vec<String> = (f.pulls().iter().skip(1))
            .map(|p| format!("#{}", p.number))
            .collect();
        let mut jobs = Vec::new();
        for (k, pull) in f.pulls().iter().enumerate() {
            let Some(repo) = f.repo(&pull.repo).or(f.repos.first()).cloned() else {
                continue;
            };
            let mine = pr_submit::of_pull(f, &items, &pull.repo, k == 0);
            let ev = if pull.mine { Event::Comment } else { event };
            let own = match (k, others.is_empty()) {
                (0, true) => text.clone(),
                (0, false) => format!(
                    "{}\n\nReviewed together with {}.",
                    text.trim(),
                    others.join(", ")
                )
                .trim()
                .to_owned(),
                _ => String::new(),
            };
            // Nothing to say on it: left out.
            if ev == Event::Comment && mine.is_empty() && own.trim().is_empty() && k > 0 {
                continue;
            }
            jobs.push((repo, pull.clone(), mine, ev, own));
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::PrHead,
            repo: None,
            what: format!("Submitting the review of #{}", first.number),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let results = (jobs.into_iter())
                .map(|(repo, pull, items, ev, own)| {
                    let done = post(&repo, &pull, &data, n, ev, items, &own).map(Box::new);
                    (pull.number, done)
                })
                .collect();
            Done::ReviewPosted {
                project,
                slug,
                results,
            }
        });
    }

    /// Review `slug` was submitted, or not: mark what went as posted, keep
    /// the review, and let the next one start afresh.
    pub(in crate::flow) fn review_posted(
        &mut self,
        project: &str,
        slug: &str,
        results: Vec<(u64, Result<Box<Submitted>, String>)>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        let mut went = false;
        for (number, result) in results {
            match result {
                Ok(done) => {
                    went = true;
                    self.one_posted(project, slug, *done);
                }
                Err(why) => {
                    tracing::warn!("submitting the review of #{number} of {project}/{slug}: {why}");
                    self.show_error(format!("Couldn't submit the review of #{number}: {why}"));
                }
            }
        }
        if !went {
            return;
        }
        // The review's text went with it: the next starts empty.
        let data = store::dir(None, project, slug);
        let n = self
            .feature(project, slug)
            .map_or(1, |f| f.shipping.reviews.len());
        let body = data.join(BODY_FILE);
        if body.exists()
            && let Err(err) = std::fs::rename(&body, data.join(format!("review-{n}.md")))
        {
            tracing::warn!("keeping {}: {err}", body.display());
        }
        self.probe_feature(project, slug);
        self.jobs.github_asked.insert(project.to_owned());
    }

    /// One pull request's review went (`done`): mark what went as posted and
    /// keep the review.
    fn one_posted(&mut self, project: &str, slug: &str, done: Submitted) {
        let data = store::dir(None, project, slug);
        let n = self
            .feature(project, slug)
            .map_or(1, |f| f.shipping.reviews.len() + 1);
        // The comments that went leave Code review's file, kept apart.
        let posted: Vec<&review::Comment> = (done.from.iter())
            .filter_map(|from| match from {
                From::Comment(c) => Some(c),
                _ => None,
            })
            .collect();
        if !posted.is_empty() {
            let path = data.join(COMMENTS);
            let mut own = review::load_file(&path);
            let kept = review::Review {
                comments: posted.iter().map(|c| (*c).clone()).collect(),
                ..review::Review::default()
            };
            own.comments.retain(|c| !posted.contains(&c));
            let archive = data.join(format!("posted-comments-{n}.json"));
            let saved =
                review::save_file(&archive, &kept).and_then(|()| review::save_file(&path, &own));
            if let Err(err) = saved {
                tracing::warn!("keeping the posted comments of {project}/{slug}: {err}");
                self.show_warning(format!(
                    "The comments went, but couldn't be cleared here: {err}"
                ));
            }
        }
        let findings: Vec<String> = (done.from.iter())
            .filter_map(|from| match from {
                From::Finding(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let manual = done.from.iter().any(|from| matches!(from, From::Manual(_)));
        let url = done.posted.url.clone();
        let change = ShipChange::Posted {
            findings,
            manual,
            posted: done.posted,
        };
        let Some(text) = self.shipped_change::<Option<String>>(project, slug, change) else {
            return;
        };
        self.out.push(crate::flow::engine::Effect::ReviewPosted {
            project: project.to_owned(),
            slug: slug.to_owned(),
            text,
            url,
        });
    }
}
