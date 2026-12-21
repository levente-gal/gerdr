//! What a gerdr with a window adds to `after`.

use crate::flow::acted;
use super::*;
use crate::{Gerdr, Tab, projects::TabRecord};

impl Gerdr {
    /// The tabs of workspace `w` as gerdr saves them, as JSON: what undoing
    /// its closing opens again.
    pub(crate) fn kept_tabs(&self, w: usize) -> Vec<serde_json::Value> {
        self.kept_tabs_where(w, |_| true)
    }

    /// `kept_tabs`, but only those that come back once closed: a file's, or
    /// one with an app in it. A closed terminal doesn't.
    pub(crate) fn kept_app_tabs(&self, w: usize) -> Vec<serde_json::Value> {
        self.kept_tabs_where(w, |tab| tab.doc.is_some() || tab.layout.holds_apps())
    }

    fn kept_tabs_where(
        &self,
        w: usize,
        keep: impl Fn(&TabRecord) -> bool,
    ) -> Vec<serde_json::Value> {
        let Some(ws) = self.workspaces.get(w) else {
            return Vec::new();
        };
        (ws.tabs.iter())
            .filter_map(Tab::save)
            .filter(|tab| keep(tab))
            .filter_map(|tab| {
                serde_json::to_value(tab)
                    .inspect_err(|err| tracing::warn!("keeping a closed tab: {err}"))
                    .ok()
            })
            .collect()
    }

    /// Note that `step` followed shipping feature `slug` now, `tabs` its
    /// workspace's and `heads` its worktrees'.
    pub(crate) fn note_after_ship(
        &mut self,
        project: &str,
        slug: &str,
        step: AfterStep,
        tabs: Vec<serde_json::Value>,
        heads: Vec<feature::KeptHead>,
    ) {
        let change = acted::ShipAfterRan { step, tabs, heads };
        let _: bool = self.flow_act(project, slug, change);
    }

    /// Say `text`, a success of shipping feature `slug`: with a Reopen
    /// button when it closed its workspace, or its tabs, just now.
    pub(crate) fn show_shipped(&mut self, project: &str, slug: &str, text: String) {
        let closed = self.ui.overlays.feature_tab.take_just_closed(project, slug);
        let button = closed.map(|step| toast_button(project, slug, step));
        self.toast_with(text, crate::ui::toast::Level::Success, button);
    }

    /// Say that feature `slug`'s worktrees went, with a Restore button when
    /// they can come back.
    pub(crate) fn show_removed(
        &mut self,
        project: &str,
        slug: &str,
        text: String,
        abandoned: bool,
    ) {
        let can = (self.feature(project, slug))
            .is_some_and(|f| after_refusal(f, AfterStep::Remove).is_none());
        let button = can.then(|| toast_button(project, slug, AfterStep::Remove));
        // Not a success: no done green on what was given up.
        let level = match abandoned {
            true => crate::ui::toast::Level::Info,
            false => crate::ui::toast::Level::Success,
        };
        self.toast_with(text, level, button);
    }

    /// Undo `step`, as it last followed shipping feature `slug`; or say why
    /// it can't be.
    pub(crate) fn undo_after_ship(&mut self, project: &str, slug: &str, step: AfterStep) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        if let Some(why) = after_refusal(feature, step) {
            return self.show_warning(why);
        }
        if self.feature_busy(project, slug) {
            let title = feature.title.clone();
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        match step {
            AfterStep::Close | AfterStep::CloseTabs => {
                self.reopen_shipped_workspace(project, slug, step);
            }
            AfterStep::Remove => self.ship_run(project, slug, super::super::run::ShipRun::Restore),
        }
    }

    /// Open feature `slug`'s workspace again on its Ship page, with the tabs
    /// it had when shipping closed it, or them (`step`).
    fn reopen_shipped_workspace(&mut self, project: &str, slug: &str, step: AfterStep) {
        let Some(done) = (self.feature(project, slug))
            .and_then(|f| f.after_done(step))
            .cloned()
        else {
            return;
        };
        if !self.reopen_with_tabs(project, slug, &done) {
            return;
        }
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        if !self.flow_act(project, slug, acted::ShipAfterUndid { step }) {
            return;
        }
        let tabs = step == AfterStep::CloseTabs;
        self.show_success(match tabs {
            true => format!("Reopened the tabs of \u{201c}{title}\u{201d}"),
            false => format!("Reopened the workspace of \u{201c}{title}\u{201d}"),
        });
    }

    /// Show feature `slug`'s workspace on its page, opening it if it isn't,
    /// with the tabs `done` kept brought back into it. Whether it shows.
    fn reopen_with_tabs(&mut self, project: &str, slug: &str, done: &AfterDone) -> bool {
        let Some((w, _)) = self.ensure_feature_workspace(project, slug) else {
            return false;
        };
        let tabs: Vec<TabRecord> = (done.tabs.iter())
            .filter_map(|tab| {
                serde_json::from_value(tab.clone())
                    .inspect_err(|err| tracing::warn!("reading a kept tab: {err}"))
                    .ok()
            })
            .collect();
        let zed = self.restore_app_tabs(w, &tabs, true).1;
        if zed {
            self.launch_next_zed();
        }
        self.prune();
        self.arrange();
        self.open_feature(project, slug);
        true
    }

    /// Feature `slug`'s worktrees are back and set up again
    /// (`Effect::WorktreesBack`): its folders link to its stage files again,
    /// and its workspace opens with the tabs it had.
    pub(crate) fn worktrees_back(
        &mut self,
        project: &str,
        slug: &str,
        dirs: Vec<std::path::PathBuf>,
        text: String,
    ) {
        for dir in &dirs {
            self.view.features.docs_linked.remove(dir);
        }
        let done =
            (self.feature(project, slug)).and_then(|f| f.after_done(AfterStep::Remove).cloned());
        if let Some(done) = done {
            self.reopen_with_tabs(project, slug, &done);
        }
        self.show_success(text);
    }
}
