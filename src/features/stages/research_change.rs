//! What research changes in a feature's record, made by the flow daemon
//! (`flow::Act::Research`): the desktop opens and watches the research
//! agents' tabs and says what came of them; the daemon keeps it.

use serde_json::{Value, json};

use crate::feature::{self, agents::ResearchRun, artifacts::Ask};

/// One change research makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResearchChange {
    /// `research.md` asks `asks`: answers whether any was new.
    Asked { asks: Vec<Ask> },
    /// Research `id`'s agent `agent` started in tab `pane`: answers
    /// whether it still waited to (if not, that tab is one too many).
    Started {
        id: u32,
        agent: String,
        pane: String,
    },
    /// Research `id` is answered: answers whether it was running still.
    Answered { id: u32 },
    /// Research `id` stopped without an answer: `why`.
    Stopped { id: u32, why: String },
    /// Run research `id` again: answers why not, if not.
    Rerun { id: u32 },
}

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn research_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ResearchChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::Research { change })
    }
}

impl crate::flow::engine::Engine {
    /// Make research's `change` to feature `slug`, and save it if it
    /// changed: its answer.
    pub(crate) fn change_research(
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
                let new = super::research::new_runs(f, &asks);
                if new.is_empty() {
                    return json!(false);
                }
                f.research.extend(new);
                json!(true)
            }
            ResearchChange::Started { id, agent, pane } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id && r.waits()) else {
                    return json!(false);
                };
                run.agent = agent.clone();
                run.pane = Some(pane);
                run.started = Some(now);
                f.log(now, format!("Research R{id} started: {agent}"));
                json!(true)
            }
            ResearchChange::Answered { id } => {
                let Some(run) = f.research.iter_mut().find(|r| r.id == id && r.running()) else {
                    return json!(false);
                };
                run.done = Some(now);
                run.pane = None;
                let what = format!("Research R{id} answered: {}", run.question);
                f.log(now, what);
                json!(true)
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
                    return json!(format!("No research R{id}"));
                };
                if run.running() {
                    return json!(format!("Research R{id} is running already"));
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
