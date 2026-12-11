//! What a gerdr with a window adds to `work`.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    pub(crate) fn work_of(&self, id: &str) -> Option<&Work> {
        self.machines.work_of(id)
    }

    pub(crate) fn machine_name(&self, id: &str) -> String {
        self.machines.machine_name(id)
    }

    pub(crate) fn is_machine_view(&self, pane: &str) -> bool {
        self.machines.is_machine_view(pane)
    }

    /// Where the threads of links say things; set up the first time.
    pub(crate) fn work_sender(&mut self) -> Option<WorkTx> {
        if self.machines.jobs.work_tx.is_none() {
            let (tx, rx) = channel::channel::<(String, WorkEvent)>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((id, event)) = event {
                    state.work_event(&id, event);
                }
            });
            match inserted {
                Ok(_) => self.machines.jobs.work_tx = Some(tx),
                Err(err) => {
                    tracing::warn!("machines: {err}");
                    return None;
                }
            }
        }
        self.machines.jobs.work_tx.clone()
    }

    /// Machine `name`'s link is up: what this desktop looks at there can
    /// start. The flow's work there is the flow daemon's, on its own link.
    pub(crate) fn start_work(&mut self, name: &str, target: String, info: LinkInfo) {
        if self.work_sender().is_none() {
            return self.show_error(format!("gerdr can't run work on {name}"));
        }
        match self.machines.start_work(name, target, info) {
            Ok(id) => {
                self.clean_left_there(&id);
                self.look_for_sandbox_leftovers_there(&id);
            }
            Err(err) => {
                tracing::warn!("machine {name}: starting its work: {err}");
                self.show_error(format!("gerdr can't run work on {name}: {err}"));
            }
        }
    }

    /// What this desktop knows of the panes, for the flow it runs
    /// (`flow::engine::PaneFacts`).
    pub(crate) fn pane_facts(&self) -> crate::flow::engine::PaneFacts {
        crate::flow::engine::PaneFacts {
            shown: self.project.clone(),
            agents: (self.session.agents.iter())
                .map(|a| (a.pane_id.clone(), a.agent_status))
                .collect(),
            here: (self.workspaces.iter())
                .flat_map(|ws| &ws.tabs)
                .flat_map(|t| t.herdr_panes())
                .map(|p| p.pane_id.clone())
                .collect(),
            // Other machines' panes are the flow daemon's to list (`Mirror::machine_panes`).
            machines: HashMap::new(),
            lines_watched: self.chat_jobs.lines_watched.iter().cloned().collect(),
            watching: self.features_shown(),
            code_wanted: self.code_wanted(),
            chats: self.web_chats(),
        }
    }

    /// Whether herdr pane `pane` is still there. On another machine, unless
    /// told otherwise by a list of its panes: what can't be reached isn't gone.
    pub(crate) fn pane_there(&self, pane: &str) -> bool {
        if let Some((_, alive)) = self.seen_pane_state(pane) {
            return alive;
        }
        let Some((id, bare)) = split_pane(pane) else {
            return self.herdr_pane_place(pane).is_some();
        };
        (self.machines.work_of(id).and_then(|w| w.panes.as_ref()))
            .is_none_or(|p| p.contains_key(bare))
    }

    /// Whether the machine of `pane` can't say how it stands now: nothing
    /// that depends on it is decided meanwhile.
    pub(crate) fn pane_out_of_reach(&self, pane: &str) -> bool {
        if let Some(out) = self.seen_out_of_reach(pane) {
            return out;
        }
        split_pane(pane).is_some_and(|(id, _)| {
            (self.machines.work_of(id).and_then(|w| w.panes.as_ref())).is_none()
        })
    }

    /// The socket to ask about `pane` on, and what it is called there.
    pub(crate) fn pane_socket(&self, pane: &str) -> Option<(PathBuf, String)> {
        match split_pane(pane) {
            None => {
                let socket = self.session.herdr.as_ref()?.socket().to_path_buf();
                Some((socket, pane.to_owned()))
            }
            Some((id, bare)) => {
                // In its writer's own session: no socket to that one comes here.
                if (self.view.features.seen.get(pane)).is_some_and(|seen| seen.session.is_some()) {
                    return None;
                }
                let work = self.machines.work_of(id)?;
                Some((work.info.socket.clone(), bare.to_owned()))
            }
        }
    }

    /// This machine's folders and the ones of machine `id`, for `feature`
    /// and the shown project.
    pub(crate) fn machine_paths(&self, id: &str, feature: Option<&Feature>) -> Option<Paths> {
        let (machines, projects) = (&self.machines, &self.projects);
        machines.paths(projects, id, feature, self.project.as_deref())
    }

    /// The feature whose stage agent or check runs in `pane`.
    fn owner_of_pane(&self, pane: &str) -> Option<&Feature> {
        let viewed = self.view.features.viewed.values().flatten();
        (self.view.features.all.values().flatten().chain(viewed))
            .find(|f| crate::feature::view::panes_of(f).contains(&pane))
    }

    /// Show `pane` on another machine: its view's tab, or a new one attached
    /// to it, taking it from any other view. Whether it is shown; if not, the
    /// user was told why.
    pub(crate) fn show_machine_pane(&mut self, pane: &str) -> bool {
        let Some((id, bare)) = split_pane(pane) else {
            return false;
        };
        let name = self.machines.machine_name(id);
        if let Some(view) = self.machines.views.get(pane).cloned() {
            let open = self.herdr_pane_place(&view).is_some();
            if open && self.pane_bar_content(&view).status.runs() {
                return self.show_herdr_pane(&view);
            }
            // Its connection dropped, or another took the terminal: a new
            // view takes the old one's place.
            self.machines.views.remove(pane);
            if open && self.machines.work_of(id).is_some() {
                self.close_herdr_pane(&view);
            }
        }
        let command = match self.seen_pane_line(pane) {
            Some(Ok(line)) => line,
            Some(Err(why)) => {
                self.show_warning(why);
                return false;
            }
            None => {
                let Some(work) = self.machines.work_of(id) else {
                    self.show_warning(format!(
                        "{name} can't be reached: what runs there keeps running"
                    ));
                    return false;
                };
                let Some(panes) = &work.panes else {
                    self.show_warning(format!(
                        "{name} isn't answering yet: what runs there keeps running"
                    ));
                    return false;
                };
                let Some(listed) = panes.get(bare) else {
                    self.show_warning(format!("That terminal is gone from {name}"));
                    return false;
                };
                work.attach_line(&listed.terminal, &name)
            }
        };
        let owner = self
            .owner_of_pane(pane)
            .map(|f| (f.project.clone(), f.slug.clone(), f.dir.clone()));
        let opened = match owner {
            Some((project, slug, dir)) => {
                self.open_feature_tab(&project, &slug, &dir, Some(command))
            }
            None => {
                let w = self.active_workspace;
                let dir = self.workspaces.get(w).map(|ws| ws.dir.clone());
                dir.and_then(|dir| self.new_tab_pane(w, &dir, Some(command)))
            }
        };
        let Some(view) = opened else {
            tracing::warn!("no tab to show pane {pane}");
            self.show_error(format!("Couldn't open a tab to show what runs on {name}"));
            return false;
        };
        self.machines.views.insert(pane.to_owned(), view);
        true
    }

    /// What this desktop's threads on machine `id` came to.
    fn work_event(&mut self, id: &str, event: WorkEvent) {
        match event {
            WorkEvent::Panes(panes) => {
                if let Some(work) = self.machines.work_of_mut(id) {
                    work.listed(panes, Instant::now());
                }
            }
            WorkEvent::Looked { load, sandboxes } => {
                if let Some(work) = self.machines.work_of_mut(id) {
                    work.load = load;
                }
                self.machines.machine_seen(id);
                self.machines.sandboxes_looked(id, sandboxes);
            }
            // Asked of the flow daemon's own link: none comes on this one.
            other => tracing::debug!("machine {id}: {other:?} is the flow daemon's"),
        }
    }

    /// Stop `stage`'s agent on another machine of feature `slug`, asking
    /// first while it works: Show agent's tab only ends the view of it.
    pub(crate) fn ask_stop_on_machine(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(run) = self.feature(project, slug).and_then(|f| f.runs.get(&stage)) else {
            return;
        };
        let Some(id) = run.machine.clone().filter(|_| run.pane.is_some()) else {
            return self.show_warning(format!("{} has no agent on another machine", stage.label()));
        };
        if !self.view.run_at_work(project, run) {
            return self.stop_on_machine(project, slug, stage);
        }
        let name = self.machines.machine_name(&id);
        self.ask(
            format!("Stop {}?", run.agent),
            format!("It is working on {name}: stopping it there ends what it is doing"),
            "Stop agent",
            Then::StopOnMachine(project.to_owned(), slug.to_owned(), stage),
        );
    }

    /// Stop `stage`'s agent on another machine. Out of reach, it runs on, and
    /// its run still knows it.
    pub(crate) fn stop_on_machine(&mut self, project: &str, slug: &str, stage: Stage) {
        let stop = crate::flow::Act::StopOnMachine { stage };
        self.flow_act::<()>(project, slug, stop);
    }

    /// Whether a fresh start of `stage`'s agent would end an agent at work,
    /// here or on another machine (nothing here shows that one, or could).
    /// Then it asks, and it starts if told to (`Then::FreshOnMachine`).
    pub(crate) fn asks_before_fresh(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
        let Some(run) = self.feature(project, slug).and_then(|f| f.runs.get(&stage)) else {
            return false;
        };
        let live = run.pane.as_deref().is_some_and(|p| self.pane_there(p));
        let Some((title, body)) = (self.view).fresh_ask(&self.projects, project, slug, stage, live)
        else {
            return false;
        };
        self.ask(
            title,
            body,
            "Start fresh",
            Then::FreshOnMachine(project.to_owned(), slug.to_owned(), stage),
        );
        true
    }

    /// Look after what this desktop shows of other machines: who reached
    /// this one, and the sandboxes there.
    pub(crate) fn machine_work_tick(&mut self) {
        let mut ui = ui!(self);
        self.machines.reach_tick(&mut ui);
        // Before anything that needs a link: losing the last closes what used it.
        self.sandbox_places_tick();
        self.sandbox_views_tick();
        self.sandbox_lan_tick();
        if self.machines.links.values().all(|link| link.work.is_none()) {
            return;
        }
        self.same_repos_tick();
    }

    /// Run `stage`'s next agent on the next machine that is up, then on whichever
    /// is least busy, then here again (Ctrl+Shift+W, the button on its agent
    /// card). One that runs goes on where it is.
    pub(crate) fn cycle_stage_machine(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if let Some(why) = self.view.next_place_refusal(&self.projects, feature, stage) {
            return self.show_warning(why);
        }
        let running = (feature.runs.get(&stage))
            .filter(|r| r.live())
            .map(|r| r.machine.clone().unwrap_or_else(|| HERE.to_owned()));
        let next = crate::flow::Act::NextPlace { stage };
        let Some(next) = self.flow_act::<Option<String>>(project, slug, next) else {
            return;
        };
        let name = self.machines.machine_name(&next);
        if running.is_some_and(|on| on != next) {
            let place = match next.as_str() {
                HERE => "here".to_owned(),
                LEAST_BUSY => "on the least busy".to_owned(),
                _ => format!("on {name}"),
            };
            self.show_warning(format!(
                "The agent already open stays where it is: the next one runs {place}"
            ));
        }
    }
}
