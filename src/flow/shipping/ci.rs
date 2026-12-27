//! The stage flow of `features::shipping::ci`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::ci::*;
use crate::feature::{
    Stage,
    pr::{self},
};
use crate::features::stages::fix::FixStart;
use crate::flow::stages::fix_request::{FixRequest, Takes};

impl crate::flow::engine::Engine {
    /// The pull requests of feature `slug` failing checks, as its project's
    /// GitHub state has them.
    fn ci_failing(&self, project: &str, slug: &str) -> Vec<Failing> {
        let Some(feature) = self.feature(project, slug) else {
            return Vec::new();
        };
        self.feature_github(project, slug)
            .map_or_else(Vec::new, |read| failing(feature, &read.prs))
    }

    /// Feature `slug`'s pull requests and base CI, as its project's GitHub
    /// state has them (ADR 0033).
    fn feature_github(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<&crate::github::state::FeatureGithub> {
        self.view.github(project)?.features.get(slug)
    }

    /// Send the checks failing on feature `slug`'s pull requests to its
    /// Build agent as a fix round asked by Ship: to plan first when
    /// `planning`, else to fix at once. A shipped feature opens again at
    /// Ship for it.
    pub(in crate::flow) fn fix_ship_ci(
        &mut self,
        project: &str,
        slug: &str,
        planning: bool,
        fresh: Option<bool>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let failing = self.ci_failing(project, slug);
        if failing.is_empty() {
            return self.show_warning(format!(
                "No check of \u{201c}{title}\u{201d}'s pull requests failed, as GitHub was last read"
            ));
        }
        let text = failures_text(&title, &failing);
        let request = FixRequest {
            asked: Stage::Ship,
            what: WHAT.into(),
            text,
            plan: (!planning).then(|| fixes_plan(&title, &failing)),
            takes: Takes::Ship("CI failed on GitHub: Ship to do again once fixed"),
            again: Some(FixStart::ShipCi { planning }),
            picked: fresh,
        };
        self.start_fixes(project, slug, request);
    }

    /// Run the failed GitHub Actions runs of repository `repo` of feature
    /// `slug` again on GitHub: its pull request's, else those of the base
    /// shipping pushed.
    pub(in crate::flow) fn rerun_ship_ci(&mut self, project: &str, slug: &str, repo: &str) {
        let pr = (self.ci_failing(project, slug).into_iter()).find(|f| f.repo == repo);
        let base = (self.feature_github(project, slug)).and_then(|f| f.base_ci.get(repo).cloned());
        let dir = self
            .feature(project, slug)
            .and_then(|f| Some(f.repo(repo)?.main.clone()));
        let (what, checks, dir) = match (pr, base, dir) {
            (Some(f), ..) => {
                let n = f
                    .url
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                (format!("#{n}"), f.checks, f.dir.into())
            }
            (None, Some(ci), Some(dir)) => (ci.base, ci.checks.unwrap_or_default(), dir),
            _ => return self.show_warning(format!("{repo} has no failed check to run again")),
        };
        let ids = pr::rerun_ids(&checks);
        let arg = checks.iter().find_map(|c| repo_arg(c.link.as_deref()?));
        let Some(arg) = arg.filter(|_| !ids.is_empty()) else {
            return self.show_warning(format!(
                "The failed checks of {repo} aren't GitHub Actions runs: run them again where they ran"
            ));
        };
        self.rerun_failed_runs(project, slug, vec![(what, arg, dir, ids)]);
    }
}
