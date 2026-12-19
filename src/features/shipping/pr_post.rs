//! Ship's page of a pull request's review: submitting the review to GitHub
//! (see `feature::pr_submit`). Its fixes and merges go by Ship
//! (`feature::ship::PullCheck`, ADR 0032).
//!
//! A submitted review leaves it open: once the author pushes again, it
//! goes over the new code from AI review on (`pr_watch`), what was posted kept
//! as posted, and a later review posts only what is new.

#[cfg(feature = "desktop")]
mod desktop;

use crate::features::shipping::change::ShipChange;
use std::path::Path;

use crate::git::runner::{self, Reach};
use crate::{
    feature::{
        self, Feature, Stage, Status, manual,
        pr_submit::{self, BODY_FILE, Event, From, Posted},
        store,
    },
    features::{Busy, Done, Job, stages::code_review::COMMENTS},
    git::repos::review,
};

/// What a submit took, for its end to mark.
pub(crate) struct Submitted {
    pub posted: Posted,
    /// What went, to mark posted.
    pub from: Vec<From>,
}

impl crate::flow::view::View {
    /// What a review of `f` would post now: its findings to comment, its
    /// comments of Code review as their file has them, and Manual test's
    /// failures and comments not sent.
    fn submit_items(&self, f: &Feature) -> Vec<pr_submit::Item> {
        let data = store::dir(None, &f.project, &f.slug);
        let own = review::load_file(&data.join(COMMENTS));
        let criteria = self.features.criteria(&f.project, &f.slug).to_vec();
        let unsent = manual::unsent(f.manual.as_ref(), &criteria);
        pr_submit::items(f, &own, &unsent)
    }

    /// Why review `slug` can't be submitted as `event` now, if it can't.
    fn submit_refusal(
        &self,
        projects: &crate::projects::Store,
        f: &Feature,
        event: Event,
    ) -> Option<String> {
        let pull = f.pull()?;
        if f.status != Status::Open || f.writer.is_some() {
            return Some(format!("\u{201c}{}\u{201d} isn't open here", f.title));
        }
        if f.current() != Some(Stage::Ship) {
            let at = f.current().map_or("its stages", Stage::label);
            return Some(format!("Finish {at} first"));
        }
        if self.feature_busy(&f.project, &f.slug) {
            return Some(format!(
                "\u{201c}{}\u{201d} has work running: wait for it",
                f.title
            ));
        }
        if f.pulls().iter().all(|p| p.mine) && event != Event::Comment {
            return Some(
                "GitHub doesn't take an approval or a change request of your own pull request"
                    .into(),
            );
        }
        if !self.row_ctx(projects, f, 0, false).on_head {
            return Some(match pull.works_here() {
                true => "The code here isn't on GitHub yet: push it first".into(),
                false => format!(
                    "The code here isn't #{}'s head: push your fixes (Ship\u{2026}) or update to its head",
                    pull.number
                ),
            });
        }
        None
    }

    /// What is asked before submitting review `slug` as `event`, by a
    /// desktop and a web client alike: its title and words (what goes, and
    /// that it goes out as the user); why not, if it can't go.
    pub(crate) fn submit_ask(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        event: Event,
    ) -> Result<(String, String), String> {
        let Some(f) = self
            .feature(project, slug)
            .filter(|f| !f.pulls().is_empty())
        else {
            return Err("It has no pull request to review".into());
        };
        if let Some(why) = self.submit_refusal(projects, f, event) {
            return Err(why);
        }
        let items = self.submit_items(f);
        let data = store::dir(None, project, slug);
        let own = std::fs::read_to_string(data.join(BODY_FILE)).unwrap_or_default();
        if items.is_empty() && own.trim().is_empty() && event != Event::Approve {
            return Err(
                "Nothing to post: comment on a finding or the code, or write the review's text (Ctrl+E)"
                    .into(),
            );
        }
        let what = match items.len() {
            0 => "Only the review's text goes".to_owned(),
            1 => "1 comment goes, on its line where GitHub shows it".to_owned(),
            n => format!("{n} comments go, each on its line where GitHub shows it"),
        };
        let mut body = format!("{what}\nIt is posted as you and can't be taken back from gerdr");
        // GitHub refuses Approve and Request changes on your own pull request.
        let yours: Vec<String> = (f.pulls().iter())
            .filter(|p| p.mine && event != Event::Comment)
            .map(|p| format!("#{}", p.number))
            .collect();
        if !yours.is_empty() {
            body.push_str(&format!(
                "\n{} is yours: it gets a comment",
                yours.join(", ")
            ));
        }
        let verb = event.label().trim_end_matches('\u{2026}');
        let numbers: Vec<String> = f.pulls().iter().map(|p| format!("#{}", p.number)).collect();
        Ok((format!("{verb} on {}?", numbers.join(" and ")), body))
    }
}

