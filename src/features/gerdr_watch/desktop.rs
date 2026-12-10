//! What a gerdr with a window adds to `gerdr_watch`.

use super::*;

impl Gerdr {
    // ------------------------------------------------------ patch watch

    /// Start the patch watch, once: every `PANEL_EVERY` it probes the
    /// feature shown, and the watched ones not probed for as long as
    /// `watch_every` says.
    pub(in crate::features) fn watch_features(&mut self) {
        if self.desktop.watching {
            return;
        }
        let timer = Timer::from_duration(PANEL_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, state| {
            state.feature_watch_tick();
            TimeoutAction::ToDuration(PANEL_EVERY)
        });
        match inserted {
            Ok(_) => self.desktop.watching = true,
            Err(err) => tracing::warn!("watching the features' code: {err}"),
        }
    }

    /// Read the shown feature's agent tail now, then every
    /// `page::TAIL_EVERY` while a feature's tab shows; the timer stops
    /// once none does.
    pub(in crate::features) fn watch_feature_tail(&mut self) {
        self.feature_tail_tick();
        if self.desktop.tailing {
            return;
        }
        let every = feature::page::TAIL_EVERY;
        let inserted =
            self.loop_handle
                .insert_source(Timer::from_duration(every), move |_, _, state| {
                    if state.feature_tail_tick() {
                        TimeoutAction::ToDuration(every)
                    } else {
                        state.desktop.tailing = false;
                        TimeoutAction::Drop
                    }
                });
        match inserted {
            Ok(_) => self.desktop.tailing = true,
            Err(err) => tracing::warn!("reading the feature agent's pane: {err}"),
        }
    }

