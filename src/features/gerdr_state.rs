//! `Gerdr`'s side of features: loading, saving, the AI work kept, work done off the thread.

use super::*;

impl Gerdr {
    // ------------------------------------------------------------ state

    /// Read the features of every project from their store, as at start
    /// and when the projects' file is read again. A project whose features
    /// can't be read keeps those it had, and says so.
    pub fn load_features(&mut self) {
        let ids: Vec<(String, String)> = self
            .engine
            .projects
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        // No daemon, nothing is read: what is here stays, and the user is
        // told with a way to start it again.
        if !self.flow_start() {
            return;
        }
        let mut all = BTreeMap::new();
        for (id, name) in ids {
            match self.flow_load(&id) {
                Ok(features) => {
                    all.insert(id, features);
                }
                Err(why) => {
                    tracing::warn!("reading the features of {id}: {why}");
                    self.show_error(format!("Couldn't read the features of {name}: {why}"));
                    if let Some(kept) = self.engine.view.features.all.remove(&id) {
                        all.insert(id, kept);
                    }
                }
            }
        }
        self.engine.view.features.all = all;
        self.flow_subscribe();
        match store::take_moved() {
            0 => {}
            1 => self.show_success("Moved the activity of 1 feature to files of its own".into()),
            n => self.show_success(format!(
                "Moved the activity of {n} features to files of their own"
            )),
        }
        self.seen_folders_changed();
        let all = &self.engine.view.features.all;
        let viewed = &self.engine.view.features.viewed;
        let kept = |(project, slug): &(String, String)| {
            [all, viewed].into_iter().any(|map| {
                map.get(project)
                    .is_some_and(|fs| fs.iter().any(|f| f.slug == *slug))
            })
        };
        self.engine.view.features.probes.retain(|key, _| kept(key));
        self.ui.overlays.feature_tab.keep_asked_of(kept);
        self.watch_features();
        // The workspaces on features get their tab, those on features gone
        // lose it, and the panel follows.
        self.prune();
        self.sync_feature_panel();
    }

    pub fn feature(&self, project: &str, slug: &str) -> Option<&Feature> {
        self.engine.view.features.feature(project, slug)
    }

    /// Make branch `to.0`, at commit `to.1`, the base of repository `key` of
    /// feature `slug`, with an Undo unless `undoing` already. Its diff and
    /// patch-id are taken against it from now on.
    pub(crate) fn set_feature_base(
        &mut self,
        project: &str,
        slug: &str,
        key: &str,
        to: (String, String),
        undoing: bool,
    ) {
        let branch = to.0.clone();
        let change = crate::features::record_change::RecordChange::SetBase {
            repo: key.to_owned(),
            to,
        };
        let Some(old) = self.record_change::<Option<(String, String)>>(project, slug, change)
        else {
            return self.show_warning(format!("{key} isn't in that feature any more"));
        };
        let text = format!("{key} now has base {branch}");
        let undo = (!undoing).then(|| {
            let then = MenuAction::SetFeatureBase {
                project: project.to_owned(),
                slug: slug.to_owned(),
                repo: key.to_owned(),
                to: old,
                undoing: true,
            };
            ("Undo".to_owned(), then)
        });
        self.toast_with(text, Level::Success, undo);
        self.probe_feature(project, slug);
    }

    /// The slugs of the features the panel lists for `project`.
    pub(super) fn listed_slugs(&self, project: &str) -> Vec<String> {
        let own = self
            .engine
            .view
            .features
            .all
            .get(project)
            .map(|all| listed(all));
        let viewed = listed(self.viewed_of(project));
        (own.unwrap_or_default().into_iter().chain(viewed))
            .map(|f| f.slug.clone())
            .collect()
    }

    /// Where the threads send what they came to; set up the first time.
    pub(crate) fn feature_sender(&mut self) -> Option<channel::Sender<Done>> {
        if self.desktop.done.is_none() {
            let (tx, rx) = channel::channel::<Done>();
            let inserted = self
                .loop_handle
                .insert_source(rx, |event, _, state| match event {
                    channel::Event::Msg(done) => state.feature_done(done),
                    channel::Event::Closed => {}
                });
            match inserted {
                Ok(_) => self.desktop.done = Some(tx),
                Err(err) => {
                    tracing::warn!("working on features: {err}");
                    self.show_error(format!("Couldn't start the work on features: {err}"));
                    return None;
                }
            }
        }
        self.desktop.done.clone()
    }

