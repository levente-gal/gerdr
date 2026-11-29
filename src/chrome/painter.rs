//! Drawing text, fields, keycaps and buttons into a `Canvas` with the
//! system font.

use super::glyphs::{self, Face};
use super::{
    BUTTON_RADIUS, CAP_GAP, CAP_PADDING, CAP_RADIUS, CARET_WIDTH, CHECKBOX_SIZE, Canvas, Check,
    FOCUS_GAP, FOCUS_RING, GIT_MARK_GAP, GIT_MARK_WIDTH, PADDING, Palette, ROW_HIGHLIGHT_RADIUS,
    Rect, Rgb, SHADOW, arrow, caret_height, check, coverage, cross, detail_font_size, font_size,
    key_font_size, line, mix, segment, small_font_size, tiny_font_size,
};
use crate::git::{Change, GitStatus};
use crate::ui::text_field::Line;
use smithay::utils::{Logical, Rectangle, Size};
use std::cell::RefCell;

/// A button's count badge: its height, and the least room on each side of
/// the number.
fn badge_height() -> i32 {
    line(tiny_font_size(), 3)
}
const BADGE_PAD: i32 = 4;

/// How many bytes of popup backgrounds `Painter` keeps, besides the last
/// one drawn.
const POPUP_CACHE_BYTES: usize = 64 << 20;

/// Text is shaped and drawn by `glyphs`, in the UI font, its bold, the
/// monospace font and its bold.
pub(super) struct Painter {
    /// Popup backgrounds drawn lately, the last used first: a popup drawn
    /// again, say as its list scrolls, starts from a copy.
    popups: RefCell<Vec<(PopupKey, Canvas)>>,
}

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

/// The line of `whole`, a field of lines drawn in `area` (`shown` of it in
/// view), the pointer at `pos` is on, and the byte of `whole` its text
/// starts at: above or below its lines, the nearest.
pub fn field_line_spot(
    area: Rect,
    shown: Rect,
    whole: &Line,
    pos: smithay::utils::Point<f64, Logical>,
    scale: f64,
) -> (FieldSpot, usize) {
    let lines = sub_lines(whole);
    let at = ((pos.y - area.loc.y as f64) / field_line() as f64).floor();
    let sub = &lines[(at.max(0.0) as usize).min(lines.len() - 1)];
    let spot = FieldSpot {
        area: shown,
        text: field_text(area, scale),
        size: font_size(),
        line: sub.line.clone(),
    };
    (spot, sub.start)
}

/// The text caret at `x`, vertically centred in the band `(top, height)`.
pub(super) fn caret(c: &mut Canvas, x: f32, (top, height): (i32, i32), scale: f64, color: Rgb) {
    let px = |v: i32| (v as f64 * scale).round() as i32;
    let h = px(caret_height()).min(height);
    c.fill(
        x.round() as i32,
        top + (height - h) / 2,
        px(CARET_WIDTH).max(1),
        h,
        color,
    );
}

