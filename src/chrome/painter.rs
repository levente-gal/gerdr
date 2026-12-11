//! Drawing text, fields, keycaps and buttons into a `Canvas` with the
//! system font.

#[cfg(feature = "desktop")]
mod desktop;

use super::{CARET_WIDTH, PADDING, Palette, Rect, Rgb, font_size, line, mix, tiny_font_size};
use crate::geometry::{Logical, Rectangle, Size};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub(super) use desktop::*;

/// A button's count badge: its height, and the least room on each side of
/// the number.
fn badge_height() -> i32 {
    line(tiny_font_size(), 3)
}
const BADGE_PAD: i32 = 4;

/// How many bytes of popup backgrounds `Painter` keeps, besides the last
/// one drawn.
const POPUP_CACHE_BYTES: usize = 64 << 20;

/// What a popup's background is drawn from.
#[derive(Clone, Copy, PartialEq)]
struct PopupKey {
    size: Size<i32, Logical>,
    radius: f32,
    scale: f64,
    border: Rgb,
    elevated: Rgb,
    shadow: f32,
}

/// A logical rectangle's left and right edges in physical pixels.
pub(super) fn phys(rect: Rect, scale: f64) -> (f32, f32) {
    let px = |v: i32| (v as f64 * scale).round() as f32;
    (px(rect.loc.x), px(rect.loc.x + rect.size.w))
}

/// A logical rectangle in physical pixels (x, y, width, height), its edges
/// on whole pixels.
pub(super) fn rect_px(rect: Rect, scale: f64) -> (f32, f32, f32, f32) {
    let px = |v: i32| (v as f64 * scale).round() as f32;
    let (x, y) = (px(rect.loc.x), px(rect.loc.y));
    (
        x,
        y,
        px(rect.loc.x + rect.size.w) - x,
        px(rect.loc.y + rect.size.h) - y,
    )
}

/// A logical rectangle's rows as the band `(top, height)` text is centred in.
/// Halves round up, also below zero: a piece drawn in a band of the page
/// above its top lands on the rows it does on the page drawn whole.
pub(super) fn band(rect: Rect, scale: f64) -> (i32, i32) {
    let px = |v: i32| (v as f64 * scale + 0.5).floor() as i32;
    (
        px(rect.loc.y),
        px(rect.loc.y + rect.size.h) - px(rect.loc.y),
    )
}

/// The focused text field of an overlay: the area a click in it lands in,
/// where its text goes (physical pixels, from and up to), and what it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldSpot {
    pub area: Rect,
    pub text: (f32, f32),
    /// The size of the font its text is in.
    pub size: f32,
    pub line: Line,
}

/// Where the text of a field drawn in `rect` (by `Painter::field`) goes.
pub(super) fn field_text(rect: Rect, scale: f64) -> (f32, f32) {
    let px = |v: i32| (v as f64 * scale).round() as f32;
    let (x, _, w, _) = rect_px(rect, scale);
    let pad = PADDING * scale as f32;
    (x + pad, x + w - pad - px(CARET_WIDTH + 1))
}

/// How much lower each line of a field of lines (`Painter::lines_field`)
/// is than the one before.
pub fn field_line() -> i32 {
    line(font_size(), 5)
}

/// How high a field of `lines` lines is: a one-line field's height, and
/// `field_line()` more for each line past its first.
pub(super) fn field_lines_height(lines: usize) -> i32 {
    super::quit_button() + (lines.max(1) as i32 - 1) * field_line()
}

/// A line of a field of several: its text, with the caret and selection of
/// the whole as far as they are in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SubLine {
    pub(super) line: Line,
    /// The byte of the whole where it starts.
    pub(super) start: usize,
    pub(super) has_caret: bool,
}

