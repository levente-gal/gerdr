//! The stage flow of `features::shipping::conflicts`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::flow::acted;
use crate::features::shipping::conflicts::*;
use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{
        self, Resolving, Stage, Taking, UpdateWay,
        agents::{command_line, with_prompt},
        ship::{self, MergeBegun, Resolution},
        store,
    },
    features::{
        Busy, Job, prompts,
        stages::agents::{vars, write_prompt},
    },
};

impl crate::flow::engine::Engine {
    /// Take on the conflicts of every repository of feature `slug` with
    /// its base, at once, or of repository `only`: `planning`, an agent
    /// plans their resolution and changes nothing; else gerdr starts the
    /// merges and an agent resolves them. Resolving as planned takes on the
    /// plan's repositories.
    pub(in crate::flow) fn resolve_conflicts(
        &mut self,
        project: &str,
        slug: &str,
        planning: bool,
        only: Option<&str>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        // One take at a time: resolving as planned goes on from the plan.
        let going = feature.shipping.resolving.as_ref();
        if let Some(r) = going.filter(|r| !r.planning) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is taking on the conflicts of {} already",
                r.names()
            ));
        }
        if let Err(why) = self.view.summary_agent(&self.projects, &feature) {
            return self.show_warning(format!("Couldn't take the conflicts on: {why}"));
        }
        let bases = (self.view.features.last_probe(project, slug)).map(|p| p.bases.clone());
        let known = |key: &str| {
            (bases.as_ref().and_then(|b| b.get(key)))
                .map(|b| b.conflicts.clone())
                .unwrap_or_default()
        };
        let repos: Vec<(String, Vec<String>)> = match going {
            Some(r) => (r.repos.iter())
                .map(|t| (t.repo.clone(), known(&t.repo)))
                .collect(),
            None => (feature.repos.iter())
                .map(|r| r.key())
                .map(|key| {
                    let files = known(&key);
                    (key, files)
                })
                .filter(|(key, files)| !files.is_empty() && only.is_none_or(|o| o == key))
                .collect(),
        };
        if repos.is_empty() {
            return self.show_warning(format!(
                "Nothing of \u{201c}{title}\u{201d} conflicts with its base now"
            ));
        }
        let only = (repos.len() == 1).then(|| repos[0].0.clone());
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Ship,
            repo: only,
            what: format!("Taking on the conflicts of \u{201c}{title}\u{201d}"),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let (begun, failed) = begin_all(&feature, repos, planning);
            Done::ConflictsBegun {
                project,
                slug,
                planning,
                begun,
                failed,
            }
        });
    }

    /// The merges for the conflicts of `begun`'s repositories started, or
    /// the plan of them is to be written: one agent takes them on in a tab.
    /// `failed`: why the rest didn't start.
    pub(in crate::flow) fn conflicts_begun(
        &mut self,
        project: &str,
        slug: &str,
        planning: bool,
        begun: Vec<(String, MergeBegun)>,
        failed: Option<String>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        if let Some(why) = failed {
            tracing::warn!("taking on the conflicts of {project}/{slug}: {why}");
            self.show_error(format!(
                "Couldn't take on the conflicts of \u{201c}{title}\u{201d}: {why}"
            ));
        }
        if begun.is_empty() {
            return;
        }
        let data = store::dir(None, project, slug);
        // Resolving as planned stays the plan's turn; else a new one.
        let n = match feature.shipping.resolving.as_ref() {
            Some(r) if r.planning && !planning => r.n,
            _ => next_turn(&data),
        };
        let repos: Vec<Taking> = (begun.into_iter())
            .map(|(repo, b)| Taking {
                repo,
                onto: b.onto,
                onto_sha: b.onto_sha,
                before: b.before,
                files: b.files,
            })
            .collect();
        let mut resolving = Resolving {
            at: feature::now(),
            repos,
            agent: String::new(),
            pane: None,
            n,
            planning,
            nudged: false,
        };
        let names = resolving.names();
        // They merged cleanly after all: the next read finds them done.
        if !planning && resolving.repos.iter().all(|t| t.files.is_empty()) {
            return self.set_resolving(project, slug, resolving, "Merged cleanly");
        }
        // The merges are under way: kept now, so they can be stopped
        // whatever comes of the agent.
        if !planning {
            let what = format!("Merges into {names} started for their conflicts");
            self.set_resolving(project, slug, resolving.clone(), &what);
        }
        let (agent, base) = match self.view.summary_agent(&self.projects, &feature) {
            Ok(pick) => pick,
            Err(why) => return self.show_warning(format!("Couldn't take the conflicts on: {why}")),
        };
        let dirs: Vec<(String, String)> = (resolving.repos.iter())
            .filter_map(|t| {
                let dir = feature.repo(&t.repo)?.worktree.display().to_string();
                Some((t.repo.clone(), dir))
            })
            .collect();
        let to_do: Vec<&Taking> = (resolving.repos.iter())
            .filter(|t| planning || !t.files.is_empty())
            .collect();
        // One repository: its agent works in its worktree; more, in the
        // feature's folder over them all.
        let dir = match to_do.as_slice() {
            [one] => match feature.repo(&one.repo) {
                Some(repo) => repo.worktree.clone(),
                None => return,
            },
            _ => feature.dir.clone(),
        };
        let names_vars = self.projects.names(&feature);
        let mut values = vars(&feature, &names_vars, &data, Stage::Ship);
        self.projects.sandbox_var(&feature, &mut values);
        values.insert(
            "conflicts.repos".into(),
            listed(&resolving.repos, &dirs, planning),
        );
        let plan = resolving.plan(&data);
        let followed = if !planning && plan.exists() {
            format!(
                "Follow the plan at {}, as the user reviewed it.\n",
                plan.display()
            )
        } else {
            String::new()
        };
        values.insert("conflicts.plan".into(), followed);
        values.insert("conflicts.plan_path".into(), plan.display().to_string());
        let questions = resolving.questions(&data);
        values.insert(
            "conflicts.questions".into(),
            questions.display().to_string(),
        );
        let template = if planning {
            "conflicts-plan"
        } else {
            "conflicts"
        };
        let text = match prompts::render_builtin(template, &values) {
            Ok(text) => text,
            Err(err) => {
                return self.show_error(format!("Couldn't write the conflicts prompt: {err}"));
            }
        };
        let prompt = match write_prompt(&data, &format!("{template}-{n}.md"), &text) {
            Ok(prompt) => prompt,
            Err(why) => {
                tracing::warn!("{why}");
                return self.show_error(why);
            }
        };
        let line = command_line(&base, &prompt, &feature.agent_dirs_for(&base, &data));
        let command = with_prompt(&line, &format!("Read {} and follow it.", prompt.display()));
        let tab = crate::features::stages::agents::conflicts_tab_label(&agent);
        let pane = match self.open_feature_tab(&feature, &tab, &dir, &command) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("opening the conflicts agent of {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't open the conflicts agent: {why}"));
            }
        };
        resolving.agent = agent.clone();
        resolving.pane = Some(pane);
        // Its agent too, now.
        let what = match planning {
            true => format!("{agent} plans the resolution of the conflicts in {names}"),
            false => format!("{agent} resolves the conflicts in {names}"),
        };
        self.set_resolving(project, slug, resolving, &what);
        self.show_success(format!("\u{201c}{title}\u{201d}: {what}"));
    }

    /// Keep `resolving` on feature `slug`, logging `what`.
    fn set_resolving(&mut self, project: &str, slug: &str, resolving: Resolving, what: &str) {
        let what = what.to_owned();
        self.change_ship(project, slug, ShipChange::Resolving { resolving, what });
        self.probe_feature(project, slug);
    }

    /// Stop the conflicts feature `slug`'s agent takes on, once asked: the
    /// merge is aborted off the thread.
    pub(in crate::flow) fn stop_resolving(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Ship,
            repo: None,
            what: format!("Stopping the merge of \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::ResolvingStopped {
            result: ship::abort_conflict_merge(&feature),
            project,
            slug,
        });
    }

    /// The merges feature `slug`'s agent resolved were aborted, or weren't;
    /// those `committed` already stay, and the next read takes them back
    /// to Verify.
    pub(in crate::flow) fn resolving_stopped(
        &mut self,
        project: &str,
        slug: &str,
        result: Result<Vec<String>, String>,
    ) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let committed = match result {
            Ok(committed) => committed,
            Err(why) => {
                tracing::warn!("stopping the merge of {project}/{slug}: {why}");
                return self.show_error(why);
            }
        };
        let change = acted::ShipResolvingStopped { committed };
        let stopped = self.changed(project, slug, change);
        self.probe_feature(project, slug);
        // Some committed already: the read that follows takes them back to
        // Verify, and says so.
        if !stopped {
            return;
        }
        self.show_success(format!(
            "Stopped taking on the conflicts of \u{201c}{title}\u{201d}"
        ));
    }
}

