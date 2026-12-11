//! What a gerdr with a window adds to `tab_steps`.

use super::*;

impl FeaturePanel {
    /// A press at `pos` on the bar's button `label`: whether it is the
    /// other half of a press on another button just now
    /// (`other_button_again`), kept as the last press when not.
    pub(crate) fn press_bar(&mut self, pos: Point<f64, Logical>, label: String) -> bool {
        let now = Instant::now();
        let again = (self.bar_press.as_ref())
            .is_some_and(|last| super::super::desktop::other_button_again(last, now, pos, &label));
        if !again {
            self.bar_press = Some((now, pos, label));
        }
        again
    }
}
