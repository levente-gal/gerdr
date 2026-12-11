//! What a gerdr with a window adds to `handback`.

use crate::Gerdr;

impl Gerdr {
    /// Hand feature `slug` back to the machine it was taken over from: the
    /// flow daemon asks the one there to take it.
    pub(crate) fn hand_back(&mut self, project: &str, slug: &str) {
        self.flow_act::<()>(project, slug, crate::flow::Act::HandBack);
    }
}
