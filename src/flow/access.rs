//! The work under way, the daemon's own and as its mirror says.

use crate::feature;
use crate::features::*;

/// The work under way, the daemon's own and as its mirror says.
impl crate::flow::engine::Engine {
    /// The plan of repository `repo` of feature `slug`, kept from now on, with
    /// the route it has now if it had no plan yet.
    pub(in crate::flow) fn ship_repo_plan(
        &mut self,
        project: &str,
        slug: &str,
        repo: &str,
    ) -> Option<&mut feature::RepoPlan> {
        let key = (project.to_owned(), slug.to_owned());
        let check = (self.view.features.probes.get(&key))
            .and_then(|p| p.last.as_ref())
            .and_then(|p| p.ship.as_ref())?;
        // A review's pull request's ticks go with its repository too.
        let default = match check.repos.iter().find(|r| r.key == repo) {
            Some(r) => r.plan(),
            None => check.pulls.iter().find(|p| p.key == repo)?.plan(),
        };
        let feature = self.feature_mut(project, slug)?;
        let plans = &mut feature.ship_plan.repos;
        Some(plans.entry(repo.to_owned()).or_insert(default))
    }

    /// `job` on feature `slug` of `project` is over.
    // Called from outside flow: features::{access, gerdr_graph},
    // machines::{handback, lease, remote_sandbox}.
    pub(crate) fn unbusy(&mut self, project: &str, slug: &str, job: Job) {
        self.jobs.running.unbusy(project, slug, job);
        self.publish();
    }
}
