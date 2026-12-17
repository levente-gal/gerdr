//! What a gerdr with a window adds to `update`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Ask before taking the base of repository `repo` into feature
    /// `slug`'s branch, `way`, saying what follows, as its press plan says.
    pub(crate) fn ask_update_base(
        &mut self,
        project: &str,
        slug: &str,
        repo: String,
        way: UpdateWay,
    ) {
        let update = crate::features::PanelOutcome::UpdateBase(repo, way);
        self.press_planned(project, slug, &update, "");
    }

    /// Ask before merging their bases into every repository of feature
    /// `slug` that is behind with no conflict, as its last check read them.
    pub(crate) fn ask_update_all_bases(&mut self, project: &str, slug: &str) {
        let update = crate::features::PanelOutcome::UpdateAllBases;
        self.press_planned(project, slug, &update, "");
    }
}
