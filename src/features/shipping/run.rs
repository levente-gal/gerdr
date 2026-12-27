//! Ship's git work, run by the flow daemon (`flow::Act::ShipRun`): opening
//! pull requests and pushing, squashing, finishing, what follows shipping,
//! and taking a feature's worktrees away. A desktop asks, and shows what
//! comes of it; the daemon runs it whether one is open or not.

#[cfg(feature = "desktop")]
mod desktop;

use serde_json::Value;

use crate::feature::{self};
use crate::features::{Asked, FeatureRemoval};

/// What a desktop asks Ship to run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipRun {
    /// Ship as the Ship sheet asked, a squash committed with `message`.
    Ship { asked: Asked, message: String },
    /// Finish at Ship, every step ticked having run (`unshipped`: with
    /// nothing shipped, its branch and worktrees staying).
    Finish { unshipped: bool },
    /// It was finished another way (a pull request's review, its pull
    /// request ended): what follows shipping runs, and `text` says so.
    Finished { text: String },
    /// Take the bases of `repos` into its branch, `way`, once asked; none:
    /// of each behind with no conflict, as its last check read them.
    UpdateBase {
        repos: Vec<String>,
        way: feature::UpdateWay,
    },
    /// Move `repo`'s base on to origin's, only fast-forward.
    PullBase { repo: String },
    /// Undo `step` of `repo`, once asked.
    Undo {
        repo: String,
        step: feature::ShipStep,
    },
    /// Take on the conflicts with the base, of `only` or every repository:
    /// `planning`, an agent plans their resolution first.
    ResolveConflicts {
        planning: bool,
        only: Option<String>,
    },
    /// Stop taking the conflicts on, once asked: the merge is aborted.
    StopResolving,
    /// Send the checks failing on its pull requests to Build: planned
    /// first (`planning`), or fixed at once. `fresh`: the agent picked for
    /// it (`Act::FindingsGo`).
    FixCi {
        planning: bool,
        #[serde(default)]
        fresh: Option<bool>,
    },
    /// Run `repo`'s failed GitHub Actions runs again.
    RerunCi { repo: String },
    /// Have an agent fix why shipping stopped, planned first or not.
    FixProblem {
        planning: bool,
        #[serde(default)]
        fresh: Option<bool>,
    },
    /// Bring its worktrees back as they were when they went.
    Restore,
    /// Take repositories `keys` out of it, as `how` says.
    RemoveRepos {
        keys: Vec<String>,
        how: crate::features::RepoRemoval,
    },
    /// Submit its review as `event` on GitHub.
    SubmitReview {
        event: crate::feature::pr_submit::Event,
    },
    /// Take its worktrees away as `how` says, its workspace closed already
    /// with `tabs` (kept to bring it back).
    Remove {
        how: FeatureRemoval,
        tabs: Vec<Value>,
    },
    /// Take its worktrees away as `how` says, asked on the web: the desktop
    /// showing its workspace closes it first, or with none the daemon
    /// closes its panes (`Effect::RemoveFeature`).
    RemoveAsked { how: FeatureRemoval },
}

/// What goes once a feature ships: its worktrees, or the other tabs of its
/// workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closes {
    Worktrees,
    Tabs,
}

/// What goes once a feature ships by `plan`, and whether its retro starts
/// first (`retro_due`: its project runs one as it ships). The workspace
/// stays open: its page closes it. The retro runs in its worktrees and
/// workspace: removed, it doesn't start; it takes the other tabs' place.
pub(crate) fn after_ship_closes(
    plan: &feature::ShipPlan,
    retro_due: bool,
) -> (bool, Option<Closes>) {
    if plan.remove_worktrees {
        (false, Some(Closes::Worktrees))
    } else {
        (retro_due, retro_due.then_some(Closes::Tabs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipping_keeps_the_workspace_unless_the_worktrees_go() {
        let plan = |remove_worktrees| feature::ShipPlan {
            remove_worktrees,
            ..Default::default()
        };
        let closes = |p: &feature::ShipPlan, retro| after_ship_closes(p, retro);
        assert_eq!(closes(&plan(false), false), (false, None));
        // The retro's tab takes the others' place.
        assert_eq!(closes(&plan(false), true), (true, Some(Closes::Tabs)));
        // The worktrees gone, no retro runs.
        assert_eq!(closes(&plan(true), true), (false, Some(Closes::Worktrees)));
        assert_eq!(closes(&plan(true), false), (false, Some(Closes::Worktrees)));
    }
}
