//! What a gerdr with a window adds to `views`.

use super::*;
use crate::Gerdr;
use std::collections::BTreeSet;

impl Gerdr {
    /// Which machine writes feature `slug` of `project`, when it is shown here
    /// and written on another.
    pub(crate) fn feature_writer(&self, project: &str, slug: &str) -> Option<&str> {
        self.feature(project, slug)?.writer.as_deref()
    }

    /// This project's features other machines write.
    pub(crate) fn viewed_of(&self, project: &str) -> &[Feature] {
        self.view.viewed_of(project)
    }

    /// Whether this machine is `id`.
    pub(crate) fn is_this_machine(id: &str) -> bool {
        crate::flow::engine::Engine::is_this_machine(id)
    }

    /// How pane `pane` of a feature another machine writes stands, unless it is
    /// no such pane: what can't be told is taken to be there, as ever.
    pub(crate) fn seen_pane_state(
        &self,
        pane: &str,
    ) -> Option<(Option<crate::panes::herdr::AgentStatus>, bool)> {
        let seen = self.view.features.seen.get(pane)?;
        let known = seen.stands(feature::now()) && self.machines.work_of(&seen.writer).is_some();
        Some(match known {
            true => (seen.status, seen.alive),
            false => (Some(crate::panes::herdr::AgentStatus::Unknown), true),
        })
    }

    /// Whether what pane `pane`'s writer says can't be told now.
    pub(crate) fn seen_out_of_reach(&self, pane: &str) -> Option<bool> {
        let seen = self.view.features.seen.get(pane)?;
        Some(!seen.stands(feature::now()) || self.machines.work_of(&seen.writer).is_none())
    }

    /// The line showing pane `pane` of a feature another machine writes, in a
    /// terminal here, or why there is none. One in its writer's own session shows
    /// in that machine's gerdr: it is only looked at. One on a worker goes to
    /// whoever asks last, as there nothing is taken from anyone's screen.
    pub(crate) fn seen_pane_line(&self, pane: &str) -> Option<Result<String, String>> {
        let seen = self.view.features.seen.get(pane)?;
        let (id, _) = split_pane(pane)?;
        let writer = self.machines.machine_name(&seen.writer);
        let Some(terminal) = seen.terminal.as_deref().filter(|_| seen.alive) else {
            return Some(Err(format!("That terminal is gone from {writer}")));
        };
        if !seen.stands(feature::now()) {
            return Some(Err(format!(
                "gerdr on {writer} isn't saying how its work stands: open it there"
            )));
        }
        if Self::is_this_machine(id) {
            return Some(Ok(crate::machines::work::attach_here(terminal)));
        }
        let name = self.machines.machine_name(id);
        let Some(work) = self.machines.work_of(id) else {
            return Some(Err(format!("Connect {name} to show what runs there")));
        };
        Some(Ok(match &seen.session {
            Some(session) => work.observe_line(terminal, session, seen.rows, &name),
            None => work.attach_line(terminal, &name),
        }))
    }

    /// What the flow daemon views of other machines came as it mirrors it:
    /// the workspaces of those gone with no word close.
    pub(crate) fn viewed_came(&mut self, mirror: &crate::features::Mirror) {
        for (id, name) in &mirror.names {
            (self.machines.names)
                .entry(id.clone())
                .or_insert_with(|| name.clone());
        }
        self.view.features.seen = mirror.seen.clone();
        self.view.features.code_here = mirror.code_here.iter().cloned().collect();
        let mut viewed = mirror.viewed.clone();
        for f in viewed.values_mut().flatten() {
            f.writer = (mirror.writers.iter())
                .find(|((p, s), _)| *p == f.project && *s == f.slug)
                .map(|(_, writer)| writer.clone());
        }
        if self.view.features.viewed == viewed {
            return;
        }
        self.view.features.viewed = viewed;
        self.seen_folders_changed();
        self.prune();
        self.sync_feature_panel();
        self.sync_feature_page();
    }

    /// The viewed features whose code this desktop wants here: those shown or
    /// with a workspace.
    pub(crate) fn code_wanted(&self) -> BTreeSet<(String, String)> {
        (self.view.features.viewed.values().flatten())
            .filter(|f| {
                let shown = (self.ui.overlays.feature_tab.panel.as_ref())
                    .is_some_and(|p| p.project == f.project && p.slug == f.slug);
                shown || self.feature_workspace(&f.project, &f.slug).is_some()
            })
            .map(|f| (f.project.clone(), f.slug.clone()))
            .collect()
    }

    /// Close feature `slug`'s workspace here and say `closed`, unless what the user
    /// started runs in it: then only say `running`. Views of what ran elsewhere
    /// aren't that.
    pub(crate) fn close_feature_workspace(
        &mut self,
        project: &str,
        slug: &str,
        running: String,
        closed: String,
    ) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let panes: Vec<_> = (self.workspaces[w].tabs.iter())
            .flat_map(|tab| &tab.panes)
            .filter(|p| {
                let herdr = p.herdr.as_ref().map(|h| h.pane_id.as_str());
                !herdr.is_some_and(|pane| self.machines.is_machine_view(pane))
            })
            .filter_map(|p| self.running_in(p))
            .collect();
        if !panes.is_empty() {
            return self.show_warning(running);
        }
        self.close_workspace_now(w);
        self.show_warning(closed);
    }

    /// Everything reading a feature's files finds those of the ones shown here.
    pub(crate) fn seen_folders_changed(&self) {
        self.view.seen_folders_changed();
    }
}