    /// Run `work` off the thread, its result sent back as a `Done`; `busy`
    /// shows in the tasks panel and the feature tab meanwhile.
    pub(crate) fn feature_work(
        &mut self,
        busy: Option<Busy>,
        work: impl FnOnce(channel::Sender<Done>) -> Done + Send + 'static,
    ) {
        let Some(tx) = self.feature_sender() else {
            return;
        };
        let running = &mut self.desktop.running;
        if let Some(b) = &busy {
            let key = (b.project.clone(), b.slug.clone(), b.job);
            running.since.entry(key).or_insert_with(Instant::now);
        }
        let waits = (busy.as_ref()).map(|b| (b.project.clone(), b.slug.clone(), b.job));
        running.busy.extend(busy);
        self.mirror_own_work();
        run_off(tx, waits, work);
    }

    /// The view's mirror: the flow daemon's, as it last sent it, and this
    /// desktop's own reads beside its work.
    pub(crate) fn mirror_own_work(&mut self) {
        let now = crate::sys::clock::now_secs();
        let running = &self.desktop.running;
        let mut mirror = self.desktop.pushed.clone();
        mirror.busy.extend((running.busy.iter()).map(|b| {
            let since = running
                .since
                .get(&(b.project.clone(), b.slug.clone(), b.job));
            let at = now.saturating_sub(since.map_or(0, |at| at.elapsed().as_secs()));
            (running.shown(b), at)
        }));
        self.engine.view.mirror = mirror;
    }