/// Post review number `n` of `pull` as `event`, from the worktree of `repo`,
/// its payload kept in `data`: what went.
fn post(
    repo: &feature::Repo,
    pull: &feature::pr::PullRef,
    data: &Path,
    n: usize,
    event: Event,
    items: Vec<pr_submit::Item>,
    own: &str,
) -> Result<Submitted, String> {
    // Its CI is its Verify: no approval while its checks fail. Comments go.
    if event == Event::Approve {
        match feature::pr::required_ci(&repo.worktree, &pull.repo_arg(), pull.number) {
            Ok((_, failed)) if !failed.is_empty() => {
                let why = feature::pr::ci_failed(pull.number, &failed).unwrap_or_default();
                return Err(format!("{why}: approve it once its CI passes"));
            }
            Ok(_) => {}
            Err(err) => tracing::warn!("reading the checks of #{}: {err}", pull.number),
        }
    }
    let range = format!("{}...{}", repo.base, pull.head_sha);
    let diff = runner::run(
        &repo.worktree,
        &["diff", "-U3", "--no-color", "--no-ext-diff", &range],
        Reach::Read,
    )?;
    let hunks = pr_submit::Hunks::of(&diff);
    let from: Vec<From> = items.iter().map(|i| i.from.clone()).collect();
    let path = format!("repos/{}/pulls/{}/reviews", pull.slug, pull.number);
    let send = |placed: &pr_submit::Placed| -> Result<String, String> {
        let payload = pr_submit::payload(&pull.head_sha, event, own, placed);
        let file = data.join(format!("review-post-{n}-{}.json", pull.number));
        write(&file, &payload)?;
        let file = file.to_string_lossy();
        let args = [
            "api",
            "--hostname",
            &pull.host,
            "-X",
            "POST",
            &path,
            "--input",
            &file,
        ];
        feature::ship::run_gh("gh", data, &args)
    };
    let placed = pr_submit::place(items.clone(), &hunks, true);
    let (out, placed, flattened) = match send(&placed) {
        Ok(out) => (out, placed, false),
        // A line GitHub won't take fails the whole review: all in its text.
        Err(why) if !placed.inline.is_empty() && refused_lines(&why) => {
            tracing::warn!(
                "GitHub refused the lines of #{}'s review: {why}",
                pull.number
            );
            let flat = pr_submit::place(items, &hunks, false);
            (send(&flat)?, flat, true)
        }
        Err(why) => return Err(why),
    };
    let url = serde_json::from_str::<serde_json::Value>(&out)
        .ok()
        .and_then(|v| v["html_url"].as_str().map(str::to_owned))
        .unwrap_or_else(|| pull.url.clone());
    Ok(Submitted {
        posted: Posted {
            repo: repo.key(),
            at: feature::now(),
            event,
            url,
            commit: pull.head_sha.clone(),
            inline: placed.inline.len(),
            in_body: placed.in_body.len(),
            flattened,
        },
        from,
    })
}

/// Whether GitHub's answer `why` says it couldn't place a comment's line.
fn refused_lines(why: &str) -> bool {
    why.contains("422") || why.contains("Unprocessable") || why.contains("could not be resolved")
}

/// Write `payload` to `file`.
fn write(file: &Path, payload: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(payload).map_err(|err| err.to_string())?;
    crate::projects::write_atomic(file, text.as_bytes())
        .map_err(|err| format!("couldn't write {}: {err}", file.display()))
}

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
    pub(crate) fn submit_review(&mut self, project: &str, slug: &str, event: Event) {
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
    pub(crate) fn review_posted(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::tests::{Temp, commit, run};

    #[test]
    fn a_head_moved_on_the_remote_refuses_the_push() {
        let t = Temp::new();
        let bare = t.0.join("origin.git");
        let bare_arg = bare.to_str().unwrap();
        run(&t.0, &["init", "-q", "--bare", "-b", "main", bare_arg]);
        let mine = t.repo("api", "main");
        run(&mine, &["remote", "add", "origin", bare_arg]);
        run(&mine, &["push", "-q", "origin", "main"]);
        let seen = run(&mine, &["rev-parse", "HEAD"]).trim().to_owned();
        // Someone else pushes to the branch after it was last seen.
        let other = t.0.join("other");
        run(&t.0, &["clone", "-q", bare_arg, other.to_str().unwrap()]);
        commit(&other, "b", "theirs");
        run(&other, &["push", "-q", "origin", "main"]);
        let theirs = run(&other, &["rev-parse", "HEAD"]).trim().to_owned();
        commit(&mine, "a", "mine");
        let repo = feature::Repo {
            name: "api".into(),
            main: mine.clone(),
            worktree: mine.clone(),
            base: "main".into(),
            base_commit: seen.clone(),
            touched: true,
            branch: Some("main".into()),
            project: None,
        };
        let mut pull = feature::pr::PullRef {
            mine: true,
            head_ref: "main".into(),
            head_sha: seen,
            ..Default::default()
        };
        assert!(feature::ship::push_pull(&repo, &pull).is_err());
        assert_eq!(run(&bare, &["rev-parse", "main"]).trim(), theirs);
        // At the head GitHub has, it goes over it.
        pull.head_sha = theirs;
        let head = feature::ship::push_pull(&repo, &pull).unwrap();
        assert_eq!(run(&bare, &["rev-parse", "main"]).trim(), head);
    }
}
