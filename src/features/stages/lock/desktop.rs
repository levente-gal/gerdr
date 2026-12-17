//! What a gerdr with a window adds to `lock`.

use super::*;
use crate::{
    Gerdr,
    features::PanelOutcome,
    git::{repos::review::Review, worktrees::diff::DocOf},
};

impl Gerdr {
    /// Reopen done `stage` of feature `slug`, as its press plan says.
    pub(crate) fn reopen_stage(&mut self, project: &str, slug: &str, stage: Stage) {
        self.press_planned(project, slug, &PanelOutcome::Untick(stage), "");
    }

    /// Ask before starting current `stage` of feature `slug` over, as its
    /// press plan says.
    pub(crate) fn ask_start_over(&mut self, project: &str, slug: &str, stage: Stage) {
        self.press_planned(project, slug, &PanelOutcome::StartOver(stage), "");
    }

    /// `stage`'s file of feature `slug` went to the archive folder: its
    /// tabs here close, and those of other workspaces, with no comments
    /// left to save, say it is gone when they show.
    pub(crate) fn forget_doc_tabs(&mut self, project: &str, slug: &str, stage: Stage) {
        let is_it = |d: &DocOf| d.project == project && d.slug == slug && d.file.stage() == stage;
        let tabs = self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs);
        for wd in tabs.filter_map(|tab| tab.review_mut()).map(|r| &mut r.wd) {
            if wd.doc().is_some_and(is_it) {
                wd.diff.review = Review::default();
                wd.diff.review_dirty = false;
                wd.saved.clear();
            }
        }
        let Some(ws) = self.workspace() else {
            return;
        };
        let here: Vec<usize> = (ws.tabs.iter().enumerate())
            .filter(|(_, tab)| {
                let doc = tab.review().and_then(|r| r.wd.doc());
                doc.is_some_and(is_it)
            })
            .map(|(idx, _)| idx)
            .collect();
        for idx in here.into_iter().rev() {
            self.close_tab_now(idx);
        }
    }
}