    /// The end of work on a feature, the panel open or not: what it came
    /// to is kept and said.
    fn feature_done(&mut self, done: Done) {
        match done {
            Done::RunReady { result } => self.run_ready(result),
            Done::ProposalsFiled { origin, went } => self.proposals_filed(origin, went),
            // The flow daemon's: none comes here.
            Done::HandBack { project, slug, .. } => {
                tracing::debug!("{project}/{slug}: a hand back is the flow daemon's");
            }
            Done::SameRepos {
                id,
                project,
                result,
            } => self.same_repos_found(&id, &project, result),
            Done::SandboxTools {
                project,
                slug,
                missing,
            } => {
                self.unbusy(&project, &slug, Job::Sandbox);
                self.sandbox_tools_found(&project, &slug, missing);
            }
            // The flow daemon's: none comes here.
            Done::SandboxAsked { project, slug, .. } => {
                tracing::debug!("{project}/{slug}: a stop from afar is the flow daemon's");
            }
            Done::SandboxLeftGone {
                file,
                title,
                name,
                result,
            } => self.sandbox_left_gone(&file, &title, &name, result),
            Done::SandboxLeftovers {
                machine,
                stacks,
                still_paused,
            } => {
                self.sandbox_still_paused(machine.is_none(), still_paused);
                self.sandbox_leftovers(machine, stacks);
            }
            Done::SandboxLeftoversRemoved { removed, problems } => {
                self.sandbox_leftovers_removed(removed, problems);
            }
            Done::CommandsFound {
                serial,
                project,
                result,
                pages,
            } => self.commands_found(serial, &project, result, pages),
            Done::Found {
                serial,
                from,
                result,
            } => {
                if let Err(why) = &result {
                    tracing::warn!("finding where a feature goes: {why}");
                }
                // Dropped when the dialog it was for closed: a new one
                // looks again.
                if let Some(dialog) = self.ui.overlays.new_feature.as_mut()
                    && dialog.serial == serial
                {
                    if let Some(from) = from {
                        dialog.from = from;
                    }
                    dialog.found(result);
                }
                self.find_bases();
            }
            Done::FoundRepos {
                project,
                slug,
                source,
                result,
            } => {
                if let Err(why) = &result {
                    let of = source.as_deref().unwrap_or(&project);
                    tracing::warn!("finding the repositories of project {of}: {why}");
                }
                let found = match result {
                    Ok(root) => Finding::Found(root),
                    Err(why) => Finding::Failed(why),
                };
                let feature = (self.engine.view.features.all.get(&project))
                    .and_then(|list| list.iter().find(|f| f.slug == slug));
                if let Some(panel) = self.ui.overlays.feature_tab.panel_of_mut(&project, &slug)
                    && let Some(feature) = feature
                {
                    panel.found_repos(feature, &source, found);
                }
            }
            Done::FoundOther {
                serial,
                project,
                result,
            } => {
                if let Err(why) = &result {
                    tracing::warn!("finding the repositories of project {project}: {why}");
                }
                // Dropped when the dialog it was for closed, as above.
                if let Some(dialog) = self.ui.overlays.new_feature.as_mut()
                    && dialog.serial == serial
                {
                    dialog.found_other(&project, result);
                }
                self.find_bases();
            }
            Done::BaseBranches {
                serial,
                repo,
                result,
            } => {
                if let Err(why) = &result {
                    tracing::warn!("listing the branches of {}: {why}", repo.1);
                }
                // Dropped when the dialog it was for closed, as above.
                if let Some(dialog) = self.ui.overlays.new_feature.as_mut()
                    && dialog.serial == serial
                {
                    dialog.base_branches(&repo, result);
                }
            }
            Done::OpenPulls {
                serial,
                repo,
                result,
            } => {
                if let Err(why) = &result {
                    tracing::warn!("listing the pull requests of {}: {why}", repo.1);
                }
                // Dropped when the dialog it was for closed, as above.
                if let Some(dialog) = self.ui.overlays.new_feature.as_mut()
                    && dialog.serial == serial
                {
                    dialog.pulls_listed(&repo, result);
                }
            }
            Done::RemoteBase {
                serial,
                repo,
                result,
            } => {
                // Offline is no fault of the dialog's: what git has here
                // stands, which the row shows.
                let branch = result.unwrap_or_else(|why| {
                    tracing::warn!("asking origin for the default of {}: {why}", repo.1);
                    None
                });
                if let Some(dialog) = self.ui.overlays.new_feature.as_mut()
                    && dialog.serial == serial
                    && let Some(branch) = branch
                {
                    dialog.remote_base(&repo, branch);
                }
            }
            Done::DocsLinked { title, result } => match result {
                Ok(None) => {}
                Ok(Some(exclude)) => self.show_success(format!(
                    "Added /{} to {}",
                    layout::DOCS_LINK,
                    short_folder(&exclude)
                )),
                Err(why) => {
                    tracing::warn!("linking the stage files of {title}: {why}");
                    self.show_warning(format!(
                        "Agents in \u{201c}{title}\u{201d} can't name its stage files: {why}"
                    ));
                }
            },
            Done::CursorFreed { root, result } => match result {
                Ok(false) => {}
                Ok(true) => self.show_success(cursor_freed_text(&root)),
                Err(why) => {
                    tracing::warn!("opening {} to Cursor: {why}", root.display());
                    self.show_warning(format!("Cursor agents can't edit feature folders: {why}"));
                }
            },
            Done::PushAccess {
                project,
                slug,
                results,
            } => self.push_access_read(&project, &slug, results),
            Done::CiRerun {
                project,
                slug,
                number,
                ran,
                failed,
            } => self.ci_rerun(&project, &slug, number, ran, failed),
            Done::ReopenChecked {
                project,
                slug,
                stage,
                refusal,
            } => self.reopen_ci_read(&project, &slug, stage, refusal),
            Done::Losses {
                project,
                slug,
                losses,
            } => {
                self.unbusy(&project, &slug, Job::Losses);
                self.ask_remove_feature(project, slug, losses);
            }
            Done::RemovalLosses {
                project,
                slug,
                keys,
                to_context,
                result,
            } => {
                self.unbusy(&project, &slug, Job::RemoveRepos);
                self.ask_remove_repos(project, slug, keys, to_context, result);
            }
            Done::Probed {
                project,
                slug,
                probe,
            } => self.probe_came(project, slug, *probe),
            Done::Tail { pane, lines } => self.desktop.feature_tail_read(&pane, lines),
            Done::CheckTail { pane, lines } => {
                if let Some(tail) = self.desktop.check_tails.get_mut(&pane) {
                    tail.read(&pane, lines);
                }
            }
            Done::Waiting {
                project,
                slug,
                job,
                what,
            } => {
                self.desktop.running.waits(project, slug, job, what);
                self.mirror_own_work();
            }
            Done::Progress {
                project,
                slug,
                job,
                what,
            } => {
                if let Some(busy) = (self.desktop.running.busy.iter_mut())
                    .find(|b| b.project == project && b.slug == slug && b.job == job)
                {
                    busy.what = what;
                    self.mirror_own_work();
                }
            }
            // The flow daemon does these, with the stage flow they start.
            Done::SetUp { .. }
            | Done::Verified { .. }
            | Done::ChecksBegun { .. }
            | Done::Graphed { .. }
            | Done::ChecksOpened { .. }
            | Done::SetupPane { .. }
            | Done::CheckEnded { .. }
            | Done::CheckTurn { .. }
            | Done::Read { .. }
            | Done::Checked { .. }
            | Done::ReviewScope { .. }
            | Done::PlanReviewBaseline { .. }
            | Done::BasesPushed { .. }
            | Done::Created { .. }
            | Done::IssueTaken { .. }
            | Done::GivenBack { .. }
            | Done::Undone
            | Done::Shipped { .. }
            | Done::Squashed { .. }
            | Done::MemoryKept { .. }
            | Done::ShippedLosses { .. }
            | Done::Removed { .. }
            | Done::BaseUpdated { .. }
            | Done::BasePulled { .. }
            | Done::ShipUndone { .. }
            | Done::ConflictsBegun { .. }
            | Done::ResolvingStopped { .. }
            | Done::WorktreesRestored { .. }
            | Done::ReposRemoved { .. }
            | Done::Sandbox { .. }
            | Done::SandboxStopped { .. }
            | Done::SandboxShellThere { .. }
            | Done::Touched { .. }
            | Done::PrRead { .. }
            | Done::PrMoved { .. }
            | Done::ReviewAdded { .. }
            | Done::PrReview { .. }
            | Done::ReviewPosted { .. }
            | Done::PrPushed { .. }
            | Done::Linked { .. } => tracing::warn!("a flow result came to a desktop"),
            Done::AiStats { scope, result } => self.ai_stats_read(scope, result),
            Done::AiWork(report) => self.ai_work_done(report),
        }
    }

