//! What a gerdr with a window adds to `gerdr_state`.

use super::*;

impl Gerdr {
    // ------------------------------------------------------------ state

    /// Read the features of every project from their store, as at start
    /// and when the projects' file is read again. A project whose features
    /// can't be read keeps those it had, and says so.
    pub fn load_features(&mut self) {
        let ids: Vec<(String, String)> = self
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
                    if let Some(kept) = self.view.features.all.remove(&id) {
                        all.insert(id, kept);
                    }
                }
            }
        }
        self.view.features.all = all;
        self.flow_subscribe();
        self.flow_take_settings();
        match store::take_moved() {
            0 => {}
            1 => self.show_success("Moved the activity of 1 feature to files of its own".into()),
            n => self.show_success(format!(
                "Moved the activity of {n} features to files of their own"
            )),
        }
        self.seen_folders_changed();
        let all = &self.view.features.all;
        let viewed = &self.view.features.viewed;
        let kept = |(project, slug): &(String, String)| {
            [all, viewed].into_iter().any(|map| {
                map.get(project)
                    .is_some_and(|fs| fs.iter().any(|f| f.slug == *slug))
            })
        };
        self.view.features.probes.retain(|key, _| kept(key));
        self.ui.overlays.feature_tab.keep_asked_of(kept);
        self.watch_features();
        // The workspaces on features get their tab, those on features gone
        // lose it, and the panel follows.
        self.prune();
        self.sync_feature_panel();
    }

    pub fn feature(&self, project: &str, slug: &str) -> Option<&Feature> {
        self.view.features.feature(project, slug)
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
    pub(in crate::features) fn listed_slugs(&self, project: &str) -> Vec<String> {
        self.view.listed_slugs(project)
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
        self.view.mirror = mirror;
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
                branches,
            } => {
                self.unbusy(&project, &slug, Job::Sandbox);
                self.sandbox_tools_found(&project, &slug, missing, &branches);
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
            Done::SettingsRepos { project, result } => self.settings_repos_found(&project, result),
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
                let feature = (self.view.features.all.get(&project))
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
            Done::PressChecked {
                project,
                slug,
                then,
                after,
                refusal,
            } => self.press_ci_read(&project, &slug, *then, after, refusal),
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
            | Done::Undone { .. }
            | Done::Shipped { .. }
            | Done::Squashed { .. }
            | Done::MemoryKept { .. }
            | Done::ShippedLosses { .. }
            | Done::Removed { .. }
            | Done::BaseUpdated { .. }
            | Done::CiRerun { .. }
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
        self.view.feature_busy(project, slug)
    }

    pub(crate) fn busy_with(&self, project: &str, slug: &str, job: Job) -> Option<&Busy> {
        self.view.busy_with(project, slug, job)
    }

    pub(crate) fn feature_reading(&self, project: &str, slug: &str) -> Option<&Reading> {
        self.view.features.feature_reading(project, slug)
    }

    pub(crate) fn feature_docs(&self, project: &str, slug: &str) -> Option<&feature::page::Docs> {
        self.view.features.feature_docs(project, slug)
    }

    /// See `page_state::planned_checks`.
    pub(in crate::features) fn planned_checks(&self, feature: &Feature) -> Vec<PlannedCheck> {
        super::super::page_state::planned_checks(&self.projects, feature)
    }

    /// What the panel's rows need of `feature` besides it (see
    /// `View::row_ctx`): the comments of its open diff, and whether this
    /// desktop opened its sandbox to the network.
    pub(crate) fn row_ctx(&self, feature: &Feature) -> RowCtx {
        let key = (feature.project.clone(), feature.slug.clone());
        // The open diff's may not be saved yet. Its count means nothing once
        // it is closed: the file says, and a press looks again (`findings_go`).
        let open = (self.diff_open_of(&feature.project, &feature.slug))
            .then(|| self.code_reviews.get(&key))
            .flatten();
        let lan_open = self.desktop.sandbox_lan.contains_key(&key);
        (self.view).row_ctx(
            &self.projects,
            feature,
            open.map_or(0, |c| c.comments),
            lan_open,
        )
    }
}