impl crate::flow::engine::Engine {
    /// A read of feature `slug` found its conflicts as `found`, its code
    /// `patch`'s: once no merge is under way any more, each committed one
    /// takes it back to Verify; an aborted one ends there. Says whether it
    /// took the code on, so the marks needn't go.
    pub(in crate::flow) fn resolution_read(
        &mut self,
        project: &str,
        slug: &str,
        found: &Resolution,
        patch: Option<&str>,
    ) -> bool {
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        let Some(resolving) = feature.shipping.resolving.clone() else {
            return false;
        };
        // Read for another take: old by now.
        let other = found.at != resolving.at || found.planning != resolving.planning;
        if other || resolving.planning || found.merging() {
            return false;
        }
        let title = feature.title.clone();
        let now = feature::now();
        feature.shipping.resolving = None;
        let mut resolved = Vec::new();
        let mut stopped = Vec::new();
        for t in &resolving.repos {
            // Committed: the base is in.
            let Some(f) = found
                .of(&t.repo)
                .filter(|f| f.took_in && f.head != t.before)
            else {
                stopped.push(t.repo.clone());
                continue;
            };
            let update = feature::BaseUpdate {
                at: now,
                repo: t.repo.clone(),
                way: UpdateWay::Merge,
                onto: t.onto.clone(),
                onto_sha: t.onto_sha.clone(),
                before: t.before.clone(),
                after: f.head.clone(),
            };
            feature.log(now, format!("Conflicts in {} resolved", t.repo));
            feature.updated_from_base(update, patch, now);
            resolved.push(t.repo.clone());
        }
        let (resolved, stopped) = (resolved.join(", "), stopped.join(", "));
        if !stopped.is_empty() {
            feature.log(
                now,
                format!("Conflicts in {stopped}: the merge was stopped"),
            );
        }
        self.save_feature(project, slug);
        if resolved.is_empty() {
            self.show_warning(format!(
                "\u{201c}{title}\u{201d}: the merge in {stopped} was stopped before it was committed"
            ));
            return false;
        }
        self.feature_cursor_to_current_of(project, slug);
        match stopped.is_empty() {
            true => self.show_success(format!(
                "\u{201c}{title}\u{201d}: the conflicts in {resolved} are resolved; back to Verify"
            )),
            false => self.show_warning(format!(
                "\u{201c}{title}\u{201d}: the conflicts in {resolved} are resolved, the merge in \
                 {stopped} was stopped; back to Verify"
            )),
        }
        let key = (project.to_owned(), slug.to_owned());
        if !self.jobs.build.verifying.contains(&key) {
            self.recheck(project, slug);
        }
        true
    }
}
