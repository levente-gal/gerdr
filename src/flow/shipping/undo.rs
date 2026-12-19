//! The stage flow of `features::shipping::undo`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{ShipStep, ship},
    features::{Busy, Done, Job},
};

impl crate::flow::engine::Engine {
    /// Undo `step` of repository `repo` of feature `slug` off the thread,
    /// once asked.
    pub(in crate::flow) fn undo_ship(
        &mut self,
        project: &str,
        slug: &str,
        repo: &str,
        step: ShipStep,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let undos = match ship::undo_of(&feature, repo, step) {
            Ok(undos) => undos,
            Err(why) => return self.show_warning(why),
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Ship,
            repo: Some(repo.to_owned()),
            what: format!("Undoing what shipped \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let (undone, failed) = ship::run_undo(&feature, &undos, "gh");
            Done::ShipUndone {
                project,
                slug,
                undone,
                failed,
            }
        });
    }

    /// What undoing feature `slug`'s steps came to: those undone count as
    /// never run, so its page offers them again.
    pub(in crate::flow) fn ship_undone(
        &mut self,
        project: &str,
        slug: &str,
        undone: Vec<(String, ShipStep)>,
        failed: Option<String>,
    ) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        let change = ShipChange::Undone {
            undone,
            failed: failed.clone(),
        };
        let said: Vec<String> = self.shipped_change(project, slug, change);
        self.probe_feature(project, slug);
        match failed {
            Some(why) => {
                tracing::warn!("undoing what shipped {project}/{slug}: {why}");
                self.show_error(format!(
                    "Couldn't undo all of \u{201c}{title}\u{201d}: {why}"
                ));
            }
            None => self.show_success(format!(
                "Undone for \u{201c}{title}\u{201d}: {}",
                said.join(", ")
            )),
        }
    }
}
