//! What a window does with the run commands the flow daemon runs (ADR
//! 0025): it starts, stops and shows them by asking the daemon, as a
//! browser does, so both see and control the same ones. Each runs in its
//! pane, in the project's own workspaces (ADR 0029).

use std::{path::Path, time::Instant};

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

    /// Whether workspace `w` is the "Run" workspace the daemon's consoles
    /// were in before ADR 0029.
    pub(crate) fn runs_workspace(&self, w: usize) -> bool {
        (self.workspaces.get(w)).is_some_and(|ws| ws.record.starts_with("run:"))
    }

    /// The shown project's id, if it lists run commands.
    fn runs_project(&self) -> Option<String> {
        let id = self.project.clone()?;
        let project = self.projects.project(&id)?;
        (!project.workflow.run.is_empty()).then_some(id)
    }

    /// The command whose pane is herdr pane `pane`: the project, the
    /// command's id and whether it runs. The pane it ran in last, else the
    /// one the shared file gives it.
    pub(crate) fn run_of_pane(&mut self, pane: &str) -> Option<(String, String, bool)> {
        let project = self.runs_project()?;
        let recorded = self.projects.project(&project).and_then(|p| {
            (p.workspaces.iter()).find_map(|ws| {
                let record = ws.panes.iter().find(|r| r.pane_id == pane)?;
                super::bound_id(p, ws, record)
            })
        });
        let standing = self.flow_runs(&project, Ask::Standing)?;
        let all = standing["commands"].as_array()?;
        let booked = (all.iter().find(|c| c["pane"] == pane))
            .and_then(|c| c["id"].as_str())
            .map(str::to_owned);
        let id = booked.or(recorded)?;
        let runs = (all.iter()).any(|c| c["id"] == id.as_str() && c["pane"] == pane && up(c));
        Some((project, id, runs))
    }

    /// The command that runs, or ran last, in herdr pane `pane`, as the
    /// daemon last told: asked every frame, so of what it told.
    pub(crate) fn run_command_of(&self, pane: &str) -> Option<String> {
        let (of, standing) = self.life.runs.as_ref()?;
        (self.project.as_deref() == Some(of.as_str())).then_some(())?;
        let all = standing["commands"].as_array()?;
        let command = all.iter().find(|c| c["pane"] == pane)?;
        command["command"].as_str().map(str::to_owned)
    }

    /// The herdr panes of the shown project's commands: they come back from
    /// a reboot as they are, for the daemon to start them in.
    pub(crate) fn run_panes(&mut self) -> Vec<String> {
        let Some(project) = self.runs_project() else {
            return Vec::new();
        };
        let standing = self.flow_runs(&project, Ask::Standing);
        let all = standing.as_ref().and_then(|s| s["commands"].as_array());
        (all.into_iter().flatten())
            .filter_map(|c| c["pane"].as_str().map(str::to_owned))
            .collect()
    }

    /// Prefix S or A, or a pane bar's Stop or Restart, on a command's pane:
    /// the daemon stops or restarts its command. Whether the pane was one.
    /// A Stop while the command doesn't run there stops what does.
    pub(crate) fn run_console_key(&mut self, pane: &str, restart: bool) -> bool {
        let Some((project, id, runs)) = self.run_of_pane(pane) else {
            return false;
        };
        if !restart && !runs {
            return false;
        }
        let ask = match restart {
            true => Ask::Restart { only: id },
            false => Ask::Stop { only: Some(id) },
        };
        self.flow_runs(&project, ask);
        true
    }

    /// Herdr pane `pane` closes: if a command's, what ran in it stopped
    /// on purpose (no ended notice), and the command has no pane now.
    pub(crate) fn run_console_closing(&mut self, pane: &str) {
        if let Some(project) = self.runs_project() {
            let pane = pane.to_owned();
            self.flow_runs(&project, Ask::Closing { pane });
        }
    }

    /// Herdr pane `from` moved to another workspace as `to`: a command
    /// whose pane it is goes with it.
    pub(crate) fn run_pane_moved(&mut self, from: &str, to: &str) {
        if from != to
            && let Some(project) = self.runs_project()
        {
            let (from, to) = (from.to_owned(), to.to_owned());
            self.flow_runs(&project, Ask::Moved { from, to });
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
            None => self.show_notice("Its pane isn't shown yet".into()),
        }
    }

    /// Ask the daemon to start project `project`'s run commands once what
    /// is being opened now is laid out: their panes are made first.
    pub(crate) fn runs_start_soon(&mut self, project: &str) {
        if self.life.runs_soon.replace(project.to_owned()).is_some() {
            return;
        }
        self.loop_handle.insert_idle(|gerdr| {
            if let Some(project) = gerdr.life.runs_soon.take() {
                gerdr.run_start(&project, None);
            }
        });
    }

    /// Whether `command`, of a shared file's tab on `dir`, is one of the
    /// shown project's run commands there: the daemon runs it in its pane.
    pub(crate) fn is_run_command_in(&self, dir: &Path, command: &str) -> bool {
        let Some(project) = (self.project.as_deref()).and_then(|id| self.projects.project(id))
        else {
            return false;
        };
        if project.workflow.run.is_empty() {
            return false;
        }
        let dir = crate::sys::fs::canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
        (super::mains(project).iter()).any(|(main, run)| *main == dir && run == command.trim())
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
