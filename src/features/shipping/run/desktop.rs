//! What a gerdr with a window adds to `run`.

use super::*;

impl crate::Gerdr {
    /// Have the flow daemon run `run` for feature `slug`.
    pub(crate) fn ship_run(&mut self, project: &str, slug: &str, run: ShipRun) {
        self.flow_act::<()>(
            project,
            slug,
            crate::flow::Act::ShipRun { run: Box::new(run) },
        );
    }
}
