//! What a window does with the run commands the flow daemon runs (ADR
//! 0025): it starts, stops and shows them by asking the daemon, as a
//! browser does, so both see and control the same ones.

use std::time::Instant;

use calloop::timer::{TimeoutAction, Timer};
use serde_json::Value;

use super::{Ask, POLL, PROJECT_STOP_WAIT};
use crate::Gerdr;

/// Whether a command, as `runs_standing` tells it, runs or is starting.
pub(crate) fn up(command: &Value) -> bool {
    command["state"] == "running" || command["state"] == "starting"
}

impl Gerdr {
    /// How the shown project's run commands stand, asked of the daemon and
    /// kept for the run prompt; none when it lists none.
    pub(crate) fn runs_look(&mut self) {
        let id = (self.project.clone())
            .filter(|id| (self.projects.project(id)).is_some_and(|p| !p.workflow.run.is_empty()));
        self.life.runs = id.and_then(|id| Some((id.clone(), self.flow_runs(&id, Ask::Standing)?)));
    }

    /// Whether workspace `w` is the one the daemon's consoles are in.
    pub(crate) fn runs_workspace(&self, w: usize) -> bool {
        (self.workspaces.get(w)).is_some_and(|ws| ws.record.starts_with("run:"))
    }

    /// The command whose console is herdr pane `pane`, of the shown
    /// project's Run workspace: the project and the command's id.
    fn run_of_pane(&mut self, pane: &str) -> Option<(String, String)> {
        if !self.runs_workspace(self.active_workspace) {
            return None;
        }
        let project = self.project.clone()?;
        let standing = self.flow_runs(&project, Ask::Standing)?;
        let all = standing["commands"].as_array()?;
        let id = all.iter().find(|c| c["pane"] == pane)?["id"].as_str()?;
        Some((project, id.to_owned()))
    }

    /// Prefix S or A on a console of the Run workspace: the daemon stops or
    /// restarts its command. Whether the pane was one.
    pub(crate) fn run_console_key(&mut self, pane: &str, restart: bool) -> bool {
        let Some((project, id)) = self.run_of_pane(pane) else {
            return false;
        };
        let ask = match restart {
            true => Ask::Restart { only: id },
            false => Ask::Stop { only: Some(id) },
        };
        self.flow_runs(&project, ask);
        true
    }

    /// Herdr pane `pane` closes: one of the Run workspace's consoles, what
    /// ran in it stopped on purpose (no ended notice).
    pub(crate) fn run_console_closing(&mut self, pane: &str) {
        let console = (self.workspaces.iter())
            .filter(|ws| ws.record.starts_with("run:"))
            .flat_map(|ws| &ws.tabs)
            .any(|tab| tab.herdr_panes().any(|p| p.pane_id == pane));
        if let Some(project) = self.project.clone().filter(|_| console) {
            let pane = pane.to_owned();
            self.flow_runs(&project, Ask::Closing { pane });
        }
    }

    /// Of the run prompt: command `id` of project `project` started, or,
    /// running, its console shown.
    pub(crate) fn run_command_picked(&mut self, project: &str, id: &str) {
        let standing = (self.life.runs.as_ref())
            .filter(|(of, _)| of == project)
            .and_then(|(_, v)| {
                v["commands"]
                    .as_array()?
                    .iter()
                    .find(|c| c["id"] == id)
                    .cloned()
            });
        let Some(command) = standing else {
            return self.show_warning("That command is gone: look again".into());
        };
        if command["state"] == "elsewhere" {
            return self.show_notice(
                "It runs in a terminal gerdr didn't start: gerdr can't show or stop it".into(),
            );
        }
        if !up(&command) {
            return self.run_start(project, Some(id.to_owned()));
        }
        let pane = command["pane"].as_str().unwrap_or_default();
        let found = (self.workspaces.iter().enumerate())
            .filter(|(w, _)| self.runs_workspace(*w))
            .find_map(|(w, ws)| {
                let t = (ws.tabs.iter())
                    .position(|tab| tab.herdr_panes().any(|p| p.pane_id == pane))?;
                Some((w, t))
            });
        match found {
            Some((w, t)) => {
                self.workspaces[w].active_tab = t;
                self.switch_workspace(w);
            }
            None => self.show_notice("Its console isn't shown yet".into()),
        }
    }

    /// Ask the daemon to start project `project`'s run command `only`, or
    /// all Start starts; commands not trusted yet ask first.
    pub(crate) fn run_start(&mut self, project: &str, only: Option<String>) {
        let Some(trusted) = (self.projects.project(project)).map(crate::projects::trust::trusted)
        else {
            return;
        };
        if !trusted {
            return self.ask_trust_runs(project, only);
        }
        self.flow_runs(project, Ask::Start { only, hook: false });
    }

    /// Ask the daemon to stop project `project`'s run commands, and once
    /// they ended, or `PROJECT_STOP_WAIT` went by, do `then`.
    pub(crate) fn after_runs_stop(
        &mut self,
        project: &str,
        then: impl FnOnce(&mut Gerdr) + 'static,
    ) {
        if self.flow_runs(project, Ask::Stop { only: None }).is_none() {
            return;
        }
        let deadline = Instant::now() + PROJECT_STOP_WAIT;
        let of = project.to_owned();
        let project = project.to_owned();
        let mut then = Some(then);
        let timer = Timer::from_duration(POLL);
        let inserted = self.loop_handle.insert_source(timer, move |_, _, gerdr| {
            let standing = gerdr.flow_runs(&project, Ask::Standing);
            let up = standing.as_ref().is_some_and(|s| {
                !s["doing"].is_null() || (s["commands"].as_array().into_iter().flatten()).any(up)
            });
            if up && Instant::now() < deadline {
                return TimeoutAction::ToDuration(POLL);
            }
            if let Some(then) = then.take() {
                then(gerdr);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            tracing::warn!("waiting for {of}'s run commands to stop: {err}");
        }
    }
}
