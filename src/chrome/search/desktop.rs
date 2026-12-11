//! What a gerdr with a window adds to `search`.

use super::super::{
    BUTTON_RADIUS, Canvas, Painter, band, chevron_down, cross, font_size, icon_sdf, magnifier,
    physical, rect_px, small_font_size,
};
use super::*;
use crate::geometry::{Logical, Size};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

impl Painter {
    /// A popup's query row `rect` (buffer coordinates), the one look every
    /// list's filter has: a magnifier lined up with the rows' marks, then
    /// `query`, or `placeholder` while it is empty (a short imperative
    /// ending in "…", like "Filter worktrees…"), with its caret when
    /// `focused`. Its text goes where `query_text` says.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn query_field(
        &self,
        c: &mut Canvas,
        query: &Line,
        placeholder: &str,
        rect: Rect,
        focused: bool,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        icon_sdf(c, query_mark(rect), scale, p.placeholder, |x, y| {
            magnifier(x, y, s)
        });
        self.edit_line(
            c,
            query,
            placeholder,
            query_text(rect, scale),
            band(rect, scale),
            focused,
            font_size(),
            scale,
            p,
        );
    }

    /// The search's `parts` (see `search_spots`): its button while `bar`
    /// is closed; open, its field, its buttons and, in `count`, how many
    /// it found. `hover` is the part under the pointer.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn search_bar(
        &self,
        c: &mut Canvas,
        bar: Option<&SearchBar>,
        parts: &[(SearchPart, Rect)],
        count: Option<Rect>,
        hover: Option<SearchPart>,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        for &(part, rect) in parts {
            let hovered = hover == Some(part);
            if part == SearchPart::Field {
                let Some(bar) = bar else { continue };
                let (x, y, w, h) = rect_px(rect, scale);
                let (b, r) = (px(1).max(1) as f32, BUTTON_RADIUS * s);
                let (edge, fill) = if bar.focused {
                    (p.accent, p.element)
                } else if hovered {
                    (p.border, mix(p.element, p.selected, 0.4))
                } else {
                    (p.border, mix(p.elevated, p.element, 0.6))
                };
                c.rounded(x, y, w, h, r, edge);
                c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, fill);
                // The magnifier every query field starts with.
                icon_sdf(c, search_mark(rect), scale, p.placeholder, |x, y| {
                    magnifier(x, y, 0.9 * s)
                });
                let (text_x, mut text_end) = search_field_text(rect, scale);
                // A whole word: a tag at the right end says so.
                if bar.whole {
                    let tw = self.text_width(WHOLE_TAG, small_font_size(), scale);
                    let pad = (6.0 * s).round();
                    let (tx, tend) = (text_end - tw - pad, text_end + pad / 2.0);
                    if tx - pad > text_x {
                        let (ty, th) = (y + 4.0 * b, h - 8.0 * b);
                        let tag = mix(fill, p.accent, 0.25);
                        c.rounded(tx - pad / 2.0, ty, tend - tx, th, r - b, tag);
                        let band = band(rect, scale);
                        self.text(
                            c,
                            WHOLE_TAG,
                            small_font_size(),
                            tx,
                            tend,
                            band,
                            scale,
                            p.muted,
                        );
                        text_end = tx - pad;
                    }
                }
                self.edit_line(
                    c,
                    &bar.query,
                    &bar.placeholder,
                    (text_x, text_end),
                    band(rect, scale),
                    bar.focused,
                    font_size(),
                    scale,
                    p,
                );
                continue;
            }
            // Going on or back needs places found.
            let enabled = match part {
                SearchPart::Prev | SearchPart::Next => bar.is_some_and(|b| b.found),
                _ => true,
            };
            let (x, y, w, h) = rect_px(rect, scale);
            let b = ((scale.round() as i32).max(1)) as f32;
            let r = BUTTON_RADIUS * s;
            let fill = if hovered && enabled {
                mix(p.element, p.selected, 0.5)
            } else {
                p.element
            };
            c.rounded(x, y, w, h, r, p.border);
            c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, fill);
            let color = match enabled {
                true if hovered => p.text,
                true => p.muted,
                false => p.placeholder,
            };
            icon_sdf(c, rect, scale, color, |x, y| match part {
                SearchPart::Open => magnifier(x, y, 0.9 * s),
                SearchPart::Prev => chevron_down(x, -y, 1.2 * s),
                SearchPart::Next => chevron_down(x, y, 1.2 * s),
                _ => cross(x, y, 0.8 * s),
            });
        }
        if let (Some(bar), Some(rect)) = (bar, count) {
            let color = if bar.found { p.muted } else { p.error };
            self.centered(c, &bar.count, small_font_size(), rect, scale, color);
        }
    }

    /// The places the search found, as ticks across a scrollbar `track`
    /// (in buffer coordinates) on `ground`: the one gone to taller, in
    /// the accent.
    pub(in crate::chrome) fn search_ticks(
        &self,
        c: &mut Canvas,
        ticks: &[(f64, bool)],
        track: Rect,
        ground: Rgb,
        scale: f64,
        p: &Palette,
    ) {
        let (x, y, w, h) = rect_px(track, scale);
        let th = (SEARCH_TICK as f64 * scale).round().max(1.0) as f32;
        let found = mix(ground, p.warning, FOUND_CURRENT_TINT);
        let mut current = None;
        let mut last = None;
        for &(at, on) in ticks {
            let ty = (y + (h - th) * at as f32).round();
            if on {
                current = Some(ty);
            }
            // Ticks on one pixel row are one.
            if last != Some(ty) {
                c.rounded(x, ty, w, th, 0.0, found);
                last = Some(ty);
            }
        }
        if let Some(ty) = current {
            let ty = (ty - th / 2.0).clamp(y, y + h - 2.0 * th);
            c.rounded(x, ty, w, 2.0 * th, th / 2.0, p.accent);
        }
    }

    /// The ticks of `search_ticks` in a buffer of their own, the track's
    /// size: over the scrollbar's thumb, they show on it too.
    pub(in crate::chrome) fn search_ticks_buffer(
        &self,
        ticks: &[(f64, bool)],
        size: Size<i32, Logical>,
        ground: Rgb,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let mut c = Canvas::new(physical(size, scale));
        let track = Rectangle::new((0, 0).into(), size);
        self.search_ticks(&mut c, ticks, track, ground, scale, p);
        c.into_buffer(false)
    }

    /// Tint the places the search `found` in `text` (by char index) on
    /// `ground`, its first character at `x` and each measured by `width`
    /// of the text before it, cut at `end`: the one gone to more.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn found_tints(
        &self,
        c: &mut Canvas,
        text: &str,
        found: &[(Range<usize>, bool)],
        (x, end): (f32, f32),
        (y, h): (i32, i32),
        width: impl Fn(&str) -> f32,
        ground: Rgb,
        scale: f64,
        p: &Palette,
    ) {
        let border = ((scale.round() as i32).max(1)) as f32;
        let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(b, _)| b);
        for (range, current) in found {
            let x0 = x + width(&text[..byte(range.start)]);
            if x0 >= end {
                break;
            }
            let x1 = (x + width(&text[..byte(range.end)])).min(end);
            let tint = if *current {
                FOUND_CURRENT_TINT
            } else {
                FOUND_TINT
            };
            let (ty, th) = (y as f32 + border, h as f32 - 2.0 * border);
            let color = mix(ground, p.warning, tint);
            c.rounded(x0, ty, x1 - x0, th, 2.0 * scale as f32, color);
        }
    }

    /// Underline `word` of `text` (by char index), the word at the caret
    /// that `*` searches for, placed as `found_tints` places its tints:
    /// at the bottom of the row band `(y, h)`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn word_underline(
        &self,
        c: &mut Canvas,
        text: &str,
        word: &Range<usize>,
        (x, end): (f32, f32),
        (y, h): (i32, i32),
        width: impl Fn(&str) -> f32,
        scale: f64,
        p: &Palette,
    ) {
        let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(b, _)| b);
        let x0 = (x + width(&text[..byte(word.start)])).round();
        let x1 = (x + width(&text[..byte(word.end)])).min(end).round();
        if x0 >= x1 {
            return;
        }
        let thick = (scale.round() as i32).max(1);
        let under = y + h - 2 * thick;
        c.fill(x0 as i32, under, (x1 - x0) as i32, thick, p.muted);
    }

    /// Characters `chars` of `text` selected: a band under them, placed
    /// as `found_tints` places its tints; a space's width for none, as on
    /// an empty line.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn chosen_tint(
        &self,
        c: &mut Canvas,
        text: &str,
        chars: &Range<usize>,
        (x, end): (f32, f32),
        (y, h): (i32, i32),
        width: impl Fn(&str) -> f32,
        scale: f64,
        p: &Palette,
    ) {
        let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(b, _)| b);
        let x0 = x + width(&text[..byte(chars.start)]);
        let mut x1 = x + width(&text[..byte(chars.end)]);
        if x1 <= x0 {
            x1 = x0 + width(" ");
        }
        let (x0, x1) = (x0.round(), x1.min(end).round());
        if x0 >= x1 {
            return;
        }
        let border = ((scale.round() as i32).max(1)) as f32;
        let (ty, th) = (y as f32 + border, h as f32 - 2.0 * border);
        c.rounded(
            x0,
            ty,
            x1 - x0,
            th,
            scale as f32,
            mix(p.elevated, p.accent, CHOSEN_TINT),
        );
    }

    /// The caret: a block over character `ch` of `text` (past its end, a
    /// space's width), placed as `found_tints` places its tints, in the
    /// accent on `ground`, the text drawn over it after.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::chrome) fn caret_block(
        &self,
        c: &mut Canvas,
        text: &str,
        ch: usize,
        (x, end): (f32, f32),
        (y, h): (i32, i32),
        width: impl Fn(&str) -> f32,
        ground: Rgb,
        scale: f64,
        p: &Palette,
    ) {
        let byte = |n: usize| text.char_indices().nth(n).map(|(b, _)| b);
        let x0 = x + width(&text[..byte(ch).unwrap_or(text.len())]);
        let x1 = match byte(ch + 1).or(byte(ch).map(|_| text.len())) {
            Some(b) => x + width(&text[..b]),
            None => x0 + width(" "),
        };
        let (x0, x1) = (x0.round(), x1.min(end).round());
        if x0 >= x1 {
            return;
        }
        let border = ((scale.round() as i32).max(1)) as f32;
        let (ty, th) = (y as f32 + border, h as f32 - 2.0 * border);
        let color = mix(ground, p.accent, CARET_TINT);
        c.rounded(x0, ty, x1 - x0, th, scale as f32, color);
    }
}
