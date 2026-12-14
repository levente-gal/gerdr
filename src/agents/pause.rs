//! Pausing an agent: its pane's processes paused (`Signal::Pause`) and let
//! go (`Signal::Resume`), so it goes on where it was.
//!
//! The pane's shell stops first. A shell whose foreground job stops takes
//! the terminal back ("Stopped"), and the job would come back in the
//! background, cut off from its terminal. Stopped, the shell can't see
//! that, and the job is let go before it, so it never does. Each process
//! is kept with its start time: one that took its pid later is left alone.
//!
//! Only a pane's own tree is signalled, from its shell down, never a scan
//! of what else runs; `process::signal` refuses gerdr and init.

#[cfg(feature = "desktop")]
mod desktop;

use std::{cell::RefCell, sync::atomic::AtomicBool};

use calloop::channel;
use serde::{Deserialize, Serialize};

use crate::{
    panes::herdr::{self, Herdr},
    sys::process::{self, Pid, Process, Signal},
    ui::toast::Level,
};

/// An agent paused: its pane in its project's herdr session, and what was
/// stopped there. Kept in `state.json`, so a gerdr started again lets it go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paused {
    pub project: String,
    pub pane: String,
    pub procs: Vec<Process>,
}

impl Paused {
    /// Whether something stopped still runs: else there is nothing to let go.
    pub(crate) fn live(&self) -> bool {
        self.procs.iter().any(Process::runs)
    }
}

/// What a pass pausing the agents came to: those paused, and the projects
/// whose agents couldn't be read.
struct Found {
    paused: Vec<Paused>,
    unread: Vec<String>,
}

/// Whether a pass pausing the agents runs.
static PAUSING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Where a pass sends what it paused, to the event loop.
    static DONE: RefCell<Option<channel::Sender<Found>>> = const { RefCell::new(None) };
}

/// The agents of every project in `sessions` (id, herdr session), but the
/// panes in `skip` (project, pane: views of what runs on other machines),
/// paused.
fn pause_all(sessions: Vec<(String, String)>, skip: &[(String, String)]) -> Found {
    let mut found = Found {
        paused: Vec::new(),
        unread: Vec::new(),
    };
    for (project, session) in sessions {
        if !herdr::is_running(&session) {
            continue;
        }
        let mut herdr = Herdr::on_socket(herdr::socket_path(&session));
        let agents = match herdr.agent_list() {
            Ok(agents) => agents,
            Err(err) => {
                tracing::warn!("listing the agents of {project}: {err}");
                found.unread.push(project);
                continue;
            }
        };
        for agent in agents {
            let view = (skip.iter()).any(|(p, pane)| *p == project && *pane == agent.pane_id);
            if agent.agent.is_none() || view {
                continue;
            }
            let info = match herdr.process_info(&agent.pane_id) {
                Ok(info) => info,
                Err(err) => {
                    tracing::warn!("what runs in pane {} of {project}: {err}", agent.pane_id);
                    found.unread.push(project.clone());
                    continue;
                }
            };
            let roots: Vec<u32> = match info.shell_pid {
                Some(shell) => vec![shell],
                None => (info.foreground_processes.iter()).map(|p| p.pid).collect(),
            }
            .into_iter()
            .filter_map(|pid| u32::try_from(pid).ok())
            .collect();
            let procs = freeze(&roots);
            if !procs.is_empty() {
                found.paused.push(Paused {
                    project: project.clone(),
                    pane: agent.pane_id,
                    procs,
                });
            }
        }
    }
    found.unread.dedup();
    found
}

/// How many times the tree is walked again for children started while it
/// was being stopped.
const WALKS: usize = 4;

/// The children of `pid` that still run.
fn children(pid: u32) -> Vec<u32> {
    (process::children(Pid(pid)).into_iter())
        .map(|p| p.0)
        .collect()
}

/// `roots` and everything under them, parents before their children.
fn tree(roots: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut next = roots.to_vec();
    while !next.is_empty() {
        let mut deeper = Vec::new();
        for pid in next {
            if !out.contains(&pid) {
                out.push(pid);
                deeper.extend(children(pid));
            }
        }
        next = deeper;
    }
    out
}

/// Stop `roots` (a pane's shell, or what runs in it without one) and all
/// under them, parents first. What was stopped, to let go with `thaw`.
pub fn freeze(roots: &[u32]) -> Vec<Process> {
    // Not from gerdr or init down: all else would stop.
    let roots: Vec<u32> = (roots.iter().copied())
        .filter(|pid| *pid > 1 && *pid != std::process::id())
        .collect();
    let mut stopped: Vec<Process> = Vec::new();
    for _ in 0..WALKS {
        let fresh: Vec<u32> = (tree(&roots).into_iter())
            .filter(|pid| !stopped.iter().any(|p| p.pid == *pid))
            .collect();
        if fresh.is_empty() {
            break;
        }
        for pid in fresh {
            let p = Process::new(pid);
            if p.start != 0 && process::signal(Pid(pid), Signal::Pause).is_ok() {
                stopped.push(p);
            }
        }
    }
    stopped
}

/// Let `stopped` go on, children before their parents: the shell last.
/// One whose pid another process took since is left alone. How many were.
pub fn thaw(stopped: &[Process]) -> usize {
    (stopped.iter().rev())
        .filter(|p| p.runs() && process::signal(Pid(p.pid), Signal::Resume).is_ok())
        .count()
}

impl crate::flow::engine::Engine {
    /// A stage agent can't start while the agents are paused: say so, with
    /// a Resume button. Whether it can.
    pub(crate) fn starts_while_paused(&mut self) -> bool {
        if !self.projects.paused_agents.iter().any(|p| p.live()) {
            return true;
        }
        let button = (
            "Resume".to_owned(),
            crate::flow::button::Button::PauseAgents,
        );
        self.toast_with(
            "Agents are paused: resume them, then start it".into(),
            Level::Warning,
            Some(button),
        );
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// The state letter of `pid`: `T` stopped, `S` sleeping.
    fn state(pid: u32) -> Option<char> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?.1.trim_start().chars().next()
    }

    /// Wait for `pid` to come to state `want`.
    fn comes_to(pid: u32, want: char) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if state(pid) == Some(want) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[cfg(unix)]
    #[test]
    fn a_tree_stops_from_its_root_down_and_goes_on_again() {
        // Its own group and its own children only: nothing else is signalled.
        let mut sh = Command::new("sh")
            .args(["-c", "sleep 30 & sleep 30 & wait"])
            .process_group(0)
            .spawn()
            .expect("sh runs");
        let root = sh.id();
        let until = Instant::now() + Duration::from_secs(5);
        while tree(&[root]).len() < 3 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let stopped = freeze(&[root]);
        assert_eq!(stopped.len(), 3, "{stopped:?}");
        assert_eq!(stopped[0].pid, root, "the root stops first");
        assert!(stopped.iter().all(|p| comes_to(p.pid, 'T')));
        assert_eq!(thaw(&stopped), 3);
        assert!(stopped.iter().all(|p| comes_to(p.pid, 'S')));
        let _ = process::signal_group(Pid(sh.id()), Signal::Kill);
        let _ = sh.wait();
    }

    #[test]
    fn what_ended_is_neither_stopped_nor_let_go() {
        assert!(freeze(&[u32::MAX]).is_empty());
        let gone = Process {
            pid: std::process::id(),
            start: 1,
        };
        assert_eq!(thaw(&[gone]), 0);
        // Nothing under gerdr or init is walked.
        assert!(freeze(&[1]).is_empty());
    }
}
