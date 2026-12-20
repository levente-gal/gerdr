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

use crate::feature::{self, Status, pr};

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
