//! The stage flow of `features::shipping::after`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{AfterStep, layout},
    features::{Busy, Done, Job},
};

impl crate::flow::engine::Engine {
    /// Bring feature `slug`'s worktrees back off the thread, as they were
    /// when they went.
    pub(in crate::flow) fn restore_worktrees(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(heads) = (feature.after_done(AfterStep::Remove)).map(|d| d.heads.clone()) else {
            return;
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Remove,
            repo: None,
            what: format!("Restoring \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::WorktreesRestored {
            result: layout::restore(&feature, &heads),
            project,
            slug,
        });
    }

    /// Restoring feature `slug`'s worktrees came to `result`: back, they are
    /// set up again (what isn't in git is copied, its commands run), and its
    /// workspace opens with the tabs it had.
    pub(in crate::flow) fn worktrees_restored(
        &mut self,
        project: &str,
        slug: &str,
        result: Result<(), String>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        if let Err(why) = result {
            tracing::warn!("restoring the worktrees of feature {project}/{slug}: {why}");
            return self.show_error(format!(
                "Couldn't restore the worktrees of \u{201c}{title}\u{201d}: {why}"
            ));
        }
        let restored = self.shipped_change::<Option<(bool, Vec<std::path::PathBuf>)>>(
            project,
            slug,
            ShipChange::Restored,
        );
        let Some((abandoned, dirs)) = restored else {
            return;
        };
        let setting_up = self.start_setup_of(project, slug, None);
        self.probe_feature(project, slug);
        let what = match abandoned {
            true => format!("\u{201c}{title}\u{201d}"),
            false => format!("the worktrees of \u{201c}{title}\u{201d}"),
        };
        let text = match setting_up {
            true => format!("Restored {what}; setting it up"),
            false => format!("Restored {what}"),
        };
        self.out.push(crate::flow::engine::Effect::WorktreesBack {
            project: project.to_owned(),
            slug: slug.to_owned(),
            dirs,
            text,
        });
    }
}
