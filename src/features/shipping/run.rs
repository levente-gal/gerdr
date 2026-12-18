//! Ship's git work, run by the flow daemon (`flow::Act::ShipRun`): opening
//! pull requests and pushing, squashing, finishing, what follows shipping,
//! and taking a feature's worktrees away. A desktop asks, and shows what
//! comes of it; the daemon runs it whether one is open or not.

#[cfg(feature = "desktop")]
mod desktop;

use serde_json::Value;

use super::change::ShipChange;
use crate::feature::{self, AfterStep, Stage, layout, ship};
use crate::features::ship_model::{Shipped, SquashEnd, split_ship};
use crate::features::stages::sandbox_change::SandboxChange;
use crate::features::{Asked, Busy, Done, FeatureRemoval, Job};
use crate::flow::engine::Effect;

/// What a desktop asks Ship to run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipRun {
    /// Ship as the Ship sheet asked, a squash committed with `message`.
    Ship { asked: Asked, message: String },
    /// Finish at Ship, every step ticked having run (`unshipped`: with
    /// nothing shipped, its branch and worktrees staying).
    Finish { unshipped: bool },
    /// It was finished another way (a pull request's review, its pull
    /// request ended): what follows shipping runs, and `text` says so.
    Finished { text: String },
    /// Take the bases of `repos` into its branch, `way`, once asked; none:
    /// of each behind with no conflict, as its last check read them.
    UpdateBase {
        repos: Vec<String>,
        way: feature::UpdateWay,
    },
    /// Move `repo`'s base on to origin's, only fast-forward.
    PullBase { repo: String },
    /// Undo `step` of `repo`, once asked.
    Undo {
        repo: String,
        step: feature::ShipStep,
    },
    /// Take on the conflicts with the base, of `only` or every repository:
    /// `planning`, an agent plans their resolution first.
    ResolveConflicts {
        planning: bool,
        only: Option<String>,
    },
    /// Stop taking the conflicts on, once asked: the merge is aborted.
    StopResolving,
    /// Send the checks failing on its pull requests to Build: planned
    /// first (`planning`), or fixed at once.
    FixCi { planning: bool },
    /// Run `repo`'s failed GitHub Actions runs again.
    RerunCi { repo: String },
    /// Have an agent fix why shipping stopped, planned first or not.
    FixProblem { planning: bool },
    /// Bring its worktrees back as they were when they went.
    Restore,
    /// Take repositories `keys` out of it, as `how` says.
    RemoveRepos {
        keys: Vec<String>,
        how: crate::features::RepoRemoval,
    },
    /// Submit its review as `event` on GitHub.
    SubmitReview {
        event: crate::feature::pr_submit::Event,
    },
    /// Take its worktrees away as `how` says, its workspace closed already
    /// with `tabs` (kept to bring it back).
    Remove {
        how: FeatureRemoval,
        tabs: Vec<Value>,
    },
    /// Take its worktrees away as `how` says, asked on the web: the desktop
    /// showing its workspace closes it first, or with none the daemon
    /// closes its panes (`Effect::RemoveFeature`).
    RemoveAsked { how: FeatureRemoval },
}

impl crate::flow::engine::Engine {
    /// Run `run` for feature `slug`.
    pub(crate) fn ship_run(&mut self, project: &str, slug: &str, run: ShipRun) {
        match run {
            ShipRun::Ship { asked, message } => self.ship_now(project, slug, asked, message),
            ShipRun::Finish { unshipped } => self.finish_ship(project, slug, unshipped),
            ShipRun::Remove { how, tabs } => self.remove_feature_now(project, slug, how, tabs),
            ShipRun::RemoveAsked { how } => self.out.push(Effect::RemoveFeature {
                project: project.to_owned(),
                slug: slug.to_owned(),
                how,
            }),
            ShipRun::UpdateBase { repos, way } => self.update_base(project, slug, repos, way),
            ShipRun::PullBase { repo } => self.pull_base(project, slug, &repo),
            ShipRun::Undo { repo, step } => self.undo_ship(project, slug, &repo, step),
            ShipRun::ResolveConflicts { planning, only } => {
                self.resolve_conflicts(project, slug, planning, only.as_deref())
            }
            ShipRun::StopResolving => self.stop_resolving(project, slug),
            ShipRun::FixCi { planning } => self.fix_ship_ci(project, slug, planning),
            ShipRun::RerunCi { repo } => self.rerun_ship_ci(project, slug, &repo),
            ShipRun::FixProblem { planning } => self.fix_ship_problem(project, slug, planning),
            ShipRun::Restore => self.restore_worktrees(project, slug),
            ShipRun::SubmitReview { event } => self.submit_review(project, slug, event),
            ShipRun::RemoveRepos { keys, how } => self.remove_repos_now(project, slug, keys, how),
            ShipRun::Finished { text } => {
                self.after_ship(project, slug);
                self.show_shipped(project, slug, text);
                self.probe_feature(project, slug);
            }
        }
    }