    /// This desktop's own read `job` on feature `slug` is over.
    pub(crate) fn unbusy(&mut self, project: &str, slug: &str, job: Job) {
        self.desktop.running.unbusy(project, slug, job);
        self.mirror_own_work();
    }

    pub(crate) fn feature_busy(&self, project: &str, slug: &str) -> bool {
        self.engine.feature_busy(project, slug)
    }

    pub(crate) fn busy_with(&self, project: &str, slug: &str, job: Job) -> Option<&Busy> {
        self.engine.busy_with(project, slug, job)
    }

    pub(crate) fn feature_reading(&self, project: &str, slug: &str) -> Option<&Reading> {
        self.engine.view.features.feature_reading(project, slug)
    }

    pub(crate) fn feature_docs(&self, project: &str, slug: &str) -> Option<&feature::page::Docs> {
        self.engine.view.features.feature_docs(project, slug)
    }

    /// The checks `feature`'s Verify page lists (see `verify::plan_cards`).
    pub(super) fn planned_checks(&self, feature: &Feature) -> Vec<PlannedCheck> {
        let config = self
            .engine
            .projects
            .workflows(feature, |w| w.verify.clone());
        feature::verify::plan_cards(feature, &config)
    }

    /// What the panel's rows need of `feature` besides it.
    pub(crate) fn row_ctx(&self, feature: &Feature) -> RowCtx {
        let config = self
            .engine
            .projects
            .workflows(feature, |w| w.verify.clone());
        let checks = !feature::verify::checks(feature, &config).is_empty();
        let all_skipped = !checks && !feature::verify::skipped(feature, &config).is_empty();
        let criteria = self.criteria(&feature.project, &feature.slug).len();
        let manual = self.manual_counts(feature).unwrap_or_default();
        let key = (feature.project.clone(), feature.slug.clone());
        let last = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let docs = last.map(|p| &p.docs);
        let written = Stage::ALL.map(|stage| docs.is_some_and(|d| d.written.contains(&stage)));
        let away = Stage::ALL.map(|stage| {
            (feature.runs.get(&stage).and_then(|r| r.pane.as_deref()))
                .is_some_and(|pane| self.pane_out_of_reach(pane))
        });
        // The open diff's may not be saved yet. Its count means nothing once
        // it is closed: the file says, and a press looks again (`findings_go`).
        let open = (self.diff_open_of(&feature.project, &feature.slug))
            .then(|| self.code_reviews.get(&key))
            .flatten();
        let comments = (docs.map_or(0, |d| d.comments)).max(open.map_or(0, |c| c.comments));
        RowCtx {
            checks,
            criteria,
            manual,
            written,
            away,
            fixing: self.engine.build_agent_fixing(feature),
            sandbox_busy: (self.engine.view.mirror.sandbox_stops)
                .contains(&(feature.project.clone(), feature.slug.clone()))
                || (feature.writer.is_some()
                    && (feature.sandbox.as_ref()).is_some_and(|run| {
                        run.finished.is_none() && run.failed.is_none() && !run.stopped
                    })),
            all_skipped,
            ship_nothing: ship_planned(feature, last).is_some_and(|planned| planned.nothing),
            ship_left: ship_planned(feature, last).map_or(0, |planned| planned.steps()),
            ship_read: last
                .and_then(|p| p.ship.as_ref())
                .is_some_and(|c| !c.unread),
            // Anything holding it up, an agent's work on its conflicts too:
            // then the card's way out is the one primary.
            ship_blocked: ship_planned(feature, last).is_some_and(|p| !p.blockers.is_empty())
                || feature.shipping.resolving.is_some()
                || last.is_some_and(|p| p.bases.values().any(|b| !b.conflicts.is_empty())),
            checks_busy: self.engine.checks_busy(&feature.project, &feature.slug),
            setting_up: self.engine.setting_up(&feature.project, &feature.slug),
            feature_busy: self.feature_busy(&feature.project, &feature.slug),
            comments,
            lan_open: (self.desktop.sandbox_lan)
                .contains_key(&(feature.project.clone(), feature.slug.clone())),
            on_head: on_head(feature, last.map(|p| &p.reading)),
            decisions: docs.map_or(0, |d| d.decisions),
            dirty: (self.feature_reading(&feature.project, &feature.slug))
                .is_some_and(|r| !r.dirty.is_empty()),
            skills_missing: last.is_some_and(|p| !p.skills.missing.is_empty()),
            retro_offered: self.engine.projects.retro_setting(feature)
                != crate::projects::Retro::Off,
            retro_written: docs.is_some_and(|d| d.retro.is_some()),
            retro_agent: self.engine.retro_agent(feature),
        }
    }
}