/// A ring in `color` around a button in `rect` with corners of `radius`
/// (logical pixels), held off it by a gap showing `behind`.
pub(super) fn focus_ring(
    c: &mut Canvas,
    rect: Rect,
    radius: f32,
    behind: Rgb,
    scale: f64,
    color: Rgb,
) {
    let s = scale as f32;
    let (x, y, w, h) = rect_px(rect, scale);
    let (gap, out) = (FOCUS_GAP * s, (FOCUS_GAP + FOCUS_RING) * s);
    let grown = |by: f32| (x - by, y - by, w + 2.0 * by, h + 2.0 * by, radius * s + by);
    let (rx, ry, rw, rh, rr) = grown(out);
    c.rounded(rx, ry, rw, rh, rr, color);
    let (gx, gy, gw, gh, gr) = grown(gap);
    c.rounded(gx, gy, gw, gh, gr, behind);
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

/// How wide a button labelled `label` is (logical pixels), as
/// `Painter::button_width` says; for layouts, which have no painter.
pub(super) fn button_width(label: &str) -> i32 {
    let text = measure(label, font_size()).unwrap_or(label.chars().count() as f32 * 8.0);
    (text.ceil() as i32 + 2 * BUTTON_PADDING).max(BUTTON_MIN_WIDTH)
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

/// How wide `text` is in the UI font at `size`, in logical pixels, for a
/// layout that has no painter at hand; `None` without a font.
pub(super) fn measure(text: &str, size: f32) -> Option<f32> {
    glyphs::available().then(|| glyphs::width(text, Face::Ui, size))
}

/// Width of `text` in the bold UI font (else the UI font) at `size`, at
/// scale 1, as `measure` has it.
pub(super) fn measure_bold(text: &str, size: f32) -> Option<f32> {
    glyphs::available().then(|| glyphs::width(text, Face::Bold, size))
}

/// Width of `text` in the monospace font (else the UI font) at `size`,
/// at scale 1, as `measure` has it.
pub(super) fn measure_mono(text: &str, size: f32) -> Option<f32> {
    glyphs::available().then(|| glyphs::width(text, Face::Mono, size))
}

/// The line text in `face` at `px` pixels sits on, centred on its cap
/// height in the band `(top, height)`: a font's ascent and descent include
/// line gap padding.
fn baseline(face: Face, px: f32, (top, height): (i32, i32)) -> f32 {
    // Halves up, below zero too, as `band` rounds.
    (top as f32 + (height as f32 + glyphs::cap_height(face, px)) / 2.0 + 0.5).floor()
}

/// Draw `text` in `face` as `Painter::text` does.
#[allow(clippy::too_many_arguments)]
fn text_in(
    face: Face,
    c: &mut Canvas,
    text: &str,
    size: f32,
    x: f32,
    max_x: f32,
    band: (i32, i32),
    scale: f64,
    color: Rgb,
) -> f32 {
    if !glyphs::available() {
        return x;
    }
    let px = size * scale as f32;
    let baseline = baseline(face, px, band);
    let shaped = glyphs::shaped(text, face, px);
    // A pixel of slack: rooms sized to text in logical pixels lose up to
    // one rounding their edges to physical ones at a fractional scale.
    if x + shaped.w <= max_x + 1.0 {
        return glyphs::draw(c, text, face, px, x, baseline, None, color);
    }
    // The longest start of `text` whose glyphs fit with an ellipsis after it.
    let room = max_x - x - glyphs::width("…", face, px);
    let mut end = 0;
    for glyph in &shaped.glyphs {
        if glyph.x + glyph.w > room {
            break;
        }
        end = end.max(glyph.end);
    }
    let cut = format!("{}…", &text[..end]);
    glyphs::draw(c, &cut, face, px, x, baseline, None, color)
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

impl Painter {
    pub(super) fn new() -> Self {
        Self {
            popups: RefCell::default(),
        }
    }

    /// Whether there is a font to draw text with: without, labels are blank.
    #[cfg(test)]
    pub(super) fn has_font(&self) -> bool {
        glyphs::available()
    }

    /// A canvas for a popup panel of logical `size` with its shadow, border
    /// and fill drawn (see `Canvas::popup`), the panel `SHADOW` in from the
    /// top left.
    pub(super) fn popup(
        &self,
        size: Size<i32, Logical>,
        radius: f32,
        scale: f64,
        p: &Palette,
    ) -> Canvas {
        let key = PopupKey {
            size,
            radius,
            scale,
            border: p.border,
            elevated: p.elevated,
            shadow: p.shadow,
        };
        let mut popups = self.popups.borrow_mut();
        let entry = match popups.iter().position(|(k, _)| *k == key) {
            Some(i) => popups.remove(i),
            None => {
                let outer = Size::from((size.w + 2 * SHADOW, size.h + 2 * SHADOW));
                let mut c = Canvas::new(physical(outer, scale));
                c.popup(size, radius, scale, p);
                (key, c)
            }
        };
        popups.insert(0, entry);
        let mut kept = 0;
        popups.retain(|(_, c)| {
            let keep = kept == 0 || kept + c.px.len() <= POPUP_CACHE_BYTES;
            if keep {
                kept += c.px.len();
            }
            keep
        });
        popups[0].1.clone()
    }

    /// Whether the UI font itself has a glyph for `ch` (not a fallback).
    pub(super) fn has_glyph(&self, ch: char) -> bool {
        glyphs::has_glyph(Face::Ui, ch)
    }

    /// Width of `text` in the monospace font, in physical pixels.
    pub(super) fn mono_width(&self, text: &str, size: f32, scale: f64) -> f32 {
        glyphs::width(text, Face::Mono, size * scale as f32)
    }

    /// Draw `text` in the monospace font as `text` does. Returns where it
    /// ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn mono_text(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        text_in(Face::Mono, c, text, size, x, max_x, band, scale, color)
    }

    /// Whether the monospace font has a bold face of its own, which
    /// `mono_bold_text` draws in.
    pub(super) fn has_mono_bold(&self) -> bool {
        glyphs::has_mono_bold()
    }

    /// Draw `text` in the bold monospace font as `mono_text` does, else
    /// (none found) in the monospace font. Returns where it ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn mono_bold_text(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        match self.has_mono_bold() {
            true => text_in(Face::MonoBold, c, text, size, x, max_x, band, scale, color),
            false => self.mono_text(c, text, size, x, max_x, band, scale, color),
        }
    }

    /// A checkbox at the left of `rect`, vertically centred: an outlined
    /// square, filled in the accent with a check mark when `On` and a dash
    /// when `Partial`; lighter when `hovered`. Returns where it ends
    /// (physical pixels).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn checkbox(
        &self,
        c: &mut Canvas,
        rect: Rect,
        state: Check,
        hovered: bool,
        scale: f64,
        p: &Palette,
    ) -> f32 {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let side = px(CHECKBOX_SIZE) as f32;
        let (bx, by) = (
            px(rect.loc.x) as f32,
            (px(rect.loc.y) as f32 + (px(rect.size.h) as f32 - side) / 2.0).round(),
        );
        let (b, r) = (px(1).max(1) as f32, CAP_RADIUS * s);
        if state == Check::Off {
            c.rounded(bx, by, side, side, r, p.border);
            let inner = if hovered { p.selected } else { p.elevated };
            c.rounded(bx + b, by + b, side - 2.0 * b, side - 2.0 * b, r - b, inner);
            return bx + side;
        }
        let fill = if hovered {
            mix(p.accent, p.text, 0.12)
        } else {
            p.accent
        };
        c.rounded(bx, by, side, side, r, fill);
        let (cx, cy) = (bx + side / 2.0, by + side / 2.0);
        c.paint_in(
            bx as i32,
            by as i32,
            side as i32,
            side as i32,
            p.on_accent,
            |x, y| {
                let (x, y) = (x - cx, y - cy);
                coverage(match state {
                    Check::Partial => segment(x, y, -3.5 * s, 0.0, 3.5 * s, 0.0) - 1.1 * s,
                    _ => check(x, y, s),
                })
            },
        );
        bx + side
    }

    /// A radio button at the left of `rect`, its height's middle: one choice
    /// of several, `on` when it is the one. Its right edge, as `checkbox`'s.
    pub(super) fn radio(
        &self,
        c: &mut Canvas,
        rect: Rect,
        on: bool,
        scale: f64,
        p: &Palette,
    ) -> f32 {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let side = px(CHECKBOX_SIZE) as f32;
        let (bx, by) = (
            px(rect.loc.x) as f32,
            (px(rect.loc.y) as f32 + (px(rect.size.h) as f32 - side) / 2.0).round(),
        );
        let (b, r) = (px(1).max(1) as f32, side / 2.0);
        if !on {
            c.rounded(bx, by, side, side, r, p.border);
            c.rounded(
                bx + b,
                by + b,
                side - 2.0 * b,
                side - 2.0 * b,
                r - b,
                p.elevated,
            );
            return bx + side;
        }
        c.rounded(bx, by, side, side, r, p.accent);
        let dot = (side * 0.4).round();
        let at = ((side - dot) / 2.0).round();
        c.rounded(bx + at, by + at, dot, dot, dot / 2.0, p.on_accent);
        bx + side
    }

    /// A text field in `rect`, like the switcher's query: `line` (or
    /// `placeholder` without any) and, when `focused`, its caret and
    /// selection.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn field(
        &self,
        c: &mut Canvas,
        line: &Line,
        placeholder: &str,
        rect: Rect,
        focused: bool,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let (x, y, w, h) = rect_px(rect, scale);
        let (b, r) = (px(1).max(1) as f32, BUTTON_RADIUS * s);
        c.rounded(x, y, w, h, r, p.border);
        c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, p.element);
        let field_band = band(rect, scale);
        self.edit_line(
            c,
            line,
            placeholder,
            field_text(rect, scale),
            field_band,
            focused,
            font_size(),
            scale,
            p,
        );
    }

    /// A field of lines in `rect`: each as one line of a field is, the
    /// caret and selection where they are when `focused`, and `placeholder`
    /// while it is empty.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn field_of_lines(
        &self,
        c: &mut Canvas,
        whole: &Line,
        placeholder: &str,
        rect: Rect,
        focused: bool,
        scale: f64,
        p: &Palette,
    ) {
        self.field_box(c, rect, scale, p);
        let subs = sub_lines(whole);
        self.sub_lines_in(c, &subs, placeholder, rect, focused, scale, p);
    }

    /// A field's box in `rect`: its border, and the element colour in it.
    pub(super) fn field_box(&self, c: &mut Canvas, rect: Rect, scale: f64, p: &Palette) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let (x, y, w, h) = rect_px(rect, scale);
        let (b, r) = (px(1).max(1) as f32, BUTTON_RADIUS * s);
        c.rounded(x, y, w, h, r, p.border);
        c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, p.element);
    }

    /// `subs`, lines of a field of several, one under the other from the
    /// top of the field in `rect`: the caret and selection where they are
    /// when `focused`, and `placeholder` on the first while it is empty.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sub_lines_in(
        &self,
        c: &mut Canvas,
        subs: &[SubLine],
        placeholder: &str,
        rect: Rect,
        focused: bool,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let text = field_text(rect, scale);
        for (i, sub) in subs.iter().enumerate() {
            let line_band = band(field_line_rect(rect, i), scale);
            let selection = sub.line.selection();
            if focused && !sub.has_caret && !selection.is_empty() {
                // The caret's line paints its own selection, with the
                // caret; the rest of it goes over these.
                let width = |t: &str| self.text_width(t, font_size(), scale);
                let from = text.0 + width(&sub.line[..selection.start]);
                let to = (text.0 + width(&sub.line[..selection.end])).min(text.1);
                let inset = px(3) as f32;
                c.rounded(
                    from - s,
                    line_band.0 as f32 + inset,
                    to - from + 2.0 * s,
                    line_band.1 as f32 - 2.0 * inset,
                    2.0 * s,
                    p.selected,
                );
            }
            self.edit_line(
                c,
                &sub.line,
                if i == 0 { placeholder } else { "" },
                text,
                line_band,
                focused && sub.has_caret,
                font_size(),
                scale,
                p,
            );
        }
    }

    /// The text of a field being edited, `line`, between `x` and `max_x`
    /// (physical pixels) in the band `(top, height)`: `placeholder` without
    /// any text, and when `focused`, the selection behind it and the caret.
    /// A line too long to fit scrolls to keep the caret in view; otherwise
    /// it is cut off with "…".
    #[allow(clippy::too_many_arguments)]
    pub(super) fn edit_line(
        &self,
        c: &mut Canvas,
        line: &Line,
        placeholder: &str,
        (x, max_x): (f32, f32),
        field_band: (i32, i32),
        focused: bool,
        size: f32,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        if line.is_empty() {
            let shown = x + px(CARET_WIDTH + 2) as f32;
            self.text(
                c,
                placeholder,
                size,
                shown,
                max_x,
                field_band,
                scale,
                p.placeholder,
            );
            if focused {
                caret(c, x, field_band, scale, p.accent);
            }
            return;
        }
        let width = |text: &str| self.text_width(text, size, scale);
        let to_caret = width(&line[..line.caret]);
        // How far the text moves left for the caret to show.
        let scrolled = width(&line[..self.shown_from(line, max_x - x, size, scale)]);
        let start = x - scrolled;
        let selection = line.selection();
        if focused && !selection.is_empty() {
            let from = (start + width(&line[..selection.start])).max(x);
            let to = (start + width(&line[..selection.end])).min(max_x);
            let (top, height) = field_band;
            let inset = px(3) as f32;
            c.rounded(
                from - s,
                top as f32 + inset,
                to - from + 2.0 * s,
                height as f32 - 2.0 * inset,
                2.0 * s,
                p.selected,
            );
        }
        if scrolled > 0.0 {
            let clip = (x, max_x);
            self.clipped_text(c, line, start, clip, field_band, size, scale, p.text);
        } else {
            self.text(c, line, size, x, max_x, field_band, scale, p.text);
        }
        if focused {
            let nudge = if line.caret > 0 { px(1) as f32 } else { 0.0 };
            caret(c, start + to_caret + nudge, field_band, scale, p.accent);
        }
    }

    /// A button in `rect` like the quit dialog's, labelled `label`, in
    /// `style`: plain, the primary one in the accent, or a destructive
    /// one in the error colour (`true` and `false` stand for primary and
    /// plain), dimmed while it can't be pressed, or only its label until
    /// hovered. `(hovered, focused)`
    /// lightens it and rings it, the ring in the button's own colour.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn button(
        &self,
        c: &mut Canvas,
        label: &str,
        rect: Rect,
        (hovered, focused): (bool, bool),
        style: impl Into<ButtonStyle>,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let (x, y, w, h) = rect_px(rect, scale);
        let (b, r) = (((scale).round() as f32).max(1.0), BUTTON_RADIUS * s);
        let style = style.into();
        let hovered = hovered && style != ButtonStyle::Off;
        if focused {
            let ring = match style {
                ButtonStyle::Destructive | ButtonStyle::Failed | ButtonStyle::Danger => p.error,
                ButtonStyle::Passed => p.success,
                _ => p.accent,
            };
            focus_ring(c, rect, BUTTON_RADIUS, p.elevated, scale, ring);
        }
        let color = match style {
            ButtonStyle::Primary
            | ButtonStyle::Destructive
            | ButtonStyle::Passed
            | ButtonStyle::Failed => {
                let base = match style {
                    ButtonStyle::Destructive | ButtonStyle::Failed => p.error,
                    ButtonStyle::Passed => p.success,
                    _ => p.accent,
                };
                let fill = if hovered {
                    mix(base, p.text, 0.12)
                } else {
                    base
                };
                c.rounded(x, y, w, h, r, fill);
                p.on_accent
            }
            ButtonStyle::Quiet if !hovered => p.text,
            ButtonStyle::Plain | ButtonStyle::Off | ButtonStyle::Quiet | ButtonStyle::Danger => {
                let fill = if hovered { p.button_hover() } else { p.element };
                let edge = match style {
                    ButtonStyle::Danger => p.error,
                    _ => p.border,
                };
                c.rounded(x, y, w, h, r, edge);
                c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, fill);
                match style {
                    ButtonStyle::Off => p.muted,
                    _ => p.text,
                }
            }
        };
        self.centered(c, label, font_size(), rect, scale, color);
    }

    /// How wide a dialog button labelled `label` is (logical pixels): its
    /// text with room either side, and never under `BUTTON_MIN_WIDTH`, so
    /// no dialog keeps a table of widths that drift from its labels.
    #[cfg(test)]
    pub(super) fn button_width(&self, label: &str) -> i32 {
        button_width(label)
    }

    /// A toggle between choices, like a popup's "This workspace / All"
    /// scope: an outlined `track`, and on it a segment per (label, rect),
    /// the one `on` filled in `selected` with its label in `text`, the one
    /// under the pointer (`hover`) lit as a hovered row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn segmented(
        &self,
        c: &mut Canvas,
        track: Rect,
        segments: &[(&str, Rect)],
        on: usize,
        hover: Option<usize>,
        scale: f64,
        p: &Palette,
    ) {
        self.segmented_off(c, track, segments, (on, hover, &[]), scale, p);
    }

    /// `segmented`, with some segments (by index) that can't be picked:
    /// their labels dim, and they don't light up under the pointer.
    pub(super) fn segmented_off(
        &self,
        c: &mut Canvas,
        track: Rect,
        segments: &[(&str, Rect)],
        (on, hover, off): (usize, Option<usize>, &[usize]),
        scale: f64,
        p: &Palette,
    ) {
        let rects: Vec<Rect> = segments.iter().map(|&(_, rect)| rect).collect();
        self.segment_grounds(c, track, &rects, (on, hover, off), scale, p);
        for (i, &(label, rect)) in segments.iter().enumerate() {
            let color = segment_tint(i, on, off, p);
            self.centered(c, label, small_font_size(), rect, scale, color);
        }
    }

    /// What `segmented_off` paints under its labels: the outline `track`,
    /// and the fill of the segment that is on or under the pointer. For
    /// segments that hold something else, in `segment_tint`.
    pub(super) fn segment_grounds(
        &self,
        c: &mut Canvas,
        track: Rect,
        rects: &[Rect],
        (on, hover, off): (usize, Option<usize>, &[usize]),
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let (x, y, w, h) = rect_px(track, scale);
        let (b, r) = (((scale).round() as f32).max(1.0), BUTTON_RADIUS * s);
        c.rounded(x, y, w, h, r, p.border);
        c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, p.element);
        for (i, &rect) in rects.iter().enumerate() {
            // The one picked is ringed too: a lighter fill alone is easy to
            // miss.
            if i == on {
                let (x, y, w, h) = rect_px(rect, scale);
                let r = ROW_HIGHLIGHT_RADIUS * s;
                c.rounded(x, y, w, h, r, p.accent);
                c.rounded(
                    x + b,
                    y + b,
                    w - 2.0 * b,
                    h - 2.0 * b,
                    (r - b).max(0.0),
                    p.selected,
                );
                continue;
            }
            let fill = if hover == Some(i) && !off.contains(&i) {
                Some(mix(p.element, p.selected, 0.5))
            } else {
                None
            };
            if let Some(fill) = fill {
                let (x, y, w, h) = rect_px(rect, scale);
                c.rounded(x, y, w, h, ROW_HIGHLIGHT_RADIUS * s, fill);
            }
        }
    }

    /// The ground of a list row in `rect` (buffer coordinates): the
    /// selected row in `selected`, a hovered one fading into `element`
    /// as far as `hover` (0 to 1) says, rounded by
    /// `ROW_HIGHLIGHT_RADIUS`; nothing for a row neither selected nor
    /// hovered. Every list's rows are lit this one way.
    pub(super) fn row_highlight(
        &self,
        c: &mut Canvas,
        rect: Rect,
        (selected, hover): (bool, f32),
        scale: f64,
        p: &Palette,
    ) {
        let Some(fill) = row_fill(p, selected, hover) else {
            return;
        };
        let (x, y, w, h) = rect_px(rect, scale);
        c.rounded(x, y, w, h, ROW_HIGHLIGHT_RADIUS * scale as f32, fill);
    }

    /// `text` with the characters at `hits` (char positions) in the second
    /// of `colors`. Draws nothing where not even "…" fits.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn marked(
        &self,
        c: &mut Canvas,
        text: &str,
        hits: &[usize],
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        (color, hit): (Rgb, Rgb),
    ) -> f32 {
        let chars: Vec<char> = text.chars().collect();
        let width = |n: usize| self.text_width(&chars[..n].iter().collect::<String>(), size, scale);
        let ellipsis = self.text_width("…", size, scale);
        let mut n = chars.len();
        let cut = x + width(n) > max_x;
        if cut {
            if x + ellipsis > max_x {
                return x;
            }
            while n > 0 && x + width(n) + ellipsis > max_x {
                n -= 1;
            }
        }
        let mut pen = x;
        let mut i = 0;
        while i < n {
            let is_hit = hits.contains(&i);
            let run = (i..n).find(|j| hits.contains(j) != is_hit).unwrap_or(n);
            let text: String = chars[i..run].iter().collect();
            pen = self.text(
                c,
                &text,
                size,
                pen,
                f32::MAX,
                band,
                scale,
                if is_hit { hit } else { color },
            );
            i = run;
        }
        if cut {
            pen = self.text(c, "…", size, pen, f32::MAX, band, scale, color);
        }
        pen
    }

    /// Width of `keys` drawn as keycaps, in physical pixels.
    pub(super) fn keycaps_width(&self, keys: &str, scale: f64) -> f32 {
        let pad = 2.0 * CAP_PADDING as f32 * scale as f32;
        let sep =
            self.text_width("/", key_font_size(), scale) + 2.0 * CAP_GAP as f32 * scale as f32;
        let caps: Vec<f32> = keys
            .split(" / ")
            .map(|k| self.text_width(&keycap_text(k), key_font_size(), scale) + pad)
            .collect();
        caps.iter().sum::<f32>() + sep * (caps.len() - 1) as f32
    }

    /// Draw `keys` as Zed-style keycaps from `x`, vertically centred in the band
    /// `(top, height)`, alternatives (" / ") split by a dim slash. Returns where they end.
    pub(super) fn keycaps(
        &self,
        c: &mut Canvas,
        keys: &str,
        x: f32,
        (top, height): (i32, i32),
        scale: f64,
        p: &Palette,
    ) -> f32 {
        let s = scale as f32;
        let (cap_h, border) = ((20.0 * s).round(), (s.round()).max(1.0));
        let cap_y = (top as f32 + (height as f32 - cap_h) / 2.0).round();
        let band = (cap_y as i32, cap_h as i32);
        let mut pen = x;
        for (i, key) in keys.split(" / ").enumerate() {
            let key = &*keycap_text(key);
            if i > 0 {
                pen += CAP_GAP as f32 * s;
                self.text(
                    c,
                    "/",
                    key_font_size(),
                    pen,
                    f32::MAX,
                    band,
                    scale,
                    p.placeholder,
                );
                pen += self.text_width("/", key_font_size(), scale) + CAP_GAP as f32 * s;
            }
            let w = (self.text_width(key, key_font_size(), scale) + 2.0 * CAP_PADDING as f32 * s)
                .round();
            let (cx, r) = (pen.round(), CAP_RADIUS * s);
            c.rounded(cx, cap_y, w, cap_h, r, p.border);
            c.rounded(
                cx + border,
                cap_y + border,
                w - 2.0 * border,
                cap_h - 2.0 * border,
                r - border,
                p.element,
            );
            self.text(
                c,
                key,
                key_font_size(),
                cx + CAP_PADDING as f32 * s,
                f32::MAX,
                band,
                scale,
                p.muted,
            );
            pen = cx + w;
        }
        pen
    }

    pub(super) fn text_width(&self, text: &str, size: f32, scale: f64) -> f32 {
        glyphs::width(text, Face::Ui, size * scale as f32)
    }

    /// Width of `text` in the bold UI font, in physical pixels.
    pub(super) fn bold_width(&self, text: &str, size: f32, scale: f64) -> f32 {
        glyphs::width(text, Face::Bold, size * scale as f32)
    }

    /// Draw `text` centred in a logical rectangle.
    pub(super) fn centered(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        rect: Rectangle<i32, Logical>,
        scale: f64,
        color: Rgb,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        // Wider than its place: from its start, cut short at its end.
        let x = px(rect.loc.x) as f32
            + ((px(rect.size.w) as f32 - self.text_width(text, size, scale)) / 2.0).max(0.0);
        let band = (px(rect.loc.y), px(rect.size.h));
        self.text(
            c,
            text,
            size,
            x,
            px(rect.loc.x + rect.size.w) as f32,
            band,
            scale,
            color,
        );
    }

    /// A badge of `fill` with `count` (past `max`, "`max`+") on the top
    /// right corner of the button at `rect`, sticking `out` past it, in a
    /// ring of `ground` setting it off the button's icon.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn count_badge(
        &self,
        c: &mut Canvas,
        rect: Rect,
        count: usize,
        max: usize,
        out: i32,
        (ground, fill, ink): (Rgb, Rgb, Rgb),
        scale: f64,
    ) {
        let s = scale as f32;
        let label = if count > max {
            format!("{max}+")
        } else {
            count.to_string()
        };
        let text_w = (self.text_width(&label, tiny_font_size(), scale) / s).ceil() as i32;
        let w = (text_w + 2 * BADGE_PAD).max(badge_height());
        let badge = Rectangle::new(
            (
                rect.loc.x + rect.size.w + out - w,
                (rect.loc.y - out).max(0),
            )
                .into(),
            (w, badge_height()).into(),
        );
        let pill = |c: &mut Canvas, rect: Rect, color: Rgb| {
            let (x, y, w, h) = rect_px(rect, scale);
            c.rounded(x, y, w, h, h / 2.0, color);
        };
        let ring = Rectangle::new(
            (badge.loc.x - 1, badge.loc.y - 1).into(),
            (w + 2, badge_height() + 2).into(),
        );
        pill(c, ring, ground);
        pill(c, badge, fill);
        self.centered(c, &label, tiny_font_size(), badge, scale, ink);
    }

    /// The marks after a branch: a red cross for a merge, rebase or the
    /// like stopped half-way or a conflicted file, a dot for uncommitted
    /// changes, then arrows
    /// with the commits ahead of and behind the upstream. Drawn from `x` in
    /// the band `(top, height)`, as far as `max_x` leaves room. Returns where
    /// they end.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn git_marks(
        &self,
        c: &mut Canvas,
        git: &GitStatus,
        x: f32,
        max_x: f32,
        (top, height): (i32, i32),
        scale: f64,
        p: &Palette,
    ) -> f32 {
        let s = scale as f32;
        let (w, gap) = (
            (GIT_MARK_WIDTH as f32 * s).round(),
            (GIT_MARK_GAP as f32 * s).round(),
        );
        let mark = |c: &mut Canvas, x: f32, color: Rgb, shape: &dyn Fn(f32, f32) -> f32| {
            let x = x + gap;
            if x + w > max_x {
                return None;
            }
            let (cx, cy) = (x + w / 2.0, top as f32 + height as f32 / 2.0);
            c.paint_in(x as i32, top, w as i32, height, color, |px, py| {
                coverage(shape(px - cx, py - cy))
            });
            Some(x + w)
        };
        let mut x = x;
        if git.op.is_some() || git.changes.iter().any(Change::conflicted) {
            let Some(end) = mark(c, x, p.error, &|x, y| cross(x, y, 0.85 * s) - 0.3 * s) else {
                return x;
            };
            x = end;
        }
        if git.dirty {
            let Some(end) = mark(c, x, p.warning, &|x, y| x.hypot(y) - 2.5 * s) else {
                return x;
            };
            x = end;
        }
        for (count, up) in [(git.ahead, true), (git.behind, false)] {
            if count == 0 {
                continue;
            }
            let Some(end) = mark(c, x, p.muted, &|x, y| arrow(up, x, y, s)) else {
                return x;
            };
            x = self.text(
                c,
                &count.to_string(),
                detail_font_size(),
                end + s,
                max_x,
                (top, height),
                scale,
                p.muted,
            );
        }
        x
    }

    /// Draw `text` from `x`, vertically centred in the band `(top, height)`, cut
    /// off with "…" before `max_x`. Coordinates are physical pixels. Returns
    /// where it ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        text_in(Face::Ui, c, text, size, x, max_x, band, scale, color)
    }

    /// Draw `text` in the bold UI font as `text` does. Returns where it
    /// ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bold_text(
        &self,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        text_in(Face::Bold, c, text, size, x, max_x, band, scale, color)
    }

    /// Draw `text` in `face` as `text` does. Returns where it ends.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn face_text(
        &self,
        face: Face,
        c: &mut Canvas,
        text: &str,
        size: f32,
        x: f32,
        max_x: f32,
        band: (i32, i32),
        scale: f64,
        color: Rgb,
    ) -> f32 {
        text_in(face, c, text, size, x, max_x, band, scale, color)
    }

    /// The byte `line`'s view starts at in a field `room` physical pixels
    /// wide: where it started (`Line::scroll`), moved only as far as the
    /// caret needs to be in view, and back for the text's end to fill the
    /// field when it can.
    pub(super) fn shown_from(&self, line: &Line, room: f32, size: f32, scale: f64) -> usize {
        let text = line.text.as_str();
        let width = |from: usize, to: usize| self.text_width(&text[from..to], size, scale);
        let caret = line.caret.min(text.len());
        let mut first = line.scroll.min(caret);
        while !text.is_char_boundary(first) {
            first -= 1;
        }
        // The caret past the right edge: on until it shows.
        let from = first;
        for (i, c) in text[from..caret].char_indices() {
            if width(first, caret) <= room {
                break;
            }
            first = from + i + c.len_utf8();
        }
        // Room after the text's end: back while it still fits.
        for (i, _) in text[..first].char_indices().rev() {
            if width(i, text.len()) > room {
                break;
            }
            first = i;
        }
        first
    }

    /// The byte of `line`, drawn by `edit_line` between `x` and `max_x`,
    /// nearest `at` (physical pixels).
    pub(super) fn caret_at(
        &self,
        line: &Line,
        (x, max_x): (f32, f32),
        at: f32,
        size: f32,
        scale: f64,
    ) -> usize {
        let width = |text: &str| self.text_width(text, size, scale);
        let scrolled = width(&line[..self.shown_from(line, max_x - x, size, scale)]);
        let mut pen = x - scrolled;
        for (i, ch) in line.char_indices() {
            let advance = width(ch.encode_utf8(&mut [0; 4]));
            if at < pen + advance / 2.0 {
                return i;
            }
            pen += advance;
        }
        line.len()
    }

    /// Draw `text` from `x` as `text` does, but only the characters wholly
    /// between `min_x` and `max_x`: a line scrolled in a field.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn clipped_text(
        &self,
        c: &mut Canvas,
        text: &str,
        x: f32,
        (min_x, max_x): (f32, f32),
        band: (i32, i32),
        size: f32,
        scale: f64,
        color: Rgb,
    ) {
        let px = size * scale as f32;
        let clip = Some((min_x, max_x));
        let baseline = baseline(Face::Ui, px, band);
        glyphs::draw(c, text, Face::Ui, px, x, baseline, clip, color);
    }
}

