//! What the sandbox changes in a feature's record, made by the flow daemon
//! (`flow::Act::Sandbox`): the desktop starts and stops it and says what
//! came of it; the daemon keeps it.

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::sandbox_run::SandboxRun;
use crate::features::stages::gerdr_sandbox::StopFor;

/// One change the sandbox makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SandboxChange {
    /// Commands checked or not, by repository and words.
    Picked { picks: Vec<(String, String, bool)> },
    /// It starts, here or on `machine`.
    Starting { machine: Option<String> },
    /// Starting it ended as `run` says: running, or failed (`stopped`: as
    /// asked).
    Started { run: Box<SandboxRun>, stopped: bool },
    /// Its terminals are `panes`.
    Panes { panes: Vec<String> },
    /// One more shell in it, `pane`.
    Shell { pane: String },
    /// Stopping it failed as `why` says.
    StopFailed { why: String },
    /// It stopped as `what` asked.
    Stopped { what: StopFor },
    /// Asked from machine `name` to do `what`.
    AskedFrom { what: StopFor, name: String },
    /// It goes with its worktrees: answers the run taken off.
    Take,
    /// The pages it shows are `pages`, as the project file says now.
    Pages {
        pages: Vec<crate::feature::sandbox_pages::Page>,
    },
}
