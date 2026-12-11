//! What a gerdr with a window adds to `pr_post`.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    /// Ask before submitting review `slug` as `event` (`View::submit_ask`).
    pub(crate) fn ask_submit_review(&mut self, project: &str, slug: &str, event: Event) {
        match self.view.submit_ask(&self.projects, project, slug, event) {
            Err(why) => self.show_warning(why),
            Ok((title, body)) => {
                let then = Then::SubmitReview {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                    event,
                };
                self.ask(title, body, "Submit", then);
            }
        }
    }

    /// Ask before pushing the fixes of the user's own pull request review
    /// `slug` (`View::push_ask`).
    pub(crate) fn ask_push_pr(&mut self, project: &str, slug: &str, only: Option<&str>) {
        match self.view.push_ask(project, slug, only) {
            Err(why) => self.show_warning(why),
            Ok((title, body)) => {
                let then = Then::PushPr {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                    only: only.map(str::to_owned),
                };
                self.ask(title, body, "Push", then);
            }
        }
    }
}

impl Gerdr {
    /// Fix review `slug`, of someone else's pull request, here, or go back
    /// to commenting. Fixing asks first, once gerdr read off the thread
    /// that the user can push to its branch; going back is refused while
    /// fixes made here aren't on GitHub.
    pub(crate) fn toggle_fix_here(&mut self, project: &str, slug: &str) {
        let Some(f) = self.feature(project, slug) else {
            return;
        };
        let others: Vec<_> = (f.pulls().iter()).filter(|p| !p.own()).cloned().collect();
        let Some(pull) = others.first() else {
            return self.show_warning("Your own pull request is fixed here already".into());
        };
        if f.status != Status::Open || f.writer.is_some() {
            return self.show_warning(format!("\u{201c}{}\u{201d} isn't open here", f.title));
        }
        if self.feature_busy(project, slug) || f.fix_round.is_some() {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} has work running: wait for it",
                f.title
            ));
        }
        if pull.fix_here {
            if !self.row_ctx(f).on_head {
                return self.show_warning(
                    "Fixes made here aren't on GitHub: push them, or drop them, first".into(),
                );
            }
            return self.set_fix_here(project, slug, None);
        }
        let asks: Vec<_> = (others.iter())
            .filter_map(|p| Some((f.repo(&p.repo).or(f.repos.first())?.main.clone(), p.clone())))
            .collect();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::PrHead,
            repo: None,
            what: format!("Asking GitHub who can push to #{}", pull.number),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::PushAccess {
            results: (asks.iter())
                .map(|(dir, pull)| {
                    (
                        pull.repo.clone(),
                        pull.number,
                        feature::pr::push_access(dir, pull),
                    )
                })
                .collect(),
            project,
            slug,
        });
    }

    /// Whether the user can push to each of review `slug`'s pull requests
    /// is known: ask before fixing them here, or say why one can't be.
    pub(crate) fn push_access_read(
        &mut self,
        project: &str,
        slug: &str,
        results: Vec<(String, u64, feature::pr::Access)>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        let mut head_repos = Vec::new();
        for (key, number, result) in results {
            match result {
                Ok(Ok(head_repo)) => head_repos.push((key, head_repo)),
                Ok(Err(why)) => {
                    return self.show_warning(format!("Can't fix #{number} here: {why}"));
                }
                Err(why) => {
                    tracing::warn!("reading who can push to #{number} of {project}/{slug}: {why}");
                    return self.show_error(format!(
                        "Couldn't tell whether you can push to #{number}: {why}"
                    ));
                }
            }
        }
        let Some(f) = self.feature(project, slug) else {
            return;
        };
        let lines: Vec<String> = (head_repos.iter())
            .filter_map(|(key, at)| {
                let pull = f.pulls().iter().find(|p| p.repo == *key)?;
                Some(format!("#{} to {} on {at}", pull.number, pull.head_ref))
            })
            .collect();
        let body = format!(
            "Its code runs here: setup, its checks, and an agent fixing it\nIts fixes go out when you push them from Ship:\n{}",
            lines.join("\n")
        );
        let numbers: Vec<String> = (head_repos.iter())
            .filter_map(|(key, _)| f.pulls().iter().find(|p| p.repo == *key))
            .map(|p| format!("#{}", p.number))
            .collect();
        let then = Then::FixHere {
            project: project.to_owned(),
            slug: slug.to_owned(),
            head_repos,
        };
        self.ask(
            format!("Fix {} here?", numbers.join(", ")),
            body,
            "Fix here",
            then,
        );
    }

    /// Review `slug` fixes its pull requests here (`head_repos` their
    /// branches' repositories, by `PullRef::repo`), or comments again (`None`).
    pub(crate) fn set_fix_here(
        &mut self,
        project: &str,
        slug: &str,
        head_repos: Option<Vec<(String, String)>>,
    ) {
        let on = head_repos.is_some();
        let change = ShipChange::FixHere { head_repos };
        let Some((text, back, goes_on)) =
            self.ship_change::<Option<(String, bool, bool)>>(project, slug, change)
        else {
            return;
        };
        self.show_success(text);
        if back {
            self.feature_cursor_to_current_of(project, slug);
        }
        if goes_on {
            self.flow_act::<()>(
                project,
                slug,
                crate::flow::Act::ReadAndTick {
                    stage: Stage::AiReview,
                },
            );
        }
        // Trusted now: it can be set up for the agent and its checks.
        if on
            && self
                .feature(project, slug)
                .is_some_and(|f| f.setup.is_none())
        {
            self.flow_act::<bool>(project, slug, crate::flow::Act::StartSetup { only: None });
        }
        self.probe_feature(project, slug);
    }
}