impl crate::flow::engine::Engine {
    /// Feature `slug` of `project` was saved: what changed since the save
    /// before goes to its AI work. One made since gerdr started is all new.
    pub(crate) fn ai_work_saved(&mut self, project: &str, slug: &str) {
        if !self.ai_work.is_on() {
            return;
        }
        let key = (project.to_owned(), slug.to_owned());
        let feature =
            (self.view.features.all.get(project)).and_then(|fs| fs.iter().find(|f| f.slug == slug));
        let Some(feature) = feature else {
            return;
        };
        let prev = self.ai_work.seen.remove(&key).unwrap_or_default();
        let diffed = ai_work::observe::diff(Some(&prev), feature);
        self.ai_work_keep(feature, diffed.events, diffed.follow);
        self.ai_work.seen.insert(key, diffed.digest);
    }

    /// Feature `slug` of `project` is closed for good, its worktrees gone:
    /// its record and its chats are kept as they are now. Nothing of its
    /// AI work goes with it.
    pub(crate) fn ai_work_close(&self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).filter(|_| self.ai_work.is_on()) else {
            return;
        };
        let mut follow: Vec<Follow> = (ai_work::observe::runs_of(feature))
            .map(|(stage, run)| {
                Follow::Capture(ai_work::observe::chat(feature, stage, run, run.session()))
            })
            .collect();
        follow.push(Follow::Snapshot);
        self.ai_work_keep(feature, Vec::new(), follow);
    }

    /// Append `events` of `feature` to its AI work, and give the thread what
    /// `follow` asks. A failed write is said as a problem, gone once one
    /// works again.
    fn ai_work_keep(
        &self,
        feature: &Feature,
        events: Vec<(Option<u64>, ai_work::Event)>,
        follow: Vec<Follow>,
    ) {
        use ai_work::{Event, Line, thread::Job, write};
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let Some(dir) = self.ai_work.dir(project, slug) else {
            return;
        };
        let now = ai_work::now_ms();
        let append = |event: Event, at: Option<u64>| {
            let line = Line {
                at_ms: at.unwrap_or(now),
                ..Line::now(event)
            };
            write::append(&dir, &line)
        };
        let mut written = Vec::new();
        for (at, mut event) in events {
            if let Event::RunStarted {
                stage, n, prompt, ..
            } = &mut event
            {
                *prompt = keep_prompt(&dir, feature, *stage, *n);
            }
            written.push(append(event, at));
        }
        let data = store::dir(None, project, slug);
        let (p, s) = (project.to_owned(), slug.to_owned());
        for follow in follow {
            match follow {
                Follow::Capture(mut chat) => {
                    let there = match chat.machine.as_deref() {
                        Some(id) => match self.machines.archive_reach(id) {
                            Some(there) => {
                                // Found there by its folders as that machine has them.
                                if let Some(paths) = self.machine_paths(id, Some(feature), None) {
                                    chat.folders =
                                        chat.folders.iter().map(|f| paths.map(f)).collect();
                                }
                                Some(there)
                            }
                            // Its chat stays there: it is kept once watched again.
                            None => {
                                tracing::info!(
                                    "{project}/{slug}: {}'s chat isn't kept now: its machine can't be reached",
                                    chat.stage.label()
                                );
                                continue;
                            }
                        },
                        None => None,
                    };
                    self.ai_work.send(Job::Capture {
                        project: p.clone(),
                        slug: s.clone(),
                        chat,
                        there,
                    });
                }
                Follow::Outputs { files, reason } => self.ai_work.send(Job::Outputs {
                    project: p.clone(),
                    slug: s.clone(),
                    files: (files.into_iter())
                        .map(|name| {
                            let path = data.join(&name);
                            (name, path)
                        })
                        .collect(),
                    reason,
                }),
                Follow::SetupSlice { run } => self.ai_work.send(Job::SetupSlice {
                    project: p.clone(),
                    slug: s.clone(),
                    run,
                    log: feature::setup::log_path(&data),
                }),
                Follow::Snapshot => written.push(
                    snapshot(&dir, feature)
                        .and_then(|record| append(Event::Snapshot { record }, None)),
                ),
                Follow::Watch => self.ai_work.send(Job::Watch {
                    chats: self.view.features.ai_work_chats(),
                }),
            }
        }
        let wrote = written.iter().any(Result::is_ok);
        // Each feature's own: one that keeps failing keeps its problem.
        let at = format!("{p}/{s}");
        match written.into_iter().find_map(Result::err) {
            Some(err) => crate::problems::report_at(
                "ai-work",
                &at,
                format!(
                    "Couldn't keep the AI work of \u{201c}{}\u{201d}: {err}",
                    feature.title
                ),
            ),
            None if wrote => crate::problems::clear_at("ai-work", &at),
            None => {}
        }
        if wrote {
            self.ai_work.send(Job::Index {
                project: p,
                slug: s,
            });
        }
    }

    /// Run `work` off the thread, its result sent back as a `Done`; `busy`
    /// shows in the tasks panel meanwhile.
    pub(crate) fn feature_work(
        &mut self,
        busy: Option<Busy>,
        work: impl FnOnce(channel::Sender<Done>) -> Done + Send + 'static,
    ) {
        let Some(tx) = self.feature_sender() else {
            return;
        };
        if let Some(b) = &busy {
            let key = (b.project.clone(), b.slug.clone(), b.job);
            self.jobs
                .running
                .since
                .entry(key)
                .or_insert_with(Instant::now);
        }
        let waits = (busy.as_ref()).map(|b| (b.project.clone(), b.slug.clone(), b.job));
        self.jobs.running.busy.extend(busy);
        self.publish();
        run_off(tx, waits, work);
    }
}

