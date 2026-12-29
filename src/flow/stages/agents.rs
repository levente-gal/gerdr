//! The stage flow of `features::stages::agents`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::agents::*;
use std::{path::Path, time::Instant};
use crate::{
    agents,
    agents::integrations::by_command,
    ai_work::SendKind,
    feature::{
        self, Feature, Stage, Status,
        agents::{
            StageRun, Stop, command_line, needs, resume_line, run_needs, session_file, with_prompt,
        },
        artifacts,
        run::{Next, Phase, Starting},
        store, verify,
        watch::Seen,
    },
    features::prompts::{self, render::Vars},
    flow::{
        agent_pane::AgentPane,
        watching::{Call, Pane, Sight, Watches},
    },
    machines::work::{Placed, StartKind},
};

impl crate::flow::engine::Engine {
    /// The tab of `stage`'s agent of feature `slug` is gone: its run
    /// forgets it.
    // Called from outside flow: machines::work.
    pub(crate) fn forget_pane(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(r) = f.runs.get_mut(&stage)
        {
            r.pane = None;
            f.log(
                feature::now(),
                format!("{} agent's tab closed", stage.label()),
            );
            self.save_feature(project, slug);
        }
    }
}

impl crate::flow::engine::Engine {
    /// Run `stage` of feature `slug` with agent `name` from its next start
    /// on; none: the one it gets anyway.
    // Called from outside flow: features::gerdr_starting.
    pub(crate) fn pick_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        name: Option<String>,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        match name {
            Some(name) => feature.stage_agents.insert(stage, name),
            None => feature.stage_agents.remove(&stage),
        };
        self.save_feature(project, slug);
    }

    /// Start `stage`'s `agent` on `value` of `kind` (none: its own default)
    /// from its next start on.
    pub(in crate::flow) fn set_stage_pick(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        agent: &str,
        kind: PickKind,
        value: Option<String>,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        put_pick(feature, stage, agent, kind, value);
        self.save_feature(project, slug);
    }
}

impl crate::flow::engine::Engine {
    /// Note in feature `slug`'s history, once, that run `n` of `stage`'s agent
    /// left its tab: where AI work's stats end the run, not when the next
    /// thing happens.
    fn log_exited(&mut self, project: &str, slug: &str, stage: Stage, n: u32) {
        let line = crate::ai_work::exited_line(stage, n);
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if f.history.iter().rev().any(|e| e.what == line) {
            return;
        }
        f.log(feature::now(), line);
        self.save_feature(project, slug);
    }

    /// Note in feature `slug`'s history that `stage`'s agent couldn't
    /// start, `why`: the toast goes, the activity keeps it.
    fn log_not_started(&mut self, project: &str, slug: &str, stage: Stage, why: &str) {
        if let Some(f) = self.feature_mut(project, slug) {
            let what = format!("{} agent couldn't start: {why}", stage.label());
            f.log(feature::now(), what);
            self.save_feature(project, slug);
        }
    }

    /// The line that tells own agent `n` of `feature` what the feature is,
    /// and `task` if it has one: its prompt written to the feature's data
    /// folder, as stage agents' are.
    fn own_agent_prompt(
        &self,
        feature: &Feature,
        project: &str,
        slug: &str,
        n: u32,
        task: Option<OwnTask>,
    ) -> Result<String, String> {
        let data = store::dir(None, project, slug);
        let stage = feature.current().unwrap_or(Stage::Ship);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert("stage".into(), stage.label().to_owned());
        let template = task
            .as_ref()
            .map_or("agent".to_owned(), |t| t.template.clone());
        values.extend(task.into_iter().flat_map(|t| t.vars));
        let text = prompts::render_builtin(&template, &values)
            .map_err(|err| format!("Couldn't write the agent's prompt: {err}"))?;
        let prompt = write_prompt(&data, &format!("agent-{n}.md"), &text)?;
        self.start_line(feature, project, slug, stage, &prompt)
            .map_err(|err| format!("Couldn't write the agent's prompt: {err}"))
    }

    /// Whether Build of feature `slug` starts a fresh agent per milestone.
    /// It applies from the next milestone on: an agent at work goes on.
    pub(in crate::flow) fn set_fresh_milestones(&mut self, project: &str, slug: &str, fresh: bool) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.fresh_milestones != fresh {
            feature.fresh_milestones = fresh;
            self.save_feature(project, slug);
        }
    }

    /// Whether the fixes of feature `slug` go to a fresh Build agent each
    /// round, or to the one open. It applies from the next fixes sent.
    pub(in crate::flow) fn set_fresh_fixes(&mut self, project: &str, slug: &str, fresh: bool) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.fresh_fixes != fresh {
            feature.fresh_fixes = fresh;
            self.save_feature(project, slug);
        }
    }

    /// The agent Discover of `feature` starts, as its page picked it, with
    /// its picked model: its name and command. Why none, for an agent gerdr
    /// can't hand a prompt as it starts (OpenCode).
    pub(in crate::flow) fn discover_agent(
        &self,
        feature: &Feature,
    ) -> Result<(String, String), String> {
        let stage = Stage::Discover;
        let workflow = self.projects.project(&feature.project).map(|p| &p.workflow);
        match stage_pick(feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) if by_command(&base).adds_dirs() => {
                let base = with_picks(feature, stage, &agent, &base);
                Ok((agent, base))
            }
            Pick::Agent(agent, _) => Err(format!(
                "gerdr can't hand {agent} its question: pick Claude Code, Codex or Cursor for Discover"
            )),
            Pick::NoCli => Err("No coding agent CLI is installed".into()),
            Pick::Refused(why) => Err(why),
        }
    }

    /// The line that tells `stage`'s agent to do what `prompt` says.
    pub(in crate::flow) fn start_line(
        &self,
        feature: &Feature,
        project: &str,
        slug: &str,
        stage: Stage,
        prompt: &Path,
    ) -> Result<String, String> {
        let data = store::dir(None, project, slug);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert("prompt.path".into(), prompt.display().to_string());
        let line = prompts::render_builtin("start", &values).map_err(|e| e.to_string())?;
        Ok(line.trim().to_owned())
    }

    /// The agent waiting on `stage` of feature `slug` wrote the stage's file,
    /// told by the user in its tab: its prompt isn't needed, and from here it
    /// is watched like any other.
    fn held_agent_wrote(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent();
        let agent = r.agent.clone();
        let what = format!(
            "{} agent wrote its file with no prompt sent: {agent}",
            stage.label()
        );
        f.log(feature::now(), what);
        self.save_feature(project, slug);
        self.watching
            .watch_its_work((project.to_owned(), slug.to_owned(), stage));
    }

    /// gerdr closed tab `pane`, and herdr said so: a run held for its
    /// prompt there forgets it now, not after `STABLE` as when herdr only
    /// stops listing it.
    pub(in crate::flow) fn held_tab_closed(&mut self, pane: &str) {
        for (project, slug, stage) in held_in(self.view.features.all.values().flatten(), pane) {
            self.forget_pane(&project, &slug, stage);
        }
    }

    /// `stage`'s agent left a file that can't be read and won't be told again:
    /// the page shows nothing new, so the user is told what it lacks.
    fn tell_bad_file(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        lacks: &[String],
    ) {
        let label = stage.label();
        let why = lacks.join("; ");
        let title = (self.feature(project, slug)).map_or_else(String::new, |f| f.title.clone());
        tracing::warn!("feature {project}/{slug}: {label} not read: {why}");
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(feature::now(), format!("{label} not read: {why}"));
            self.save_feature(project, slug);
        }
        let lack = lacks.first().map_or("", String::as_str);
        self.show_warning(format!(
            "{label} of \u{201c}{title}\u{201d} can't be read: {lack}. Tell its agent, or edit its file"
        ));
    }
}

