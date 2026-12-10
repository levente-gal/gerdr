//! What a gerdr with a window adds to `own_checks`.

use super::*;
use crate::{
    Gerdr,
    ui::{menu::MenuAction, toast::Level},
};

impl Gerdr {
    /// Ask for the checks only feature `slug` runs.
    pub(crate) fn ask_own_checks(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_error("That feature is gone".into());
        };
        let about = "They run beside the project's: a command a line, after the repository it \
                     runs in, or alone to run in the feature's folder";
        let text = to_lines(&feature.checks);
        self.ask_checks(project, slug, about.to_owned(), text);
    }

    /// Make `text` the checks only feature `slug` runs, from its next run:
    /// whether it could be.
    pub(crate) fn save_own_checks(&mut self, project: &str, slug: &str, text: &str) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            self.show_error("That feature is gone".into());
            return false;
        };
        let before = Before::of(feature);
        // As it was: one a hand wrote over several lines stays so.
        if text.trim() == to_lines(&before.checks) {
            return true;
        }
        let repos: Vec<String> = feature.repos.iter().map(|r| r.key()).collect();
        let repos: Vec<String> = repos
            .into_iter()
            .chain(before.checks.keys().cloned())
            .collect();
        let checks = match from_lines(text, &repos) {
            Ok(checks) => checks,
            Err(why) => {
                self.show_error(why);
                return false;
            }
        };
        let change = RecordChange::Checks {
            checks,
            skip: before.skip.clone(),
        };
        // Not written: the flow said why.
        if !self.record_change::<bool>(project, slug, change) {
            return false;
        }
        let said = "This feature's checks saved; they apply from the next run";
        self.own_checks_changed(said, before);
        true
    }

    /// Skip the check `command` feature `slug` borrows for `repo`, or stop
    /// skipping it: from a card on its Verify page. It applies from the next
    /// run, and can be undone.
    pub(crate) fn set_check_skipped(
        &mut self,
        project: &str,
        slug: &str,
        repo: &str,
        command: &str,
        skip: bool,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_error("That feature is gone".into());
        };
        let before = Before::of(feature);
        let change = skip_change(feature, repo, command, skip);
        // Not written: the flow said why.
        if !self.record_change::<bool>(project, slug, change) {
            return;
        }
        let said = match skip {
            true => "Skipped for this feature; it applies from the next run",
            false => "No longer skipped; it applies from the next run",
        };
        self.own_checks_changed(said, before);
    }

    fn own_checks_changed(&mut self, said: &str, before: Before) {
        let undo = MenuAction::RestoreOwnChecks(Box::new(before));
        self.toast_with(
            said.to_owned(),
            Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
    }

    /// Put a feature's own checks back as they were.
    pub(crate) fn restore_own_checks(&mut self, was: Before) {
        if self.feature(&was.project, &was.slug).is_none() {
            return self.show_error("That feature is gone".into());
        }
        let change = RecordChange::Checks {
            checks: was.checks,
            skip: was.skip,
        };
        // Not written: the flow said why.
        if self.record_change::<bool>(&was.project, &was.slug, change) {
            self.show_success("This feature's checks put back".into());
        }
    }
}
