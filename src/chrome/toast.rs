//! The toasts at the bottom right of the app area: a stack of short
//! notes, each with a colour bar for its level, its text on up to two
//! lines, some a button, and a "×" that dismisses it.

#[cfg(feature = "desktop")]
mod desktop;

use super::{Palette, Rect, Rgb, font_size, line};
use crate::geometry::{Logical, Point, Rectangle};
use crate::ui::toast::Level;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// A toast: this wide at most, this high with one line of text (with two,
/// `toast_tall()`), this far in from the app area's bottom right corner,
/// this far apart in the stack. One line sits in a band as high as the
/// notice pill the toasts replaced, with its inset; two lines share the
/// toast's height but for `TOAST_LINES_INSET` above and below.
pub const TOAST_WIDTH: i32 = 360;
pub fn toast_height_px() -> i32 {
    line(font_size(), 29)
}
pub fn toast_tall() -> i32 {
    2 * line(font_size(), 17)
}
pub const TOAST_MARGIN: i32 = 16;
pub const TOAST_GAP: i32 = 8;
fn toast_text_band() -> i32 {
    line(font_size(), 15)
}
const TOAST_LINES_INSET: i32 = 8;
const TOAST_PADDING: i32 = 16;
/// The level's colour bar at the left, inset from the panel's edge.
const TOAST_BAR: i32 = 4;
const TOAST_BAR_INSET: i32 = 6;
/// The button at the right: its height, the room at its ends and the gap
/// before it.
fn toast_button() -> i32 {
    line(font_size(), 11)
}
const TOAST_BUTTON_PADDING: i32 = 12;
const TOAST_BUTTON_MIN: i32 = 48;
const TOAST_BUTTON_GAP: i32 = 12;
/// The "×" at the right end: its square, the room after it, and the gap
/// between it and the button or text before it.
const TOAST_CLOSE: i32 = 20;
const TOAST_CLOSE_INSET: i32 = 8;
const TOAST_CLOSE_GAP: i32 = 6;
/// The corners of the "×"'s highlight under the pointer.
const TOAST_CLOSE_RADIUS: f32 = 4.0;
const TOAST_RADIUS: f32 = 8.0;

/// What a toast shows: which one it is (to fade each in and out on its
/// own), its text, its level (for the colour bar), the label of its
/// button, if it has one, and how wide that is (see
/// `Painter::toast_button_width`). One `leaving` fades out, but keeps its
/// place in the stack, and takes no presses.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastView {
    pub id: u64,
    pub text: String,
    pub level: Level,
    pub action: Option<String>,
    pub button_w: i32,
    pub leaving: bool,
}

/// Where a toast, its button and its "×" go, in window coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastLayout {
    pub panel: Rect,
    pub button: Option<Rect>,
    pub close: Rect,
}

/// What of a toast lights up under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastSpot {
    /// Its button, which does what it says.
    Button,
    /// Its "×", which dismisses it.
    Close,
}

impl ToastLayout {
    /// What of the toast is at `pos` (window coordinates): its button, its
    /// "×", or neither.
    pub fn spot_at(&self, pos: Point<f64, Logical>) -> Option<ToastSpot> {
        let on = |rect: Rect| rect.to_f64().contains(pos);
        if on(self.close) {
            Some(ToastSpot::Close)
        } else if self.button.is_some_and(on) {
            Some(ToastSpot::Button)
        } else {
            None
        }
    }
}

/// How much room the text of `toast`, `w` wide, has on a line: from after
/// the bar to before its button, else its "×".
fn text_room(toast: &ToastView, w: i32) -> i32 {
    let start = TOAST_BAR_INSET + TOAST_BAR + TOAST_PADDING;
    let mut end = w - TOAST_CLOSE_INSET - TOAST_CLOSE - TOAST_CLOSE_GAP;
    if toast.action.is_some() {
        end -= toast.button_w.max(TOAST_BUTTON_MIN) + TOAST_BUTTON_GAP;
    }
    (end - start).max(0)
}

/// The part of the app area `area` the toasts stack up from the bottom of:
/// all of it, or what is above `unzoom`, the button over a zoomed pane, so
/// that they leave it in sight.
pub fn toast_area(area: Rect, unzoom: Option<Rect>) -> Rect {
    match unzoom {
        Some(button) => Rectangle::new(
            area.loc,
            (area.size.w, (button.loc.y - area.loc.y).max(0)).into(),
        ),
        None => area,
    }
}

/// The "×" of a toast in `panel`, at its right end.
fn close_rect(panel: Rect) -> Rect {
    Rectangle::new(
        (
            panel.loc.x + panel.size.w - TOAST_CLOSE_INSET - TOAST_CLOSE,
            panel.loc.y + (panel.size.h - TOAST_CLOSE) / 2,
        )
            .into(),
        (TOAST_CLOSE, TOAST_CLOSE).into(),
    )
}

/// The button `w` wide of a toast in `panel`, before its "×" `close`.
fn button_rect(panel: Rect, close: Rect, w: i32) -> Rect {
    let w = w.max(TOAST_BUTTON_MIN);
    Rectangle::new(
        (
            close.loc.x - TOAST_CLOSE_GAP - w,
            panel.loc.y + (panel.size.h - toast_button()) / 2,
        )
            .into(),
        (w, toast_button()).into(),
    )
}

/// The colour of a toast's bar for `level`.
fn level_color(level: Level, p: &Palette) -> Rgb {
    match level {
        Level::Info => p.accent,
        Level::Success => p.success,
        Level::Warning => p.warning,
        Level::Error => p.error,
    }
}
