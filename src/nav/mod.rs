//! Going back and forward through the tabs shown (see `nav_history`),
//! across workspaces and projects. A tab of a project left is parked by
//! its workspace's record id and its herdr tab (else its place among the
//! tabs without one); going back to it shows its project, the way the
//! last-project key does (asking first when that asks), and then the tab,
//! once the project's tabs are back. The history, parked, is kept in the
//! store every `RECORDS_INTERVAL` and when gerdr quits, and taken back as
//! gerdr starts. A project shown (gerdr starting, a switch) comes back on
//! the latest of its tabs in the history, the one it was left on.

#[cfg(feature = "desktop")]
mod desktop;
pub(crate) mod frecency;
pub(crate) mod history;
#[cfg(feature = "desktop")]
pub(crate) mod sidebar;
#[cfg(feature = "desktop")]
pub(crate) mod switcher;
#[cfg(feature = "desktop")]
pub(crate) mod tab_strip;

use std::time::{Duration, Instant};

use crate::nav::history::{NavHistory, Visit};

/// How long a tab of another project gone to is waited for once that
/// project shows: its tabs come back from herdr a moment after. Past it,
/// the project's own tab shown counts as the visit.
const PENDING_WAIT: Duration = Duration::from_secs(8);

/// A tab to show once its project's tabs are back: a step back
/// (`step` true) or forward to it, or (`None`) the tab the project shown
/// was left on.
#[derive(Debug)]
pub struct PendingVisit {
    to: Visit,
    step: Option<bool>,
    since: Instant,
}
