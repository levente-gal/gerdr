//! Checks failing on GitHub on the pull requests a feature shipped, fixed
//! from Ship's page the way Verify's failures are: they go to the Build
//! agent as one fix round, planned first or not. Its commits take the
//! feature back through Verify and the reviews to Ship, whose Push then
//! updates the pull requests. A failed GitHub Actions run can also run
//! again as it is, for a check that failed by chance.

use std::collections::BTreeMap;

use crate::feature::{
    self, Feature,
    pr::{self, CiCheck},
    ship::PrState,
};

/// What a fix round from Ship is about, in its toasts, log and file names.
pub(crate) const WHAT: &str = "CI failures";

/// A repository of a feature whose pull request fails checks: its key, its
/// worktree, its pull request's address and the checks that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failing {
    pub repo: String,
    pub dir: String,
    pub url: String,
    pub checks: Vec<CiCheck>,
}

/// Each repository of `feature` whose pull request fails checks, as `prs`
/// last read them, in their order.
pub(crate) fn failing(
    feature: &Feature,
    prs: &BTreeMap<String, Result<PrState, String>>,
) -> Vec<Failing> {
    (feature.shipping.prs.iter())
        .filter_map(|pr| {
            let state = prs.get(&pr.repo)?.as_ref().ok()?;
            let checks: Vec<CiCheck> = state.failed_checks().into_iter().cloned().collect();
            let repo = feature.repo(&pr.repo)?;
            (!checks.is_empty()).then(|| Failing {
                repo: pr.repo.clone(),
                dir: repo.worktree.display().to_string(),
                url: pr.url.clone(),
                checks,
            })
        })
        .collect()
}

/// What the Build agent is told of `failing`, the pull requests of `title`
/// failing checks: each check, its page, and how to read why it failed.
pub(crate) fn failures_text(title: &str, failing: &[Failing]) -> String {
    let mut md = format!(
        "# CI failures\n\nThe pull requests of \u{201c}{title}\u{201d} failed checks on GitHub. Find each one's cause before you change code, fix it, and commit.\n"
    );
    for f in failing {
        md.push_str(&format!("\n## {} ({})\n\nIn {}:\n\n", f.repo, f.url, f.dir));
        for check in &f.checks {
            let line = match (
                check.link.as_deref(),
                check.link.as_deref().and_then(pr::run_id),
            ) {
                (Some(link), Some(id)) => format!(
                    "- {}: {link}; `gh run view {id} --log-failed` prints its failed jobs' output (tail it, it can be long)\n",
                    check.name
                ),
                (Some(link), None) => format!(
                    "- {}: {link}; not a GitHub Actions run: read its page\n",
                    check.name
                ),
                (None, _) => format!("- {}: GitHub gave no page for it\n", check.name),
            };
            md.push_str(&line);
        }
    }
    md
}

/// The plan gerdr writes for fixes of `failing` made with none asked for:
/// each failed check is one thing to tick (`fix_round::items`).
pub(crate) fn fixes_plan(title: &str, failing: &[Failing]) -> String {
    let mut md = feature::fix_round::header(
        title,
        "the checks failing on its pull requests: the user wrote nothing of their own, so no plan was asked for. Read each check's output, as the prompt says, before you change code.",
    );
    for f in failing {
        for check in &f.checks {
            md.push_str(&format!("\n### {}: {}\n", f.repo, check.name));
        }
    }
    md
}

/// The repository whose Actions run's page `link` is, as gh's `--repo` takes
/// it: `github.com/acme/api` of `https://github.com/acme/api/actions/runs/7`.
pub(crate) fn repo_arg(link: &str) -> Option<String> {
    let (repo, _) = link.split_once("/actions/runs/")?;
    Some(repo.trim_start_matches("https://").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{feature::Pr, github::ci::CiState};

    fn check(name: &str, state: CiState, link: Option<&str>) -> CiCheck {
        CiCheck {
            name: name.into(),
            state,
            link: link.map(str::to_owned),
        }
    }

    #[test]
    fn only_open_pull_requests_failed_checks_are_sent() {
        let mut f = Feature::default();
        f.repos.push(crate::features::fixtures::repo("api", true));
        f.shipping.prs.push(Pr {
            repo: "api".into(),
            url: "https://github.com/o/api/pull/3".into(),
        });
        let run = "https://github.com/o/api/actions/runs/77/job/9";
        let state = PrState {
            state: "OPEN".into(),
            checks: vec![
                check("lint", CiState::Passed, None),
                check("test", CiState::Failed, Some(run)),
                check("deploy", CiState::Failed, Some("https://ci.example/5")),
            ],
            ..Default::default()
        };
        let prs = BTreeMap::from([("api".to_owned(), Ok(state.clone()))]);
        let got = failing(&f, &prs);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].dir, "/work/.features/bulk/api");
        let names: Vec<&str> = got[0].checks.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["test", "deploy"]);
        let text = failures_text("Login", &got);
        assert!(text.contains("`gh run view 77 --log-failed`"), "{text}");
        assert!(text.contains("deploy: https://ci.example/5; not a GitHub Actions run"));
        assert!(!text.contains("lint"));
        let plan = fixes_plan("Login", &got);
        assert!(plan.contains("\n### api: test\n") && plan.contains("\n### api: deploy\n"));
        assert_eq!(feature::fix_round::items(&plan, &[]).len(), 2);
        // Merged, nothing is left to fix.
        let merged = PrState {
            state: "MERGED".into(),
            ..state
        };
        let prs = BTreeMap::from([("api".to_owned(), Ok(merged))]);
        assert!(failing(&f, &prs).is_empty());
    }

    #[test]
    fn gh_takes_the_repository_of_an_actions_page() {
        let arg = |l| repo_arg(l);
        assert_eq!(
            arg("https://github.com/o/api/actions/runs/77/job/9").as_deref(),
            Some("github.com/o/api")
        );
        assert_eq!(arg("https://ci.example/5"), None);
    }
}
