//! What a gerdr with a window adds to `checks`.

use crate::Gerdr;

impl Gerdr {
    /// Show the terminal of feature `slug`'s check `index`.
    pub(crate) fn show_check(&mut self, project: &str, slug: &str, index: usize) {
        let pane = (self.feature(project, slug))
            .and_then(|f| f.verify.as_ref())
            .and_then(|v| v.checks.get(index))
            .and_then(|c| c.pane.clone());
        // On another machine what's wrong was said, in that machine's words.
        let there = pane
            .as_deref()
            .is_some_and(|p| crate::machines::work::split_pane(p).is_some());
        if !pane.is_some_and(|pane| self.focus_test_run(&pane)) && !there {
            self.show_warning("That check's terminal isn't open: Run again opens one".into());
        }
    }
}
