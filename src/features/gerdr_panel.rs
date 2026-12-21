//! `Gerdr`'s side of the feature panel: showing it, its keys and what they do.

#[cfg(feature = "desktop")]
mod desktop;

use crate::flow::Done;
use super::*;

impl PanelOutcome {
    /// The command that is all it does, on any client: a desktop and a web
    /// client send it alike. None for one that shows something, asks first,
    /// or does more.
    pub(crate) fn plain_act(&self) -> Option<crate::flow::Act> {
        use crate::{features::shipping::run::ShipRun, flow::Act};
        Some(match self {
            Self::SetUp => Act::SetUpAgain,
            Self::SendPrompt(stage) => Act::Send { stage: *stage },
            Self::ResumeAgent(stage) => Act::Resume { stage: *stage },
            Self::Continue(stage) => Act::Continue { stage: *stage },
            Self::RunFailed => Act::RerunFailedChecks,
            Self::RerunCheck(index) => Act::RerunCheck { index: *index },
            Self::StopCheck(index) => Act::StopChecks {
                index: Some(*index),
            },
            Self::StopChecks => Act::StopChecks { index: None },
            Self::PlanFixes => Act::PlanVerifyFixes,
            Self::MakeVerifyFixes => Act::MakeVerifyFixes,
            Self::AskFixPlan => Act::AskFixPlan,
            Self::AskReviewer => Act::AskReviewer,
            Self::WriteFinalPlan => Act::WriteFinalPlan,
            Self::UpdatePrHead => Act::UpdatePrHead,
            Self::WriteSummary => Act::WriteSummary,
            Self::FreshMilestones(fresh) => Act::FreshMilestones { fresh: *fresh },
            Self::FreshFixes(fresh) => Act::FreshFixes {
                fresh: *fresh,
                picked: false,
            },
            Self::Touch(repo) => Act::Touch { repo: repo.clone() },
            Self::PullBase(repo) => Act::ShipRun {
                run: Box::new(ShipRun::PullBase { repo: repo.clone() }),
            },
            Self::ResolveConflicts(repo, planning) => Act::ShipRun {
                run: Box::new(ShipRun::ResolveConflicts {
                    planning: *planning,
                    only: Some(repo.clone()),
                }),
            },
            Self::ResolveAllConflicts(planning) => Act::ShipRun {
                run: Box::new(ShipRun::ResolveConflicts {
                    planning: *planning,
                    only: None,
                }),
            },
            Self::FixCi(_, planning) => Act::ShipRun {
                run: Box::new(ShipRun::FixCi {
                    planning: *planning,
                }),
            },
            Self::RerunShipCi(repo) => Act::ShipRun {
                run: Box::new(ShipRun::RerunCi { repo: repo.clone() }),
            },
            _ => return None,
        })
    }
}

impl crate::flow::engine::Engine {
    /// Make `repo` (a `Repo::key`) one feature `slug` changes, off the
    /// thread.
    pub(crate) fn touch_repo(&mut self, project: &str, slug: &str, repo: String) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let doing = self
            .jobs
            .running
            .busy
            .iter()
            .any(|b| b.project == project && b.slug == slug && b.repo.as_ref() == Some(&repo));
        let label = (feature.repo(&repo))
            .map_or_else(|| repo.clone(), |r| self.projects.names(&feature).label(r));
        if doing {
            return self.show_warning(format!("{label} is being touched already"));
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Touch,
            repo: Some(repo.clone()),
            what: format!("Touching {label} for \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let result = layout::touch(&feature, &repo);
            Done::Touched {
                project,
                slug,
                repo,
                result,
            }
        });
    }

    pub(crate) fn feature_touched(
        &mut self,
        project: &str,
        slug: &str,
        repo: &str,
        result: Result<feature::Repo, String>,
    ) {
        let label = (self.feature(project, slug))
            .and_then(|f| Some(self.projects.names(f).label(f.repo(repo)?)))
            .unwrap_or_else(|| repo.to_owned());
        let touched = match result {
            Ok(touched) => touched,
            Err(why) => {
                tracing::warn!("touching {repo} for feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't touch {label}: {why}"));
            }
        };
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let branch = touched.branch.clone().unwrap_or_else(|| feature.branch());
        let change = crate::features::record_change::RecordChange::Touched {
            repo: repo.to_owned(),
            touched: Box::new(touched),
        };
        self.change_record(project, slug, change);
        self.show_success(format!("{label} is on {branch} now"));
        self.probe_feature(project, slug);
    }
}
