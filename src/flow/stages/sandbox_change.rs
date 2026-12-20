//! The stage flow of `features::stages::sandbox_change`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::sandbox_change::*;
use serde_json::{Value, json};
use crate::feature::{self, sandbox_run::SandboxRun};
use crate::features::stages::gerdr_sandbox::StopFor;

impl crate::flow::engine::Engine {
    /// Make the sandbox's `change` to feature `slug`, and save it: its answer.
    // Called from outside flow: machines::remote_sandbox.
    pub(crate) fn change_sandbox(
        &mut self,
        project: &str,
        slug: &str,
        change: SandboxChange,
    ) -> Value {
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let out = match change {
            SandboxChange::Picked { picks } => {
                for (repo, words, on) in picks {
                    f.sandbox_picks.entry(repo).or_default().insert(words, on);
                }
                json!(true)
            }
            SandboxChange::Starting { machine } => {
                // Its panes go with the run they belonged to: none outlive a stop.
                f.sandbox = Some(SandboxRun {
                    machine,
                    started: now,
                    ..SandboxRun::default()
                });
                // Started for real only once it runs: a failure says so after.
                f.log(now, "Sandbox starting");
                json!(true)
            }
            SandboxChange::Started { run, stopped } => {
                match &run.failed {
                    Some(why) if !stopped => f.log(now, format!("Sandbox failed to start: {why}")),
                    Some(_) => {}
                    None => f.log(now, "Sandbox started"),
                }
                f.sandbox = Some(*run);
                json!(true)
            }
            SandboxChange::Panes { panes } => {
                if let Some(run) = f.sandbox.as_mut() {
                    run.panes = panes;
                }
                json!(true)
            }
            SandboxChange::Shell { pane } => {
                if let Some(run) = f.sandbox.as_mut() {
                    run.panes.push(pane);
                }
                json!(true)
            }
            SandboxChange::StopFailed { why } => {
                // On its page too, as the one who asked may be on another machine.
                f.log(now, format!("Sandbox couldn't stop: {why}"));
                json!(true)
            }
            SandboxChange::Stopped { what } => {
                f.sandbox_stopped(what);
                json!(true)
            }
            SandboxChange::AskedFrom { what, name } => {
                let what = match what {
                    StopFor::Stop => "Sandbox stopped",
                    StopFor::Remove => "Sandbox removed",
                    StopFor::Restart => "Sandbox restarted",
                    StopFor::Reset => "Sandbox data reset",
                };
                f.log(now, format!("{what} from {name}"));
                json!(true)
            }
            SandboxChange::Take => {
                let Some(run) = f.sandbox.take() else {
                    return Value::Null;
                };
                json!(run)
            }
            SandboxChange::Pages { pages } => {
                match f.sandbox.as_mut() {
                    Some(run) if run.pages != pages => run.pages = pages,
                    _ => return Value::Null,
                }
                Value::Null
            }
        };
        self.save_feature(project, slug);
        out
    }
}
