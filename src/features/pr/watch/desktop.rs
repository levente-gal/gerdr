//! What a gerdr with a window adds to `watch`.

use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    /// Ask before finishing review `slug`, whose pull request ended
    /// (`View::finish_review_ask`).
    pub(crate) fn ask_finish_pr_review(&mut self, project: &str, slug: &str) {
        let ending = self.ending_said(project, slug);
        match self.view.finish_review_ask(project, slug, ending) {
            Err(why) => self.show_warning(why),
            Ok((title, body)) => {
                let then = Then::FinishPrReview {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                };
                self.ask(title, body, "Finish", then);
            }
        }
    }

    /// Finish review `slug`, its pull request ended: done, its workspace
    /// closed unless its Ship page keeps it.
    pub(crate) fn finish_pr_review(&mut self, project: &str, slug: &str) {
        self.flow_act::<()>(project, slug, crate::flow::Act::FinishReview);
    }
}