/// The lines of `whole`.
pub(super) fn sub_lines(whole: &Line) -> Vec<SubLine> {
    let mut start = 0;
    let mut lines = Vec::new();
    for text in whole.text.split('\n') {
        let end = start + text.len();
        let inside = |at: usize| at.clamp(start, end) - start;
        lines.push(SubLine {
            line: Line {
                text: text.to_owned(),
                caret: inside(whole.caret),
                anchor: inside(whole.anchor),
                // The view's start is the caret's line's: the others start
                // at their own.
                scroll: match (start..=end).contains(&whole.caret) {
                    true => inside(whole.scroll),
                    false => 0,
                },
            },
            start,
            has_caret: (start..=end).contains(&whole.caret),
        });
        start = end + 1;
    }
    lines
}

/// The band of line `i` of a field of lines in `field`.
pub(super) fn field_line_rect(field: Rect, i: usize) -> Rect {
    Rectangle::new(
        (field.loc.x, field.loc.y + i as i32 * field_line()).into(),
        (field.size.w, super::quit_button()).into(),
    )
}

/// What a keycap for `key` says: the key's short name, "Del" for
/// "Delete" ("Shift+Del"), so every panel names a key the same way.
pub(super) fn keycap_text(key: &str) -> std::borrow::Cow<'_, str> {
    match key.strip_suffix("Delete") {
        Some(mods) if mods.is_empty() || mods.ends_with('+') => format!("{mods}Del").into(),
        _ => key.into(),
    }
}

/// Room either side of a button's label, and the narrowest a button is.
pub(super) const BUTTON_PADDING: i32 = 20;
const BUTTON_MIN_WIDTH: i32 = 84;

/// How a button looks (see `Painter::button`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Outlined, on the element colour.
    #[default]
    Plain,
    /// Filled with the accent: the action a dialog is for.
    Primary,
    /// Filled with the error colour: an action that loses something.
    /// Never the default of its dialog.
    Destructive,
    /// Outlined like a plain one, its label dimmed (still readable): one
    /// that can't be pressed now. Hovering doesn't light it.
    Off,
    /// Only its label, until hovered, when it is lit as a plain one: one
    /// to have at hand that nothing asks for.
    Quiet,
    /// Filled with the success colour: the choice made, of a pair like a
    /// criterion's Pass and Fail. Pressing it again takes it back.
    Passed,
    /// Filled with the error colour: the other choice made of such a pair.
    Failed,
    /// Outlined in the error colour, its label as a plain one's: an action
    /// that loses something, offered but not the page's loudest (Abandon).
    Danger,
}

impl From<bool> for ButtonStyle {
    /// `true` for the primary button, `false` for a plain one.
    fn from(primary: bool) -> Self {
        if primary {
            ButtonStyle::Primary
        } else {
            ButtonStyle::Plain
        }
    }
}

/// What a list row is lit with on a popup's ground: `selected` when it is
/// the selected row, else `element` faded in from the ground as far as
/// `hover` (0 to 1) says; `None` for a row neither selected nor hovered.
pub(super) fn row_fill(p: &Palette, selected: bool, hover: f32) -> Option<Rgb> {
    if selected {
        return Some(p.selected);
    }
    let hover = hover.clamp(0.0, 1.0);
    (hover > 0.0).then(|| mix(p.elevated, p.element, hover))
}

/// Pixel size of a buffer covering `size` logical pixels.
pub(super) fn physical(size: Size<i32, Logical>, scale: f64) -> Size<i32, Logical> {
    let px = |v: i32| ((v as f64 * scale).round() as i32).max(1);
    (px(size.w), px(size.h)).into()
}

/// The file fontconfig picks for `family`.
pub(super) fn find_family(family: &str) -> Option<String> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", family])
        .output()
        .ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    (!path.is_empty()).then_some(path)
}

/// The colour of what segment `i` of a segmented control holds: `on` is
/// the one lit, `off` the ones that can't be picked.
pub(super) fn segment_tint(i: usize, on: usize, off: &[usize], p: &Palette) -> Rgb {
    match (i == on, off.contains(&i)) {
        (true, _) => p.text,
        (false, true) => p.placeholder,
        (false, false) => p.muted,
    }
}