impl crate::flow::engine::Engine {
    /// Switch the effort of `run`'s agent in pane `pane` to the one asked of
    /// it, before its prompt goes (the agent lines' thread keeps them in
    /// order): for an agent that takes none as it starts (OpenCode), in a
    /// pane of this machine. A switch that fails says so; the prompt goes
    /// all the same.
    fn stage_effort_switch(&mut self, pane: &str, run: &StageRun) {
        let agent = by_command(&run.base);
        let Some(level) = run.asked_effort.clone() else {
            return;
        };
        let there = crate::flow::agent_pane::AgentPane::of(pane).machine().is_some();
        if !agent.effort_args(&level).is_empty() || there {
            return;
        }
        let act = crate::chat::drive::Act::Effort(level);
        if let Err(why) = self.drive(pane, act, crate::chat::view::LineFor::Chat) {
            tracing::warn!("switching the effort of {}: {why}", run.agent);
            self.show_error(format!("Couldn't switch {}'s effort: {why}", run.agent));
        }
    }
}

impl crate::flow::engine::Engine {
    /// Each stage of `feature` still to run with skills to name: those
    /// skills and the machine its agent runs on, for `skills::check`.
    pub(in crate::flow) fn skill_asks(&self, feature: &Feature) -> Vec<feature::skills::Ask> {
        let workflow = self.projects.project(&feature.project).map(|p| &p.workflow);
        let set = self.projects.workflows(feature, |w| w.skills.clone()).home;
        (Stage::ALL.into_iter())
            .filter(|stage| fires(feature, *stage))
            .filter_map(|stage| {
                let names =
                    feature::skills::wanted(&set, &self.view.skills, stage, &feature.skills);
                let picked = stage_pick(feature, stage, workflow, &self.view.cli_agents);
                if names.is_empty() || !matches!(picked, Pick::Agent(..)) {
                    return None;
                }
                let on = match self.placed(feature, stage) {
                    Placed::Here => feature::skills::On::Here,
                    Placed::There(id) => feature::skills::On::There(self.skills_remote(&id)?),
                    Placed::Away(name) => feature::skills::On::Away(name),
                };
                Some(feature::skills::Ask { names, on })
            })
            .collect()
    }

    /// Machine `id`, which is up, as the skills check reaches it.
    fn skills_remote(&self, id: &str) -> Option<feature::skills::Remote> {
        let work = self.machines.work_of(id)?;
        Some(feature::skills::Remote {
            id: id.to_owned(),
            name: self.machines.machine_name(id),
            target: work.target.clone(),
            control: work.info.control.clone(),
            data: work.side().data,
        })
    }
}

impl crate::flow::engine::Engine {
    /// Own agent `n` of feature `slug` stayed gone: its record forgets its
    /// tab, and its page stops showing it.
    fn own_tab_gone(&mut self, project: &str, slug: &str, n: u32) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(own) = f.own_agents.iter_mut().find(|a| a.n == n) else {
            return;
        };
        own.pane = None;
        let what = format!("Own agent's tab closed: {} (agent {n})", own.agent);
        f.log(feature::now(), what);
        self.save_feature(project, slug);
    }

    /// The Build agent of feature `slug` (run `n`) stopped with `done` of
    /// `total` milestones ticked, and telling it to go on didn't get it
    /// further: the milestone gate waits, and the user is told. The same stop
    /// again is nothing new.
    fn milestone_stop(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        done: u32,
        total: u32,
    ) {
        // A fresh agent waits on the setup to take over from this one: its
        // stop is over (see `setup_before_build`).
        let key = (project.to_owned(), slug.to_owned());
        if self.jobs.build.pending.contains(&key) {
            return;
        }
        let at = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(Stage::Build) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&Stage::Build).filter(|r| r.n == n) else {
            return;
        };
        if !stop_is_new(run.stop(), done, total) {
            return;
        }
        run.milestone(Stop { done, total, at });
        let pane = run.pane.clone();
        feature.log(
            at,
            format!("Build stopped after milestone {done} of {total}"),
        );
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let summary =
            format!("Build of \u{201c}{title}\u{201d} stopped after milestone {done} of {total}");
        self.notify_feature(project, slug, pane, &summary);
        self.show_success(summary);
    }

    /// The Build agent of feature `slug` (run `n`) stopped because the plan
    /// doesn't hold: the gate waits, and the user is told why. The same
    /// reason again is nothing new.
    fn milestone_blocked(&mut self, project: &str, slug: &str, n: u32, why: String) {
        let at = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(Stage::Build) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&Stage::Build).filter(|r| r.n == n) else {
            return;
        };
        if run.blocked().as_ref().is_some_and(|b| b.why == why) {
            return;
        }
        run.block(feature::agents::Blocked {
            why: why.clone(),
            at,
        });
        let pane = run.pane.clone();
        feature.log(at, format!("Build blocked: {why}"));
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let why = why.trim_end_matches('.');
        let summary = format!("Build of \u{201c}{title}\u{201d} is blocked: {why}");
        self.notify_feature(project, slug, pane, &summary);
        self.show_warning(summary);
    }

    /// The agent taking on feature `slug`'s conflicts rests with its work not
    /// done (no plan or questions written; the merge not committed): it is
    /// told once (`Resolving::nudged`).
    fn nudge_conflicts_agent(&mut self, project: &str, slug: &str) {
        let Some(r) = (self.feature(project, slug)).and_then(|f| f.shipping.resolving.clone())
        else {
            return;
        };
        let Some(pane) = r.pane.clone() else {
            return;
        };
        let data = store::dir(None, project, slug);
        let found = (self.last_probe(project, slug))
            .and_then(|p| p.resolution.clone())
            .filter(|f| f.at == r.at && f.planning == r.planning);
        let found = found.as_ref();
        let slug = slug.to_owned();
        let text = if r.planning {
            let values = Vars::from([
                ("absent".to_owned(), "yes".to_owned()),
                (
                    "artifact.path".to_owned(),
                    r.plan(&data).display().to_string(),
                ),
            ]);
            match prompts::render_builtin("nudge", &values) {
                Ok(text) => text.trim().to_owned(),
                Err(err) => {
                    tracing::warn!("rendering the nudge: {err}");
                    return;
                }
            }
        } else {
            // Those not committed yet, by their worktrees.
            let left: Vec<String> = (r.repos.iter())
                .filter(|t| !found.and_then(|f| f.of(&t.repo)).is_some_and(|f| f.took_in))
                .filter_map(|t| self.feature(project, &slug)?.repo(&t.repo))
                .map(|repo| repo.worktree.display().to_string())
                .collect();
            format!(
                "The merge isn't committed yet in {}. Please resolve what is left and commit \
                 it, or write what the user must settle to {}.",
                left.join(", "),
                r.questions(&data).display()
            )
        };
        let done = match r.planning {
            true => "Conflicts agent nudged: no plan",
            false => "Conflicts agent nudged: the merge isn't committed",
        };
        // Logged once typed, or once it couldn't be.
        let then = crate::chat::LineFor::Said {
            log: Some((project.to_owned(), slug.clone())),
            done: done.to_owned(),
            failed: "Conflicts agent couldn't be nudged".to_owned(),
            success: None,
            doc: None,
        };
        let sent = self.type_to_agent(&pane, &text, then);
        let Some(f) = self.feature_mut(project, &slug) else {
            return;
        };
        let Some(going) = f.shipping.resolving.as_mut().filter(|g| g.at == r.at) else {
            return;
        };
        // Once, sent or not: a failure isn't tried again every round.
        going.nudged = true;
        if let Err(err) = sent {
            tracing::warn!("nudging the conflicts agent of {project}/{slug}: {err}");
            f.log(
                feature::now(),
                format!("Conflicts agent couldn't be nudged: {err}"),
            );
        }
        self.save_feature(project, &slug);
    }

    /// `stage` of feature `slug` is done with a good file: its gate waits.
    pub(in crate::flow) fn stage_ready(&mut self, project: &str, slug: &str, stage: Stage) {
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if feature.current() != Some(stage) {
            return;
        }
        let Some(run) = feature.runs.get_mut(&stage) else {
            return;
        };
        if run.ready().is_some() {
            return;
        }
        run.at_gate(now);
        let pane = run.pane.clone();
        feature.log(now, format!("{} ready for review", doc_word(stage)));
        // As written, to tell the agent at send back whether the user
        // edited it in the review.
        let data = store::dir(None, project, slug);
        if let Err(err) = artifacts::keep_written(&data, stage) {
            tracing::warn!("keeping {project}/{slug}'s file as written: {err}");
        }
        // Each draft is kept, for its card and what the next one changed.
        if matches!(stage, Stage::Discover | Stage::Plan) {
            let k = feature::drafts::next(&feature.drafts, stage);
            let (run, agent, model) = (feature.runs.get(&stage))
                .map(|r| (r.n, r.agent.clone(), r.model.clone().unwrap_or_default()))
                .unwrap_or_default();
            if let Err(err) = feature::drafts::keep(&data, stage, k) {
                tracing::warn!("keeping {project}/{slug}'s draft {k}: {err}");
            }
            feature.drafts.push(feature::drafts::Draft {
                stage,
                k,
                run,
                agent,
                model,
                written: now,
                sent_back: None,
                comments: Vec::new(),
                approved: None,
            });
        }
        let title = feature.title.clone();
        self.save_feature(project, slug);
        let summary = format!(
            "{} of \u{201c}{title}\u{201d} is ready for review",
            doc_word(stage)
        );
        self.notify_feature(project, slug, pane, &summary);
        // The user's turn: yellow, as the rail and the card say it; its
        // button opens the file to review.
        let review = crate::flow::button::Button::Open(crate::flow::button::Target::Doc {
            project: project.to_owned(),
            slug: slug.to_owned(),
            file: crate::features::stages::doc_review::DocFile::Stage(stage),
        });
        let button = Some(("Review".into(), review));
        self.toast_with(summary, crate::ui::toast::Level::Warning, button);
    }
}

