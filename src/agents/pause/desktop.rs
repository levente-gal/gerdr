//! What a gerdr with a window adds to `pause`.

use super::*;
use crate::{
    Gerdr,
    chrome::Dot,
    projects::lock,
    ui::{menu::MenuAction, tasks::Task},
};
use std::sync::atomic::Ordering;

impl Gerdr {
    /// The agents paused that are still there.
    fn paused_live(&self) -> impl Iterator<Item = &Paused> {
        self.projects.paused_agents.iter().filter(|p| p.live())
    }

    /// Whether some agents are paused.
    pub(crate) fn agents_paused(&self) -> bool {
        self.paused_live().next().is_some()
    }

    /// Whether the agent in herdr pane `pane` of the shown project is paused.
    pub(crate) fn pane_paused(&self, pane: &str) -> bool {
        let project = self.project.as_deref();
        (self.paused_live()).any(|p| Some(p.project.as_str()) == project && p.pane == pane)
    }

    /// herdr's list of the shown project's agents, but a paused one's status
    /// unknown: herdr's is from before it stopped, and would show it at work.
    /// One whose hook waits on its chat's answer is blocked: its screen
    /// shows no prompt for herdr to see (`chat::live`).
    pub(crate) fn mark_agent_statuses(&mut self) {
        let project = self.project.clone();
        let paused: Vec<String> = (self.paused_live())
            .filter(|p| Some(&p.project) == project.as_ref())
            .map(|p| p.pane.clone())
            .collect();
        let asks = &self.chats.live.asks;
        let menus: Vec<String> = (self.session.agents.iter())
            .filter(|a| {
                crate::chat::view::chat_of(&self.workspaces, &a.pane_id)
                    .is_some_and(|c| c.screen_wait)
            })
            .map(|a| a.pane_id.clone())
            .collect();
        for agent in &mut self.session.agents {
            let idle = matches!(
                agent.agent_status,
                herdr::AgentStatus::Idle | herdr::AgentStatus::Done
            );
            if paused.contains(&agent.pane_id) {
                agent.agent_status = herdr::AgentStatus::Unknown;
            } else if asks.waits(&agent.pane_id) || (idle && menus.contains(&agent.pane_id)) {
                agent.agent_status = herdr::AgentStatus::Blocked;
            }
        }
    }

    /// Pause every agent of every project, or let them go on while some are
    /// paused.
    pub(crate) fn toggle_agents_paused(&mut self) {
        if PAUSING.load(Ordering::Relaxed) {
            return self.show_notice("Pausing the agents; try again in a moment".into());
        }
        if self.agents_paused() {
            self.resume_agents();
        } else {
            self.pause_agents();
        }
    }

    /// Pause the agents of every project no other gerdr shows, off the
    /// event loop: herdr is asked for each. Those on other machines go on.
    fn pause_agents(&mut self) {
        let Some(done) = self.pause_channel() else {
            return;
        };
        let lock_dir = lock::dir();
        let shown = self.project.as_deref();
        // The lock test counts this gerdr's own lock: the shown project is ours.
        let sessions: Vec<(String, String)> = (self.projects.projects.iter())
            .filter(|p| {
                shown == Some(p.id.as_str())
                    || !(lock_dir.as_ref()).is_some_and(|dir| lock::is_open_elsewhere(dir, &p.id))
            })
            .map(|p| (p.id.clone(), p.session.clone()))
            .collect();
        let shown = self.project.clone().unwrap_or_default();
        let skip: Vec<(String, String)> = (self.machines.views.values())
            .map(|pane| (shown.clone(), pane.clone()))
            .collect();
        PAUSING.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let found = pause_all(sessions, &skip);
            // The loop is gone only as gerdr quits.
            let _ = done.send(found);
        });
    }

    /// The channel a pass sends what it paused on, made once.
    fn pause_channel(&mut self) -> Option<channel::Sender<Found>> {
        if let Some(tx) = DONE.with(|done| done.borrow().clone()) {
            return Some(tx);
        }
        let (tx, rx) = channel::channel::<Found>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(found) = event {
                state.agents_paused_now(found);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("pausing the agents: {err}");
            self.show_error(format!("Couldn't pause the agents: {err}"));
            return None;
        }
        DONE.with(|done| *done.borrow_mut() = Some(tx.clone()));
        Some(tx)
    }

    /// A pass paused `found`'s agents: kept, and said.
    fn agents_paused_now(&mut self, found: Found) {
        PAUSING.store(false, Ordering::Relaxed);
        let n = found.paused.len();
        self.projects.paused_agents.retain(Paused::live);
        self.projects.paused_agents.extend(found.paused);
        self.projects.save();
        self.mark_agent_statuses();
        if !found.unread.is_empty() {
            let names: Vec<String> = (found.unread.iter())
                .map(|id| {
                    self.projects
                        .project(id)
                        .map_or_else(|| id.clone(), |p| p.name.clone())
                })
                .collect();
            self.show_warning(format!(
                "Couldn't read the agents of {}: they go on",
                names.join(", ")
            ));
        }
        if n == 0 {
            return self.show_notice("No agent runs to pause".into());
        }
        let text = match n {
            1 => "Paused 1 agent".to_owned(),
            n => format!("Paused {n} agents"),
        };
        let button = ("Resume".to_owned(), MenuAction::ToggleAgentsPaused);
        self.toast_with(text, Level::Success, Some(button));
    }

    /// Let every paused agent go on.
    fn resume_agents(&mut self) {
        let paused = std::mem::take(&mut self.projects.paused_agents);
        self.projects.save();
        let n = paused.iter().filter(|p| thaw(&p.procs) > 0).count();
        match n {
            0 => self.show_notice("The paused agents ended meanwhile".into()),
            1 => self.show_success("Resumed 1 agent".into()),
            n => self.show_success(format!("Resumed {n} agents")),
        }
    }

    /// The footer's chip while agents are paused, with a Resume button.
    pub(crate) fn paused_task(&self) -> Option<Task> {
        let n = self.paused_live().count();
        (n > 0).then(|| Task {
            title: "Agents paused".to_owned(),
            chip: match n {
                1 => "1 agent paused".to_owned(),
                n => format!("{n} agents paused"),
            },
            detail: "Stopped where they were until resumed".to_owned(),
            dot: Dot::Blocked,
            actions: vec![("Resume", MenuAction::ToggleAgentsPaused)],
        })
    }
}
