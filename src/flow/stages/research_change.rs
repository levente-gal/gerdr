//! The stage flow of `features::stages::research_change`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::feature::{self, agents::ResearchRun};
use crate::features::stages::research_change::*;
use crate::flow::acted::{self, answer};
use serde_json::Value;

impl crate::flow::engine::Engine {
    /// Make research's `change` to feature `slug`, and save it if it
    /// changed: its answer.
    pub(in crate::flow) fn change_research(
        &mut self,
        project: &str,
        slug: &str,
        change: ResearchChange,
    ) -> Value {
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let out = match change {
            ResearchChange::Asked { asks } => {
                let new = crate::features::stages::research::new_runs(f, &asks);
                if new.is_empty() {
                    return answer::<acted::ResearchAsked>(false);
                }
                f.research.extend(new);
                answer::<acted::ResearchAsked>(true)
            }
            ResearchChange::Started { id, agent, pane } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id && r.waits()) else {
                    return answer::<acted::ResearchStarted>(false);
                };
                run.agent = agent.clone();
                run.pane = Some(pane);
                run.started = Some(now);
                f.log(now, format!("Research R{id} started: {agent}"));
                answer::<acted::ResearchStarted>(true)
            }
            ResearchChange::Answered { id } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id && r.running()) else {
                    return answer::<acted::ResearchAnswered>(false);
                };
                run.done = Some(now);
                run.pane = None;
                let what = format!("Research R{id} answered: {}", run.question);
                f.log(now, what);
                answer::<acted::ResearchAnswered>(true)
            }
            ResearchChange::Stopped { id, why } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id) else {
                    return Value::Null;
                };
                run.pane = None;
                run.started.get_or_insert(now);
                run.stopped = Some(why.clone());
                f.log(now, format!("Research R{id} stopped: {why}"));
                Value::Null
            }
            ResearchChange::Rerun { id } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id) else {
                    return answer::<acted::ResearchRerun>(Some(format!("No research R{id}")));
                };
                if run.running() {
                    return answer::<acted::ResearchRerun>(Some(format!("Research R{id} is running already")));
                }
                *run = ResearchRun {
                    id,
                    question: run.question.clone(),
                    why: run.why.clone(),
                    ..ResearchRun::default()
                };
                Value::Null
            }
        };
        self.save_feature(project, slug);
        out
    }
}