impl crate::flow::engine::Engine {
    /// Approve `stage` of feature `slug`: its file as it is now. Marks
    /// the stage done. False when it isn't approved, the user told why.
    ///
    /// Build isn't approved: with its `build.md` good, its code is read now
    /// as if the agent were done, and gerdr marks it done if it holds (see
    /// `code_checked`); false.
    // Called from outside flow: features::retro.
    pub(crate) fn approve_stage(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
        if let Some(why) = self.approve_refusal(project, slug, stage) {
            self.show_warning(why);
            return false;
        }
        let Some(feature) = self.feature(project, slug) else {
            return false;
        };
        let data = store::dir(None, project, slug);
        let path = artifacts::path(&data, stage);
        if stage == Stage::Build {
            let n = feature.runs.get(&stage).map_or(0, |r| r.n);
            let title = feature.title.clone();
            let stamp = path.as_deref().and_then(stamp).unwrap_or_default();
            let key = (project.to_owned(), slug.to_owned(), stage);
            let watch = self.watching.entry(key);
            if watch.n != n {
                *watch = Watch::of(n);
            }
            // Asked for: what it finds is said again.
            if !watch.check.ask(stamp) {
                self.show_warning(format!(
                    "Checking the code of \u{201c}{title}\u{201d} already"
                ));
                return false;
            }
            self.check_code(project, slug, stage, n, stamp);
            return false;
        }
        // A copy that can't be kept only costs saying it changed later.
        if let Err(why) = artifacts::keep_approved(&data, stage) {
            tracing::warn!("keeping {project}/{slug}'s file as approved: {why}");
            let text = format!("Approved, but later edits to this file won't show: {why}");
            self.show_warning(text);
        }
        let now = feature::now();
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.tick(now, "you", None);
        if let Some(draft) = feature::drafts::latest(&mut feature.drafts, stage) {
            draft.approved = Some(now);
        }
        // One line in the activity, the toast saying it as every approval's.
        let done = crate::features::done_toast(feature, stage);
        self.save_feature(project, slug);
        self.watching
            .start_over(&(project.to_owned(), slug.to_owned(), stage));
        self.feature_cursor_to_current_of(project, slug);
        self.close_done_docs(project, slug, stage);
        self.drop_doc_comments(project, slug, stage);
        self.show_success(done);
        true
    }
}

