//! `Gerdr`'s side of taking repositories out, shipping and removing a feature.

use super::*;

impl Gerdr {
    /// Whether repositories `keys` can leave feature `slug` now, whatever
    /// they hold; else says why not.
    pub(super) fn may_remove_repos(
        &mut self,
        project: &str,
        slug: &str,
        keys: &[String],
        to_context: bool,
    ) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            self.show_warning("That feature is gone".into());
            return false;
        };
        let named = keys
            .iter()
            .map(|k| self.repo_label(feature, k))
            .collect::<Vec<_>>()
            .join(", ");
        let busy = self.feature_busy(project, slug);
        let why = feature
            .repos_refusal(keys, busy, to_context, &named)
            .or_else(|| {
                let goes = |r: &feature::Repo| keys.contains(&r.key());
                // A link left with none takes its folder along.
                let folders = (feature.links.iter())
                    .filter(|l| feature.repos_of(Some(&l.project)).all(goes))
                    .map(|l| l.dir.as_path());
                let worktrees = (feature.repos.iter())
                    .filter(|r| goes(r))
                    .map(|r| r.worktree.as_path());
                folders.chain(worktrees).find_map(|dir| {
                    let user = self.folder_in_use(dir)?;
                    Some(format!(
                        "{} has {user} in it; close it first",
                        short_folder(dir)
                    ))
                })
            });
        match why {
            Some(why) => {
                self.show_warning(why);
                false
            }
            None => true,
        }
    }

    /// Look at what taking repositories `keys` out of feature `slug` loses,
    /// off the thread, then ask (see `ask_remove_repos`).
    pub(crate) fn check_remove_repos(
        &mut self,
        project: String,
        slug: String,
        keys: Vec<String>,
        to_context: bool,
    ) {
        let Some(feature) = self.feature(&project, &slug).cloned() else {
            return;
        };
        let busy = Busy {
            project: project.clone(),
            slug: slug.clone(),
            job: Job::RemoveRepos,
            repo: None,
            what: format!(
                "Checking \u{201c}{}\u{201d} for unsaved work",
                feature.title
            ),
        };
        self.engine
            .feature_work(Some(busy), move |_| Done::RemovalLosses {
                result: layout::removal_losses(&feature, &keys),
                project,
                slug,
                keys,
                to_context,
            });
    }

    /// Take repositories `keys` out of feature `slug`. One on the feature's
    /// branch always asks first: its branch goes, whatever it holds, and
    /// the question names what is lost with it. Others go at once when
    /// nothing is lost. Commits stop them, with a word on why. `to_context`:
    /// they stay on as context (see `remove_repos`).
    pub(super) fn ask_remove_repos(
        &mut self,
        project: String,
        slug: String,
        keys: Vec<String>,
        to_context: bool,
        result: Result<Vec<String>, String>,
    ) {
        let losses = match result {
            Ok(losses) => losses,
            Err(why) => return self.show_warning(format!("Can't remove it: {why}")),
        };
        let Some(feature) = self.feature(&project, &slug) else {
            return;
        };
        if !removal_asks(feature, &keys, &losses) {
            let how = RepoRemoval {
                force: false,
                to_context,
            };
            return self.remove_repos(&project, &slug, &keys, how);
        }
        let named: Vec<String> = (keys.iter()).map(|k| self.repo_label(feature, k)).collect();
        let named = named.join(", ");
        let (question, go) = match to_context {
            true => (format!("Make {named} context only?"), "Make context"),
            false => (
                format!("Remove {named} from \u{201c}{}\u{201d}?", feature.title),
                "Remove",
            ),
        };
        let repos = keys.len();
        let then = crate::ui::confirm::Then::RemoveRepos {
            project,
            slug,
            keys,
            force: !losses.is_empty(),
            to_context,
        };
        self.ask_remove_worktrees(
            question,
            remove_repos_body(repos, &losses, to_context),
            go,
            then,
        );
    }

    /// Take repositories `keys` out of feature `slug` off the thread, as
    /// `how` says: their worktrees and branches go, and agents may go on
    /// reading their main checkouts.
    pub fn remove_repos(&mut self, project: &str, slug: &str, keys: &[String], how: RepoRemoval) {
        let RepoRemoval { force, to_context } = how;
        if !self.may_remove_repos(project, slug, keys, to_context) {
            return;
        }
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let named: Vec<String> = (keys.iter())
            .map(|k| self.repo_label(&feature, k))
            .collect();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::RemoveRepos,
            repo: None,
            what: format!(
                "Removing {} from \u{201c}{}\u{201d}",
                named.join(", "),
                feature.title
            ),
        };
        let graphs = self.running_feature_graphs(project, slug);
        let (project, slug, keys) = (project.to_owned(), slug.to_owned(), keys.to_vec());
        self.engine.feature_work(Some(busy), move |_| {
            stop_graphs(graphs);
            Done::ReposRemoved {
                results: layout::remove_repos(&feature, &keys, force),
                project,
                slug,
                to_context,
            }
        });
    }

    /// Repositories were taken out of feature `slug`, or not: those gone
    /// leave it, with a link left with none, kept.
    pub(super) fn feature_repos_removed(
        &mut self,
        project: &str,
        slug: &str,
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let labels: HashMap<String, String> = (results.iter())
            .map(|(key, _)| (key.clone(), self.repo_label(feature, key)))
            .collect();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let auto = feature.auto_title();
        let title = feature.title.clone();
        let Removed {
            gone,
            failed,
            left_out,
        } = feature.repos_removed(feature::now(), to_context, results);
        let label = |key: &String| labels.get(key).cloned().unwrap_or_else(|| key.clone());
        let named: Vec<String> = gone.iter().map(label).collect();
        let failed: Vec<String> = (failed.iter())
            .map(|(key, why)| {
                tracing::warn!("removing {key} from feature {project}/{slug}: {why}");
                format!("{}: {why}", label(key))
            })
            .collect();
        if !gone.is_empty() {
            self.save_feature(project, slug);
            crate::features::pr::review::brief_drops(project, slug, &left_out);
            self.follow_auto_title(project, slug, auto);
            self.show_success(match to_context {
                true => context_text(&named.join(", ")),
                false => format!(
                    "\u{201c}{title}\u{201d} no longer holds {}",
                    named.join(", ")
                ),
            });
            self.rebuild_feature_graphs(project, slug);
        }
        if let Some(key) = gone.first() {
            self.ui
                .overlays
                .feature_tab
                .select_repo(&self.engine.features, project, slug, key);
        }
        if !failed.is_empty() {
            self.show_error(format!("Couldn't remove {}", failed.join("; ")));
        }
        self.engine.probe_feature(project, slug);
    }

    /// Look at what removing feature `slug`'s worktrees loses, off the
    /// thread, then ask (see `ask_remove_feature`).
    pub(super) fn check_remove_feature(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
        }
        // Its own workspace closes with it; anything else in it refuses.
        if let Some(user) = self.feature_folder_in_use(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} has {user} in it; close it first",
                feature.title
            ));
        }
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
        self.engine.feature_work(Some(busy), move |_| Done::Losses {
            losses: layout::losses(&feature),
            project,
            slug,
        });
    }

    /// Ship feature `slug` of `project` as its last Ship check said, once
    /// the Ship sheet is confirmed: open its pull requests off the thread,
    /// then squash it, committed with `message` (its title and summary
    /// without one).
    pub fn ship_feature(&mut self, project: &str, slug: &str, message: Option<&str>) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let message = message.map_or_else(|| ship::squash_message(&feature), str::to_owned);
        let key = (project.to_owned(), slug.to_owned());
        let asked = self.ui.overlays.feature_tab.take_asked(&key).or_else(|| {
            let probe = self.engine.features.probes.get(&key)?.last.as_ref();
            match ship_ask(&feature, probe) {
                ShipAsk::Ready(asked) => Some(asked),
                _ => None,
            }
        });
        let Some(Asked { actions, patch }) = asked else {
            return self.show_warning(format!("Nothing to ship in \u{201c}{title}\u{201d}"));
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        let (squash, prs, pushed) = split_ship(actions);
        self.settle_ship_plan(project, slug);
        // Shipping again: what stopped it last time is past.
        self.set_ship_problem(project, slug, None);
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
        self.engine.feature_work(Some(busy), move |_| {
            let (mut ran, failed) = match still_checked(&feature, patch.as_deref()) {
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

    /// Finish feature `slug` at Ship (`unshipped`: with nothing shipped,
    /// its branch and worktrees stay), every step ticked having run.
    fn finish_ship(&mut self, project: &str, slug: &str, unshipped: bool) {
        self.settle_ship_plan(project, slug);
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(text) = feature.finish_ship(feature::now(), unshipped) else {
            return;
        };
        self.save_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        self.after_ship(project, slug);
        self.show_shipped(project, slug, text);
        self.engine.probe_feature(project, slug);
    }

    /// Squash feature `slug` (`squash`, its Squash steps) off the event
    /// loop, committed with `message`: done once its branches read as
    /// merged.
    fn start_squash(&mut self, project: &str, slug: &str, (squash, message): (&[Action], &str)) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let check = self.last_probe(project, slug).and_then(|p| p.ship.as_ref());
        let trees = ship::squash_trees(&feature, squash, check);
        if trees.is_empty() {
            tracing::warn!("shipping feature {project}/{slug}: nothing to squash into");
            let why = "none of its repositories is there to squash into".to_owned();
            self.set_ship_problem(project, slug, Some(why.clone()));
            return self.show_error(format!("Couldn't ship \u{201c}{title}\u{201d}: {why}"));
        }
        if let Some((_, dir)) = trees.iter().find(|(_, dir)| !dir.exists()) {
            let why = format!("{} is gone", short_folder(dir));
            self.set_ship_problem(project, slug, Some(why.clone()));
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
        let (squash, message) = (squash.to_vec(), message.to_owned());
        self.engine
            .feature_work(Some(busy), move |_| Done::Squashed {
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
    pub(super) fn feature_squashed(
        &mut self,
        project: &str,
        slug: &str,
        (squash, message): (&[Action], String),
        done: ship::Squashed,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let SquashEnd { hooked, failed } = feature.squashed(feature::now(), squash, done);
        for (text, layout) in hooked {
            match layout {
                true => self.show_notice(text),
                false => self.show_warning(text),
            }
        }
        self.save_feature(project, slug);
        if let Some(text) = failed {
            self.keep_squash_draft(project, slug, "", message);
            tracing::warn!("shipping feature {project}/{slug}: {text}");
            self.ship_failed(project, slug, text);
        }
        self.engine.probe_feature(project, slug);
    }

    pub(crate) fn last_probe(&self, project: &str, slug: &str) -> Option<&Probe> {
        self.engine.features.last_probe(project, slug)
    }

    /// Ship was asked for on feature `slug`: say what stops it, or ask
    /// with what shipping does, as its latest Ship check has it. With none
    /// yet, as just after it moved here, it asks once there is one.
    pub(super) fn ask_ship_feature(&mut self, project: &str, slug: &str) {
        self.ask_ship_checked(project, slug, false);
    }

    /// `ask_ship_feature`, `waited` for the check it lacked.
    pub(crate) fn ask_ship_checked(&mut self, project: &str, slug: &str, waited: bool) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let (title, branch) = (feature.title.clone(), feature.branch());
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        let key = (project.to_owned(), slug.to_owned());
        let probe = self
            .engine
            .features
            .probes
            .get(&key)
            .and_then(|p| p.last.as_ref());
        match ship_ask(&feature, probe) {
            ShipAsk::Checking if waited => self.show_warning(format!(
                "Couldn't check \u{201c}{title}\u{201d}; try again in a moment"
            )),
            ShipAsk::Checking => {
                self.engine.jobs.ship_waits.insert(key);
                self.show_notice(format!(
                    "Checking \u{201c}{title}\u{201d}: Ship asks once that is done"
                ));
                self.engine.probe_feature(project, slug);
            }
            // Held up only by a base to pull: that is offered.
            ShipAsk::Blocked(why) => match pull_first_of(&feature, probe) {
                Some((repo, base, said)) => {
                    let then = crate::ui::confirm::Then::PullBase {
                        project: project.to_owned(),
                        slug: slug.to_owned(),
                        repo: repo.clone(),
                    };
                    let body = format!("{said}\nIt moves on to origin/{base}, only fast-forward");
                    self.ask(format!("Pull {base} of {repo} first?"), body, "Pull", then);
                }
                None => self.show_warning(why),
            },
            ShipAsk::Finish(dirty) => {
                let check = probe.and_then(|p| p.ship.as_ref());
                let removing = feature.ship_plan.remove_worktrees
                    && check.is_some_and(|c| ship::removable(&feature, c));
                self.ask_finish(
                    project.to_owned(),
                    slug.to_owned(),
                    (&title, &branch),
                    (feature.repos.len(), removing),
                    &dirty,
                    self.ending_said(project, slug).filter(|_| !removing),
                );
            }
            ShipAsk::AllRan if feature.status == Status::Done => self.show_notice(format!(
                "Every step ticked of \u{201c}{title}\u{201d} ran already"
            )),
            ShipAsk::AllRan => self.finish_ship(project, slug, false),
            ShipAsk::Ready(asked) => {
                let check = probe.and_then(|p| p.ship.as_ref());
                let running = (self.engine.retro_due(project, slug))
                    .then(|| self.ending_running(project, slug));
                let retro_on = self.engine.retro_setting(&feature) != crate::projects::Retro::Off;
                let (steps, squashes) =
                    ship_steps(&feature, &asked, check, running.as_deref(), retro_on);
                self.ui.overlays.feature_tab.keep_asked(key, asked);
                if !squashes {
                    return self.ask_ship(
                        project.to_owned(),
                        slug.to_owned(),
                        &title,
                        &branch,
                        &steps,
                    );
                }
                // Its commit message is asked with it: git takes it from there.
                let (heading, about) = crate::ui::confirm::ship_question(&title, &branch, &steps);
                let message = ship::squash_message(&feature);
                let ship = crate::features::stages::finding_dialog::Squash::Ship;
                self.ask_squash_message(project, slug, "", heading, about, message, ship);
            }
        }
    }

    /// The pull requests of feature `slug` are open, or some are and the
    /// rest failed: they are kept, and once all are open, Ship is done
    /// (on the code whose patch-id is `patch`), unless a squash goes on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn feature_shipped(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<&str>,
        squash: (&[Action], &str),
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    ) {
        let ok = result.is_ok();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let squashing = !squash.0.is_empty();
        let shipped = feature.shipped(feature::now(), patch, squashing, pushed, ran, result);
        self.save_feature(project, slug);
        if ok && squashing {
            self.start_squash(project, slug, squash);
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
                self.feature_cursor_to_current_of(project, slug);
                if done {
                    self.after_ship(project, slug);
                }
                self.show_shipped(project, slug, text);
            }
        }
        self.engine.probe_feature(project, slug);
    }

    /// Feature `slug` is shipped or finished, whichever way: what it runs
    /// stops, its sandbox, checks and agents (here and on other machines).
    /// Then its worktrees go, or its workspace closes, as its ticks say; kept
    /// open, every tab but the feature tab closes.
    pub(crate) fn after_ship(&mut self, project: &str, slug: &str) {
        self.keep_memory(project, slug);
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let plan = feature.ship_plan.clone();
        if feature.sandbox.is_some() {
            self.finish_stop(
                project,
                slug,
                crate::features::stages::gerdr_sandbox::StopFor::Remove,
            );
        }
        crate::panes::launch::remove_sandbox_profiles(project, slug);
        self.flow_act::<bool>(project, slug, crate::flow::Act::HaltChecks { index: None });
        if let Some(mut feature) = self.feature(project, slug).cloned() {
            // Its sandbox went its own way just now.
            feature.sandbox = None;
            self.close_machine_panes_of(&feature);
        }
        // The retro's tab opens before the others close, its workspace kept:
        // herdr ends a workspace with its last tab, and the retro's with it.
        let open =
            (self.feature_workspace(project, slug)).map_or(0, |w| self.workspaces[w].tabs.len());
        let (retro, closes) = after_ship_closes(&plan, self.engine.retro_due(project, slug));
        if retro {
            self.flow_act::<()>(project, slug, crate::flow::Act::StartRetro { sent: None });
        }
        match closes {
            Some(Closes::Worktrees) => self.check_removing_after_ship(project, slug),
            Some(Closes::Tabs) => self.close_feature_tabs(project, slug, open),
            None => {}
        }
    }

    /// Shipped multi-repository feature `slug`'s memory that spans its
    /// repositories goes into the project's home folder, off the UI thread
    /// (`feature::memory`). Not for a feature finished without shipping.
    fn keep_memory(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let unshipped = (feature.marks.get(&Stage::Ship))
            .is_some_and(|m| m.note == super::ship_page::FINISHED_UNSHIPPED);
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
        let title = self.engine.projects.names(feature).home;
        let message = format!("Project memory from feature {}", feature.title);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.engine.feature_work(None, move |_| Done::MemoryKept {
            result: feature::memory::apply(&root, &data, &title, &repos, &message),
            project,
            slug,
        });
    }

    /// The tick removing the worktrees holds only as long as what is ticked
    /// merges everything: settled before shipping, as a route may have
    /// changed since it was ticked.
    fn settle_ship_plan(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let check = (self.engine.features.probes.get(&key))
            .and_then(|p| p.last.as_ref())
            .and_then(|p| p.ship.clone());
        let Some(check) = check else {
            return;
        };
        let settled = (self.feature_mut(project, slug)).is_some_and(|f| f.settle_ship_plan(&check));
        if settled {
            self.save_feature(project, slug);
        }
    }

    /// Feature `slug`'s tick was to remove its worktrees: with nothing to
    /// lose they go at once, as asked; else it asks, naming what would.
    fn check_removing_after_ship(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if let Some(user) = self.feature_folder_in_use(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} has {user} in it; close it, then remove its worktrees",
                feature.title
            ));
        }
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
        self.engine
            .feature_work(Some(busy), move |_| Done::ShippedLosses {
                losses: layout::losses(&feature),
                project,
                slug,
            });
    }

    /// Finish feature `slug` with nothing shipped, once asked: Ship is done,
    /// its branch and worktrees stay.
    pub fn finish_unshipped(&mut self, project: &str, slug: &str) {
        if !self
            .engine
            .features
            .ship_plan_open(&mut ui!(self), &self.engine.jobs, project, slug)
        {
            return;
        }
        self.finish_ship(project, slug, true);
    }

    /// Send repository `repo` of feature `slug` the way `route` says.
    pub(super) fn set_ship_route(&mut self, project: &str, slug: &str, repo: &str, route: Route) {
        if !self
            .engine
            .features
            .ship_plan_open(&mut ui!(self), &self.engine.jobs, project, slug)
        {
            return;
        }
        if let Some(plan) = self.engine.features.ship_repo_plan(project, slug, repo) {
            plan.route = route;
            self.save_feature(project, slug);
        }
    }

    /// Tick pushing the base of repository `repo` of feature `slug`, merged
    /// here only, then ask to ship it as any tick is.
    pub(super) fn push_merged_base(&mut self, project: &str, slug: &str, repo: &str) {
        let ticked = (self.feature(project, slug))
            .and_then(|f| f.ship_plan.repos.get(repo))
            .is_some_and(|plan| plan.ticked(ShipStep::PushBase));
        if !ticked {
            self.tick_ship_step(project, slug, repo, ShipStep::PushBase);
        }
        self.ask_ship_feature(project, slug);
    }

    /// Flip tick `step` of repository `repo` of feature `slug`.
    pub(super) fn tick_ship_step(&mut self, project: &str, slug: &str, repo: &str, step: ShipStep) {
        if !self
            .engine
            .features
            .ship_plan_open(&mut ui!(self), &self.engine.jobs, project, slug)
        {
            return;
        }
        if let Some(plan) = self.engine.features.ship_repo_plan(project, slug, repo) {
            plan.toggle(step);
            self.save_feature(project, slug);
        }
    }

    /// Flip a tick of what follows shipping feature `slug`.
    pub(super) fn tick_ship_after(&mut self, project: &str, slug: &str, after: ShipAfter) {
        if !self
            .engine
            .features
            .ship_plan_open(&mut ui!(self), &self.engine.jobs, project, slug)
        {
            return;
        }
        let key = (project.to_owned(), slug.to_owned());
        let check = (self.engine.features.probes.get(&key))
            .and_then(|p| p.last.as_ref())
            .and_then(|p| p.ship.clone());
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        match feature.tick_ship_after(after, check.as_ref()) {
            Ok(()) => self.save_feature(project, slug),
            Err(why) => self.show_warning(why.into()),
        }
    }

    /// Ask before removing feature `slug`'s worktrees, naming what goes
    /// with them.
    pub(super) fn ask_remove_feature(
        &mut self,
        project: String,
        slug: String,
        losses: Vec<String>,
    ) {
        let Some(feature) = self.feature(&project, &slug) else {
            return;
        };
        let RemovalQuestion {
            question,
            go,
            mut lines,
            abandon,
        } = feature.removal_question(&losses);
        if let Some(w) = self.feature_workspace(&project, &slug) {
            let running = self.workspace_running(w);
            lines.push(crate::features::workspace::closing_text(&running));
        }
        lines.push("Restore brings it back: its toast, or Find and switch".to_owned());
        let body = format!("{}.", lines.join(".\n"));
        let force = !losses.is_empty();
        let then = crate::ui::confirm::Then::RemoveFeature {
            project,
            slug,
            abandon,
            force,
        };
        self.ask_remove_worktrees(question, body, go, then);
    }

    /// Remove feature `slug`'s worktrees off the thread as `how` says: with
    /// what they lose or not, then marking it abandoned or not.
    pub fn remove_feature(&mut self, project: &str, slug: &str, how: FeatureRemoval) {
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
        // Its sandbox goes with it: nothing else would ever stop it.
        let sandbox = self
            .feature_mut(project, slug)
            .and_then(|f| f.sandbox.take());
        if sandbox.is_some() {
            self.save_feature(project, slug);
        }
        let removal = sandbox
            .as_ref()
            .map(|run| self.sandbox_removal(&feature, run));
        // What its worktrees left outside them goes with them (`workflow.cleanup`).
        let cleanup = self
            .engine
            .projects
            .workflows(&feature, |w| w.cleanup.clone());
        let venv = self.engine.feature_venv(project, slug);
        let cleanup_log =
            crate::feature::setup::cleanup_log_path(&feature::store::dir(None, project, slug));
        // Its agents on other machines go with its tabs.
        self.close_machine_panes_of(&feature);
        // It can come back as it was, abandoned too: with these.
        let tabs =
            (self.feature_workspace(project, slug)).map_or_else(Vec::new, |w| self.kept_tabs(w));
        let (project, slug) = (project.to_owned(), slug.to_owned());
        // Its workspace closes first, its terminals gone before its
        // worktrees go.
        let (p, s) = (project.clone(), slug.clone());
        self.close_feature_workspace_then(&p, &s, move |gerdr| {
            let graphs = gerdr.running_feature_graphs(&project, &slug);
            gerdr.engine.feature_work(Some(busy), move |_| {
                stop_graphs(graphs);
                if let Some(removal) = &removal {
                    removal.go();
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
                Done::Removed {
                    result,
                    project,
                    slug,
                    abandon,
                    heads,
                    tabs,
                    cleanup: cleaned,
                }
            });
        });
    }

    /// `workflow.cleanup` failed for feature `slug` as `failed` says: what
    /// its worktrees left outside them waits for the user, and the log
    /// says what its commands printed.
    fn cleanup_failed(&mut self, project: &str, slug: &str, failed: &str) {
        tracing::warn!("cleaning up after feature {project}/{slug}: {failed}");
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        feature.log(feature::now(), format!("cleanup failed: {failed}"));
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let log =
            crate::feature::setup::cleanup_log_path(&feature::store::dir(None, project, slug));
        self.show_warning(format!(
            "Cleanup of \u{201c}{title}\u{201d} failed: {failed}; its output is in {}",
            crate::sys::paths::display(&log, crate::home_dir().as_deref(), 60)
        ));
    }

    pub(super) fn feature_removed(
        &mut self,
        project: &str,
        slug: &str,
        abandon: bool,
        result: Result<(), String>,
        (heads, tabs): (Vec<feature::KeptHead>, Vec<serde_json::Value>),
        cleanup: Vec<String>,
    ) {
        if !cleanup.is_empty() {
            self.cleanup_failed(project, slug, &cleanup.join("; "));
        }
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        if let Err(why) = result {
            tracing::warn!("removing the worktrees of feature {project}/{slug}: {why}");
            return self.show_error(format!(
                "Couldn't remove the worktrees of \u{201c}{title}\u{201d}: {why}"
            ));
        }
        let now = feature::now();
        forget_problems_of(&title);
        if abandon {
            feature.status = Status::Abandoned;
            feature.log(now, "abandoned");
            crate::panes::launch::remove_sandbox_profiles(project, slug);
        } else {
            feature.log(now, "worktrees removed");
        }
        self.save_feature(project, slug);
        if abandon || !heads.is_empty() {
            self.note_after_ship(project, slug, feature::AfterStep::Remove, tabs, heads);
        }
        // Abandoned, it closed as it was saved.
        if !abandon {
            self.ai_work_close(project, slug);
        }
        let text = match abandon {
            true => format!("Abandoned \u{201c}{title}\u{201d}"),
            false => format!("Removed the worktrees of \u{201c}{title}\u{201d}"),
        };
        self.show_removed(project, slug, text, abandon);
        if abandon {
            self.engine.free_abandoned_retros();
        }
        if let Some(feature) = self.feature(project, slug).cloned() {
            self.forget_on_machines(&feature);
        }
    }
}

/// What the feature's log and a toast say of a commit hook changing the
/// squash into repository `key`'s base, as `hooked` found.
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