#[cfg(test)]
mod tests {
    use super::{Canvas, Painter};
    use crate::chrome::{Check, Theme, font_size};
    use crate::git::{Change, GitStatus, InProgress};
    use crate::ui::text_field::Line;

    #[test]
    fn a_conflict_or_an_operation_half_done_adds_a_mark_before_the_dirty_dot() {
        let painter = Painter::new();
        let p = Theme::Dark.palette();
        let end = |git: &GitStatus| {
            let mut c = Canvas::new((200, 30).into());
            painter.git_marks(&mut c, git, 0.0, 200.0, (0, 30), 1.0, p)
        };
        let dirty = GitStatus {
            dirty: true,
            ..GitStatus::default()
        };
        let conflicted = GitStatus {
            changes: vec![Change {
                path: "a.rs".into(),
                orig: None,
                code: 'U',
            }],
            ..dirty.clone()
        };
        let merging = GitStatus {
            op: Some(InProgress::Merge),
            ..dirty.clone()
        };
        assert!(end(&conflicted) > end(&dirty));
        assert_eq!(end(&merging), end(&conflicted));
    }

    /// Ink drawn for `text` in the UI font (`mono`: the monospace one).
    fn ink(painter: &Painter, text: &str, mono: bool) -> u64 {
        let mut c = Canvas::new((80, 30).into());
        let p = Theme::Dark.palette();
        match mono {
            true => painter.mono_text(&mut c, text, 14.0, 4.0, 80.0, (0, 30), 1.0, p.text),
            false => painter.text(&mut c, text, 14.0, 4.0, 80.0, (0, 30), 1.0, p.text),
        };
        c.px.iter().map(|&b| b as u64).sum()
    }

