//! The stage flow of `features::stages::code_review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::feature::{Stage, viewed};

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
        if feature.is_done(Stage::CodeReview) {
            self.show_warning("Code review is done: reopen it first".into());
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

    /// Feature `slug`'s Code review just started a fix round with its
    /// comments: they show as that round's fixes.
    pub(in crate::flow) fn comment_fix_round(&mut self, project: &str, slug: &str) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let round = f.fix_rounds;
        f.comment_fixes.push(crate::feature::fix_round::CommentFix {
            round,
            made: Vec::new(),
        });
        self.save_feature(project, slug);
    }
}
