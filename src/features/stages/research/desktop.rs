//! What a gerdr with a window adds to `research`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Run research `id` of feature `slug` again, from its card: a fresh
    /// agent once there is room, started by the flow daemon.
    pub(crate) fn rerun_research(&mut self, project: &str, slug: &str, id: u32) {
        let change = ResearchChange::Rerun { id };
        let act = crate::flow::Act::Research { change };
        let refused: Option<String> = self.flow_act(project, slug, act);
        if let Some(why) = refused {
            self.show_warning(why);
        }
    }
}