    /// A mark the UI font lacks (`✓` in a severity pill, `⋯` in the keys
    /// sheet) is drawn from a font that has it, not as a box or blank.
    #[test]
    fn marks_the_ui_font_lacks_come_from_a_font_that_has_them() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        for ch in ['\u{2713}', '\u{22ef}'] {
            assert!(ink(&painter, &ch.to_string(), false) > 0, "{ch} not drawn");
        }
    }

    #[test]
    fn rows_are_lit_one_way_and_buttons_are_as_wide_as_their_labels() {
        let p = crate::chrome::Theme::Dark.palette();
        assert_eq!(super::row_fill(p, true, 0.0), Some(p.selected));
        assert_eq!(super::row_fill(p, true, 1.0), Some(p.selected));
        assert_eq!(super::row_fill(p, false, 1.0), Some(p.element));
        assert_eq!(super::row_fill(p, false, 0.0), None);
        assert_eq!(super::ButtonStyle::from(true), super::ButtonStyle::Primary);
        assert_eq!(super::ButtonStyle::from(false), super::ButtonStyle::Plain);
        assert_eq!(super::keycap_text("Delete"), "Del");
        assert_eq!(super::keycap_text("Shift+Delete"), "Shift+Del");
        assert_eq!(super::keycap_text("KP_Delete"), "KP_Delete");
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        assert_eq!(painter.button_width("Quit"), super::BUTTON_MIN_WIDTH);
        assert!(painter.button_width("Open in new gerdr") > painter.button_width("Switch"));
    }

    #[test]
    fn a_checkbox_ends_after_its_box_whatever_its_state() {
        let painter = Painter::new();
        let p = Theme::Light.palette();
        let rect = smithay::utils::Rectangle::new((10, 0).into(), (100, 24).into());
        for state in [Check::Off, Check::On, Check::Partial] {
            let mut c = Canvas::new((120, 24).into());
            let end = painter.checkbox(&mut c, rect, state, false, 1.0, p);
            assert_eq!(end, (10 + super::CHECKBOX_SIZE) as f32);
        }
    }

    #[test]
    fn what_the_monospace_font_lacks_is_drawn_from_another() {
        let painter = Painter::new();
        // `❯`: what Claude Code marks the chosen answer with.
        let lacked = '❯';
        if !painter.has_font() || super::glyphs::has_glyph(super::Face::Mono, lacked) {
            return;
        }
        assert!(ink(&painter, "❯", true) > 0);
    }

    /// Shaped text: an emoji draws (in colour when its font has colour),
    /// and a right-to-left line is as wide as its letters.
    #[test]
    fn emoji_and_right_to_left_text_draw() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        assert!(ink(&painter, "✅", false) > 0);
        assert!(painter.text_width("שלום", 14.0, 1.0) > 0.0);
    }

    #[test]
    fn a_line_too_long_ends_in_an_ellipsis_within_its_room() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        let text = "a line far too long for the room it has to be drawn in";
        let max_x = 4.0 + painter.text_width("a line far", 14.0, 1.0);
        let mut c = Canvas::new((400, 30).into());
        let p = Theme::Dark.palette();
        let end = painter.text(&mut c, text, 14.0, 4.0, max_x, (0, 30), 1.0, p.text);
        assert!(end <= max_x + 0.5, "{end} past {max_x}");
        assert!(end > 4.0);
    }

    #[test]
    fn text_in_a_room_its_own_width_is_never_cut_at_a_fractional_scale() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        let p = Theme::Dark.palette();
        let (scale, size) = (1.5, 14.0);
        for text in [
            "Review",
            "Plan",
            "4.1 s",
            "Show whole plan (241 more lines)",
        ] {
            // As the chat lays a label out: its logical width, rounded up,
            // at any logical x; the painter rounds both edges.
            let w = (painter.text_width(text, size, 1.0)).ceil() as f64;
            let whole = painter.text_width(text, size, scale);
            for x in 0..4 {
                let (x0, x1) = ((x as f64 * scale).round(), ((x as f64 + w) * scale).round());
                let mut c = Canvas::new((600, 30).into());
                let (x0, x1) = (x0 as f32, x1 as f32);
                let end = painter.text(&mut c, text, size, x0, x1, (0, 30), scale, p.text);
                let at = format!("{text:?} at {x}");
                assert!(end >= x0 + whole - 0.5, "{at} cut: {end} < {x0} + {whole}");
            }
        }
    }

    #[test]
    fn bold_monospace_text_is_drawn_heavier_in_its_own_face() {
        let painter = Painter::new();
        if !painter.has_mono_bold() {
            return;
        }
        let p = Theme::Dark.palette();
        let ink = |bold: bool| {
            let mut c = Canvas::new((200, 30).into());
            let text = "Compiling gerdr";
            match bold {
                true => {
                    painter.mono_bold_text(&mut c, text, 13.0, 4.0, 200.0, (0, 30), 1.0, p.text)
                }
                false => painter.mono_text(&mut c, text, 13.0, 4.0, 200.0, (0, 30), 1.0, p.text),
            };
            c.px.iter().map(|&b| b as u64).sum::<u64>()
        };
        assert!(ink(true) > ink(false));
    }

    #[test]
    fn a_click_puts_the_caret_by_the_nearest_character() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        let width = |text: &str| painter.text_width(text, super::font_size(), 1.0);
        let line = Line::from("abc def");
        let (x, max_x) = (100.0, 1000.0);
        let at = |px: f32| painter.caret_at(&line, (x, max_x), px, font_size(), 1.0);
        assert_eq!(at(0.0), 0);
        assert_eq!(at(x + width("ab") + 1.0), 2);
        assert_eq!(at(x + width("abc ") - 1.0), 4);
        assert_eq!(at(2000.0), 7);
        // Scrolled to keep the caret in view, the text starts left of `x`.
        let long = Line::from("a long line typed past the end of a narrow field");
        let narrow = (x, x + width("a long line"));
        let end = painter.caret_at(&long, narrow, narrow.1, font_size(), 1.0);
        assert_eq!(end, long.len());
        assert!(painter.caret_at(&long, narrow, x, font_size(), 1.0) > 0);
    }

    #[test]
    fn a_long_lines_view_moves_only_as_far_as_its_caret_needs() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        let width = |text: &str| painter.text_width(text, font_size(), 1.0);
        let text = "one two three four five six seven";
        let room = width("three four");
        let at = |caret: usize, scroll: usize| {
            let line = Line {
                text: text.into(),
                caret,
                anchor: caret,
                scroll,
            };
            painter.shown_from(&line, room, font_size(), 1.0)
        };
        let four = text.find("four").unwrap();
        let three = text.find("three").unwrap();
        // At the end, as far on as the caret needs.
        let end = at(text.len(), 0);
        assert!(end > 0 && width(&text[end..]) <= room);
        // Back a word, the view stays where it was: no jump under the
        // pointer.
        assert_eq!(at(text.len() - 3, end), end);
        // Left of the view, it starts at the caret.
        assert_eq!(at(three, end), three);
        // From "three", the caret on "four" is in view still.
        assert_eq!(at(four, three), three);
        // Past the end of the text, never: it fills the field from the end.
        assert_eq!(at(text.len(), text.len()), end);
        // Room for it all, from its start.
        let short = Line::from("one");
        assert_eq!(painter.shown_from(&short, room, font_size(), 1.0), 0);
    }
}
