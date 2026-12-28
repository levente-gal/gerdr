//! The stage flow of `features::stages::code_review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::feature::{Stage, viewed};
use crate::features::stages::code_review::{REVIEW_DONE, code_locked};

impl crate::flow::engine::Engine {
    /// Tick `files` of feature `slug` viewed in Code review, or untick them
    /// (`one`: toggle the one): how many were left out for changes not
    /// committed; none when refused, and why is said.
    pub(in crate::flow) fn set_viewed(
        &mut self,
        project: &str,
        slug: &str,
        files: &[viewed::ManyFile],
        one: bool,
    ) -> Option<usize> {
        let Some(feature) = self.feature_mut(project, slug) else {
            self.show_warning("That feature is gone".into());
            return None;
        };
        // A fix round of a later stage takes comments, but no ticks.
        let done = feature.is_done(Stage::CodeReview).then_some(REVIEW_DONE);
        if let Some(why) = done.or_else(|| code_locked(feature)) {
            self.show_warning(why.into());
            return None;
        }
        let set = match (one, files) {
            (true, [(key, blob, dirty)]) => {
                (feature.viewed.toggle(key, blob.as_deref(), *dirty)).map(|_| 0)
            }
            _ => feature.viewed.set_many(files),
        };
        match set {
            Ok(left) => {
                self.save_feature(project, slug);
                Some(left)
            }
            Err(why) => {
                self.show_warning(why.into());
                None
            }
        }
    }
}