impl crate::flow::engine::Engine {
    /// What the flow daemon does with a thread's result: the flow's own
    /// work (code checks, probes, code graphs, waits) is taken, and the
    /// project it was for answered; another's comes back.
    pub(crate) fn daemon_done(&mut self, done: Done) -> Result<String, Box<Done>> {
        match done {
            Done::Checked {
                project,
                slug,
                stage,
                n,
                stamp,
                result,
            } => {
                self.code_checked(&project, &slug, stage, n, stamp, result);
                Ok(project)
            }
            Done::Probed {
                project,
                slug,
                probe,
            } => {
                self.feature_probed(&project, &slug, *probe);
                Ok(project)
            }
            Done::Created {
                project,
                title,
                slug,
                root,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.feature_made(project.clone(), title, slug, root, result);
                Ok(project)
            }
            Done::IssueTaken {
                project,
                slug,
                from,
                issue,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.issue_taken(&project, &slug, from, *issue, result);
                Ok(project)
            }
            Done::Shipped {
                project,
                slug,
                patch,
                squash,
                message,
                pushed,
                result,
                ran,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                let squash = (squash, message);
                self.feature_shipped(&project, &slug, patch, squash, pushed, ran, result);
                Ok(project)
            }
            Done::Squashed {
                project,
                slug,
                squash,
                message,
                done,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.feature_squashed(&project, &slug, (squash, message), done);
                Ok(project)
            }
            Done::ConflictsBegun {
                project,
                slug,
                planning,
                begun,
                failed,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.conflicts_begun(&project, &slug, planning, begun, failed);
                Ok(project)
            }
            Done::ResolvingStopped {
                project,
                slug,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.resolving_stopped(&project, &slug, result);
                Ok(project)
            }
            Done::WorktreesRestored {
                project,
                slug,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Remove);
                self.worktrees_restored(&project, &slug, result);
                Ok(project)
            }
            Done::ReposRemoved {
                project,
                slug,
                to_context,
                results,
            } => {
                self.unbusy(&project, &slug, Job::RemoveRepos);
                self.feature_repos_removed(&project, &slug, to_context, results);
                Ok(project)
            }
            Done::Touched {
                project,
                slug,
                repo,
                result,
            } => {
                self.jobs.running.busy.retain(|b| {
                    !(b.project == project && b.slug == slug && b.repo.as_ref() == Some(&repo))
                });
                self.jobs.running.forget_ended();
                self.publish();
                self.feature_touched(&project, &slug, &repo, result);
                Ok(project)
            }
            Done::ReviewAdded {
                project,
                slug,
                drops,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Link);
                self.review_added(&project, &slug, drops, result);
                Ok(project)
            }
            Done::PrReview {
                project,
                slug,
                numbers,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.pr_review_made(project.clone(), slug, numbers, result);
                Ok(project)
            }
            Done::ReviewPosted {
                project,
                slug,
                results,
            } => {
                self.review_posted(&project, &slug, results);
                Ok(project)
            }
            Done::PrPushed {
                project,
                slug,
                results,
            } => {
                self.pr_pushed(&project, &slug, results);
                Ok(project)
            }
            Done::Linked {
                project,
                slug,
                names,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Link);
                self.feature_linked(&project, &slug, &names, result);
                Ok(project)
            }
            Done::PrRead { reads } => {
                self.pr_reviews_read(reads);
                Ok(String::new())
            }
            Done::PrMoved {
                project,
                slug,
                results,
            } => {
                self.pr_head_moved(&project, &slug, results);
                Ok(project)
            }
            Done::BaseUpdated {
                project,
                slug,
                results,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.base_updated(&project, &slug, results);
                Ok(project)
            }
            Done::BasePulled {
                project,
                slug,
                repo,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.base_pulled(&project, &slug, &repo, result);
                Ok(project)
            }
            Done::ShipUndone {
                project,
                slug,
                undone,
                failed,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.ship_undone(&project, &slug, undone, failed);
                Ok(project)
            }
            Done::MemoryKept {
                project,
                slug,
                result,
            } => {
                self.memory_kept(&project, &slug, result);
                Ok(project)
            }
            Done::ShippedLosses {
                project,
                slug,
                losses,
            } => {
                self.unbusy(&project, &slug, Job::Losses);
                self.shipped_losses(&project, &slug, losses);
                Ok(project)
            }
            Done::Removed {
                project,
                slug,
                abandon,
                result,
                heads,
                tabs,
                cleanup,
            } => {
                self.unbusy(&project, &slug, Job::Remove);
                self.feature_removed(&project, &slug, abandon, result, (heads, tabs), cleanup);
                Ok(project)
            }
            Done::GivenBack { key, result } => {
                self.given_back(&key, result);
                Ok(String::new())
            }
            Done::Undone => Ok(String::new()),
            Done::Graphed {
                project,
                slug,
                title,
                built,
            } => {
                self.feature_graphs_built(&project, &slug, &title, built);
                Ok(project)
            }
            Done::Waiting {
                project,
                slug,
                job,
                what,
            } => {
                if job == Job::Create {
                    self.starting_waits(&project, &slug, what.clone());
                }
                self.jobs.running.waits(project.clone(), slug, job, what);
                self.publish();
                Ok(project)
            }
            Done::Progress {
                project,
                slug,
                job,
                what,
            } => {
                match job {
                    Job::Create => self.starting_repo(&project, &slug, &what),
                    _ => {
                        let busy = (self.jobs.running.busy.iter_mut())
                            .find(|b| b.project == project && b.slug == slug && b.job == job);
                        if let Some(busy) = busy {
                            busy.what = what;
                        }
                        self.publish();
                    }
                }
                Ok(project)
            }
            Done::Read {
                project,
                slug,
                stage,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Read);
                self.feature_read(&project, &slug, stage, result);
                Ok(project)
            }
            Done::ReviewScope {
                project,
                slug,
                title,
                n,
                result,
            } => {
                self.review_scope(&project, &slug, &title, n, result);
                Ok(project)
            }
            Done::PlanReviewBaseline {
                project,
                slug,
                result,
            } => {
                self.plan_review_baseline(&project, &slug, result);
                Ok(project)
            }
            Done::BasesPushed {
                project,
                slug,
                results,
                finishing,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.bases_pushed(&project, &slug, results, finishing);
                Ok(project)
            }
            Done::SetUp {
                project,
                slug,
                report,
            } => {
                self.unbusy(&project, &slug, Job::Setup);
                self.setup_done(&project, &slug, report);
                Ok(project)
            }
            Done::Verified {
                project,
                slug,
                n,
                evidence,
            } => {
                self.unbusy(&project, &slug, Job::Verify);
                self.verify_done(&project, &slug, n, evidence);
                Ok(project)
            }
            Done::ChecksBegun {
                project,
                slug,
                n,
                begun,
            } => {
                self.checks_begun(&project, &slug, n, begun);
                Ok(project)
            }
            Done::ChecksOpened {
                project,
                slug,
                n,
                panes,
            } => {
                self.checks_opened(&project, &slug, n, panes);
                Ok(project)
            }
            Done::SetupPane {
                project,
                slug,
                pane,
            } => {
                let run = self
                    .feature_mut(&project, &slug)
                    .and_then(|f| f.setup.as_mut());
                if let Some(run) = run {
                    run.pane = Some(pane);
                    self.save_feature(&project, &slug);
                }
                Ok(project)
            }
            Done::CheckEnded {
                project,
                slug,
                n,
                index,
                outcome,
            } => {
                self.check_ended(&project, &slug, n, index, outcome);
                Ok(project)
            }
            Done::CheckTurn {
                project,
                slug,
                n,
                index,
                turn,
            } => {
                self.check_turn(&project, &slug, n, index, turn);
                Ok(project)
            }
            Done::HandBack {
                project,
                slug,
                result,
            } => {
                self.handed_back(&project, &slug, result);
                Ok(project)
            }
            Done::SandboxAsked {
                project,
                slug,
                result,
            } => {
                self.sandbox_asked(&project, &slug, result);
                Ok(project)
            }
            // A stop asked here, or by another machine.
            Done::SandboxStopped {
                project,
                slug,
                what,
                result,
            } => {
                let key = (project.clone(), slug.clone());
                match self.jobs.build.sandbox_stops.contains_key(&key) {
                    true => {
                        self.unbusy(&project, &slug, Job::Sandbox);
                        self.sandbox_stopped(&project, &slug, what, result);
                    }
                    false => self.sandbox_stopped_afar(&project, &slug, what, result),
                }
                Ok(project)
            }
            Done::Sandbox {
                project,
                slug,
                run,
                stopped,
                opened,
            } => {
                self.unbusy(&project, &slug, Job::Sandbox);
                self.sandbox_started(&project, &slug, run, stopped, opened);
                Ok(project)
            }
            Done::SandboxShellThere {
                project,
                slug,
                result,
            } => {
                self.sandbox_shell_there(&project, &slug, result);
                Ok(project)
            }
            // What came of bringing a feature's AI work from the machine it left.
            Done::AiWork(crate::ai_work::Report::PullEnded { project, slug }) => {
                self.ai_work.pulls.remove(&(project.clone(), slug));
                Ok(project)
            }
            Done::AiWork(crate::ai_work::Report::NotBrought { title, from, why }) => {
                self.show_warning(format!(
                    "The AI work of \u{201c}{title}\u{201d} stays on {from}: {why}"
                ));
                Ok(String::new())
            }
            // What its thread did with what the daemon kept: no one to show it.
            Done::AiWork(
                crate::ai_work::Report::Worked { .. } | crate::ai_work::Report::Indexed { .. },
            ) => Ok(String::new()),
            Done::AiWork(crate::ai_work::Report::Failed { at, what, why }) => {
                tracing::warn!("ai-work: {at}: {what}: {why}");
                Ok(String::new())
            }
            other => Err(Box::new(other)),
        }
    }
}

