//! What a gerdr with a window adds to `from_issue`.

use super::*;
use crate::inbox::{Detail, InboxItem, Target};

impl Gerdr {
    /// Start a feature from inbox item `item`: a todo's at once, an issue's
    /// once its text is read and, on the team's tracker, it is taken.
    pub(crate) fn start_feature_from(&mut self, item: &InboxItem) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let from = self.project_home();
        if let (Target::Todo(_), Detail::Todo { text, .. }) = (&item.target, &item.detail) {
            let title = text.lines().next().unwrap_or_default().trim().to_owned();
            let seed = Seed {
                from: "a todo".into(),
                idea: text.trim().to_owned(),
                issue: None,
                brief: None,
                run: None,
            };
            self.close_inbox();
            return self.open_seeded(from, &title, seed);
        }
        let issues = self.inbox.issues.issues();
        let Some(issue) = issues
            .into_iter()
            .find(|i| item_id(i) == item.id.0)
            .cloned()
        else {
            return self.show_warning("That issue is gone from the list".into());
        };
        if from.is_none() {
            return self.show_warning("Add a workspace with a folder to start a feature".into());
        }
        self.close_inbox();
        // Its page shows at once, reading it.
        let act = crate::flow::Act::StartFromIssue {
            from,
            issue: Box::new(issue),
            web: None,
        };
        self.flow_act::<()>(&project, "", act);
    }

    /// The issue of feature `slug`'s start was read (`Effect::IssueRead`):
    /// the new feature dialog opens seeded with it, in its project only.
    pub(crate) fn issue_read(
        &mut self,
        project: String,
        slug: String,
        from: Option<PathBuf>,
        title: &str,
        seed: Seed,
    ) {
        if self.project.as_deref() != Some(project.as_str()) {
            let act = crate::flow::Act::Starting {
                act: starting::Act::Stop,
            };
            self.flow_act::<()>(&project, &slug, act);
            return self.show_warning(format!(
                "{} was read for another project: start it from there",
                seed.from
            ));
        }
        self.open_seeded(from, title, seed);
        if let Some(dialog) = self.ui.overlays.new_feature.as_mut() {
            dialog.starting = Some(slug);
        }
    }

    /// A feature from a seeded dialog was made and kept, the issue it came
    /// from with it (`Effect::StartingMade`): its Discover agent starts on
    /// what it is for.
    pub(crate) fn seeded_made(&mut self, seed: Seed, project: String, slug: String) {
        if self.feature(&project, &slug).is_none() {
            return;
        }
        if let Some((id, n)) = seed.run {
            self.run_made(id, n, &slug);
        }
        let data = store::dir(None, &project, &slug);
        // Its brief written already: Discover is done with it.
        if let Some(brief) = seed.brief {
            let Some(path) = feature::artifacts::path(&data, Stage::Discover) else {
                return;
            };
            if let Err(err) = crate::projects::write_atomic(&path, brief.as_bytes()) {
                tracing::warn!("writing {}: {err}", path.display());
                return self.show_error(format!("Couldn't give it its brief: {err}"));
            }
            self.flow_act::<bool>(
                &project,
                &slug,
                crate::flow::Act::Approve {
                    stage: Stage::Discover,
                },
            );
            return;
        }
        let idea = seed.idea.trim();
        if !idea.is_empty() {
            let path = data.join(feature::artifacts::IDEA);
            if let Err(err) = std::fs::write(&path, format!("{idea}\n")) {
                tracing::warn!("writing {}: {err}", path.display());
                return self.show_error(format!("Couldn't keep what it is for: {err}"));
            }
        }
        // Started on its own: asked first where its skills aren't here.
        let (set, own) = (self.feature(&project, &slug))
            .map(|f| {
                (
                    self.projects.workflows(f, |w| w.skills.clone()).home,
                    f.skills.clone(),
                )
            })
            .unwrap_or_default();
        let wanted = feature::skills::wanted(&set, &self.settings.skills, Stage::Discover, &own);
        let without = crate::ui::confirm::Then::StartStage {
            project: project.clone(),
            slug: slug.clone(),
            stage: Stage::Discover,
        };
        if !self.ask_skills(&wanted, "Discover stage", without) {
            self.start_stage_agent(&project, &slug, Stage::Discover, false);
        }
    }
}