    /// The answer of Ship's record `change`, as `T`.
    pub(crate) fn shipped_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ShipChange,
    ) -> T {
        serde_json::from_value(self.change_ship(project, slug, change)).unwrap_or_default()
    }

    /// Keep `why` as why shipping feature `slug` stopped, or clear it.
    fn ship_problem(&mut self, project: &str, slug: &str, why: Option<String>) {
        let unchanged = (self.feature(project, slug))
            .is_none_or(|f| f.shipping.problem.as_ref().map(|p| &p.why) == why.as_ref());
        if !unchanged {
            self.change_ship(project, slug, ShipChange::Problem { why });
        }
    }

    /// Ship feature `slug` as `asked`: its pull requests opened off the
    /// thread, then its squash, committed with `message`.
    fn ship_now(&mut self, project: &str, slug: &str, asked: Asked, message: String) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        let Asked { actions, patch } = asked;
        let (squash, prs, pushed) = split_ship(actions);
        self.change_ship(project, slug, ShipChange::Settle);
        // Shipping again: what stopped it last time is past.
        self.ship_problem(project, slug, None);
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Ship,
            repo: None,
            what: format!("Shipping \u{201c}{title}\u{201d}"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        // The code is read again first: a commit since the Ship check
        // would ship what no gate saw.
        self.feature_work(Some(busy), move |_| {
            let still = crate::features::texts::still_checked(&feature, patch.as_deref());
            let (mut ran, failed) = match still {
                Err(why) => (ship::Ran::default(), Some(why)),
                Ok(()) if prs.is_empty() => (ship::Ran::default(), None),
                Ok(()) => ship::run_steps(&feature, &prs, "gh", feature::now()),
            };
            let result = match failed {
                None => Ok(std::mem::take(&mut ran.prs)),
                Some(why) => Err((why, std::mem::take(&mut ran.prs))),
            };
            Done::Shipped {
                result,
                ran,
                project,
                slug,
                patch,
                squash,
                message,
                pushed,
            }
        });
    }

    /// The pull requests of feature `slug` are open, or some are and the
    /// rest failed: they are kept, and once all are open, Ship is done
    /// (on the code whose patch-id is `patch`), unless a squash goes on.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn feature_shipped(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<String>,
        (squash, message): (Vec<ship::Action>, String),
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<feature::Pr>, (String, Vec<feature::Pr>)>,
    ) {
        let ok = result.is_ok();
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let squashing = !squash.is_empty();
        let change = ShipChange::Shipped {
            patch,
            squashing,
            pushed,
            ran,
            result,
        };
        let Some(shipped) = self.shipped_change::<Option<Shipped>>(project, slug, change) else {
            return;
        };
        if ok && squashing {
            self.start_squash(project, slug, squash, message);
        }
        match shipped {
            Shipped::Failed { why } => {
                tracing::warn!("shipping feature {project}/{slug}: {why}");
                let text = format!("Couldn't ship \u{201c}{title}\u{201d}: {why}");
                self.ship_failed(project, slug, text);
            }
            Shipped::BasePushed { text } => self.show_success(text),
            Shipped::SquashOnly => {}
            Shipped::Opened { text, done } => {
                self.cursor_to_current(project, slug);
                if done {
                    self.after_ship(project, slug);
                }
                self.show_shipped(project, slug, text);
            }
        }
        self.probe_feature(project, slug);
        // A review's pull requests moved or merged: GitHub is read again.
        if self
            .feature(project, slug)
            .is_some_and(|f| f.pull().is_some())
        {
            self.refresh_pr_reviews();
        }
    }

    pub(crate) fn cursor_to_current(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::CursorToCurrent {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// Squash feature `slug` (`squash`, its Squash steps) off the thread,
    /// committed with `message`: done once its branches read as merged.
    fn start_squash(
        &mut self,
        project: &str,
        slug: &str,
        squash: Vec<ship::Action>,
        message: String,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let check = (self.view.features.last_probe(project, slug)).and_then(|p| p.ship.as_ref());
        let trees = ship::squash_trees(&feature, &squash, check);
        if trees.is_empty() {
            tracing::warn!("shipping feature {project}/{slug}: nothing to squash into");
            let why = "none of its repositories is there to squash into".to_owned();
            self.ship_problem(project, slug, Some(why.clone()));
            return self.show_error(format!("Couldn't ship \u{201c}{title}\u{201d}: {why}"));
        }
        if let Some((_, dir)) = trees.iter().find(|(_, dir)| !dir.exists()) {
            let why = format!("{} is gone", crate::features::short_folder(dir));
            self.ship_problem(project, slug, Some(why.clone()));
            return self.show_error(format!("Couldn't ship \u{201c}{title}\u{201d}: {why}"));
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Ship,
            repo: None,
            what: format!("Squashing \u{201c}{title}\u{201d}"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::Squashed {
            done: ship::squash(&feature, &trees, &message),
            project,
            slug,
            squash,
            message,
        });
    }

    /// The squash of feature `slug` (`squash`, its Squash steps) ran: all
    /// of it, and it is done once its branches read as merged, which the
    /// next read finds; or it stopped at a repository, those squashed
    /// before kept as done, and `message` kept as the next try's draft.
    pub(crate) fn feature_squashed(
        &mut self,
        project: &str,
        slug: &str,
        (squash, message): (Vec<ship::Action>, String),
        done: ship::Squashed,
    ) {
        let change = ShipChange::Squashed { squash, done };
        let end = self.shipped_change::<Option<SquashEnd>>(project, slug, change);
        let Some(SquashEnd { hooked, failed }) = end else {
            return;
        };
        for (text, layout) in hooked {
            match layout {
                true => self.show_notice(text),
                false => self.show_warning(text),
            }
        }
        if let Some(text) = failed {
            self.out.push(Effect::SquashDraft {
                project: project.to_owned(),
                slug: slug.to_owned(),
                message,
            });
            tracing::warn!("shipping feature {project}/{slug}: {text}");
            self.ship_failed(project, slug, text);
        }
        self.probe_feature(project, slug);
    }

    /// Finish feature `slug` at Ship (`unshipped`: with nothing shipped,
    /// its branch and worktrees stay), every step ticked having run.
    fn finish_ship(&mut self, project: &str, slug: &str, unshipped: bool) {
        let change = ShipChange::Finish { unshipped };
        let Some(text) = self.shipped_change::<Option<String>>(project, slug, change) else {
            return;
        };
        self.cursor_to_current(project, slug);
        self.after_ship(project, slug);
        self.show_shipped(project, slug, text);
        self.probe_feature(project, slug);
    }

    /// Feature `slug` is shipped or finished, whichever way: what it runs
    /// stops, its sandbox, checks and agents (here and on other machines).
    /// Then its worktrees go, or its other tabs close, as its ticks say; a
    /// retro due starts first, in its workspace.
    pub(crate) fn after_ship(&mut self, project: &str, slug: &str) {
        self.keep_memory(project, slug);
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.sandbox.is_some() {
            let what = crate::features::stages::gerdr_sandbox::StopFor::Remove;
            self.finish_stop(project, slug, what);
        }
        crate::panes::launch::remove_sandbox_profiles(project, slug);
        self.halt_checks(project, slug, None);
        let mut ended = feature.clone();
        // Its sandbox goes its own way.
        ended.sandbox = None;
        self.close_machine_panes_of(&ended);
        let retro_due = self.view.retro_due(&self.projects, project, slug);
        let (retro, closes) = after_ship_closes(&feature.ship_plan, retro_due);
        // The other tabs close before the retro's opens: it stays.
        if closes == Some(Closes::Tabs) {
            self.out.push(Effect::CloseFeatureTabs {
                project: project.to_owned(),
                slug: slug.to_owned(),
            });
        }
        if retro {
            self.start_retro(project, slug, None);
        }
        if closes == Some(Closes::Worktrees) {
            self.check_removing_after_ship(project, slug);
        }
    }

    /// Shipped multi-repository feature `slug`'s memory that spans its
    /// repositories goes into the project's home folder, off the thread
    /// (`feature::memory`). Not for a feature finished without shipping.
    fn keep_memory(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let unshipped = (feature.marks.get(&Stage::Ship))
            .is_some_and(|m| m.note == crate::features::ship_page::FINISHED_UNSHIPPED);
        let data = feature::store::dir(None, project, slug);
        // A home repository took it in its own commits, shipped with it.
        let home = feature.repos_of(None).any(|r| feature.is_home(r));
        if !feature.multi || home || unshipped || !data.join(feature::memory::DIR).is_dir() {
            return;
        }
        // Read now: the worktrees may go before the work runs.
        let repos: Vec<String> = (feature.touched())
            .filter(|r| r.project.is_none() && r.worktree.join("GLOSSARY.md").is_file())
            .map(|r| r.name.clone())
            .collect();
        let root = feature.root.clone();
        let title = self.projects.names(feature).home;
        let message = format!("Project memory from feature {}", feature.title);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(None, move |_| Done::MemoryKept {
            result: feature::memory::apply(&root, &data, &title, &repos, &message),
            project,
            slug,
        });
    }

    /// Feature `slug`'s memory went into the home folder, or couldn't:
    /// said, and logged on the feature.
    pub(crate) fn memory_kept(
        &mut self,
        project: &str,
        slug: &str,
        result: Result<Option<String>, String>,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let line = match &result {
            Ok(None) => return,
            Ok(Some(did)) => format!("Shipped: {did}"),
            Err(why) => format!("Couldn't add to the project's memory: {why}"),
        };
        let change = crate::features::record_change::RecordChange::Log { line };
        self.change_record(project, slug, change);
        match result {
            Ok(Some(did)) => self.show_success(format!("\u{201c}{title}\u{201d} {did}")),
            Err(why) => {
                tracing::warn!("feature {project}/{slug}: project memory: {why}");
                self.show_error(format!(
                    "Couldn't add \u{201c}{title}\u{201d}'s terms and decisions to the project's memory: {why}"
                ));
            }
            Ok(None) => {}
        }
    }

    /// Feature `slug`'s tick was to remove its worktrees: read what that
    /// would lose off the thread first (`Done::ShippedLosses`).
    fn check_removing_after_ship(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Losses,
            repo: None,
            what: format!(
                "Checking \u{201c}{}\u{201d} for unsaved work",
                feature.title
            ),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::ShippedLosses {
            losses: layout::losses(&feature),
            project,
            slug,
        });
    }

    /// What removing feature `slug`'s worktrees after it shipped would
    /// lose was read: a desktop removes them, closing their workspace
    /// first, or asks, naming what would go. It waits for one.
    pub(crate) fn shipped_losses(&mut self, project: &str, slug: &str, losses: Vec<String>) {
        self.out.push(Effect::RemoveAfterShip {
            project: project.to_owned(),
            slug: slug.to_owned(),
            losses,
        });
    }

    /// Remove feature `slug`'s worktrees as `how` says with no desktop
    /// running its flow (`Effect::RemoveAfterShip` with nothing to lose,
    /// `Effect::RemoveFeature`): its panes close and its worktrees go now,
    /// as a desktop would do.
    pub(crate) fn remove_here(&mut self, project: &str, slug: &str, how: FeatureRemoval) {
        // Its panes close once its worktrees went (`feature_removed`): a
        // removal refused leaves it as it was.
        // shortcut: no tabs kept, so Restore brings back the worktrees but not their tabs; keep them once the daemon reads tab layouts.
        let run = ShipRun::Remove {
            how,
            tabs: Vec::new(),
        };
        self.ship_run(project, slug, run);
    }

    /// Close the herdr panes `feature`'s workspace still has: none once a
    /// desktop closed it.
    pub(crate) fn close_panes_of(&mut self, feature: &feature::Feature) {
        if let Ok((session, workspace, _)) = self.panes_of(feature) {
            let at = crate::flow::engine::Place {
                session: &session,
                workspace: workspace.as_deref(),
                dir: &feature.dir,
                title: &feature.title,
                tab: "",
            };
            let panes = (self.herdr.tabs(&at)).unwrap_or_else(|why| {
                tracing::warn!("herdr: {why}");
                Vec::new()
            });
            for pane in panes.into_iter().flat_map(|(_, panes)| panes) {
                if let Err(why) = self.herdr.close(&session, &pane) {
                    tracing::warn!("closing {pane}: {why}");
                }
            }
        }
    }

    /// Remove feature `slug`'s worktrees off the thread as `how` says, its
    /// workspace closed already (`tabs`, to bring it back): with what they
    /// lose or not, then marking it abandoned or not.
    fn remove_feature_now(
        &mut self,
        project: &str,
        slug: &str,
        how: FeatureRemoval,
        tabs: Vec<Value>,
    ) {
        let FeatureRemoval { abandon, force } = how;
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Remove,
            repo: None,
            what: format!(
                "Removing the worktrees of \u{201c}{}\u{201d}",
                feature.title
            ),
        };
        // Its sandbox goes with it: nothing else would ever stop it. It
        // stops first, its data kept, and goes once its worktrees did.
        let removal = (feature.sandbox.as_ref()).map(|run| self.sandbox_removal(&feature, run));
        let sandbox_ran = (feature.sandbox.as_ref()).is_some_and(|run| run.alive());
        if sandbox_ran {
            let stopped = SandboxChange::Stopped {
                what: crate::features::stages::gerdr_sandbox::StopFor::Stop,
            };
            self.change_sandbox(project, slug, stopped);
        }
        // What its worktrees left outside them goes with them (`workflow.cleanup`).
        let cleanup = self.projects.workflows(&feature, |w| w.cleanup.clone());
        if let Some(why) = self.projects.shared_error(&feature) {
            // A removal isn't refused for it: the project's commands clean up.
            tracing::warn!("feature {project}/{slug} cleans up with its project's commands: {why}");
        }
        let venv = self.feature_venv(project, slug);
        let cleanup_log =
            crate::feature::setup::cleanup_log_path(&feature::store::dir(None, project, slug));
        let graphs = (self.jobs.graphs)
            .get(&(project.to_owned(), slug.to_owned()))
            .cloned();
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            crate::features::stop_graphs(graphs);
            if let Some(removal) = &removal {
                removal.stop();
            }
            // Only where the worktrees go: a removal refused for what it
            // would lose leaves them as they are.
            let clean = || match force || layout::losses(&feature).is_empty() {
                true => crate::feature::setup::cleanup(&feature, &cleanup, &venv, &cleanup_log),
                false => Vec::new(),
            };
            let mut cleaned = Vec::new();
            // Abandoned, all it has is kept first: commits, changes.
            let (heads, result) = match abandon {
                true => match layout::keep(&feature) {
                    Ok(heads) => {
                        cleaned = clean();
                        let result = layout::remove(&feature, force);
                        // Stopped on the way: what stays has its changes back.
                        if result.is_err() {
                            layout::unkeep(&feature, &heads);
                        }
                        (heads, result)
                    }
                    Err(why) => (Vec::new(), Err(format!("nothing went: {why}"))),
                },
                false => {
                    cleaned = clean();
                    (layout::heads(&feature), layout::remove(&feature, force))
                }
            };
            if let (Some(removal), Ok(())) = (&removal, &result) {
                removal.go();
            }
            Done::Removed {
                result,
                project,
                slug,
                abandon,
                heads,
                tabs,
                cleanup: cleaned,
                sandbox_ran,
            }
        });
    }

    /// Feature `slug`'s worktrees went, or not.
    pub(crate) fn feature_removed(
        &mut self,
        project: &str,
        slug: &str,
        abandon: bool,
        result: Result<(), String>,
        (heads, tabs, sandbox_ran): (Vec<feature::KeptHead>, Vec<Value>, bool),
        cleanup: Vec<String>,
    ) {
        if !cleanup.is_empty() {
            self.cleanup_failed(project, slug, &cleanup.join("; "));
        }
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        if let Err(why) = result {
            tracing::warn!("removing the worktrees of feature {project}/{slug}: {why}");
            self.show_error(format!(
                "Couldn't remove the worktrees of \u{201c}{title}\u{201d}: {why}"
            ));
            // Its sandbox, stopped for the removal, runs again.
            if sandbox_ran {
                self.start_sandbox(project, slug);
            }
            return;
        }
        // Its sandbox went with them.
        self.change_sandbox(project, slug, SandboxChange::Take);
        // What ran in them goes with them, here and on other machines.
        if let Some(feature) = self.feature(project, slug).cloned() {
            self.close_panes_of(&feature);
            self.close_machine_panes_of(&feature);
        }
        if abandon {
            crate::panes::launch::remove_sandbox_profiles(project, slug);
        }
        // What its sandbox said goes with it.
        let said = format!("The sandbox of \u{201c}{title}\u{201d} ");
        let source = crate::features::stages::gerdr_sandbox::RUN_PROBLEMS;
        if let Some(texts) = self.view.features.problems.get_mut(source) {
            texts.retain(|t| !t.starts_with(&said));
        }
        self.change_ship(project, slug, ShipChange::Removed { abandon });
        if abandon || !heads.is_empty() {
            let change = ShipChange::AfterRan {
                step: AfterStep::Remove,
                tabs,
                heads,
            };
            self.change_ship(project, slug, change);
        }
        let text = match abandon {
            true => format!("Abandoned \u{201c}{title}\u{201d}"),
            false => format!("Removed the worktrees of \u{201c}{title}\u{201d}"),
        };
        self.out.push(Effect::FeatureRemoved {
            project: project.to_owned(),
            slug: slug.to_owned(),
            title,
            text,
            abandoned: abandon,
        });
        if let Some(feature) = self.feature(project, slug).cloned() {
            self.forget_on_machines(&feature);
        }
    }

    /// `workflow.cleanup` failed for feature `slug` as `failed` says: what
    /// its worktrees left outside them waits for the user, and the log
    /// says what its commands printed.
    fn cleanup_failed(&mut self, project: &str, slug: &str, failed: &str) {
        tracing::warn!("cleaning up after feature {project}/{slug}: {failed}");
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let change = ShipChange::CleanupFailed {
            failed: failed.to_owned(),
        };
        self.change_ship(project, slug, change);
        let log =
            crate::feature::setup::cleanup_log_path(&feature::store::dir(None, project, slug));
        self.show_warning(format!(
            "Cleanup of \u{201c}{title}\u{201d} failed: {failed}; its output is in {}",
            crate::sys::paths::display(&log, crate::home_dir().as_deref(), 60)
        ));
    }
}

