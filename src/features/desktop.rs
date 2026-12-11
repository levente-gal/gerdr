//! What a gerdr with a window adds to `features`.

use super::*;

/// Whether a press at `pos` on a bar button named `label` at `now` is the
/// second of a double click whose first, `last`, was on another button.
pub(super) fn other_button_again(
    last: &(Instant, Point<f64, Logical>, String),
    now: Instant,
    pos: Point<f64, Logical>,
    label: &str,
) -> bool {
    let (when, from, was) = last;
    let slop = crate::input::MULTI_CLICK_SLOP;
    now.duration_since(*when) < crate::input::MULTI_CLICK
        && (from.x - pos.x).abs() < slop
        && (from.y - pos.y).abs() < slop
        && was != label
}
