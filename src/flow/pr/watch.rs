//! The stage flow of `features::pr::watch`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::pr::watch::*;
use crate::{
    feature::{self, Status, layout, pr},
    features::{Busy, Done, Job, pr::change::PrChange},
    ui::toast::Level,
};

impl crate::flow::engine::Engine {
    /// Run the failed jobs of `runs` again on GitHub, off the thread: each
    /// what ran them as the toast names it ("#12", "main"), its `--repo`, a
    /// folder of its repository, and its runs' ids.
    pub(in crate::flow) fn rerun_failed_runs(
        &mut self,
        project: &str,
        slug: &str,
        runs: Vec<(String, String, std::path::PathBuf, Vec<u64>)>,
    ) {
        let number = (runs.iter())
            .map(|(n, ..)| n.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::PrHead,
            repo: None,
            what: format!("Running the failed checks of {number} again on GitHub"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let mut ran = 0;
            let mut failed = Vec::new();
            for (n, arg, dir, ids) in runs {
                for id in ids {
                    let id = id.to_string();
                    let args = ["run", "rerun", &id, "--failed", "--repo", &arg];
                    match feature::ship::run_gh("gh", &dir, &args) {
                        Ok(_) => ran += 1,
                        Err(why) => failed.push(format!("{n} run {id}: {why}")),
                    }
                }
            }
            Done::CiRerun {
                project,
                slug,
                number,
                ran,
                failed,
            }
        });
    }

    /// The failed runs of review `slug` were asked to run again: say so, and
    /// read how its checks stand soon.
    pub(in crate::flow) fn ci_rerun(
        &mut self,
        project: &str,
        slug: &str,
        number: String,
        ran: usize,
        failed: Vec<String>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        if let Some(why) = failed.first() {
            tracing::warn!(
                "running the checks of {number} again: {}",
                failed.join("; ")
            );
            self.show_error(format!("Couldn't run the checks of {number} again: {why}"));
        }
        if ran > 0 {
            let runs = if ran == 1 { "run" } else { "runs" };
            self.show_success(format!(
                "{number}: {ran} failed {runs} going again on GitHub"
            ));
            // Its pull requests and checks: read again at once.
            self.jobs.github_asked.insert(project.to_owned());
        }
    }
}

impl crate::flow::engine::Engine {
    /// Ship's or a review's record `change`: its answer, as `T`.
    pub(in crate::flow) fn pr_changed<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: PrChange,
    ) -> T {
        serde_json::from_value(self.change_pr(project, slug, change)).unwrap_or_default()
    }

    /// Keep what reading project `project`'s pull requests under review
    /// found. What changed is saved and told once; what couldn't be read is
    /// a problem of the project until it can, as it is read again in a
    /// minute anyway.
    pub(in crate::flow) fn pr_reviews_read(
        &mut self,
        project: &str,
        reads: Vec<(String, String, String, Result<pr::Remote, String>)>,
    ) {
        let mut failed = Vec::new();
        for (project, slug, key, read) in reads {
            let read = match read {
                Ok(read) => read,
                Err(why) => {
                    tracing::warn!("reading the pull request of {project}/{slug}: {why}");
                    failed.push(why);
                    continue;
                }
            };
            let change = PrChange::Read { key, read };
            let told: Option<(String, bool)> = self.pr_changed(&project, &slug, change);
            let Some((text, moved)) = told else { continue };
            use crate::flow::button::{Button, Target};
            let button = match moved {
                true => {
                    let act = Button::act(&project, &slug, crate::flow::Act::UpdatePrHead);
                    ("Update".to_owned(), act)
                }
                false => (
                    "Open".to_owned(),
                    Button::Open(Target::Feature { project, slug }),
                ),
            };
            self.toast_with(text, Level::Warning, Some(button));
        }
        let name = (self.projects.project(project)).map_or(project, |p| p.name.as_str());
        let of = format!("Couldn't read the pull requests under review in {name}: ");
        if let Some(texts) = self.view.features.problems.get_mut(PROBLEMS) {
            texts.retain(|text| !text.starts_with(&of));
        }
        if let Some(why) = failed.first() {
            self.problem(PROBLEMS, format!("{of}{why}"));
        }
    }

    /// Move the worktree of pull request review `slug` to the head and base
    /// GitHub has now, off the thread, unless its checks failed; then it is
    /// reviewed from AI review on.
    pub(in crate::flow) fn update_pr_head(&mut self, project: &str, slug: &str) {
        let Some(f) = self.feature(project, slug) else {
            return self.show_warning("That review is gone".into());
        };
        let Some((first, _)) = f.pr_moved() else {
            let n = f.pull().map_or(0, |p| p.number);
            return self.show_warning(format!("#{n} is on its head already"));
        };
        let number = first.number;
        if f.status != Status::Open || f.writer.is_some() {
            return self.show_warning(format!(
                "“{}” is done or open on another machine: nothing to update here",
                f.title
            ));
        }
        if self.feature_busy(project, slug) {
            return self.show_warning(format!("“{}” has work running: wait for it", f.title));
        }
        // Every pull request GitHub moved, each in its repository.
        let moves: Vec<(feature::Repo, pr::PullRef, pr::Remote)> = (f.pulls().iter())
            .filter_map(|p| {
                let to = p.moved()?.clone();
                let repo = f.repo(&p.repo).or(f.repos.first())?.clone();
                Some((repo, p.clone(), to))
            })
            .collect();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::PrHead,
            repo: None,
            what: format!("Updating #{number} to its new head"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let reads = pr::ci_reads(f);
        self.feature_work(Some(busy), move |_| {
            // Its CI is its Verify: a head whose checks failed isn't reviewed.
            let refused = pr::ci_refusals(&reads);
            let results = (moves.iter())
                .map(|(repo, pull, to)| {
                    let moved = match &refused {
                        Some(why) => Err(why.clone()),
                        None => layout::update_pr(repo, pull, to),
                    };
                    (repo.key(), moved)
                })
                .collect();
            Done::PrMoved {
                results,
                project,
                slug,
            }
        });
    }

    /// The worktree of review `slug` moved, or not: keep where it is now and
    /// read its code, which sends it back to AI review.
    pub(in crate::flow) fn pr_head_moved(
        &mut self,
        project: &str,
        slug: &str,
        results: Vec<(String, Result<layout::MovedPr, String>)>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        let mut done = Vec::new();
        for (key, result) in results {
            let moved = match result {
                Ok(moved) => moved,
                Err(why) => {
                    tracing::warn!("updating {key} of {project}/{slug} to its new head: {why}");
                    self.show_error(format!("Couldn't update {key} to its new head: {why}"));
                    continue;
                }
            };
            done.push((key, moved));
        }
        if done.is_empty() {
            return;
        }
        let done: Vec<String> = self.pr_changed(project, slug, PrChange::HeadMoved { moved: done });
        if done.is_empty() {
            return;
        }
        self.show_success(done.join(", "));
        // Its code is read: new code sends it back to AI review.
        self.probe_feature(project, slug);
        self.cursor_to_current(project, slug);
        // A fresh reviewer goes over the new head, as a Verify pass starts
        // one on a feature: GitHub's CI is its Verify.
        let fresh = (self.feature(project, slug))
            .filter(|f| f.reviews_new_head())
            .map(|f| f.title.clone());
        if let Some(title) = fresh {
            self.start_reviewer(project, slug, &title);
        }
    }
}