/// What goes once a feature ships: its worktrees, or the other tabs of its
/// workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closes {
    Worktrees,
    Tabs,
}

/// What goes once a feature ships by `plan`, and whether its retro starts
/// first (`retro_due`: its project runs one as it ships). The workspace
/// stays open: its page closes it. The retro runs in its worktrees and
/// workspace: removed, it doesn't start; it takes the other tabs' place.
fn after_ship_closes(plan: &feature::ShipPlan, retro_due: bool) -> (bool, Option<Closes>) {
    if plan.remove_worktrees {
        (false, Some(Closes::Worktrees))
    } else {
        (retro_due, retro_due.then_some(Closes::Tabs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipping_keeps_the_workspace_unless_the_worktrees_go() {
        let plan = |remove_worktrees| feature::ShipPlan {
            remove_worktrees,
            ..Default::default()
        };
        let closes = |p: &feature::ShipPlan, retro| after_ship_closes(p, retro);
        assert_eq!(closes(&plan(false), false), (false, None));
        // The retro's tab takes the others' place.
        assert_eq!(closes(&plan(false), true), (true, Some(Closes::Tabs)));
        // The worktrees gone, no retro runs.
        assert_eq!(closes(&plan(true), true), (false, Some(Closes::Worktrees)));
        assert_eq!(closes(&plan(true), false), (false, Some(Closes::Worktrees)));
    }
}
