//! What a gerdr with a window adds to `dialog`.

use super::*;

impl NewFeatureDialog {
    /// Where its parts go on an output of `size`: for how many rows fit,
    /// which keys and the wheel decide before a frame.
    pub(in crate::features) fn layout(
        &self,
        size: crate::geometry::Size<i32, Logical>,
    ) -> chrome::NewFeatureLayout {
        chrome::new_feature_layout(size, self.slots(), self.error.is_some(), self.reviewers())
    }
}
