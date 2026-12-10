//! What a gerdr with a window adds to `record_change`.

use super::*;

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn record_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: RecordChange,
    ) -> T {
        self.flow_act(project, slug, crate::flow::Act::Record { change })
    }
}