impl crate::flow::engine::Engine {
    /// Start agent CLI `command` for feature `slug` in a new tab of its
    /// workspace, shown unless its task opens it behind: told what the
    /// feature is (`agent.md`) where gerdr knows how to give it a prompt,
    /// then left to the user. The feature keeps it
    /// (`Feature::own_agents`), its log says so and its page shows it. Whether
    /// it started one: not for a feature that isn't written here.
    // Called from outside flow: features::retro.
    pub(crate) fn start_own_agent(
        &mut self,
        project: &str,
        slug: &str,
        command: &str,
        task: Option<OwnTask>,
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        let data = store::dir(None, project, slug);
        let mut dirs = feature.agent_dirs_for(command, &data);
        dirs.extend(task.iter().flat_map(|t| t.dirs.iter().cloned()));
        let line = feature::agents::allowed_into(command, &dirs);
        let n = feature.own_agents.last().map_or(1, |a| a.n + 1);
        let agent = (self.view.cli_agents.iter())
            .find(|a| command == a.command || command.starts_with(&format!("{} ", a.command)))
            .map_or_else(
                || feature::agents::program(command).to_owned(),
                |a| a.name.clone(),
            );
        // Another CLI may read a bare argument as something else (OpenCode,
        // as a folder): it starts untold.
        let told = by_command(command).adds_dirs();
        if !told && let Some(task) = &task {
            self.show_warning(format!(
                "{agent} can't be told what to do: pick Claude Code, Codex or Cursor as the {}",
                task.picked
            ));
            return true;
        }
        let called = task
            .as_ref()
            .map_or("Own agent".to_owned(), |t| t.called.clone());
        let template = task.as_ref().map(|t| t.template.clone());
        let behind = task.as_ref().is_some_and(|t| t.behind);
        let run = feature::agents::OwnRun {
            n,
            agent: agent.clone(),
            pane: None,
            started: feature::now(),
            task: template,
            written: None,
        };
        let line = match told {
            true => match self.own_agent_prompt(&feature, project, slug, n, task) {
                Ok(start) => with_prompt(&line, &start),
                Err(why) => {
                    tracing::warn!("{why}");
                    self.show_error(why);
                    return true;
                }
            },
            false => line,
        };
        // No pane to follow (herdr gone, or the tab didn't open): nothing
        // to keep.
        let label = own_tab_label(&agent, n, run.task_label().as_deref());
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &line) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent} of {project}/{slug}: {why}");
                self.show_error(format!("Couldn't open a tab for {agent}: {why}"));
                return true;
            }
        };
        if !behind {
            self.focus_agent(&agents::AgentKey::Herdr(pane.clone()));
        }
        let now = run.started;
        let Some(f) = self.feature_mut(project, slug) else {
            return true;
        };
        f.own_agents.push(feature::agents::OwnRun {
            pane: Some(pane),
            ..run
        });
        f.log(now, format!("{called} started: {agent} (agent {n})"));
        self.save_feature(project, slug);
        true
    }

    /// Show the agent waiting for `stage`'s prompt of feature `slug`. With
    /// its tab closed one opens behind what shows, its agent told the prompt
    /// as it starts. The run stays, so the prompt isn't lost, whatever it was
    /// rendered with. Its chat id is a new one: the last never got a message.
    /// `waited` is set once it has waited for the code graph: before that it
    /// does so first, as any new agent.
    pub(crate) fn open_held_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        waited: bool,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        let Some(run) = feature.runs.get(&stage) else {
            return;
        };
        // Its agent and model may have been picked since: nothing has run
        // on the old, which keeps its tab (`picked_now`).
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let (agent, base) = match stage_pick(&feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) => (agent, base),
            _ => (run.agent.clone(), run.base.clone()),
        };
        let model = picked(&feature, stage, &agent, &base, PickKind::Model);
        let effort = picked(&feature, stage, &agent, &base, PickKind::Effort);
        let moved = run.base != base || run.asked_model != model || run.asked_effort != effort;
        if !moved && let Some(pane) = (run.pane.clone()).filter(|p| self.pane_there(project, p)) {
            return self.focus_agent(&agents::AgentKey::Herdr(pane));
        }
        if let Some(why) = self.prompt_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        if !waited && self.waits_for_graph(project, slug, run.machine.is_some()) {
            if let Some(r) = (self.feature_mut(project, slug)).and_then(|f| f.runs.get_mut(&stage))
            {
                r.pane = None;
                r.starting = Some(Starting::for_graph(feature::now()));
            }
            self.save_feature(project, slug);
            return;
        }
        let mut dirs = feature.agent_dirs_for(&base, &store::dir(None, project, slug));
        // Its prompt names skills to read there (`skills::stamp`).
        if run.template.contains(" skills:") {
            dirs.push(self.skills_home());
        }
        let line = command_line(
            &with_picks(&feature, stage, &agent, &base),
            &run.prompt,
            &dirs,
        );
        let command = match self.start_line(&feature, project, slug, stage, &run.prompt) {
            Ok(text) => with_prompt(&line, &text),
            Err(err) => {
                tracing::warn!("rendering the start of {}: {err}", stage.label());
                return self.show_error(format!(
                    "Couldn't write the {} prompt: {err}",
                    stage.label()
                ));
            }
        };
        if let Some(id) = &run.machine {
            let job = (stage, run.n, StartKind::Sent);
            let Some(job) = self.machine_start_job(id, &feature, job, &base, &command) else {
                let name = self.machine_name(id);
                return self.show_warning(format!(
                    "{name} can't be reached: try again once it is back"
                ));
            };
            let stored = job.command.clone();
            if let Some(r) = self
                .feature_mut(project, slug)
                .and_then(|f| f.runs.get_mut(&stage))
            {
                r.pane = None;
                r.command = stored;
                r.agent.clone_from(&agent);
                r.base.clone_from(&base);
                r.model.clone_from(&model);
                r.asked_model.clone_from(&model);
                r.asked_effort.clone_from(&effort);
                r.nudge_owed();
            }
            self.save_feature(project, slug);
            return self.start_on_machine(&id.clone(), job);
        }
        let label = agent_tab_label(&agent, stage);
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent}, waiting on {}: {why}", stage.label());
                return self.show_error(format!("Couldn't open a tab for {agent}"));
            }
        };
        let Some(r) = (self.feature_mut(project, slug)).and_then(|f| f.runs.get_mut(&stage)) else {
            return;
        };
        r.command = command;
        r.agent.clone_from(&agent);
        r.base = base;
        r.model.clone_from(&model);
        r.asked_model.clone_from(&model);
        r.asked_effort = effort;
        let again = if waited { "" } else { " again" };
        let log = format!("{} agent's tab opened{again}: {agent}", stage.label());
        let opened = AgentPane::Here(pane);
        if !self.pane_opened((project, slug, stage), opened, StartKind::Sent, log) {
            return;
        }
        self.show_success(sent_text(&agent, stage, model.as_deref()));
    }

    /// Tell the agent waiting on `stage` of feature `slug` to read its
    /// prompt, in one line: a terminal agent would send a pasted line break
    /// as Enter. From here on its work is watched. Its tab gone, or its CLI
    /// quit, the run forgets the tab, and Start agent opens one again.
    pub(in crate::flow) fn send_stage_prompt(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(run) = feature.runs.get(&stage).cloned() else {
            return;
        };
        // As its page asks now (ADR 0004).
        let at = self.next_in(&feature, stage);
        match run.next(at.agent, at.locked, crate::features::rows::gate_doc(stage)) {
            Next::SendPrompt => {}
            next => return self.say_next(project, slug, stage, next),
        }
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        if let Some(why) = self.prompt_refusal(project, slug, stage) {
            return self.show_warning(why);
        }
        let pane = (run.pane.clone()).filter(|p| self.pane_there(project, p));
        if let Some(pane) = &pane {
            self.stage_effort_switch(pane, &run);
        }
        let sent = match &pane {
            None => Err(String::from(crate::features::stages::build::TAB_GONE)),
            Some(_) => self
                .start_line(&feature, project, slug, stage, &run.prompt)
                .and_then(|line| {
                    self.tell_stage_agent(project, slug, stage, SendKind::Start, &line)
                }),
        };
        let agent = run.agent;
        if let Err(why) = sent {
            tracing::warn!(
                "sending {} prompt of {project}/{slug} to {agent}: {why}",
                stage.label()
            );
            let lost = pane.is_none() || why == crate::features::stages::build::AGENT_QUIT;
            if lost
                && let Some(r) = self
                    .feature_mut(project, slug)
                    .and_then(|f| f.runs.get_mut(&stage))
            {
                r.pane = None;
                self.save_feature(project, slug);
            }
            let then = if lost {
                "; Start agent opens it again"
            } else {
                ""
            };
            return self.show_warning(format!("Couldn't send the prompt to {agent}: {why}{then}"));
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent();
        // Its work starts now: what it writes is new from here.
        r.started = now;
        f.log(now, format!("{} prompt sent to {agent}", stage.label()));
        self.save_feature(project, slug);
        self.watching
            .watch_its_work((project.to_owned(), slug.to_owned(), stage));
        self.show_success(format!("Sent the prompt to {agent}"));
    }

    /// Tell `run`'s agent once that its file isn't there (`absent`) or
    /// lacks `missing`.
    fn nudge_stage_agent(
        &mut self,
        feature: &Feature,
        stage: Stage,
        run: &StageRun,
        absent: bool,
        missing: String,
    ) {
        if run.agent_key().is_none() {
            return;
        }
        let project = feature.project.clone();
        let slug = feature.slug.clone();
        let names = self.projects.names(feature);
        let data = store::dir(None, &project, &slug);
        let mut values = vars(feature, &names, &data, stage);
        self.projects.sandbox_var(feature, &mut values);
        values.insert(
            "absent".into(),
            if absent { "yes".into() } else { String::new() },
        );
        values.insert("missing".into(), missing.clone());
        let text = match prompts::render_builtin("nudge", &values) {
            Ok(text) => text.trim().to_owned(),
            Err(err) => return tracing::warn!("rendering the nudge: {err}"),
        };
        let sent = self.tell_stage_agent(&project, &slug, stage, SendKind::Nudge, &text);
        let now = feature::now();
        let Some(f) = self.feature_mut(&project, &slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        // Once, sent or not: a failure isn't tried again every round.
        r.nudge();
        match sent {
            Ok(()) => {
                let why = if absent {
                    "no file".to_owned()
                } else {
                    missing
                };
                f.log(now, format!("{} agent nudged: {why}", stage.label()));
            }
            Err(err) => {
                tracing::warn!(
                    "nudging the {} agent of {project}/{slug}: {err}",
                    stage.label()
                );
                f.log(
                    now,
                    format!("{} agent couldn't be nudged: {err}", stage.label()),
                );
            }
        }
        self.save_feature(&project, &slug);
    }
}

impl crate::flow::engine::Engine {
    /// Tell why a press on `stage`'s agent of feature `slug` didn't go, its
    /// page offering `next` now (`next_words`); its tab shown, if that is
    /// what it offers.
    pub(in crate::flow) fn say_next(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        next: Next,
    ) {
        let run = self.feature(project, slug).and_then(|f| f.runs.get(&stage));
        let pane = run.and_then(|r| r.pane.clone());
        if next == Next::Starting && run.is_some_and(|r| r.awaits_graph().is_some()) {
            return self.show_notice(format!(
                "{}'s agent is still starting: the code graph is updated first",
                stage.label()
            ));
        }
        let id = run.and_then(|r| r.machine.clone());
        let machine = match (id, next) {
            (Some(id), _) => self.machine_name(&id),
            (None, Next::Starting) => "another machine".to_owned(),
            (None, _) => "Its machine".to_owned(),
        };
        if let (Next::Show, Some(pane)) = (next, pane) {
            self.focus_agent(&agents::AgentKey::Herdr(pane));
        }
        let (level, text) = next_words(stage, next, &machine);
        self.toast_with(text, level, None);
    }
}

impl crate::flow::engine::Engine {
    /// Whether a new agent of feature `slug` waits for its code graph, seen
    /// to now (ADR 0044): `there` on another machine, or here while the
    /// project's session runs. With none, its tab starts the session, and
    /// nothing would tell that from a project stopped while it waited.
    fn waits_for_graph(&mut self, project: &str, slug: &str, there: bool) -> bool {
        self.ensure_feature_graphs(project, slug) && (there || self.session_runs(project))
    }

    /// `start_stage_agent`, past asking.
    // Called from outside flow: features::gerdr_starting.
    pub(crate) fn start_stage_agent_now(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        fresh: bool,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if needs(stage).is_none() {
            return self.show_warning(format!("No agent runs {} yet", stage.label()));
        }
        if self.agent_starting(project, slug, stage) {
            return self.say_next(project, slug, stage, Next::Starting);
        }
        // As its page asks now (ADR 0004). No agent, held prompt or fresh,
        // starts beside one out of reach or on its way up.
        let at = self.next_in(feature, stage);
        let way = (feature.runs.get(&stage)).and_then(|r| r.to_agent(at.agent, at.locked));
        if let Some(next @ (Next::Starting | Next::Unreachable)) = way {
            return self.say_next(project, slug, stage, next);
        }
        let last = (!fresh).then(|| feature.runs.get(&stage)).flatten();
        // Before `startable`: a fresh Build agent for fixes waits while Build
        // is done, and what it was to be told is in its prompt. Held, Start
        // opens its prompt's tab again, its tab there or not: on picks made
        // since, a new tab.
        if last.is_some_and(StageRun::unsent) {
            if self.lacks_repository(project, slug, stage) {
                return;
            }
            return self.open_held_agent(project, slug, stage, false);
        }
        if let Err(why) = startable(feature, stage) {
            return self.show_warning(why);
        }
        let pane = feature.runs.get(&stage).and_then(|r| r.pane.clone());
        // The first agent gets a failed setup run again, like a fresh one.
        let first = !feature.runs.contains_key(&stage);
        // A fresh agent replaces the one there, or gone.
        match way {
            Some(Next::Show) if !fresh => return self.say_next(project, slug, stage, Next::Show),
            Some(Next::Resume) if !fresh => return self.resume_stage_agent(project, slug, stage),
            _ => {}
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        if stage == Stage::Build && self.setup_before_build(project, slug, fresh || first) {
            return;
        }
        if self.launch_stage_agent(project, slug, stage, &[]) {
            // The one it replaces goes with its tab and sidebar row: asked
            // first if it was at work (its press plan, `features::press`).
            let now = (self.feature(project, slug)).and_then(|f| f.runs.get(&stage)?.pane.clone());
            if let Some(old) =
                pane.filter(|p| fresh && Some(p) != now.as_ref() && self.pane_there(project, p))
            {
                self.close_herdr_pane(&old);
            }
        }
    }

    /// Go back to the chat of `stage`'s last agent of feature `slug`, its
    /// tab closed, in a new tab. The stage stays where it was: a done one
    /// stays done, and an open one waits for the agent to work again.
    pub(in crate::flow) fn resume_stage_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't open"));
        }
        if self.lacks_repository(project, slug, stage) {
            return;
        }
        let Some(run) = feature.runs.get(&stage) else {
            return self.show_warning(format!("{} has no chat to resume", stage.label()));
        };
        // As its page asks now (ADR 0004): its tab back only shows it, and
        // a locked chat of the stage the feature is at gives way to a new
        // agent, as its page offers.
        let at = self.next_in(&feature, stage);
        match run.to_agent(at.agent, at.locked) {
            Some(Next::Resume) => {}
            Some(next @ (Next::Show | Next::Starting | Next::Unreachable)) => {
                return self.say_next(project, slug, stage, next);
            }
            Some(Next::Start) | None if feature.current() == Some(stage) => {
                return self.start_stage_agent_now(project, slug, stage, false);
            }
            _ if !run.resumes() => {
                return self.show_warning(format!("{} has no chat to resume", stage.label()));
            }
            _ => {
                let why = self.stage_lock_warning(project, slug, stage);
                let why = why.unwrap_or_else(|| format!("{} is locked", stage.label()));
                return self.show_warning(why);
            }
        }
        let Some(session) = run.session() else {
            tracing::warn!("no chat id in {}", session_file(&run.prompt).display());
            let fresh = match feature.current() == Some(stage) {
                true => "; Ctrl+R starts a new agent",
                false => "",
            };
            return self.show_warning(format!(
                "Couldn't find {}'s chat on {}{fresh}",
                run.agent,
                stage.label()
            ));
        };
        let data = store::dir(None, project, slug);
        let command = resume_line(
            &feature::agents::resume_base(run),
            &session,
            &feature.agent_dirs_for(&run.base, &data),
        );
        let agent = run.agent.clone();
        if let Some(id) = &run.machine {
            let job = (stage, run.n, StartKind::Resumed);
            let Some(job) = self.machine_start_job(id, &feature, job, &run.base, &command) else {
                let name = self.machine_name(id);
                return self.show_warning(format!(
                    "{name} can't be reached, and {agent}'s chat stays there: try again once it is back"
                ));
            };
            return self.start_on_machine(&id.clone(), job);
        }
        let label = agent_tab_label(&agent, stage);
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(why) => {
                tracing::warn!("no tab for {agent}'s chat on {}: {why}", stage.label());
                return self.show_error(format!("Couldn't open a tab for {agent}'s chat: {why}"));
            }
        };
        self.focus_agent(&agents::AgentKey::Herdr(pane.clone()));
        let log = format!("{} agent resumed: {agent}", stage.label());
        let opened = AgentPane::Here(pane);
        if !self.pane_opened((project, slug, stage), opened, StartKind::Resumed, log) {
            return;
        }
        self.show_success(format!("Resumed {agent} on {}", stage.label()));
    }

    /// Start a new run of `stage`'s agent, its prompt rendered with `extra`
    /// over the feature's values (`comments` when it is sent back with
    /// them, `evidence` for a Build agent fixing Verify's failures). New work
    /// for an agent that still waits goes to that agent, model picked and
    /// all, not to a second tab: its new prompt names the one it never got.
    /// Whether it started. It starts on its prompt in a tab behind what
    /// shows, clicked or not; with checks running on the code its prompt
    /// waits for the user (see `send_stage_prompt`). A new agent waits for
    /// the feature's code graph first, its run kept meanwhile
    /// (`start_after_graph`).
    pub(in crate::flow) fn launch_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        extra: &[(&str, String)],
    ) -> bool {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return false;
        };
        if !self.starts_while_paused() {
            return false;
        }
        if self.lacks_repository(project, slug, stage) {
            return false;
        }
        if let Some(why) = crate::features::stages::lock::authors_agent(&feature, stage, extra) {
            self.show_warning(why);
            return false;
        }
        let Some(need) = run_needs(&feature, stage) else {
            return false;
        };
        let names = self.projects.names(&feature);
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let (agent, base) = match stage_pick(&feature, stage, workflow, &self.view.cli_agents) {
            Pick::Agent(agent, base) => (agent, base),
            Pick::NoCli => {
                let why = "No coding agent CLI is installed: install Claude Code, Codex or Cursor Agent, or set one under [agents] in Settings";
                crate::problems::report("features", why);
                self.show_error(why.to_owned());
                self.log_not_started(project, slug, stage, "no coding agent CLI installed");
                return false;
            }
            Pick::Refused(why) => {
                self.log_not_started(project, slug, stage, &why);
                self.show_warning(why);
                return false;
            }
        };
        let machine = match self.placed(&feature, stage) {
            Placed::Here => None,
            Placed::There(id) => Some(id),
            Placed::Away(name) => {
                let why = format!(
                    "{name} isn't connected: connect it, or run {} here",
                    stage.label()
                );
                self.log_not_started(project, slug, stage, &why);
                self.show_warning(why);
                return false;
            }
        };
        let data = store::dir(None, project, slug);
        let last = feature.runs.get(&stage);
        let n = feature.next_run(stage);
        let mut values = vars(&feature, &names, &data, stage);
        self.projects.sandbox_var(&feature, &mut values);
        if stage == Stage::AiReview {
            let heads = self.feature_reading(project, slug).map(|r| &r.heads);
            values.extend(crate::features::stages::review::review_vars(
                &feature, heads,
            ));
        }
        let config = self.projects.workflows(&feature, |w| w.verify.clone());
        values.insert(
            "checks".into(),
            checks_list(&verify::checks(&feature, &config)),
        );
        let set = self.projects.workflows(&feature, |w| w.skills.clone()).home;
        let wanted = feature::skills::wanted(&set, &self.view.skills, stage, &feature.skills);
        // Named by their files in gerdr's folder here: on another machine the
        // prompt's paths are made its own, as its data folder holds them.
        let skills_home = self.skills_home();
        let skills = match &machine {
            None => feature::skills::found(&skills_home, &wanted),
            // shortcut: another machine's are as the probe last found them,
            // none in the seconds after gerdr starts before it has asked.
            Some(id) => {
                let found = self.view.features.skills_there.get(id);
                let found = found.map_or(&[][..], Vec::as_slice);
                (wanted.iter())
                    .filter_map(|n| found.iter().find(|f| &f.name == n).cloned())
                    .collect()
            }
        };
        values.insert(
            "skills".into(),
            feature::skills::listed(&skills_home, &skills),
        );
        for (key, value) in extra {
            values.insert((*key).to_owned(), value.clone());
        }
        if stage == Stage::PlanReview {
            self.plan_review_starts(project, slug);
        }
        let version = prompts::builtin(need.template).map_or(0, |(_, v)| v);
        let stamped = feature::skills::stamp(&skills, &skills_home);
        let asked_model = (by_command(&base).picks_model())
            .then(|| picked(&feature, stage, &agent, &base, PickKind::Model))
            .flatten();
        let asked_effort = (by_command(&base).takes_effort())
            .then(|| picked(&feature, stage, &agent, &base, PickKind::Effort))
            .flatten();
        let asked = (asked_model.as_deref(), asked_effort.as_deref());
        let waiting = takes_new_work(last, &base, asked, extra)
            .filter(|r| r.machine == machine)
            .filter(|r| (r.pane.as_deref()).is_some_and(|p| self.pane_there(project, p)));
        let text = match prompts::render_builtin(need.template, &values) {
            Ok(text) => {
                // One still waiting for the code graph never got its prompt either.
                let unread = waiting
                    .or_else(|| last.filter(|r| r.awaits_graph().is_some() && !extra.is_empty()));
                unread.map_or_else(|| text.clone(), |r| with_earlier_prompt(&text, &r.prompt))
            }
            Err(err) => {
                tracing::warn!("rendering the {} prompt: {err}", need.template);
                self.show_error(format!(
                    "Couldn't write the {} prompt: {err}",
                    stage.label()
                ));
                self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                return false;
            }
        };
        // What an agent reads names the folders of the machine it runs on.
        let text = match machine.as_deref() {
            None => text,
            Some(id) => match self.machine_paths(id, Some(&feature), Some(&feature.project)) {
                Some(paths) => paths.text(&text),
                None => text,
            },
        };
        let prompt = match write_prompt(&data, &format!("{}-{n}.md", stage.key()), &text) {
            Ok(prompt) => prompt,
            Err(why) => {
                tracing::warn!("{why}");
                self.show_error(why);
                self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                return false;
            }
        };
        // A new tab's agent is told as it starts. One already waiting is told
        // once its run is new; checks running on the code hold off both.
        let refused = self.prompt_refusal(project, slug, stage);
        let at_once = waiting.is_none() && refused.is_none();
        let started = with_picks(&feature, stage, &agent, &base);
        let mut dirs = feature.agent_dirs_for(&base, &data);
        if !skills.is_empty() {
            dirs.push(skills_home.clone());
        }
        let line = command_line(&started, &prompt, &dirs);
        let command = if at_once {
            match self.start_line(&feature, project, slug, stage, &prompt) {
                Ok(text) => with_prompt(&line, &text),
                Err(err) => {
                    tracing::warn!("rendering the start of {}: {err}", stage.label());
                    self.show_error(format!(
                        "Couldn't write the {} prompt: {err}",
                        stage.label()
                    ));
                    self.log_not_started(project, slug, stage, "its prompt couldn't be written");
                    return false;
                }
            }
        } else {
            line
        };
        // Its chat goes on under the new prompt: `resume` looks beside that.
        if let Some(r) = waiting
            && let Err(err) = std::fs::copy(session_file(&r.prompt), session_file(&prompt))
        {
            tracing::warn!("keeping the chat id of {}: {err}", r.prompt.display());
        }
        let job = match (machine.as_deref(), waiting) {
            (Some(id), None) => {
                let kind = if at_once {
                    StartKind::Sent
                } else {
                    StartKind::Held
                };
                let job = self.machine_start_job(id, &feature, (stage, n, kind), &base, &command);
                let Some(job) = job else {
                    let why = format!("{} can't be reached", self.machine_name(id));
                    self.log_not_started(project, slug, stage, &why);
                    self.show_warning(why);
                    return false;
                };
                Some(job)
            }
            _ => None,
        };
        // Nothing refuses it any more, so graphify runs only for an agent that
        // starts. One held for its prompt doesn't wait: its user does.
        let graph =
            waiting.is_none() && self.waits_for_graph(project, slug, machine.is_some()) && at_once;
        let job = job.filter(|_| !graph);
        // The agent runs in a tab of the feature's own workspace.
        let pane = match waiting {
            Some(r) => r.pane.clone(),
            // Once its run is kept: `machine_started` gives it its pane.
            None if machine.is_some() || graph => None,
            None => {
                let label = agent_tab_label(&agent, stage);
                match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
                    Ok(pane) => Some(pane),
                    Err(why) => {
                        tracing::warn!("no tab for {agent} on {}: {why}", stage.label());
                        self.show_error(format!("Couldn't open a tab for {agent}: {why}"));
                        None
                    }
                }
            }
        };
        // Nothing here could show the one before, or end it.
        let replaced = (last.filter(|_| waiting.is_none()))
            .filter(|r| r.machine.is_some())
            .and_then(|r| r.pane.clone());
        let told = waiting.is_some();
        let now = feature::now();
        // With no tab it never got the prompt: Start agent opens it again.
        let sent = at_once && pane.is_some();
        let sent_model = asked_model.clone();
        let run = StageRun {
            // What it was asked for, until its chat says what it used.
            model: asked_model.clone(),
            asked_model,
            asked_effort,
            n,
            agent: agent.clone(),
            command: job.as_ref().map_or(command, |job| job.command.clone()),
            base,
            pane,
            machine: machine.clone(),
            prompt,
            template: format!("builtin:{}@{version}{stamped}", need.template),
            started: now,
            phase: if sent {
                Phase::default()
            } else {
                Phase::Prompt
            },
            sent_back: last.map_or(0, |r| r.sent_back),
            starting: graph.then(|| Starting::for_graph(now)),
            ..StageRun::default()
        };
        let opened = run.pane.clone();
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.runs.insert(stage, run);
        let who = run_name(feature, stage);
        let what = match told {
            true => format!("{who} agent waiting got new work: {agent} (run {n})"),
            false => format!("{who} agent started: {agent} (run {n})"),
        };
        feature.log(now, what);
        let title = feature.title.clone();
        self.save_feature(project, slug);
        self.watching
            .start_over(&(project.to_owned(), slug.to_owned(), stage));
        if let Some(old) = replaced {
            self.close_machine_pane(&old);
        }
        if let (Some(id), Some(job)) = (machine.as_deref(), job) {
            self.start_on_machine(id, job);
            return true;
        }
        if sent {
            self.show_success(sent_text(&agent, stage, sent_model.as_deref()));
            return true;
        }
        if told && refused.is_none() {
            self.send_stage_prompt(project, slug, stage);
            return true;
        }
        // No tab: opening it said why.
        if opened.is_some() {
            let text = held_text(&agent, stage, &title);
            self.notify_feature(project, slug, opened, &text);
            self.show_success(text);
        }
        true
    }

    /// Send `stage` of feature `slug` back to its agent with `comments`
    /// (Markdown, as `review::markdown` writes it): pasted into its pane,
    /// else a fresh agent is started with them.
    ///
    /// The comments go to a file next to the prompts, and the pane is told
    /// where in one line: a terminal agent would send a pasted line break
    /// as Enter.
    pub(in crate::flow) fn send_back_stage(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        comments: String,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if feature.status != Status::Open || feature.current() != Some(stage) {
            return self.show_warning(format!("{} isn't waiting for review", stage.label()));
        }
        let Some(run) = feature.runs.get(&stage).cloned() else {
            self.drop_doc_comments(project, slug, stage);
            self.launch_stage_agent(project, slug, stage, &[("comments", comments)]);
            return;
        };
        let data = store::dir(None, project, slug);
        let comments = with_edits_told(comments, &data, stage);
        let back = run.sent_back + 1;
        let name = format!("{}-{}-back-{back}.md", stage.key(), run.n);
        let alive = run
            .pane
            .as_deref()
            .is_some_and(|p| self.pane_there(project, p));
        let mut sent = Err(String::from(crate::features::stages::build::TAB_GONE));
        if alive {
            sent = write_prompt(&data, &name, &comments)
                .and_then(|file| {
                    let names = self.projects.names(&feature);
                    let mut values = vars(&feature, &names, &data, stage);
                    self.projects.sandbox_var(&feature, &mut values);
                    values.insert("comments".into(), comments.clone());
                    values.insert("comments.path".into(), file.display().to_string());
                    prompts::render_builtin("send-back", &values).map_err(|e| e.to_string())
                })
                .and_then(|line| {
                    self.tell_stage_agent(project, slug, stage, SendKind::SendBack, line.trim())
                });
        }
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        r.sent_back = back;
        r.go_on();
        if let Some(draft) = feature::drafts::latest(&mut f.drafts, stage) {
            draft.sent_back = Some(now);
        }
        let Some(r) = f.runs.get_mut(&stage) else {
            return;
        };
        let agent = r.agent.clone();
        let what = doc_word(stage).to_lowercase();
        f.log(now, format!("{} sent back ({back})", doc_word(stage)));
        self.save_feature(project, slug);
        self.drop_doc_comments(project, slug, stage);
        let key = (project.to_owned(), slug.to_owned(), stage);
        match sent {
            Ok(()) => {
                let watch = self.watching.entry(key);
                *watch = Watch {
                    n: run.n,
                    after: now,
                    ..Watch::default()
                };
                self.show_success(format!("Sent the {what} back to {agent}"));
            }
            Err(why) => {
                if alive {
                    tracing::warn!("sending {project}/{slug} back to its agent: {why}");
                }
                self.watching.start_over(&key);
                self.launch_stage_agent(project, slug, stage, &[("comments", comments)]);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// The Build agent of feature `slug` (run `n`) rests with `done` of
    /// `total` milestones ticked: it goes on, with nobody asked.
    fn milestone_go_on(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        done: u32,
        total: u32,
    ) {
        // A fresh agent waits on the setup to take over from this one (see
        // `setup_before_build`).
        let key = (project.to_owned(), slug.to_owned());
        if self.jobs.build.pending.contains(&key) {
            return;
        }
        let at = feature::now();
        let current = self.feature(project, slug).filter(|feature| {
            feature.current() == Some(Stage::Build)
                && feature.runs.get(&Stage::Build).is_some_and(|r| r.n == n)
        });
        if let Some(feature) = current {
            // It would be refused at every look: it waits for the user.
            if crate::feature::layout::needs_repository(feature) {
                return self.milestone_stop(project, slug, n, done, total);
            }
            let stop = Stop { done, total, at };
            self.go_on_from(project, slug, Stage::Build, stop, false);
        }
    }
}

impl crate::flow::engine::Engine {
    /// What a tick of `project` sees at `now`, for `Watching`.
    fn pane_seen(&self, project: &str, pane: &str) -> Pane {
        let (status, alive) =
            self.agent_key_state(project, &agents::AgentKey::Herdr(pane.to_owned()));
        Pane {
            out_of_reach: self.pane_out_of_reach(pane),
            paused: self.pane_paused(pane),
            there: self.pane_there(project, pane),
            seen: Seen { status, alive },
            told: self.machines.machine_line_pending(pane)
                || self.facts.lines_watched.contains(pane),
        }
    }

    /// Look at the watches of `kind` of `project` at `now`, and do what
    /// they call for, in order.
    pub(in crate::flow) fn watching_tick(&mut self, project: &str, kind: Watches, now: Instant) {
        let Some(features) = self.view.features.all.get(project) else {
            return;
        };
        // Out while it looks: what it sees borrows the engine.
        let mut watching = std::mem::take(&mut self.watching);
        let calls = watching.look(
            kind,
            &Sight {
                project,
                features,
                pane: &|pane| self.pane_seen(project, pane),
                data: &|slug| store::dir(None, project, slug),
                probe: &|slug| self.last_probe(project, slug),
                pulled: &|id, slug, since| {
                    (self.machines).machine_pulled_since(id, (project, slug), since)
                },
                now,
            },
        );
        self.watching = watching;
        for call in calls {
            match call {
                Call::FixPlan {
                    slug,
                    next,
                    at,
                    refused,
                } => self.fix_plan_seen(project, &slug, next, at, refused),
                Call::Fixes { slug, fixes } => self.fixes_seen(project, &slug, fixes),
                Call::FixGone { slug, live } => self.fix_agent_gone(project, &slug, live, now),
                Call::ConflictsNudge { slug } => self.nudge_conflicts_agent(project, &slug),
                Call::HeldWrote { slug, stage } => self.held_agent_wrote(project, &slug, stage),
                Call::Exited { slug, stage, n } => self.log_exited(project, &slug, stage, n),
                Call::GoOn { slug, stage } => self.run_goes_on(project, &slug, stage),
                Call::CheckCode {
                    slug,
                    stage,
                    n,
                    stamp,
                } => self.check_code(project, &slug, stage, n, stamp),
                Call::Ready { slug, stage } => self.stage_ready(project, &slug, stage),
                Call::MilestoneStop {
                    slug,
                    n,
                    done,
                    total,
                } => self.milestone_stop(project, &slug, n, done, total),
                Call::MilestoneGoOn {
                    slug,
                    n,
                    done,
                    total,
                } => self.milestone_go_on(project, &slug, n, done, total),
                Call::MilestoneBlocked { slug, n, why } => {
                    self.milestone_blocked(project, &slug, n, why);
                }
                Call::Nudge {
                    slug,
                    stage,
                    run,
                    absent,
                    missing,
                } => {
                    if let Some(feature) = self.feature(project, &slug).cloned() {
                        self.nudge_stage_agent(&feature, stage, &run, absent, missing);
                    }
                }
                Call::TellBad { slug, stage, lacks } => {
                    self.tell_bad_file(project, &slug, stage, &lacks);
                }
                Call::Probe { slug } => self.probe_feature(project, &slug),
                Call::Forget { slug, stage } => self.forget_pane(project, &slug, stage),
                Call::OwnGone { slug, n } => self.own_tab_gone(project, &slug, n),
                Call::RetroWritten { slug, n, pane, at } => {
                    self.retro_written(project, &slug, n, pane, at);
                }
                Call::ResearchAnswered { slug, id, pane } => {
                    self.research_answered(project, &slug, id, pane);
                }
                Call::ResearchStopped { slug, id, why } => {
                    self.research_stopped(project, &slug, id, why.into());
                }
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// The flow's part of the tick at `now`: every watch of `project`, kind by
    /// kind, each kind's calls done before the next is looked at.
    pub(in crate::flow) fn flow_tick(&mut self, project: &str, now: Instant) {
        self.graph_waits_tick(project);
        self.fix_rounds_tick(project, now);
        self.watching_tick(project, Watches::Conflicts, now);
        self.watching_tick(project, Watches::Own, now);
        self.watching_tick(project, Watches::Retro, now);
        self.research_tick(project, now);
        self.watching_tick(project, Watches::Idle, now);
        self.watching_tick(project, Watches::Stage, now);
    }

    /// Run `stage` of feature `slug` waits on nothing now: it goes on.
    fn run_goes_on(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(r) = (self.feature_mut(project, slug)).and_then(|f| f.runs.get_mut(&stage)) {
            r.go_on();
            self.save_feature(project, slug);
        }
    }
}
