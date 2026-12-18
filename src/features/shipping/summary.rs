//! A shipping feature's summary: an agent writes `summary.md` in its data
//! dir from the brief, the plan and the diff, once Ship is reached or when
//! the user asks again. Ship's recap shows it, its pull requests take it as
//! their body and its squash as its message (`ship::pr_body`,
//! `ship::squash_message`).

#[cfg(feature = "desktop")]
mod desktop;

use crate::features::shipping::change::ShipChange;
use std::path::Path;

use crate::{
    feature::{
        Feature, SUMMARY_FILE, Stage, Status,
        agents::{command_line, with_prompt},
        store,
    },
    features::{
        prompts,
        stages::agents::{vars, write_prompt},
    },
};

/// What tells each repository's diff, for the prompt: "- <worktree>: `git
/// diff main...HEAD`". A pull request's review's own repositories only:
/// the summary is the body of their pull requests (ADR 0032).
fn diffs(feature: &Feature) -> String {
    (feature.own_repos())
        .map(|repo| {
            format!(
                "- {}: `git diff {}...HEAD` and `git log --oneline {}..HEAD`",
                repo.worktree.display(),
                repo.base,
                repo.base
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pull requests a review's own repositories go with, for the prompt to
/// read as context only: "- <worktree>: #516 <url>". None for a feature.
fn context(feature: &Feature) -> String {
    (feature.pulls().iter())
        .filter_map(|p| {
            let repo = feature.repo(&p.repo)?;
            Some(format!(
                "- {}: #{} {}",
                repo.worktree.display(),
                p.number,
                p.url
            ))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `feature` still wants a summary started on its own: at Ship or
/// done here, with none written and none asked for. A pull request's
/// review wants one only of its own repositories (ADR 0032).
pub fn wants_summary(feature: &Feature, data: &Path) -> bool {
    feature.writer.is_none()
        && (feature.pull().is_none() || feature.ships_own())
        && feature.shipping.summary.is_none()
        && (feature.status == Status::Open && feature.current() == Some(Stage::Ship))
        && !data.join(SUMMARY_FILE).exists()
}

impl crate::flow::engine::Engine {
    /// Ask an agent to write feature `slug`'s summary, in a tab of its
    /// workspace behind what shows. `asked`: the user pressed for it, so
    /// what stops it says so.
    pub(crate) fn write_ship_summary(&mut self, project: &str, slug: &str, asked: bool) {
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
