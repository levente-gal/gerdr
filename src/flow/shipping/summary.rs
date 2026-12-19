//! The stage flow of `features::shipping::summary`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::summary::*;
use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{
        SUMMARY_FILE, Stage,
        agents::{command_line, with_prompt},
        store,
    },
    features::{
        prompts,
        stages::agents::{vars, write_prompt},
    },
};

impl crate::flow::engine::Engine {
    /// Ask an agent to write feature `slug`'s summary, in a tab of its
    /// workspace behind what shows. `asked`: the user pressed for it, so
    /// what stops it says so.
    pub(in crate::flow) fn write_ship_summary(&mut self, project: &str, slug: &str, asked: bool) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let say = |engine: &mut Self, why: String| {
            tracing::warn!("writing the summary of {project}/{slug}: {why}");
            if asked {
                engine.show_warning(format!(
                    "Couldn't write the summary of \u{201c}{}\u{201d}: {why}",
                    feature.title
                ));
            }
        };
        let (agent, base) = match self.view.summary_agent(&self.projects, &feature) {
            Ok(pick) => pick,
            Err(why) => return say(self, why),
        };
        let data = store::dir(None, project, slug);
        let n = feature.shipping.summary.as_ref().map_or(1, |run| run.n + 1);
        let names = self.projects.names(&feature);
        let mut values = vars(&feature, &names, &data, Stage::Ship);
        self.projects.sandbox_var(&feature, &mut values);
        values.insert(
            "summary.path".into(),
            data.join(SUMMARY_FILE).display().to_string(),
        );
        values.insert("summary.diffs".into(), diffs(&feature));
        values.insert("summary.context".into(), context(&feature));
        let danger = (feature.review.as_ref()).and_then(|r| r.danger.as_ref());
        values.insert(
            "summary.danger".into(),
            danger.map(|d| d.said()).unwrap_or_default(),
        );
        let text = match prompts::render_builtin("summary", &values) {
            Ok(text) => text,
            Err(err) => return say(self, format!("its prompt couldn't be written: {err}")),
        };
        let prompt = match write_prompt(&data, &format!("summary-{n}.md"), &text) {
            Ok(prompt) => prompt,
            // It follows "Couldn't write the summary of …: ".
            Err(why) => return say(self, why.replacen("Couldn't", "couldn't", 1)),
        };
        let line = command_line(&base, &prompt, &feature.agent_dirs_for(&base, &data));
        let start = format!("Read {} and follow it.", prompt.display());
        let command = with_prompt(&line, &start);
        let tab = crate::features::stages::agents::summary_tab_label(&agent);
        let pane = match self.open_feature_tab(&feature, &tab, &feature.dir, &command) {
            Ok(pane) => pane,
            Err(why) => return say(self, format!("its tab didn't open: {why}")),
        };
        let change = ShipChange::SummaryAsked {
            agent: agent.clone(),
            pane,
            n,
        };
        if self.change_ship(project, slug, change) != serde_json::Value::Bool(true) {
            return;
        }
        if asked {
            self.show_success(format!("{agent} is writing the summary"));
        }
    }
}
