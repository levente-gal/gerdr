//! What the sandbox changes in a feature's record, made by the flow daemon
//! (`flow::Act::Sandbox`): the desktop starts and stops it and says what
//! came of it; the daemon keeps it.

use serde_json::{Value, json};

use crate::feature::{self, sandbox_run::SandboxRun};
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

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn sandbox_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: SandboxChange,
    ) -> T {
        self.flow_act(
            project,
            slug,
            crate::flow::Act::Sandbox {
                change: Box::new(change),
            },
        )
    }
}

impl crate::flow::engine::Engine {
    /// Make the sandbox's `change` to feature `slug`, and save it: its answer.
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
