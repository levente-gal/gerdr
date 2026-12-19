//! Shipping that stopped short (`Shipping::problem`), fixed from Ship's
//! page, planned first or at once. A commit or push hook that refused the
//! feature's code is the Build agent's, as one fix round asked by Ship (the
//! way CI failures go, `ship_ci`): its commits take the feature back through
//! Verify and the reviews. Anything else (origin moved on, a squash left
//! staged, a folder on the wrong branch, a login) goes to an agent of the
//! feature's own, told what failed and where git's output is.

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::{Feature, ship};

/// What a fix round from a Ship problem is about, in its toasts, log and
/// file names.
pub(crate) const WHAT: &str = "Ship problems";

/// Whether `why` says a git hook here refused it: the feature's code is
/// what such a hook checks, so the Build agent fixes it. A hook on origin
/// (`pre-receive`) is the server's rule, not the code's.
pub(crate) fn by_hook(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    why.contains("hook") && !why.contains("pre-receive") && !why.contains("remote")
}

/// Where each repository of `feature` has its base checked out, as `check`
/// last read it (`RepoCheck::tree`), else its main worktree, one line each:
/// "- api: dev in /w/api". No git runs here: it is called on the UI thread.
pub(crate) fn bases(feature: &Feature, check: Option<&ship::ShipCheck>) -> String {
    (feature.own_repos())
        .map(|r| {
            let read = (check.into_iter().flat_map(|c| &c.repos)).find(|c| c.key == r.key());
            let tree = read.map_or(&r.main, |c| &c.tree);
            format!("- {}: {} in {}", r.key(), r.base, tree.display())
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// What the Build agent is told of a hook refusing `title` to ship: `why`,
/// and how to find the rest.
pub(crate) fn hook_text(title: &str, why: &str, log: &str) -> String {
    format!(
        "# Ship problem\n\nShipping \u{201c}{title}\u{201d} stopped: a git hook refused it.\n\n```\n{why}\n```\n\ngit's full output is at the end of {log}. Run what the hook runs in the feature's worktrees, find what fails on the feature's code, fix it and commit. Don't push, and never skip the hook.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature;

    #[test]
    fn a_hooks_refusal_goes_to_build_and_the_rest_to_an_own_agent() {
        assert!(by_hook("husky - pre-push hook exited with code 1 (error)"));
        assert!(!by_hook(
            "Couldn't push dev of api: pre-receive hook declined"
        ));
        assert!(!by_hook("Couldn't push dev of api: Updates were rejected"));
        let text = hook_text("Login", "pre-commit hook failed", "/s/git.log");
        assert!(text.contains("pre-commit hook failed") && text.contains("/s/git.log"));
        let plan = feature::fix_round::header("Login", "a hook");
        assert_eq!(
            feature::fix_round::items(&format!("{plan}\n### pre-commit hook failed\n"), &[]).len(),
            1
        );
    }
}
