//! What a gerdr with a window adds to `sandbox_change`.

use super::*;

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn sandbox_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: SandboxChange,
    ) -> T {
        self.flow_act(
            project,
            slug,
            crate::flow::Act::Sandbox {
                change: Box::new(change),
            },
        )
    }
}
