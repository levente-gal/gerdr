//! What a window does with the run commands the flow daemon runs (ADR
//! 0025): it starts, stops and shows them by asking the daemon, as a
//! browser does, so both see and control the same ones. Each runs in its
//! pane, in the project's own workspaces (ADR 0029).

use std::{path::Path, time::Instant};

use calloop::timer::{TimeoutAction, Timer};

use super::{Ask, CommandState, POLL, PROJECT_STOP_WAIT, RunNow};
use crate::{Gerdr, ui::confirm::ProjectAct};

impl Gerdr {
    /// How the shown project's run commands stand, asked of the daemon and
    /// kept for the run prompt; none when it lists none.
    pub(crate) fn runs_look(&mut self) {
        let id = (self.project.clone())
            .filter(|id| (self.projects.project(id)).is_some_and(|p| !p.workflow.run.is_empty()));
        self.life.runs = id.and_then(|id| Some((id.clone(), self.flow_ask_told(crate::flow::ask::RunStanding { project: id.to_owned() })?)));
    }

    /// Ask the daemon `ask` of project `project`'s run commands: whether it
    /// took it; the user is told why not. What a window asked it to start
    /// or stop is told once done (`runs_came`).
    pub(crate) fn runs_do(&mut self, project: &str, ask: Ask) -> bool {
        let work = !matches!(ask, Ask::Closing { .. });
        let asked = crate::flow::ask::RunCommands {
            project: project.to_owned(),
            ask,
        };
        let took = self.flow_ask_told(asked).is_some();
        if took && work {
            self.life.runs_asked.insert(project.to_owned());
        }
        took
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
        let all = self.flow_ask_told(crate::flow::ask::RunStanding { project: project.to_owned() })?.commands;
        let booked = (all.iter().find(|c| c.pane.as_deref() == Some(pane))).map(|c| c.id.clone());
        let id = booked.or(recorded)?;
        let runs = (all.iter()).any(|c| c.id == id && c.pane.as_deref() == Some(pane) && c.up());
        Some((project, id, runs))
    }

    /// The command that runs, or ran last, in herdr pane `pane`, as the
    /// daemon last told: asked every frame, so of what it told.
    pub(crate) fn run_command_of(&self, pane: &str) -> Option<String> {
        let (of, standing) = self.life.runs.as_ref()?;
        (self.project.as_deref() == Some(of.as_str())).then_some(())?;
        let command = (standing.commands.iter()).find(|c| c.pane.as_deref() == Some(pane))?;
        Some(command.command.clone())
    }

    /// The herdr panes of the shown project's commands: they come back from
    /// a reboot as they are, for the daemon to start them in.
    pub(crate) fn run_panes(&mut self) -> Vec<String> {
        let Some(project) = self.runs_project() else {
            return Vec::new();
        };
        let all = self.flow_ask_told(crate::flow::ask::RunStanding { project: project.to_owned() }).map(|s| s.commands);
        (all.into_iter().flatten()).filter_map(|c| c.pane).collect()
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
        match restart {
            true => _ = self.run_restart_as(&project, vec![id], None),
            false => _ = self.runs_do(&project, Ask::Stop { only: Some(id) }),
        }
        true
    }

    /// Herdr pane `pane` closes: if a command's, what ran in it stopped
    /// on purpose (no ended notice), and the command has no pane now.
    pub(crate) fn run_console_closing(&mut self, pane: &str) {
        if let Some(project) = self.runs_project() {
            let pane = pane.to_owned();
            self.runs_do(&project, Ask::Closing { pane });
        }
    }

    /// Herdr pane `from` moved to another workspace as `to`: a command
    /// whose pane it is goes with it.
    pub(crate) fn run_pane_moved(&mut self, from: &str, to: &str) {
        if from != to
            && let Some(project) = self.runs_project()
        {
            let (from, to) = (from.to_owned(), to.to_owned());
            self.runs_do(&project, Ask::Moved { from, to });
        }
    }

    /// Of the run prompt: command `id` of project `project` started, or,
    /// running, its console shown.
    pub(crate) fn run_command_picked(&mut self, project: &str, id: &str) {
        let standing = (self.life.runs.as_ref())
            .filter(|(of, _)| of == project)
            .and_then(|(_, s)| s.commands.iter().find(|c| c.id == id).cloned());
        let Some(command) = standing else {
            return self.show_warning("That command is gone: look again".into());
        };
        if command.state == RunNow::Elsewhere {
            return self.show_notice(
                "It runs in a terminal gerdr didn't start: gerdr can't show or stop it".into(),
            );
        }
        if !command.up() {
            return self.run_start(project, Some(id.to_owned()));
        }
        let pane = command.pane.as_deref().unwrap_or_default();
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
        self.run_start_as(project, only, None);
    }

    /// `run_start`, `yes` as in `enter_project_as`.
    pub(crate) fn run_start_as(&mut self, project: &str, only: Option<String>, yes: Option<&str>) {
        let Some(held) = self.projects.project(project) else {
            return;
        };
        let run = crate::projects::press::Run::Start;
        let press = crate::projects::press::runs(&self.project_sees(held), run, yes);
        let Some(ProjectAct::Start(only)) = self.carry_press(project, press, ProjectAct::Start(only))
        else {
            return;
        };
        self.runs_do(project, Ask::Start { only, hook: false });
    }

    /// Ask the daemon to restart project `project`'s run commands `only`;
    /// commands not trusted yet ask first. `yes` as in `enter_project_as`.
    /// Whether it was asked now.
    pub(crate) fn run_restart_as(
        &mut self,
        project: &str,
        only: Vec<String>,
        yes: Option<&str>,
    ) -> bool {
        let Some(held) = self.projects.project(project) else {
            return false;
        };
        let run = crate::projects::press::Run::Restart;
        let press = crate::projects::press::runs(&self.project_sees(held), run, yes);
        let act = ProjectAct::Restart(only);
        let Some(ProjectAct::Restart(only)) = self.carry_press(project, press, act) else {
            return false;
        };
        self.runs_do(project, Ask::Restarts { only });
        true
    }

    /// Ask the daemon to stop project `project`'s run commands, and once
    /// they ended, or `PROJECT_STOP_WAIT` went by, do `then`.
    pub(crate) fn after_runs_stop(
        &mut self,
        project: &str,
        then: impl FnOnce(&mut Gerdr) + 'static,
    ) {
        if !self.runs_do(project, Ask::Stop { only: None }) {
            return;
        }
        let deadline = Instant::now() + PROJECT_STOP_WAIT;
        let of = project.to_owned();
        let project = project.to_owned();
        let mut then = Some(then);
        let timer = Timer::from_duration(POLL);
        let inserted = self.loop_handle.insert_source(timer, move |_, _, gerdr| {
            let standing = gerdr.flow_ask_told(crate::flow::ask::RunStanding { project: project.to_owned() });
            let up = (standing.as_ref())
                .is_some_and(|s| s.doing.is_some() || s.commands.iter().any(CommandState::up));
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
