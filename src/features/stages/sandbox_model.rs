//! What starting and stopping a sandbox decide apart from `Gerdr`: the
//! shell (`gerdr_sandbox`) saves, says and starts as the outcomes say.

use crate::feature::{Feature, sandbox_run::SandboxRun};

use super::gerdr_sandbox::StopFor;

/// Why a sandbox can't start now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartRefusal {
    /// It is being started or stopped.
    Busy,
    /// It runs already.
    Running,
    /// No command is set for it to run.
    NoCommands,
}

/// Why `feature`'s sandbox can't start, checked in that order; `None` when it
/// can. `stopping`: it is being started or stopped.
pub(crate) fn sandbox_start_refusal(
    feature: &Feature,
    stopping: bool,
    has_commands: bool,
) -> Option<StartRefusal> {
    if stopping {
        Some(StartRefusal::Busy)
    } else if feature.sandbox.as_ref().is_some_and(SandboxRun::alive) {
        Some(StartRefusal::Running)
    } else if !has_commands {
        Some(StartRefusal::NoCommands)
    } else {
        None
    }
}

impl Feature {
    /// Its sandbox stopped for `what`: what of it is kept is kept.
    pub(crate) fn sandbox_stopped(&mut self, what: StopFor) {
        if what.starts_again() && what.removes() {
            // It starts again where it was: only its data goes.
            let machine = self.sandbox.take().and_then(|run| run.machine);
            self.sandbox = Some(SandboxRun {
                machine,
                stopped: true,
                ..SandboxRun::default()
            });
        } else if what.removes() {
            self.sandbox = None;
        } else if let Some(run) = self.sandbox.as_mut() {
            run.stopped = true;
            run.panes.clear();
            run.holder = None;
            run.pasta = None;
        }
    }
}
