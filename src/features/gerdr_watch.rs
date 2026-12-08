//! `Gerdr`'s side of features: the patch watch, probes and reads of their code.

use super::*;

impl Gerdr {
    // ------------------------------------------------------ patch watch

    /// Start the patch watch, once: every `PANEL_EVERY` it probes the
    /// feature shown, and the watched ones not probed for as long as
    /// `watch_every` says.
    pub(super) fn watch_features(&mut self) {
        if self.engine.jobs.watching {
            return;
        }
        let timer = Timer::from_duration(PANEL_EVERY);
        let inserted = self.loop_handle.insert_source(timer, |_, _, state| {
            state.feature_watch_tick();
            TimeoutAction::ToDuration(PANEL_EVERY)
        });
        match inserted {
            Ok(_) => self.engine.jobs.watching = true,
            Err(err) => tracing::warn!("watching the features' code: {err}"),
        }
    }

    /// Read the shown feature's agent tail now, then every
    /// `page::TAIL_EVERY` while a feature's tab shows; the timer stops
    /// once none does.
    pub(super) fn watch_feature_tail(&mut self) {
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
            .panel_feature(&self.engine.view.features)?;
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
        self.engine.feature_work(None, move |_| Done::Tail {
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
            .panel_feature(&self.engine.view.features)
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
            self.engine.feature_work(None, move |_| Done::CheckTail {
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
            self.engine.view.load_criteria(&project, &slug);
        }
    }

    /// Install the skills feature `slug`'s stages name that gerdr's folder
    /// of them lacks, as last probed, in a new tab typed at its shell, so what runs
    /// shows. With no workspace to open it in, the line goes on the
    /// clipboard. The next probe sees them installed.
    pub(crate) fn install_skills(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let probed = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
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
        let found = feature::skills::found(&self.engine.skills_home(), wanted);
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
        self.engine.view.load_criteria(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        self.engine.view.features.probes.entry(key).or_default().at = Some(Instant::now());
        let () = self.flow_act(project, slug, crate::flow::Act::Probe { prs, fetch });
    }

    /// A probe of feature `slug` of `project` came back: what it read shows.
    /// The flow acted on it where it ran; a Ship that waited for it asks here.
    pub(crate) fn probe_came(&mut self, project: String, slug: String, probe: Probe) {
        // The diff's comments may be others now: the keyboard stays on its card.
        let key = (project.clone(), slug.clone());
        let on_tab = (self.ui.overlays.feature_tab.panel.as_ref())
            .is_some_and(|p| p.project == project && p.slug == slug);
        let notes_changed = on_tab && self.engine.view.features.notes_changed(&key, &probe);
        let selected = notes_changed.then(|| self.selected_review_card()).flatten();
        self.engine.view.features.took_probe(&key, probe);
        self.reselect_review_card(selected);
        let asks = (self.feature(&project, &slug))
            .is_some_and(|f| f.status == Status::Open || f.ships_more());
        if self.engine.jobs.ship_waits.remove(&key) && asks {
            self.ask_ship_checked(&project, &slug, true);
        }
    }

    /// Read feature `slug`'s pull requests on GitHub again now, with the
    /// rest of its probe, not after the minute a probe waits for them.
    pub(crate) fn read_prs_now(&mut self, project: &str, slug: &str) {
        self.probe_feature_now(project, slug, true, false);
    }

    /// Read Ship's check of feature `slug` of `project` again now, as its
    /// Check again button asks: fetching origin and asking for its pull
    /// requests too, which a probe does only every few minutes.
    pub(super) fn check_ship_again(&mut self, project: &str, slug: &str) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        self.probe_feature_now(project, slug, true, true);
        self.show_notice(format!("Checking \u{201c}{title}\u{201d} again"));
    }
}

impl crate::flow::engine::Engine {
    /// The models feature `slug`'s agents use, as last read: kept with their
    /// runs. A run started since the read isn't the one it was of.
    fn feature_models_are(
        &mut self,
        project: &str,
        slug: &str,
        models: BTreeMap<Stage, (u32, String)>,
    ) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let mut changed = false;
        for (stage, (n, model)) in models {
            if let Some(run) = f.runs.get_mut(&stage).filter(|r| r.n == n)
                && run.model.as_ref() != Some(&model)
            {
                run.model = Some(model);
                changed = true;
            }
        }
        if changed {
            self.save_feature(project, slug);
        }
    }

    /// The criteria of feature `slug` are as last read from its brief:
    /// Manual test is to do again when they changed (`Feature::criteria_read`),
    /// and the toast says so.
    fn feature_criteria_are(&mut self, project: &str, slug: &str) {
        let criteria = self.criteria(project, slug).to_vec();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if !feature.criteria_read(&criteria, feature::now()) {
            return;
        }
        let title = feature.title.clone();
        tracing::info!("criteria of {project}/{slug} changed: Manual test to do again");
        self.save_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        self.show_warning(format!(
            "The acceptance criteria of \u{201c}{title}\u{201d} changed: back to Manual test"
        ));
    }
}

impl crate::flow::engine::Engine {
    /// The patch watch, run by the daemon each tick: probe the features
    /// a desktop shows (`shown`) every `PANEL_EVERY`, and the watched ones
    /// as often as `watch_every` says, unless probed since or one runs.
    pub(crate) fn watch_tick(&mut self, shown: &BTreeSet<(String, String)>) {
        let mut due: Vec<_> = (shown.iter())
            .map(|(project, slug)| (project.clone(), slug.clone(), PANEL_EVERY))
            .collect();
        for (project, all) in &self.view.features.all {
            for feature in all.iter().filter(|f| watched(f)) {
                due.push((project.clone(), feature.slug.clone(), watch_every(feature)));
            }
        }
        let now = Instant::now();
        // The timer's own jitter doesn't skip a round.
        let slack = Duration::from_secs(1);
        for (project, slug, every) in due {
            let probed = self
                .view
                .features
                .probes
                .get(&(project.clone(), slug.clone()));
            let fresh = probed
                .and_then(|p| p.at)
                .is_some_and(|at| now.duration_since(at) + slack < every);
            if !fresh && !probed.is_some_and(|p| p.running) {
                self.probe_feature(&project, &slug);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// Probe open feature `slug` of `project` off the thread (see
    /// `ship::probe`); one running already goes again once it is back.
    pub(crate) fn probe_feature(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        // The brief may have changed: its criteria are read again. A finished
        // feature's page shows them too.
        self.view.load_criteria(project, slug);
        if feature.status != Status::Open && !feature.ships_more() {
            self.probe_finished(project, slug, &feature);
            return;
        }
        if self.feature_sender().is_none() {
            return;
        }
        let modes = self.projects.workflows(&feature, |w| w.ship);
        let probed = self
            .view
            .features
            .probes
            .entry((project.to_owned(), slug.to_owned()))
            .or_default();
        if probed.running {
            probed.again = true;
            return;
        }
        probed.running = true;
        let now = Instant::now();
        probed.at = Some(now);
        // Its pull requests, and the CI of bases it pushed lately, once a
        // while: gh asks GitHub.
        let secs = feature::now();
        let has_prs =
            feature.ships() && (feature.ship_log().iter()).any(|d| d.step == ShipStep::OpenPr);
        let pushed_base = !ship::base_pushes(&feature, secs).is_empty();
        let due = (has_prs || pushed_base)
            && probed
                .prs_at
                .is_none_or(|at| now.duration_since(at) >= PRS_EVERY);
        if due {
            probed.prs_at = Some(now);
        }
        let (read_prs, read_base_ci) = (due && has_prs, due && pushed_base);
        let fetch = fetches_bases(&feature)
            && probed
                .fetch_at
                .is_none_or(|at| now.duration_since(at) >= FETCH_EVERY);
        if fetch {
            probed.fetch_at = Some(now);
        }
        let data = store::dir(None, project, slug);
        // The page of the stage it is at tells the skills its stages still
        // to run lack, here. Another machine is asked once since start: the
        // prompts of its stages name the skills it has.
        let at_stage = feature.current().is_some();
        let known = &self.view.features.skills_there;
        let unknown = |ask: &feature::skills::Ask| match &ask.on {
            feature::skills::On::There(remote) => !known.contains_key(&remote.id),
            _ => false,
        };
        let skill_asks = match feature.writer {
            Some(_) => Vec::new(),
            None => (self.skill_asks(&feature).into_iter())
                .filter(|ask| at_stage || unknown(ask))
                .collect(),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let source = self.view.skills.source.clone();
        self.feature_work(None, move |_| {
            let here = crate::projects::data_dir();
            let skills = feature::skills::check(&here, &source, &skill_asks);
            Done::Probed {
                probe: Box::new(match feature.writer {
                    Some(_) => Probe {
                        docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                        ..ship::probe_seen(&feature)
                    },
                    None => Probe {
                        docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                        models: feature::agents::read_models(&feature),
                        contexts: crate::ai_work::context::read_contexts(&feature, &data),
                        prs: read_prs.then(|| ship::read_prs(&feature, "gh")),
                        base_ci: read_base_ci.then(|| ship::read_base_ci(&feature, secs)),
                        bases: match feature.ships() || fetch {
                            true => ship::read_bases(&feature, fetch),
                            false => BTreeMap::new(),
                        },
                        resolution: ship::read_resolution(&feature, &data),
                        skills,
                        ..ship::probe(&feature, &modes)
                    },
                }),
                project,
                slug,
            }
        });
    }

    /// Read finished `feature` (`slug` of `project`) for its tab: its
    /// stage files and line counts only (`ship::probe_finished`). Its code
    /// isn't watched any more, nor its hooks made sure of.
    fn probe_finished(&mut self, project: &str, slug: &str, feature: &Feature) {
        if self.feature_sender().is_none() {
            return;
        }
        let probed = self
            .view
            .features
            .probes
            .entry((project.to_owned(), slug.to_owned()))
            .or_default();
        if probed.running {
            return;
        }
        probed.running = true;
        probed.at = Some(Instant::now());
        let data = store::dir(None, project, slug);
        let (project, slug, feature) = (project.to_owned(), slug.to_owned(), feature.clone());
        self.feature_work(None, move |_| Done::Probed {
            probe: Box::new(Probe {
                docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                models: feature::agents::read_models(&feature),
                // Its last agents may have closed as it finished.
                contexts: match feature.writer {
                    Some(_) => BTreeMap::new(),
                    None => crate::ai_work::context::read_contexts(&feature, &data),
                },
                ..ship::probe_finished(&feature)
            }),
            project,
            slug,
        });
    }

    /// Mark bound stage `stage` of feature `slug` done once its code is
    /// read off the thread (see `feature_read`).
    pub(crate) fn read_and_tick(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Read,
            repo: None,
            what: format!("Checking \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::Read {
            result: patch::read(&feature),
            project,
            slug,
            stage,
        });
    }
}

impl crate::flow::engine::Engine {
    /// The code of feature `slug` is `patch`'s now: the marks that no
    /// longer hold go, and the toast says so (`Feature::code_read`). The
    /// fixes Manual test asked for leave them, and Verify runs on them.
    pub(crate) fn feature_code_is(&mut self, project: &str, slug: &str, patch: &str) {
        // Shipping: its own renames are its to mark (`feature_shipped`),
        // and it reads the code again once through.
        if self.busy_with(project, slug, Job::Ship).is_some() {
            return;
        }
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        match feature.code_read(patch, feature::now()) {
            CodeIs::Merging => {}
            CodeIs::FixesLanded => self.fixes_landed(project, slug, patch),
            CodeIs::Holds { saved } => {
                if saved {
                    self.save_feature(project, slug);
                }
                // Checks held while an agent fixed a review run once it is done.
                self.due_checks_read(project, slug, false);
            }
            CodeIs::Changed { stage, own, pr } => {
                self.save_feature(project, slug);
                self.feature_cursor_to_current_of(project, slug);
                if !own {
                    self.show_warning(changed_text(&title, stage));
                }
                // No Build agent marks a review's Build done, which starts the checks.
                self.due_checks_read(project, slug, pr && stage == Stage::Verify);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// A probe of feature `slug` of `project` is back: its code changed
    /// sends it back, its squash merged makes it done (`Features::probed`).
    pub(super) fn feature_probed(&mut self, project: &str, slug: &str, mut probe: Probe) {
        self.feature_models_are(project, slug, std::mem::take(&mut probe.models));
        let milestones = probe.docs.milestones.get(&Stage::Build);
        if let Some(f) = self.feature_mut(project, slug)
            && f.contexts_read(&probe.contexts, milestones.map_or(&[], Vec::as_slice))
        {
            self.save_feature(project, slug);
        }
        (self.view.features.skills_there).append(&mut probe.skills.there);
        let key = (project.to_owned(), slug.to_owned());
        // Written elsewhere, what its code says is for its writer to act on.
        let open = (self.feature(project, slug))
            .is_some_and(|f| f.status == Status::Open && f.writer.is_none());
        for effect in self.view.features.probed(&key, probe, open, &mut self.jobs) {
            match effect {
                ProbeEffect::ClearBaseProblem => {
                    crate::problems::clear_at(BASE_PROBLEM, &format!("{project}/{slug}"));
                }
                ProbeEffect::BasesRead { was, sits } => {
                    let toasts =
                        (self.view.features).feature_bases_read(project, slug, &was, &sits);
                    for (text, then) in toasts {
                        let button = Some(("Use as base".into(), then));
                        self.toast_with(text, crate::ui::toast::Level::Warning, button);
                    }
                }
                ProbeEffect::ResolutionRead { found, patch } => {
                    self.resolution_read(project, slug, &found, patch.as_deref());
                }
                // The desktop keeps the keyboard on its card (`Done::Probed`).
                ProbeEffect::ReselectCard => {}
                ProbeEffect::RoundsRead { heads, at } => {
                    if (self.feature_mut(project, slug)).is_some_and(|f| f.rounds_read(&heads, at))
                    {
                        self.save_feature(project, slug);
                        // Fixes made with no code changed may have settled.
                        self.feature_findings_changed(project, slug);
                    }
                }
                ProbeEffect::CodeIs(patch) => {
                    self.feature_code_is(project, slug, &patch);
                    self.feature_criteria_are(project, slug);
                }
                ProbeEffect::Merged(patch) => self.feature_merged(project, slug, patch.as_deref()),
                ProbeEffect::Summary => {
                    let data = store::dir(None, project, slug);
                    if !self.jobs.summary_tried.contains(&key)
                        && (self.feature(project, slug)).is_some_and(|f| {
                            crate::features::shipping::summary::wants_summary(f, &data)
                        })
                    {
                        self.jobs.summary_tried.insert(key.clone());
                        self.write_ship_summary(project, slug, false);
                    }
                }
                ProbeEffect::ProbeAgain => self.probe_feature(project, slug),
                ProbeEffect::AskShip => self.ask_ship_checked(project, slug, true),
                ProbeEffect::ShipsMore { merged, patch, ask } => {
                    if !(self.feature(project, slug)).is_some_and(Feature::ships_more) {
                        continue;
                    }
                    if merged {
                        self.feature_merged(project, slug, patch.as_deref());
                    }
                    if ask {
                        self.ask_ship_checked(project, slug, true);
                    }
                }
            }
        }
    }

    /// The squash of feature `slug` is merged: Ship is done
    /// (`Feature::squash_merged`).
    fn feature_merged(&mut self, project: &str, slug: &str, patch: Option<&str>) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(Merged {
            finishing,
            title,
            bases,
            local,
        }) = feature.squash_merged(feature::now(), patch)
        else {
            return;
        };
        self.save_feature(project, slug);
        if let Some(local) = local {
            self.show_warning(local);
        }
        self.feature_cursor_to_current_of(project, slug);
        let text = format!("\u{201c}{title}\u{201d} is merged: done");
        // Pushed here, not in the tab: a tab closing with the workspace would
        // take a failed push's words with it. What follows waits for it.
        if !bases.is_empty() {
            self.show_success(format!("{text}; pushing"));
            let busy = Busy {
                project: project.to_owned(),
                slug: slug.to_owned(),
                job: Job::Ship,
                repo: None,
                what: format!("Pushing what \u{201c}{title}\u{201d} merged"),
            };
            let (project, slug) = (project.to_owned(), slug.to_owned());
            return self.feature_work(Some(busy), move |_| Done::BasesPushed {
                results: (bases.iter())
                    .map(|repo| (repo.key(), repo.base.clone(), ship::push_base(repo)))
                    .collect(),
                finishing,
                project,
                slug,
            });
        }
        if finishing {
            self.after_ship(project, slug);
        }
        self.show_shipped(project, slug, text);
    }

    /// The bases feature `slug` merged into went to origin, or some didn't.
    pub(super) fn bases_pushed(
        &mut self,
        project: &str,
        slug: &str,
        results: Vec<(String, String, Result<String, String>)>,
        finishing: bool,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let now = feature::now();
        let mut failed = None;
        let mut went = Vec::new();
        for (key, base, result) in results {
            match result {
                Ok(sha) => {
                    feature.log(now, format!("Pushed {base} of {key}"));
                    feature.ship_ran(feature::ShipDone {
                        at: now,
                        repo: key.clone(),
                        step: ShipStep::PushBase,
                        sha: Some(sha),
                        url: None,
                        undone: None,
                    });
                    went.push(format!("{base} of {key}"));
                }
                Err(why) => {
                    let text = format!("Couldn't push {base} of {key}: {why}");
                    feature.log(now, text.clone());
                    tracing::warn!("shipping feature {project}/{slug}: {text}");
                    failed.get_or_insert(text);
                }
            }
        }
        if let Some(why) = &failed {
            feature.shipping.problem = Some(feature::ShipProblem {
                at: now,
                why: why.clone(),
            });
        }
        self.save_feature(project, slug);
        if finishing {
            self.after_ship(project, slug);
        }
        if let Some(text) = failed {
            return self.ship_failed(project, slug, format!("\u{201c}{title}\u{201d}: {text}"));
        }
        let text = format!("Pushed {} for \u{201c}{title}\u{201d}", went.join(", "));
        self.show_shipped(project, slug, text);
    }

    /// The code of feature `slug` is read to mark `stage` done: done on
    /// that code, unless it has changes not committed, or `stage` is no
    /// longer the current one. AI review is marked by gerdr, once no
    /// finding holds up.
    pub(super) fn feature_read(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        result: Result<Reading, String>,
    ) {
        let reading = match result {
            Ok(reading) => reading,
            Err(why) => {
                tracing::warn!("reading the code of feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't mark {} done: {why}", stage.label()));
            }
        };
        if !reading.dirty.is_empty() {
            return self.show_warning(format!(
                "Commit the changes in {} first",
                reading.dirty.join(", ")
            ));
        }
        self.feature_code_is(project, slug, &reading.patch);
        let still = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(stage));
        let review = self.feature(project, slug).and_then(|f| f.review.as_ref());
        let read_in = review.is_some();
        let open = review.map_or(0, |r| r.open());
        match stage {
            _ if !still => {}
            Stage::AiReview if !read_in => {
                self.show_warning("AI review has no findings read in yet".into());
            }
            Stage::AiReview if open > 0 => {
                let title = self.feature(project, slug).map_or("", |f| f.title.as_str());
                let text = format!(
                    "AI review of \u{201c}{title}\u{201d} still has {}",
                    plural(open, "finding")
                );
                self.show_warning(text);
            }
            Stage::AiReview => self.tick_feature(project, slug, Some(&reading.patch), "gerdr"),
            Stage::ManualTest if !self.criteria(project, slug).is_empty() => {
                let criteria = self.criteria(project, slug).to_vec();
                let passed = self
                    .feature(project, slug)
                    .is_some_and(|f| feature::manual::all_passed(f.manual.as_ref(), &criteria));
                let fixed = (self.feature(project, slug)).is_some_and(|f| f.unverified.is_some());
                if !passed {
                    let comments = criteria.iter().any(|c| c.comment);
                    self.show_warning(match comments {
                        true => "Not every criterion passed and issue is done yet".into(),
                        false => "Not every criterion passed yet; try them first".into(),
                    });
                } else if fixed {
                    // Fixes landed while it was tried: the stages after
                    // Build go over them again first.
                    self.back_to_verify(project, slug);
                } else {
                    let comments = criteria.iter().filter(|c| c.comment).count();
                    let n = criteria.len() - comments;
                    let mut all = match n {
                        0 => String::new(),
                        1 => "its 1 criterion".to_owned(),
                        n => format!("all {n} criteria"),
                    };
                    if comments > 0 {
                        let done = format!("{} done", plural(comments, "issue"));
                        all = match all.is_empty() {
                            true => done,
                            false => format!("{all}, {done}"),
                        };
                    }
                    let said = format!("passed: {all}");
                    self.tick_feature_said(project, slug, Some(&reading.patch), "you", &said);
                    tracing::info!("manual test of {project}/{slug} passed: {n} criteria");
                }
            }
            Stage::Verify => {
                // Marked by hand, as when no checks are set: AI review
                // starts as on a pass, its last run's findings checked again.
                self.tick_feature(project, slug, Some(&reading.patch), "you");
                let reviewing = self.feature(project, slug).is_some_and(|f| {
                    f.status == Status::Open && f.current() == Some(Stage::AiReview)
                });
                if reviewing {
                    self.launch_stage_agent(project, slug, Stage::AiReview, &[]);
                }
            }
            _ => self.tick_feature(project, slug, Some(&reading.patch), "you"),
        }
        self.probe_feature(project, slug);
    }

    /// Mark the current stage of feature `slug` done by `by` ("you",
    /// "gerdr"), on the code whose patch-id is `patch`, and say so.
    pub(crate) fn tick_feature(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<&str>,
        by: &str,
    ) {
        let word = if by == "you" { "approved" } else { "done" };
        self.tick_feature_said(project, slug, patch, by, word);
    }

    /// `tick_feature`, the activity's line saying `said` after the stage.
    fn tick_feature_said(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<&str>,
        by: &str,
        said: &str,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(stage) = feature.tick_said(feature::now(), by, patch, said) else {
            return self.show_warning("Nothing left to mark done".into());
        };
        let toast = done_toast(feature, stage);
        self.save_feature(project, slug);
        self.show_success(toast);
        self.feature_cursor_to_current_of(project, slug);
        self.feature_diff_changed(project, slug);
    }
}
