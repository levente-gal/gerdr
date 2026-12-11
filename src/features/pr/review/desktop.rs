//! What a gerdr with a window adds to `review`.

use super::*;
use crate::{Gerdr, github::ci};

impl Gerdr {
    /// See `Features::pr_review_of`.
    pub(crate) fn pr_review_of(
        &self,
        project: &str,
        host: &str,
        slug: &str,
        number: u64,
    ) -> Option<String> {
        self.view.features.pr_review_of(project, host, slug, number)
    }

    /// Review the pull request whose page is `url` in the open project:
    /// open its review if it has one, else the review dialog from
    /// workspace `at`'s folder (else the focused one's, else the project's
    /// first workspace's), it picked once listed, to pick the reviewer and
    /// any pull requests going with it.
    pub(crate) fn start_pr_review(&mut self, at: Option<usize>, url: &str) {
        let Some((host, slug, number)) = ci::pull_request_of(url) else {
            return self.show_warning(format!("{url} isn't a pull request"));
        };
        if let Some(id) = self.project.clone()
            && let Some(open) = self.view.features.pr_review_of(&id, &host, &slug, number)
        {
            return self.open_feature(&id, &open);
        }
        let from = self.dialog_from(at);
        self.open_dialog(from, Some((host, slug, number)));
    }

    /// Review `slug` was titled `title` from `old`: its workspace follows,
    /// unless the user named it.
    pub(crate) fn review_retitled(&mut self, slug: &str, old: &str, title: &str) {
        if old.is_empty() || old == title {
            return;
        }
        let named: Vec<usize> = (0..self.workspaces.len())
            .filter(|&w| self.workspaces[w].name == old)
            .filter(|&w| self.workspace_feature(w).is_some_and(|g| g.slug == slug))
            .collect();
        for w in named {
            self.rename_workspace(w, title.to_owned());
        }
    }

    /// Why review `f`'s pull requests can't change now, if they can't.
    pub(crate) fn review_refusal(&self, f: &Feature) -> Option<String> {
        let title = &f.title;
        if f.status != Status::Open
            || f.writer.is_some()
            || f.marks.contains_key(&feature::Stage::Ship)
        {
            return Some(format!(
                "\u{201c}{title}\u{201d} can't change its pull requests now"
            ));
        }
        self.feature_busy(&f.project, &f.slug)
            .then(|| format!("\u{201c}{title}\u{201d} is busy; try again once it is done"))
    }
}
