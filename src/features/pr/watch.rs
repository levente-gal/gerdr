//! Watching the pull requests under review (see `feature::pr`): each
//! GitHub round of a project (ADR 0033, `flow::github`) has gh say how each
//! of its open reviews' pull requests stands. What changed is kept in
//! its record (`PullRef::remote`) and told once: new commits or another
//! base raise the `NewHead` gate, and the review moves to them only when
//! the user says so (`update_pr_head`); a merged or closed one raises
//! `PrEnded`, and the review can be finished (its press plan, `features::press`).
//!
//! Its checks on the head reviewed are kept too: its CI is its Verify, so
//! the card and Ship's page show how they stand (`pr::required_ci` gates
//! starting, reopening, updating and approving it).

use crate::{
    feature::{self, Status, layout, pr},
    features::{Busy, Done, Job, pr::change::PrChange},
    ui::toast::Level,
};

/// Where a pull request watch can't read GitHub goes (see `problems`).
pub const PROBLEMS: &str = "pull requests";

/// A review whose pull request is to be read: its slug, a folder of its
/// repository to run gh in, and the pull request.
pub(crate) type Asked = (String, std::path::PathBuf, pr::PullRef);

impl crate::features::Features {
    /// The open reviews of project `project` written here whose pull
    /// requests a GitHub round reads.
    pub(crate) fn reviews_asked(&self, project: &str) -> Vec<Asked> {
        (self.all.get(project).into_iter().flatten())
            .filter(|f| f.status == Status::Open && f.writer.is_none())
            .flat_map(|f| {
                f.pulls().iter().filter_map(move |pull| {
                    let repo = f.repo(&pull.repo).or(f.repos.first())?;
                    Some((f.slug.clone(), repo.main.clone(), pull.clone()))
                })
            })
            .collect()
    }

    /// Whether the checks of an open review of project `project` run: its
    /// GitHub state is read while no client shows it.
    pub(crate) fn reviews_running(&self, project: &str) -> bool {
        (self.all.get(project).into_iter().flatten()).any(|f| {
            f.status == Status::Open
                && (f.pulls().iter())
                    .filter_map(pr::PullRef::ci)
                    .any(|ci| ci.verdict() == pr::Verdict::Running)
        })
    }
}

impl crate::flow::engine::Engine {
    /// Run the failed jobs of `runs` again on GitHub, off the thread: each
    /// what ran them as the toast names it ("#12", "main"), its `--repo`, a
    /// folder of its repository, and its runs' ids.
    pub(crate) fn rerun_failed_runs(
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
    pub(crate) fn ci_rerun(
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

impl crate::flow::view::View {
    /// What is asked before finishing review `slug`, whose pull request
    /// ended, by a desktop and a web client alike: its title and words,
    /// `ending` saying what closes with it; why not, while it is open.
    pub(crate) fn finish_review_ask(
        &self,
        project: &str,
        slug: &str,
        ending: Option<String>,
    ) -> Result<(String, String), String> {
        let Some(f) = self.feature(project, slug) else {
            return Err("gerdr has no such feature".into());
        };
        // What is ticked on Ship runs, or is unticked, first (ADR 0032).
        let probe = self.features.last_probe(project, slug);
        let left = crate::features::ship_page::ship_planned(f, probe)
            .is_some_and(|p| p.steps() > 0 || !p.blockers.is_empty());
        if left && f.current() == Some(feature::Stage::Ship) {
            return Err("Steps ticked on Ship are left: ship them, or untick them".into());
        }
        let submitted = (f.shipping.reviews.last()).map(|r| r.event.done());
        let merged_here = (f.pulls().iter()).any(|p| {
            let key = f.repo(&p.repo).or(f.repos.first()).map(|r| r.key());
            key.is_some_and(|k| f.ship_done(&k, feature::ShipStep::MergePr).is_some())
        });
        let ended = f.pr_ended();
        let own_at_ship = f.pulls().iter().any(pr::PullRef::works_here)
            && f.current() == Some(feature::Stage::Ship);
        let how = match (ended, submitted) {
            (Some(end), _) if end.merged() => "It was merged on GitHub".to_owned(),
            (Some(_), _) => "It was closed on GitHub".to_owned(),
            (None, _) if merged_here => "You merged it on GitHub".to_owned(),
            (None, Some(done)) => {
                format!("You {done} on GitHub; reopen Ship to review new commits")
            }
            (None, None) if own_at_ship => "The pull request stays open on GitHub".to_owned(),
            (None, None) => {
                return Err(format!(
                    "\u{201c}{}\u{201d} is still open on GitHub: submit its review first",
                    f.title
                ));
            }
        };
        let mut body = match ending {
            Some(then) => format!("{how}\n{then}; its worktree stays"),
            None => format!("{how}\nIts workspace and worktree stay"),
        };
        // Its own repositories' work not shipped is asked about, not
        // refused (ADR 0032).
        let check = probe.and_then(|p| p.ship.as_ref());
        for repo in check.into_iter().flat_map(|c| &c.repos) {
            let shipped = repo.merged
                || f.ship_done(&repo.key, feature::ShipStep::OpenPr).is_some()
                || f.ship_done(&repo.key, feature::ShipStep::Merge).is_some();
            if !shipped {
                let commits = match repo.commits {
                    1 => "1 commit".to_owned(),
                    n => format!("{n} commits"),
                };
                body = format!(
                    "{}: {commits} not shipped; they stay on its branch\n{body}",
                    repo.key
                );
            }
        }
        Ok((format!("Finish \u{201c}{}\u{201d}?", f.title), body))
    }
}

impl crate::flow::engine::Engine {
    /// Ship's or a review's record `change`: its answer, as `T`.
    pub(crate) fn pr_changed<T: serde::de::DeserializeOwned + Default>(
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
    pub(crate) fn pr_reviews_read(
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
    pub(crate) fn update_pr_head(&mut self, project: &str, slug: &str) {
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
    pub(crate) fn pr_head_moved(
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