/// Run `work` off the thread, sending what it came to on `tx`. Work `waits`
/// names says each repository's turn it waits for; a feature being made says
/// each worktree it begins.
pub(crate) fn run_off(
    tx: channel::Sender<Done>,
    waits: Option<(String, String, Job)>,
    work: impl FnOnce(channel::Sender<Done>) -> Done + Send + 'static,
) {
    std::thread::spawn(move || {
        // A feature being made says each repository whose worktree it
        // begins, for its Starting page.
        if let Some((project, slug, Job::Create)) = waits.clone() {
            let tx = tx.clone();
            layout::on_repo(Some(Box::new(move |repo: &str| {
                let _ = tx.send(Done::Progress {
                    project: project.clone(),
                    slug: slug.clone(),
                    job: Job::Create,
                    what: repo.to_owned(),
                });
            })));
        }
        // A repository's turn it waits for shows on its row.
        if let Some((project, slug, job)) = waits {
            let tx = tx.clone();
            let say = move |what: &str| {
                let (project, slug) = (project.clone(), slug.clone());
                let what = what.to_owned();
                let _ = tx.send(Done::Waiting {
                    project,
                    slug,
                    job,
                    what,
                });
            };
            crate::git::runner::watch(Some(crate::git::runner::Watch {
                stop: Default::default(),
                say: Box::new(say),
            }));
        }
        // It fails only once the loop is gone: gerdr is quitting, and
        // nothing is left to show the result in.
        let done = work(tx.clone());
        let _ = tx.send(done);
    });
}
