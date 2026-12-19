//! What Ship changes in a feature's record, made by the flow daemon
//! (`flow::Act::Ship`): the desktop runs the git work and says what came
//! of it; the daemon keeps it.

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::{
    AfterStep, BaseUpdate, KeptHead, Pr, Resolving, Route, ShipStep, pr_submit::Posted, ship,
};
use crate::features::ShipAfter;

/// One change Ship makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShipChange {
    /// Repositories were taken out (`to_context`: kept as context): answers
    /// what went (`Removed`).
    ReposRemoved {
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    },
    /// Settle what is ticked to follow shipping: removing the worktrees
    /// holds only while what is ticked merges everything, as a route may
    /// have changed since it was ticked.
    Settle,
    /// Finish at Ship, every step ticked having run: answers what to say.
    Finish { unshipped: bool },
    /// The squash of `squash` ran as `done`: answers its end.
    Squashed {
        squash: Vec<ship::Action>,
        done: ship::Squashed,
    },
    /// The steps through origin ran: answers what to say.
    Shipped {
        patch: Option<String>,
        squashing: bool,
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    },
    /// Send `repo` the way `route` says.
    Route { repo: String, route: Route },
    /// Flip tick `step` of `repo`.
    Step { repo: String, step: ShipStep },
    /// Flip what follows shipping: refused with a warning when it can't.
    After { after: ShipAfter },
    /// `workflow.cleanup` failed as `failed` says.
    CleanupFailed { failed: String },
    /// Its worktrees went (`abandon`: abandoned too).
    Removed { abandon: bool },
    /// Steps `undone` were undone, up to `failed`: answers what each was.
    Undone {
        undone: Vec<(String, ShipStep)>,
        failed: Option<String>,
    },
    /// An agent takes on the conflicts, as `what` says.
    Resolving { resolving: Resolving, what: String },
    /// Taking on the conflicts stopped, the merges in `committed` kept:
    /// answers whether it stopped with none kept.
    ResolvingStopped { committed: Vec<String> },
    /// Branches updated from their base, or why not.
    BaseUpdated {
        results: Vec<Result<(BaseUpdate, Option<String>), String>>,
    },
    /// Agent `agent` in `pane` writes summary number `n`.
    SummaryAsked { agent: String, pane: String, n: u32 },
    /// Open a shipped feature at Ship again for a fix, logging `log`:
    /// answers whether it may go to Build.
    OpenForFix { log: String },
    /// Why shipping stopped, or none.
    Problem { why: Option<String> },
    /// A review went to GitHub: the findings `findings` and, `manual`, the
    /// manual test's items with it. Answers what to say.
    Posted {
        findings: Vec<String>,
        manual: bool,
        posted: Posted,
    },
    /// Fix the pull requests here (their branches' repositories by key),
    /// or comment again: answers what to say, whether AI review opened
    /// again and whether it goes on.
    FixHere {
        head_repos: Option<Vec<(String, String)>>,
    },
    /// `step` followed shipping, with these tabs and heads.
    AfterRan {
        step: AfterStep,
        tabs: Vec<serde_json::Value>,
        heads: Vec<KeptHead>,
    },
    /// `step` that followed shipping was undone.
    AfterUndid { step: AfterStep },
    /// Its worktrees came back: answers whether it was abandoned, and its
    /// folders.
    Restored,
}
