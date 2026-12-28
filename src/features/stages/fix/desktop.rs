//! What a gerdr with a window adds to `fix`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// The user picked the agent of the fixes of feature `slug`'s plan
    /// (`Engine::ask_who_fixes`): a fresh one or the one that planned them
    /// (`fresh`), and they go as `go` says without asking again.
    pub(crate) fn fixes_agent_picked(&mut self, project: &str, slug: &str, go: Go, fresh: bool) {
        let act = crate::flow::acted::FixesGo {
            go,
            fresh: Some(fresh),
        };
        if !self.flow_act(project, slug, act) {
            return;
        }
        // As Make fixes does (`make_fixes_now`): the plan is done with.
        if matches!(go, Go::Approved | Go::Stopped) {
            self.doc_done(project, slug, DocFile::FixPlan);
            self.close_done_doc_tabs(project, slug, |file| file == DocFile::FixPlan);
        }
        self.show_build_agent(project, slug);
    }

    /// Ask before dropping the open round of feature `slug`, as its press
    /// plan says.
    pub(crate) fn ask_drop_fix_plan(&mut self, project: String, slug: String) {
        self.press_planned(
            &project,
            &slug,
            &crate::features::PanelOutcome::DropFixPlan,
            "",
        );
    }
}
