//! What a gerdr with a window adds to `change`.

use super::*;

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn ship_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ShipChange,
    ) -> T {
        self.flow_act(
            project,
            slug,
            crate::flow::Act::Ship {
                change: Box::new(change),
            },
        )
    }
}
