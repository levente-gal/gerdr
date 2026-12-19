//! The stage flow of `features::stages::research`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::research::*;
use crate::features::stages::research_change::ResearchChange;
use crate::flow::watching::Watches;
use crate::{
    ai_work::SendKind,
    feature::{
        Feature, Stage, Status,
        agents::{allowed_into, with_prompt},
        artifacts::{self, Ask},
        store,
    },
    features::{
        prompts,
        stages::agents::{stamp, vars, write_prompt},
    },
};
use std::time::Instant;

impl crate::flow::engine::Engine {
    /// Research's `change` to feature `slug`: its answer, as `T`.
    fn research_changed<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ResearchChange,
    ) -> T {
        serde_json::from_value(self.change_research(project, slug, change)).unwrap_or_default()
    }

    /// Look at the research of every open feature of `project` at Discover,
    /// written here: start what was newly asked, as room allows, and take
    /// in what was answered or stopped.
    pub(in crate::flow) fn research_tick(&mut self, project: &str, now: Instant) {
        let Some(all) = self.view.features.all.get(project) else {
            return;
        };
        let slugs: Vec<String> = (all.iter())
            .filter(|f| f.status == Status::Open && f.current() == Some(Stage::Discover))
            // Its agent on another machine writes its questions there.
            .filter(|f| (f.runs.get(&Stage::Discover)).is_some_and(|r| r.machine.is_none()))
            .map(|f| f.slug.clone())
            .collect();
        for slug in &slugs {
            self.research_asked(project, slug);
        }
        self.watching_tick(project, Watches::Research, now);
        for slug in slugs {
            let starts = self
                .feature(project, &slug)
                .map(may_start)
                .unwrap_or_default();
            for id in starts {
                self.start_research(project, &slug, id);
            }
        }
    }

    /// Read feature `slug`'s `research.md` if it changed since last read,
    /// and keep the questions it newly asks.
    fn research_asked(&mut self, project: &str, slug: &str) {
        let data = store::dir(None, project, slug);
        let path = data.join(artifacts::RESEARCH);
        let key = (project.to_owned(), slug.to_owned());
        let Some(now) = stamp(&path) else {
            return;
        };
        // Read once per change, so one that can't be read is said once.
        if self.jobs.research_read.insert(key, now) == Some(now) {
            return;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                return;
            }
        };
        let asks = artifacts::research_asks(&text);
        self.research_changed::<bool>(project, slug, ResearchChange::Asked { asks });
    }

    /// Research `id` of feature `slug` is answered: close its tab (`pane`,
    /// if still there), log it, and tell Discover's agent.
    pub(in crate::flow) fn research_answered(
        &mut self,
        project: &str,
        slug: &str,
        id: u32,
        pane: Option<String>,
    ) {
        if let Some(pane) = &pane {
            self.close_herdr_pane(pane);
        }
        // Taken in already, by another desktop.
        if !self.research_changed::<bool>(project, slug, ResearchChange::Answered { id }) {
            return;
        }
        let path = artifacts::research_path(&store::dir(None, project, slug), id);
        let line = format!(
            "Research R{id} is answered in {}. Read it, and cite (R{id}) on the brief's lines it settles.",
            path.display()
        );
        // Not there, it is told by its prompt when it starts again (`vars`).
        if let Err(why) =
            self.tell_stage_agent(project, slug, Stage::Discover, SendKind::Research, &line)
        {
            tracing::info!("not telling Discover's agent of R{id}: {why}");
        }
    }

    /// Research `id` of feature `slug` stopped without an answer: `why`.
    pub(in crate::flow) fn research_stopped(
        &mut self,
        project: &str,
        slug: &str,
        id: u32,
        why: String,
    ) {
        self.research_changed::<()>(project, slug, ResearchChange::Stopped { id, why });
    }

    /// Start the agent of research `id` of feature `slug`, in a new tab of
    /// its workspace behind what shows. One that can't start says why on
    /// its card.
    fn start_research(&mut self, project: &str, slug: &str, id: u32) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(run) = feature.research.iter().find(|r| r.id == id) else {
            return;
        };
        let (agent, base) = match self.discover_agent(&feature) {
            Ok(pick) => pick,
            Err(why) => return self.research_stopped(project, slug, id, why),
        };
        let ask = Ask {
            id,
            question: run.question.clone(),
            why: run.why.clone(),
        };
        let command = match self.research_command(&feature, project, slug, &ask, &base) {
            Ok(command) => command,
            Err(why) => {
                tracing::warn!("{why}");
                self.show_error(why.clone());
                return self.research_stopped(project, slug, id, why);
            }
        };
        let label = tab_label(&agent, id);
        let pane = match self.open_feature_tab(&feature, &label, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(err) => {
                tracing::warn!("opening {label} of {project}/{slug}: {err}");
                let why = format!("Couldn't open a tab for {agent}");
                self.show_error(why.clone());
                return self.research_stopped(project, slug, id, why);
            }
        };
        let started = ResearchChange::Started {
            id,
            agent,
            pane: pane.clone(),
        };
        // Started meanwhile from another desktop: this tab is one too many.
        if !self.research_changed::<bool>(project, slug, started) {
            tracing::info!("closing {label} of {project}/{slug}: it runs already");
            self.close_herdr_pane(&pane);
        }
    }

    /// The command that starts agent CLI `base` on research question `ask`
    /// of `feature`: its prompt written to the feature's data folder.
    fn research_command(
        &self,
        feature: &Feature,
        project: &str,
        slug: &str,
        ask: &Ask,
        base: &str,
    ) -> Result<String, String> {
        let data = store::dir(None, project, slug);
        let names = self.projects.names(feature);
        let mut values = vars(feature, &names, &data, Stage::Discover);
        self.projects.sandbox_var(feature, &mut values);
        values.insert("research.id".into(), ask.id.to_string());
        values.insert("research.question".into(), ask.question.clone());
        values.insert("research.why".into(), ask.why.clone().unwrap_or_default());
        let answer = artifacts::research_path(&data, ask.id);
        values.insert("artifact.path".into(), answer.display().to_string());
        let text = prompts::render_builtin("research", &values)
            .map_err(|err| format!("Couldn't write the research prompt: {err}"))?;
        let prompt = write_prompt(&data, &format!("research-R{}.md", ask.id), &text)?;
        let start = self
            .start_line(feature, project, slug, Stage::Discover, &prompt)
            .map_err(|err| format!("Couldn't write the research prompt: {err}"))?;
        let line = allowed_into(base, &feature.agent_dirs_for(base, &data));
        Ok(with_prompt(&line, &start))
    }

    /// Run research `id` of feature `slug` again, from its card: a fresh
    /// agent once there is room. Why not, if refused.
    pub(in crate::flow) fn rerun_research(
        &mut self,
        project: &str,
        slug: &str,
        id: u32,
    ) -> Option<String> {
        let refused: Option<String> =
            self.research_changed(project, slug, ResearchChange::Rerun { id });
        if refused.is_some() {
            return refused;
        }
        if let Some(f) = self.feature(project, slug)
            && may_start(f).contains(&id)
        {
            self.start_research(project, slug, id);
        }
        None
    }

    /// Stop the agent of research `id` of feature `slug` by closing its
    /// tab: `research_watch` then takes it as stopped. Why not, if refused.
    pub(in crate::flow) fn stop_research(
        &mut self,
        project: &str,
        slug: &str,
        id: u32,
    ) -> Option<String> {
        let pane = (self.feature(project, slug))
            .and_then(|f| f.research.iter().find(|r| r.id == id && r.running()))
            .and_then(|r| r.pane.clone());
        let Some(pane) = pane else {
            return Some(format!("Research R{id} isn't running"));
        };
        self.close_herdr_pane(&pane);
        None
    }
}
