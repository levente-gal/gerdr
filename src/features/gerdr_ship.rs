//! `Gerdr`'s side of taking repositories out, shipping and removing a feature.

use super::*;
use crate::features::shipping::change::ShipChange;
use crate::features::shipping::run::ShipRun;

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

    /// Take repositories `keys` out of feature `slug`, as `how` says: the
    /// flow daemon takes their worktrees and branches away, and agents may
    /// go on reading their main checkouts.
    pub fn remove_repos(&mut self, project: &str, slug: &str, keys: &[String], how: RepoRemoval) {
        if !self.may_remove_repos(project, slug, keys, how.to_context) {
            return;
        }
        let run = ShipRun::RemoveRepos {
            keys: keys.to_vec(),
            how,
        };
        self.ship_run(project, slug, run);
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
            let probe = self.engine.view.features.probes.get(&key)?.last.as_ref();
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
        let asked = Asked { actions, patch };
        let run = ShipRun::Ship { asked, message };
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::ShipRun { run: Box::new(run) },
        );
    }

    /// Finish feature `slug` at Ship (`unshipped`: with nothing shipped,
    /// its branch and worktrees stay), every step ticked having run.
    fn finish_ship(&mut self, project: &str, slug: &str, unshipped: bool) {
        let run = ShipRun::Finish { unshipped };
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::ShipRun { run: Box::new(run) },
        );
    }

    pub(crate) fn last_probe(&self, project: &str, slug: &str) -> Option<&Probe> {
        self.engine.view.features.last_probe(project, slug)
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
            .view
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
                self.probe_feature(project, slug);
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
                let running = (self
                    .engine
                    .view
                    .retro_due(&self.engine.projects, project, slug))
                .then(|| self.ending_running(project, slug));
                let retro_on =
                    self.engine.projects.retro_setting(&feature) != crate::projects::Retro::Off;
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

    /// Finish feature `slug` with nothing shipped, once asked: Ship is done,
    /// its branch and worktrees stay.
    pub fn finish_unshipped(&mut self, project: &str, slug: &str) {
        let busy = self.engine.feature_busy(project, slug);
        if !self
            .engine
            .view
            .features
            .ship_plan_open(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        self.finish_ship(project, slug, true);
    }

    /// Send repository `repo` of feature `slug` the way `route` says.
    pub(super) fn set_ship_route(&mut self, project: &str, slug: &str, repo: &str, route: Route) {
        let busy = self.engine.feature_busy(project, slug);
        if !self
            .engine
            .view
            .features
            .ship_plan_open(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        let repo = repo.to_owned();
        self.ship_change::<()>(project, slug, ShipChange::Route { repo, route });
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
        let busy = self.engine.feature_busy(project, slug);
        if !self
            .engine
            .view
            .features
            .ship_plan_open(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        let repo = repo.to_owned();
        self.ship_change::<()>(project, slug, ShipChange::Step { repo, step });
    }

    /// Flip a tick of what follows shipping feature `slug`.
    pub(super) fn tick_ship_after(&mut self, project: &str, slug: &str, after: ShipAfter) {
        let busy = self.engine.feature_busy(project, slug);
        if !self
            .engine
            .view
            .features
            .ship_plan_open(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        self.ship_change::<()>(project, slug, ShipChange::After { after });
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

    /// Remove feature `slug`'s worktrees as `how` says: its workspace
    /// closes first, its terminals gone before its worktrees go, and the
    /// flow daemon takes them away with what they lose or not, then marks
    /// it abandoned or not.
    pub fn remove_feature(&mut self, project: &str, slug: &str, how: FeatureRemoval) {
        if self.feature(project, slug).is_none() {
            return;
        }
        // It can come back as it was, abandoned too: with these.
        let tabs =
            (self.feature_workspace(project, slug)).map_or_else(Vec::new, |w| self.kept_tabs(w));
        let (p, s) = (project.to_owned(), slug.to_owned());
        self.close_feature_workspace_then(project, slug, move |gerdr| {
            let run = ShipRun::Remove { how, tabs };
            let act = crate::flow::Act::ShipRun { run: Box::new(run) };
            gerdr.flow_act::<()>(&p, &s, act);
        });
    }

    /// Feature `slug` shipped with its worktrees ticked to go
    /// (`Effect::RemoveAfterShip`): with nothing to lose they go at once,
    /// as asked; else it asks, naming what would.
    pub(crate) fn remove_after_ship(&mut self, project: String, slug: String, losses: Vec<String>) {
        let Some(feature) = self.feature(&project, &slug) else {
            return;
        };
        if let Some(user) = self.feature_folder_in_use(&project, &slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} has {user} in it; close it, then remove its worktrees",
                feature.title
            ));
        }
        match losses.is_empty() {
            true => {
                let how = FeatureRemoval {
                    abandon: false,
                    force: false,
                };
                self.remove_feature(&project, &slug, how)
            }
            false => self.ask_remove_feature(project, slug, losses),
        }
    }

    /// Feature `slug`'s worktrees went (`Effect::FeatureRemoved`).
    pub(crate) fn feature_removed(
        &mut self,
        project: &str,
        slug: &str,
        title: &str,
        text: String,
        abandoned: bool,
    ) {
        forget_problems_of(title);
        self.show_removed(project, slug, text, abandoned);
    }
}

impl crate::flow::engine::Engine {
    /// Take repositories `keys` out of feature `slug` off the thread, as
    /// `how` says: their worktrees and branches go.
    pub(crate) fn remove_repos_now(
        &mut self,
        project: &str,
        slug: &str,
        keys: Vec<String>,
        how: RepoRemoval,
    ) {
        let RepoRemoval { force, to_context } = how;
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
        }
        let names = self.projects.names(&feature);
        let named: Vec<String> = (keys.iter())
            .map(|k| {
                feature
                    .repo(k)
                    .map_or_else(|| k.clone(), |r| names.label(r))
            })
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
        let graphs = (self.jobs.graphs)
            .get(&(project.to_owned(), slug.to_owned()))
            .cloned();
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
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
    pub(crate) fn feature_repos_removed(
        &mut self,
        project: &str,
        slug: &str,
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let names = self.projects.names(feature);
        let labels: HashMap<String, String> = (results.iter())
            .map(|(key, _)| {
                let label = (feature.repo(key)).map_or_else(|| key.clone(), |r| names.label(r));
                (key.clone(), label)
            })
            .collect();
        let auto = feature.auto_title();
        let title = feature.title.clone();
        let change = ShipChange::ReposRemoved {
            to_context,
            results,
        };
        let removed = self.shipped_change::<Option<Removed>>(project, slug, change);
        let Some(Removed {
            gone,
            failed,
            left_out,
        }) = removed
        else {
            return;
        };
        let label = |key: &String| labels.get(key).cloned().unwrap_or_else(|| key.clone());
        let named: Vec<String> = gone.iter().map(label).collect();
        let failed: Vec<String> = (failed.iter())
            .map(|(key, why)| {
                tracing::warn!("removing {key} from feature {project}/{slug}: {why}");
                format!("{}: {why}", label(key))
            })
            .collect();
        if !gone.is_empty() {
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
            self.out.push(crate::flow::engine::Effect::SelectRepo {
                project: project.to_owned(),
                slug: slug.to_owned(),
                key: key.clone(),
            });
        }
        if !failed.is_empty() {
            self.show_error(format!("Couldn't remove {}", failed.join("; ")));
        }
        self.probe_feature(project, slug);
    }

    /// Review `slug`'s title follows its pull requests while it was the one
    /// they gave it (`auto`, before the change): retitled, a desktop's
    /// workspace follows.
    pub(crate) fn follow_auto_title(&mut self, project: &str, slug: &str, auto: Option<String>) {
        let Some(f) = self.feature(project, slug) else {
            return;
        };
        let new = f.auto_title();
        if auto.is_some_and(|a| a == f.title)
            && let Some(new) = new.filter(|n| *n != f.title)
        {
            let change = crate::features::pr::change::PrChange::Title { title: new.clone() };
            let old: String =
                serde_json::from_value(self.change_pr(project, slug, change)).unwrap_or_default();
            self.out.push(crate::flow::engine::Effect::ReviewRetitled {
                slug: slug.to_owned(),
                old,
                title: new,
            });
        }
    }

    /// Build feature `slug`'s code graphs again, its repositories having
    /// changed; a build running now read the old ones, so this one follows it.
    pub(crate) fn rebuild_feature_graphs(&mut self, project: &str, slug: &str) {
        if self.busy_with(project, slug, Job::Graph).is_some() {
            let key = (project.to_owned(), slug.to_owned());
            self.jobs.graphs_again.insert(key);
            return;
        }
        self.refresh_feature_graphs(project, slug, false);
    }
}
