//! The stage flow of `features::stages::tell`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::tell::*;
use crate::{
    ai_work::{SendKind, Via},
    feature::{Feature, Stage, agents::StageRun},
    features::stages::build::TAB_GONE,
    flow::agent_pane::AgentPane,
};

impl crate::flow::engine::Engine {
    /// `told` didn't reach the agent `via`: `why` (see `Live::told_failed`).
    // Called from outside flow: machines::work.
    pub(crate) fn told_failed(&self, told: &Told, via: Via, why: &str) {
        self.ai_work.told_failed(told, via, why);
    }

    /// Type `line` into the agent of `stage` of feature `slug`, for `kind`.
    /// It goes as it does today: a nudge straight to where the agent is; a
    /// prompt to its tab while it waits for one; anything else only once
    /// the prompt was sent.
    pub(in crate::flow) fn tell_stage_agent(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        kind: SendKind,
        line: &str,
    ) -> Result<(), String> {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return Err("the feature is gone".into());
        };
        self.tell_agent(&feature, stage, kind, line)
    }

    /// Send `line` to the Build agent of `feature`, for `kind`, if it is
    /// there. New fixes don't go to one that isn't the agent picked for
    /// them now: a fresh one of the pick starts instead.
    pub(in crate::flow) fn tell_build_agent(
        &mut self,
        feature: &Feature,
        kind: SendKind,
        line: &str,
    ) -> Result<(), String> {
        let new_work = matches!(
            kind,
            SendKind::Compact | SendKind::FixPlan | SendKind::FixGo | SendKind::SendBack
        );
        if new_work
            && self
                .view
                .stage_agent_moved(&self.projects, feature, Stage::Build)
        {
            return Err("another agent is picked for the fixes".into());
        }
        self.tell_agent(feature, Stage::Build, kind, line)
    }

    /// Type `line` into `stage`'s agent of `feature` as it is now, and keep
    /// it with the feature's AI work.
    fn tell_agent(
        &mut self,
        feature: &Feature,
        stage: Stage,
        kind: SendKind,
        line: &str,
    ) -> Result<(), String> {
        let run = feature.runs.get(&stage);
        let told = Told {
            project: feature.project.clone(),
            slug: feature.slug.clone(),
            stage,
            n: run.map_or(0, |r| r.n),
            kind,
            text: line.to_owned(),
        };
        let sent = self.send_told(&feature.project, run, &told);
        self.ai_work.keep_told(&told, via(run), &sent);
        sent
    }

    /// Type `told` into the agent of `run`.
    fn send_told(
        &mut self,
        project: &str,
        run: Option<&StageRun>,
        told: &Told,
    ) -> Result<(), String> {
        let kind = told.kind;
        if kind == SendKind::Nudge {
            // A fresh agent is nudged as it starts: whatever runs there.
            let pane = run.and_then(StageRun::agent_pane);
            let pane = pane.ok_or_else(|| String::from(TAB_GONE))?;
            return self.tell_agent_pane(&pane, told);
        }
        if kind != SendKind::Start && run.is_some_and(|r| r.unsent()) {
            return Err("its prompt wasn't sent yet".into());
        }
        let pane = run
            .and_then(|r| r.pane.clone())
            .filter(|p| self.pane_there(project, p))
            .ok_or_else(|| String::from(TAB_GONE))?;
        self.tell_agent_pane(&AgentPane::of(&pane), told)
    }
}
