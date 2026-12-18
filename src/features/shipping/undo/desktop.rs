//! What a gerdr with a window adds to `undo`.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    /// Ask before undoing `step` of repository `repo` of feature `slug`,
    /// saying what it does; or say why it can't be undone.
    pub(crate) fn ask_undo_ship(&mut self, project: &str, slug: &str, repo: &str, step: ShipStep) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if self.feature_busy(project, slug) {
            let title = feature.title.clone();
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        let probe = self.last_probe(project, slug);
        if matches!(
            step,
            ShipStep::Push | ShipStep::PushBranch | ShipStep::OpenPr
        ) && crate::features::pr_merged(probe, repo)
        {
            return self.show_warning(format!(
                "The pull request of {repo} was merged on GitHub: that can't be undone here"
            ));
        }
        let undos = match ship::undo_of(feature, repo, step) {
            Ok(undos) => undos,
            Err(why) => return self.show_warning(why),
        };
        let branch = feature.push_branch();
        let body = (undos.iter())
            .map(|u| u.label(&branch))
            .collect::<Vec<_>>()
            .join("\n");
        let then = Then::UndoShip {
            project: project.to_owned(),
            slug: slug.to_owned(),
            repo: repo.to_owned(),
            step,
        };
        self.ask(question(repo, step), body, "Undo", then);
    }
}
