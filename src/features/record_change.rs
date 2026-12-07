//! Small changes a desktop makes to a feature's record, made by the flow
//! daemon (`flow::Act::Record`): the daemon is the one writer of records.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::feature::{self, Stage};

/// One small change a desktop makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RecordChange {
    /// Log `line` with it.
    Log { line: String },
    /// The cards of its Verify checks in terminal `pane` are dismissed.
    CheckCardOff { pane: String },
    /// `stage`'s agent tab is gone: answers whether its chat resumes.
    StagePaneGone { stage: Stage },
    /// Repository `repo` was touched, and is `touched` now.
    Touched {
        repo: String,
        touched: Box<feature::Repo>,
    },
    /// Repository `repo`'s base is branch `to.0` at commit `to.1`: answers
    /// the base before, none if it has no such repository.
    SetBase { repo: String, to: (String, String) },
    /// Its own checks are `checks`, and it skips `skip` of those it
    /// borrows: answers true.
    Checks {
        checks: BTreeMap<String, Vec<String>>,
        skip: BTreeMap<String, Vec<String>>,
    },
}

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn record_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: RecordChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::Record { change })
    }
}

impl crate::flow::engine::Engine {
    /// Make `change` to feature `slug`, and save it if it changed: its answer.
    pub(crate) fn change_record(
        &mut self,
        project: &str,
        slug: &str,
        change: RecordChange,
    ) -> Value {
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let out = match change {
            RecordChange::Log { line } => {
                f.log(now, line);
                Value::Null
            }
            RecordChange::CheckCardOff { pane } => {
                let Some(run) = f.verify.as_mut() else {
                    return Value::Null;
                };
                for c in &mut run.checks {
                    c.card_off |= c.pane.as_deref() == Some(pane.as_str());
                }
                Value::Null
            }
            RecordChange::StagePaneGone { stage } => {
                let Some(run) = f.runs.get_mut(&stage) else {
                    return json!(false);
                };
                run.pane = None;
                json!(run.resumes())
            }
            RecordChange::Touched { repo, touched } => {
                match f.repos.iter_mut().find(|r| r.key() == repo) {
                    Some(r) => *r = *touched,
                    None => f.repos.push(*touched),
                }
                f.log(now, format!("touched {repo}"));
                Value::Null
            }
            RecordChange::SetBase { repo, to } => {
                let Some(r) = f.repos.iter_mut().find(|r| r.key() == repo) else {
                    return Value::Null;
                };
                json!((
                    std::mem::replace(&mut r.base, to.0),
                    std::mem::replace(&mut r.base_commit, to.1),
                ))
            }
            RecordChange::Checks { checks, skip } => {
                f.checks = checks;
                f.skip_checks = skip;
                json!(true)
            }
        };
        self.save_feature(project, slug);
        out
    }
}