    /// The pane of the shown feature's current stage agent, while it is
    /// there.
    fn tail_pane(&self) -> Option<String> {
        let feature = self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.view.features)?;
        let stage = feature.current().filter(|s| needs(*s).is_some())?;
        let pane = feature.runs.get(&stage)?.pane.clone()?;
        self.pane_there(&pane).then_some(pane)
    }

    /// Read the shown feature's agent tail off the thread, unless a read
    /// runs; with no agent pane, the tail goes. Whether a feature's tab
    /// still shows.
    fn feature_tail_tick(&mut self) -> bool {
        if self.ui.overlays.feature_tab.panel.is_none() {
            self.desktop.tail = None;
            self.desktop.check_tails.clear();
            return false;
        }
        self.check_tails_tick();
        let Some(pane) = self.tail_pane() else {
            self.desktop.tail = None;
            return true;
        };
        let tail = self.desktop.tail.get_or_insert_with(AgentTail::default);
        if tail.pane != pane {
            *tail = AgentTail {
                pane: pane.clone(),
                ..AgentTail::default()
            };
        }
        if tail.reading {
            return true;
        }
        let Some((socket, bare)) = self.pane_socket(&pane) else {
            return true;
        };
        if let Some(tail) = self.desktop.tail.as_mut() {
            tail.reading = true;
        }
        self.feature_work(None, move |_| Done::Tail {
            lines: feature::page::read_tail(socket, &bare),
            pane,
        });
        true
    }

    /// Read off the thread the panes of the checks running on the page
    /// shown, each unless a read of it runs. A check that ended takes its
    /// tail along: its card has what it printed by then.
    fn check_tails_tick(&mut self) {
        let panes: Vec<(String, bool)> = (self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.view.features)
            .zip(self.ui.overlays.feature_tab.panel.as_ref()))
        .filter(|(feature, panel)| panel.page_stage(feature) == Stage::Verify && !panel.keys)
        .map(|(feature, _)| {
            (check_rows(feature, Stage::Verify).iter())
                .filter(|row| row.outcome.is_none() && checks_running(feature))
                .filter_map(|row| Some((row.pane.clone()?, row.began.is_some())))
                .filter(|(pane, _)| self.pane_there(pane))
                .collect()
        })
        .unwrap_or_default();
        (self.desktop.check_tails).retain(|pane, _| panes.iter().any(|(p, _)| p == pane));
        for (pane, began) in panes {
            let Some((socket, there)) = self.pane_socket(&pane) else {
                continue;
            };
            let tail = (self.desktop.check_tails.entry(pane.clone())).or_default();
            if tail.reading {
                continue;
            }
            tail.pane = pane.clone();
            tail.reading = true;
            self.feature_work(None, move |_| Done::CheckTail {
                lines: feature::page::read_check_tail(socket, &there, began),
                pane,
            });
        }
    }

    /// The features whose page shows here, by project and slug: the
    /// feature tab's, and the one of a file's tab, which says whether its
    /// stage is locked by now.
    pub(crate) fn features_shown(&self) -> BTreeSet<(String, String)> {
        let panel = (self.ui.overlays.feature_tab.panel.as_ref())
            .map(|p| (p.project.clone(), p.slug.clone()));
        let doc = (self.tab().and_then(|t| t.review()))
            .and_then(|r| r.wd.doc())
            .map(|d| (d.project.clone(), d.slug.clone()));
        panel.into_iter().chain(doc).collect()
    }

    /// Read the criteria of the features shown again, for their pages. The
    /// daemon probes them (`Engine::watch_tick`): it is told them with the
    /// panes (`pane_facts`).
    fn feature_watch_tick(&mut self) {
        self.plan_doc_follows();
        for (project, slug) in self.features_shown() {
            self.view.load_criteria(&project, &slug);
        }
    }

    /// Install the skills feature `slug`'s stages name that gerdr's folder
    /// of them lacks, as last probed, in a new tab typed at its shell, so what runs
    /// shows. With no workspace to open it in, the line goes on the
    /// clipboard. The next probe sees them installed.
    pub(crate) fn install_skills(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let probed = (self.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let missing = probed.map(|p| p.skills.missing.clone()).unwrap_or_default();
        if missing.is_empty() {
            return self.show_notice("Its stages' skills are installed".to_owned());
        }
        let data = crate::projects::data_dir();
        let lines = feature::skills::install_lines(&data, &self.settings.skills.source, &missing);
        self.type_install_lines(lines);
    }

    /// Whether skills of `wanted` aren't in gerdr's folder of them here,
    /// and the user is asked to install them or go on `without`: what
    /// `what`, the run about to start, is told to work by.
    pub(crate) fn ask_skills(
        &mut self,
        wanted: &[String],
        what: &str,
        without: crate::ui::confirm::Then,
    ) -> bool {
        let found = feature::skills::found(&self.view.skills_home(), wanted);
        let names: Vec<String> = (wanted.iter())
            .filter(|n| feature::skills::plain(n) && !found.iter().any(|f| &f.name == *n))
            .cloned()
            .collect();
        if names.is_empty() {
            return false;
        }
        let listed = names.join(", ");
        let source = self.settings.skills.source.clone();
        let missing = feature::skills::Missing { names, there: None };
        let data = crate::projects::data_dir();
        let lines = feature::skills::install_lines(&data, &source, &[missing]);
        self.ask_or(
            format!("Install {listed}?"),
            format!(
                "The {what} tells its agent to work by them. Install clones {source} into \
                 gerdr's folder of skills in a new tab: start it again once that is done."
            ),
            Some(("Start without", without)),
            "Install",
            crate::ui::confirm::Then::InstallSkills(lines),
        );
        true
    }

    /// Run the skills' install `lines`, each in a new tab of the shown
    /// workspace typed at its shell, so what runs shows; on the clipboard
    /// with no workspace.
    pub(crate) fn type_install_lines(&mut self, lines: Vec<String>) {
        if self.workspace().is_none() {
            self.copy_text(lines.join("\n"));
            let text = "No workspace to install the skills in: its commands are on the clipboard";
            return self.show_warning(text.to_owned());
        }
        let w = self.active_workspace;
        let dir = self.workspaces[w].dir.clone();
        for line in lines {
            self.new_tab_running(w, &dir, line);
        }
    }

    /// Have the daemon probe feature `slug` of `project` (`Act::Probe`):
    /// what it reads comes back to every desktop (`probe_came`). Its
    /// criteria are read again here, for its page.
    pub(crate) fn probe_feature(&mut self, project: &str, slug: &str) {
        self.probe_feature_now(project, slug, false, false);
    }

    fn probe_feature_now(&mut self, project: &str, slug: &str, prs: bool, fetch: bool) {
        // A feature being made (its Starting page) has no record to read yet.
        if self.feature(project, slug).is_none() {
            return;
        }
        self.view.load_criteria(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        self.view.features.probes.entry(key).or_default().at = Some(Instant::now());
        let () = self.flow_act(project, slug, crate::flow::Act::Probe { prs, fetch });
    }

    /// A probe of feature `slug` of `project` came back: what it read shows.
    /// The flow acted on it where it ran; a Ship that waited for it asks here.
    pub(crate) fn probe_came(&mut self, project: String, slug: String, probe: Probe) {
        // The diff's comments may be others now: the keyboard stays on its card.
        let key = (project.clone(), slug.clone());
        let on_tab = (self.ui.overlays.feature_tab.panel.as_ref())
            .is_some_and(|p| p.project == project && p.slug == slug);
        let notes_changed = on_tab && self.view.features.notes_changed(&key, &probe);
        let selected = notes_changed.then(|| self.selected_review_card()).flatten();
        self.view.features.took_probe(&key, probe);
        self.reselect_review_card(selected);
        let asks = (self.feature(&project, &slug))
            .is_some_and(|f| f.status == Status::Open || f.ships_more());
        if self.desktop.ship_waits.remove(&key) && asks {
            self.ask_ship_checked(&project, &slug, true);
        }
    }

    /// Read Ship's check of feature `slug` of `project` again now, as its
    /// Check again button asks: fetching origin and asking for its pull
    /// requests too, which a probe does only every few minutes.
    pub(in crate::features) fn check_ship_again(&mut self, project: &str, slug: &str) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        self.probe_feature_now(project, slug, true, true);
        self.show_notice(format!("Checking \u{201c}{title}\u{201d} again"));
    }
}
