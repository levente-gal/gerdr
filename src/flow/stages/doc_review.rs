//! The stage flow of `features::stages::doc_review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::doc_review::*;
use crate::{
    feature::{Stage, store},
    git::repos::review::{self, Review},
};

impl crate::flow::engine::Engine {
    /// Change the line comments on `file` of feature `slug` (see
    /// `DocCommentChange`): the daemon is the one that writes them, so a
    /// desktop and a browser see the same. Why not, if not.
    pub(in crate::flow) fn change_doc_comments(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
        change: DocCommentChange,
    ) -> Option<String> {
        if self.feature(project, slug).is_none() {
            return Some(format!("No feature {slug} in {project}"));
        }
        // Of no feature: a desktop keeps those itself.
        if matches!(file, DocFile::ChatPlan(_) | DocFile::Proposal(_)) {
            return Some("Not a feature's file".into());
        }
        let dir = store::dir(None, project, slug);
        let path = file.comments(&dir);
        let review = match changed_doc_comments(review::load_file(&path), file, &dir, change) {
            Ok(review) => review,
            Err(why) => return Some(why),
        };
        if let Err(err) = review::save_file(&path, &review) {
            tracing::warn!("saving {}: {err}", path.display());
            return Some(format!("Couldn't save the comments: {err}"));
        }
        // Every desktop showing it takes them in at once.
        self.doc_reread_shown(project, slug, file);
        None
    }

    /// `stage`'s file of feature `slug` is approved or sent back: the line
    /// comments saved on it go, as a desktop's review deletes them, for a
    /// client that has none.
    pub(in crate::flow) fn drop_doc_comments(&mut self, project: &str, slug: &str, stage: Stage) {
        let path = DocFile::Stage(stage).comments(&store::dir(None, project, slug));
        if let Err(err) = review::save_file(&path, &Review::default()) {
            tracing::warn!("deleting {}: {err}", path.display());
            self.show_warning(format!("Couldn't delete the comments on it: {err}"));
        }
    }

    /// Keep comments `sent` with feature `slug`'s `stage` draft just sent
    /// back, for its card.
    pub(in crate::flow) fn sent_back_comments(
        &mut self,
        project: &str,
        slug: &str,
        stage: crate::feature::Stage,
        sent: Vec<crate::feature::fix_round::Asked>,
    ) {
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(draft) = crate::feature::drafts::latest(&mut f.drafts, stage)
                .filter(|d| d.sent_back.is_some() && d.comments.is_empty())
        {
            draft.comments = sent;
            self.save_feature(project, slug);
        }
    }
}
