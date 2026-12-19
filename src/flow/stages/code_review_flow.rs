//! The stage flow of `features::stages::code_review_flow`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::code_review::{COMMENTS, NO_OWN_COMMENT, POSTED_LATER, stage_refusal};
use crate::features::stages::code_review_flow::*;
use crate::features::stages::doc_review::DocCommentChange;
use crate::{
    feature::{Stage, store},
    git::repos::review::{self, Review},
};
use std::path::{Path, PathBuf};

impl crate::flow::engine::Engine {
    /// Change feature `slug`'s Code review comments (see `DocCommentChange`):
    /// the daemon is the one that writes them, so a desktop and a browser
    /// see the same. Why not, if not.
    pub(in crate::flow) fn change_code_comments(
        &mut self,
        project: &str,
        slug: &str,
        change: DocCommentChange,
    ) -> Option<String> {
        let Some(feature) = self.feature(project, slug) else {
            return Some(format!("No feature {slug} in {project}"));
        };
        let path = store::dir(None, project, slug).join(COMMENTS);
        if let Err(why) = write_code_comment(feature, &path, change) {
            return Some(why);
        }
        self.code_comments_changed(project, slug);
        None
    }

    /// Every desktop's open review of feature `slug` takes its Code review
    /// comments in again.
    fn code_comments_changed(&mut self, project: &str, slug: &str) {
        self.out.push(crate::flow::engine::Effect::CodeComments {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    /// Send feature `slug`'s Code review comments to the Build agent, as a
    /// desktop's review does (`Gerdr::feature_send_back`): to plan their
    /// fixes, or, `unplanned`, to make them from a plan gerdr writes of
    /// them. Sent, they are kept for the round and deleted. Why not, if not;
    /// none too when the flow said why itself, or asked which agent first.
    pub(in crate::flow) fn code_review_fixes(
        &mut self,
        project: &str,
        slug: &str,
        unplanned: bool,
    ) -> Option<String> {
        use crate::features::stages::fix::FixStart;
        let Some(f) = self.feature(project, slug).cloned() else {
            return Some(format!("No feature {slug} in {project}"));
        };
        if f.posts_review() {
            return Some(POSTED_LATER.into());
        }
        if let Some(why) = stage_refusal(f.current()) {
            return Some(why);
        }
        let path = store::dir(None, project, slug).join(COMMENTS);
        let own = review::load_file(&path).without_findings();
        if own.is_empty() {
            return Some(NO_OWN_COMMENT.into());
        }
        let names = self.projects.names(&f);
        let branch = f.branch();
        let repo = |root: &Path| f.touched().find(|r| r.worktree == root);
        let order: Vec<PathBuf> = f.touched().map(|r| r.worktree.clone()).collect();
        // Each repository with its branch, as a desktop's review names it.
        let label = |root: &Path| match repo(root) {
            Some(r) => {
                let on = r.branch.clone().unwrap_or_else(|| branch.clone());
                format!("{} \u{b7} {on}", names.label(r))
            }
            None => root.display().to_string(),
        };
        // shortcut: no comment is marked outdated (a desktop checks each
        // against the diff it shows); read the diff here if that bites.
        let text = review::numbered_markdown(&own, &order, label, |_| false);
        let again = Some(FixStart::CodeReview {
            text: text.clone(),
            unplanned,
        });
        let what = "review comments";
        let started = match unplanned {
            true => {
                let mut plan = crate::feature::fix_round::header(
                    &f.title,
                    "Code review's comments, sent to fix with no plan asked for: each is the user's, as written. Read the code each is about before you change it.",
                );
                plan.push_str(&review::plan_items(&own, |root| {
                    repo(root).map(|r| names.label(r))
                }));
                self.fix_input(project, slug, what, &text, again)
                    .is_some_and(|input| {
                        self.start_unplanned_fix_round(
                            project,
                            slug,
                            Stage::CodeReview,
                            what,
                            input,
                            &plan,
                        )
                    })
            }
            false => self.send_to_build(project, slug, Stage::CodeReview, what, text, again),
        };
        if !started {
            return None;
        }
        if let Some(copy) = self.keep_comments(project, slug) {
            let ids = (0..review::load_file(&copy).comments.len())
                .map(review::comment_id)
                .collect();
            let back = crate::feature::fix_round::GiveBack::Comments { copy, ids };
            self.fix_round_gives_back(project, slug, back);
            self.comment_fix_round(project, slug);
        }
        if let Err(err) = review::save_file(&path, &Review::default()) {
            tracing::warn!("deleting {}: {err}", path.display());
            self.show_warning(format!("Couldn't delete the sent comments: {err}"));
        }
        self.code_comments_changed(project, slug);
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
        None
    }
}
