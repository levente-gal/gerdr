//! What a gerdr with a window adds to `scrollback`.

use super::super::{
    FIELD_GAP, FOOTER_PAD, FieldSpot, HELP_PADDING, HELP_RADIUS, HINT_KEY_GAP, Painter, SHADOW,
    band, footer_row, hint_spots, hint_strs, layers::Part, measure, measure_mono, phys, physical,
    rect_px, row_button, search_field_text, search_spots,
};
use super::*;
use crate::panes::scrollback::Fit;

/// The width of a character of the text, in logical pixels.
fn advance() -> f64 {
    measure_mono("0", mono_font_size())
        .filter(|a| *a > 0.0)
        .unwrap_or(mono_font_size() * 0.6) as f64
}

/// Where the viewer's parts go in `panel`, with `hints` under the list.
pub fn scrollback_layout(panel: Rect, hints: &[(String, String)]) -> ScrollbackLayout {
    let title = Rectangle::new(panel.loc, (panel.size.w, title_px()).into());
    let list = Rectangle::new(
        (panel.loc.x + PAD, panel.loc.y + title_px()).into(),
        (
            (panel.size.w - 2 * PAD).max(1),
            (panel.size.h - title_px() - footer_px()).max(1),
        )
            .into(),
    );
    let text = Rectangle::new(
        (list.loc.x + TEXT_INSET, list.loc.y + PAD).into(),
        (
            (list.size.w - TEXT_INSET - 2 * SCROLLBAR_GAP - SCROLLBAR).max(1),
            (list.size.h - 2 * PAD).max(1),
        )
            .into(),
    );
    let footer = Rectangle::new(
        (panel.loc.x, list.loc.y + list.size.h).into(),
        (panel.size.w, footer_px()).into(),
    );
    let hints = footer_spots(&hint_strs(hints), footer);
    ScrollbackLayout {
        panel,
        title,
        list,
        text,
        footer,
        hints,
        search: Vec::new(),
    }
}

/// Where the viewer showing `view` goes, as a frame draws it: with its
/// search's parts.
pub(in crate::chrome) fn scrollback_drawn(view: &ScrollbackView) -> ScrollbackLayout {
    let mut layout = scrollback_layout(view.panel, &view.hints);
    layout.search = (scrollback_search(view, &layout).0.into_iter())
        .map(|(_, rect)| rect)
        .collect();
    layout
}

/// Where `hints` go in the footer's one row: all that fit; else, the
/// last two (the keys and Esc) kept, as many before them as fit.
fn footer_spots(hints: &[(&str, &str)], footer: Rect) -> Vec<(usize, Rect)> {
    let row = Rectangle::new(
        (footer.loc.x + HELP_PADDING, footer.loc.y + FOOTER_PAD).into(),
        ((footer.size.w - 2 * HELP_PADDING).max(0), footer_row()).into(),
    );
    let mut keep: Vec<usize> = (0..hints.len()).collect();
    loop {
        let shown: Vec<(&str, &str)> = keep.iter().map(|&i| hints[i]).collect();
        let spots = hint_spots(&shown, row);
        if spots.len() == keep.len() || keep.len() <= 2 {
            return spots.into_iter().map(|(j, r)| (keep[j], r)).collect();
        }
        keep.remove(keep.len() - 3);
    }
}

/// Whether `n` keys listed fit in a viewer at `panel`, each column as
/// wide as `KEYS_COLUMN` at least.
pub fn scrollback_keys_fit(panel: Rect, n: usize) -> bool {
    let layout = scrollback_layout(panel, &[]);
    let (_, rows) = scrollback_keys_spots(&layout, n);
    rows.first().is_none_or(|r| r.size.w >= KEYS_COLUMN)
}

/// How the text fits in a viewer at `panel`.
pub fn scrollback_fit(panel: Rect) -> Fit {
    let text = scrollback_layout(panel, &[]).text;
    Fit {
        cols: ((text.size.w as f64 / advance()).floor() as usize).max(1),
        page: (text.size.h / row_px()).max(1) as usize,
        row_h: row_px() as f64,
        view_h: text.size.h as f64,
    }
}

/// How many rows of the text show at most in a viewer at `panel`, the
/// first and the last perhaps in part.
pub fn scrollback_shown(panel: Rect) -> usize {
    (scrollback_layout(panel, &[]).text.size.h / row_px()) as usize + 2
}

/// Where the search's parts go in the title row, left of the note (see
/// `search_spots`): its button while closed; open, its field (as wide as
/// there is room for, up to `SEARCH_MAX` with the rest), its buttons,
/// and where its count goes.
pub fn scrollback_search(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
) -> (Vec<(SearchPart, Rect)>, Option<Rect>) {
    let title = layout.title;
    let note = measure(&view.note, small_font_size()).unwrap_or(0.0).ceil() as i32;
    let right = title.loc.x + title.size.w - TITLE_INSET - note - FIELD_GAP;
    let left = (title.loc.x + TITLE_INSET).max(right - SEARCH_MAX);
    let y = title.loc.y + (title_px() - row_button()) / 2;
    match &view.search {
        None => {
            let open = Rectangle::new(
                (right - row_button(), y).into(),
                (row_button(), row_button()).into(),
            );
            (vec![(SearchPart::Open, open)], None)
        }
        Some(_) => {
            let (parts, count) = search_spots(left, right, y, row_button());
            (parts, Some(count))
        }
    }
}

/// The search's field, for the caret and selection, while it has the
/// keyboard, in the viewer laid out as `layout`.
pub fn scrollback_field(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
    scale: f64,
) -> Option<FieldSpot> {
    let bar = view.search.as_ref().filter(|bar| bar.focused)?;
    let (parts, _) = scrollback_search(view, layout);
    let &(_, area) = parts.iter().find(|(part, _)| *part == SearchPart::Field)?;
    Some(FieldSpot {
        size: font_size(),
        area,
        text: search_field_text(area, scale),
        line: bar.query.clone(),
    })
}

/// What of the viewer is at `pos`, if it is on it.
pub fn scrollback_hit(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
    pos: Point<f64, Logical>,
) -> Option<ScrollbackHit> {
    if !layout.panel.to_f64().contains(pos) {
        return None;
    }
    if layout.list.to_f64().contains(pos) {
        return Some(ScrollbackHit::Text);
    }
    let (search, _) = scrollback_search(view, layout);
    if let Some(&(part, _)) = search.iter().find(|(_, r)| r.to_f64().contains(pos)) {
        return Some(ScrollbackHit::Search(part));
    }
    // A choice of keys too ("Esc / Q"): a click presses the first.
    let hint = layout
        .hints
        .iter()
        .find(|(_, spot)| spot.to_f64().contains(pos));
    Some(match hint {
        Some(&(i, _)) => ScrollbackHit::Hint(i),
        None => ScrollbackHit::Panel,
    })
}

/// Which row and character `pos` is at, the row counted in all of them:
/// before the first row or past the last when it is above or below them.
/// The character is the one whose left edge is nearest, as a caret goes.
pub fn scrollback_point(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
    pos: Point<f64, Logical>,
) -> (i64, usize) {
    let (row, x) = scrollback_spot(view, layout, pos);
    (row, x.round().max(0.0) as usize)
}

/// Which row and character `pos` is on, as `scrollback_point` finds them
/// but the character the one under it.
pub fn scrollback_char(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
    pos: Point<f64, Logical>,
) -> (i64, usize) {
    let (row, x) = scrollback_spot(view, layout, pos);
    (row, x.floor().max(0.0) as usize)
}

/// The row `pos` is at and how many characters it is in from the left.
fn scrollback_spot(
    view: &ScrollbackView,
    layout: &ScrollbackLayout,
    pos: Point<f64, Logical>,
) -> (i64, f64) {
    let text = layout.text;
    let y = pos.y - text.loc.y as f64 + view.part * row_px() as f64 - view.overscroll;
    let row = view.first as i64 + (y / row_px() as f64).floor() as i64;
    (row, (pos.x - text.loc.x as f64) / advance())
}

impl Painter {
    /// The viewer's frame, inside a margin of `SHADOW` holding its drop
    /// shadow: its title and note, the list's ground and the key hints.
    fn scrollback_frame(
        &self,
        view: &ScrollbackView,
        scale: f64,
        p: &Palette,
    ) -> super::super::Canvas {
        let layout = scrollback_layout(view.panel, &view.hints);
        let panel = layout.panel;
        let mut c = self.popup(panel.size, HELP_RADIUS, scale, p);
        let s = scale as f32;
        let by = Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y));
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);

        let title = shift(layout.title);
        let (left, right) = phys(title, scale);
        let inset = (TITLE_INSET as f32 * s).round();
        let note_w = (measure(&view.note, small_font_size()).unwrap_or(0.0) * s).ceil();
        let note_x = right - inset - note_w;
        let (search, count) = scrollback_search(view, &layout);
        // Left of the search, open or not, if there is room.
        let title_end = match search.first() {
            Some((_, r)) => (shift(*r).loc.x as f64 * scale) as f32 - inset,
            None => note_x - inset,
        };
        self.text(
            &mut c,
            &view.note,
            small_font_size(),
            note_x,
            right,
            band(title, scale),
            scale,
            p.muted,
        );
        if title_end > left + inset {
            self.text(
                &mut c,
                &view.title,
                font_size(),
                left + inset,
                title_end,
                band(title, scale),
                scale,
                p.text,
            );
        }
        let search: Vec<(SearchPart, Rect)> = search
            .into_iter()
            .map(|(part, r)| (part, shift(r)))
            .collect();
        let hover = match view.hover {
            Some(ScrollbackHit::Search(part)) => Some(part),
            _ => None,
        };
        self.search_bar(
            &mut c,
            view.search.as_ref(),
            &search,
            count.map(shift),
            hover,
            scale,
            p,
        );

        let (x, y, w, h) = rect_px(shift(layout.list), scale);
        if view.keys.is_empty() {
            c.rounded(x, y, w, h, 4.0 * s, p.terminal_background);
        } else {
            self.scrollback_keys(&mut c, view, &layout, by, scale, p);
        }

        let hints = hint_strs(&view.hints);
        let spots: Vec<(usize, Rect)> = layout.hints.iter().map(|(i, r)| (*i, shift(*r))).collect();
        let hover = match view.hover {
            Some(ScrollbackHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(&mut c, &hints, &spots, hover, scale, p);
        c
    }

    /// The keys listed in place of the text, on the panel's own ground:
    /// a heading, then each key's keycaps and what it does. `by` moves
    /// the layout onto the frame's buffer.
    fn scrollback_keys(
        &self,
        c: &mut super::super::Canvas,
        view: &ScrollbackView,
        layout: &ScrollbackLayout,
        by: Point<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) {
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);
        let s = scale as f32;
        let (heading, rows) = scrollback_keys_spots(layout, view.keys.len());
        let heading = shift(heading);
        let (left, right) = phys(heading, scale);
        let text = "Keys in the scrollback viewer";
        let heading_band = band(heading, scale);
        self.text(
            c,
            text,
            font_size(),
            left,
            right,
            heading_band,
            scale,
            p.text,
        );
        let (caps, gap) = (KEYS_CAPS as f32 * s, HINT_KEY_GAP as f32 * s);
        for ((keys, what), rect) in view.keys.iter().zip(rows) {
            let rect = shift(rect);
            let (left, right) = phys(rect, scale);
            let row_band = band(rect, scale);
            let end = self.keycaps(c, keys, left, row_band, scale, p);
            let x = (left + caps).max(end + gap);
            let end = right - gap;
            self.text(c, what, small_font_size(), x, end, row_band, scale, p.text);
        }
    }

    /// A row of the text, `w` wide: on the terminal's background, the
    /// selected part of it on the selection's, the places the search
    /// found tinted.
    fn scrollback_row(
        &self,
        row: &ScrollbackRow,
        w: i32,
        scale: f64,
        p: &Palette,
    ) -> super::super::Canvas {
        let size = Size::from((w, row_px()));
        let mut c = super::super::Canvas::new(physical(size, scale));
        c.fill(0, 0, c.w, c.h, p.terminal_background);
        let adv = self.mono_width("0", mono_font_size(), scale);
        if let Some((from, to, on)) = row.selected {
            let x = (from as f32 * adv).round();
            let end = to as f32 + if on { 0.5 } else { 0.0 };
            let end = (end * adv).round().min(c.w as f32);
            c.fill(x as i32, 0, (end - x) as i32, c.h, selection_color(p));
        }
        let rect = Rectangle::from_size(size);
        if !row.found.is_empty() {
            let width = |t: &str| t.chars().count() as f32 * adv;
            let ground = p.terminal_background;
            let x = (0.0, c.w as f32);
            self.found_tints(
                &mut c,
                &row.text,
                &row.found,
                x,
                band(rect, scale),
                width,
                ground,
                scale,
                p,
            );
        }
        if let Some(ch) = row.caret {
            let width = |t: &str| t.chars().count() as f32 * adv;
            let x = (0.0, c.w as f32);
            let ground = p.terminal_background;
            let text = &row.text;
            self.caret_block(
                &mut c,
                text,
                ch,
                x,
                band(rect, scale),
                width,
                ground,
                scale,
                p,
            );
        }
        self.paint_styled_rows(
            &mut c,
            &[(row.text.as_str(), row.styles.as_slice())],
            rect,
            scale,
            p,
        );
        if let Some(word) = &row.word {
            let width = |t: &str| t.chars().count() as f32 * adv;
            let x = (0.0, c.w as f32);
            self.word_underline(
                &mut c,
                &row.text,
                word,
                x,
                band(rect, scale),
                width,
                scale,
                p,
            );
        }
        c
    }

    /// Terminal rows, as `crate::panes::scrollback::parse_ansi` reads them, in the
    /// monospace font `row_px()` apart down from the top left of `rect` and cut
    /// to it, over a ground the caller fills: each run in its colour, bold
    /// (in the bold monospace face) and dim, where its first character
    /// goes, the rest in the terminal's colour.
    pub(in crate::chrome) fn paint_styled_rows(
        &self,
        c: &mut super::super::Canvas,
        rows: &[StyledRow],
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let adv = self.mono_width("0", mono_font_size(), scale);
        let (left, top, w, h) = rect_px(rect, scale);
        let shown = (rect.size.h.max(0) as usize).div_ceil(row_px() as usize);
        c.clipped(left as i32, top as i32, w as i32, h as i32, |c| {
            for (i, (text, styles)) in rows.iter().take(shown).enumerate() {
                let line = Rectangle::new(
                    (rect.loc.x, rect.loc.y + i as i32 * row_px()).into(),
                    (rect.size.w, row_px()).into(),
                );
                let row_band = band(line, scale);
                let chars: Vec<(usize, char)> = text.char_indices().collect();
                let byte = |n: usize| chars.get(n).map_or(text.len(), |(b, _)| *b);
                // The runs with those drawn plainly between them.
                let mut runs = Vec::new();
                let mut at = 0;
                for (r, style) in styles.iter() {
                    if r.start > at {
                        runs.push((at..r.start, Style::default()));
                    }
                    runs.push((r.clone(), *style));
                    at = r.end;
                }
                if at < chars.len() {
                    runs.push((at..chars.len(), Style::default()));
                }
                for (r, style) in runs {
                    let text = &text[byte(r.start)..byte(r.end)];
                    let mut color = style
                        .fg
                        .map_or(p.terminal_foreground, |ink| ink_color(ink, p));
                    if style.dim {
                        color = mix(color, p.terminal_background, DIM);
                    }
                    let x = left + r.start as f32 * adv;
                    let size = mono_font_size();
                    match style.bold {
                        true if self.has_mono_bold() => {
                            self.mono_bold_text(c, text, size, x, f32::MAX, row_band, scale, color);
                        }
                        bold => {
                            self.mono_text(c, text, size, x, f32::MAX, row_band, scale, color);
                            // No bold face: struck again a little to the right.
                            if bold {
                                let x = x + BOLD_SHIFT * scale as f32;
                                self.mono_text(c, text, size, x, f32::MAX, row_band, scale, color);
                            }
                        }
                    }
                }
            }
        });
    }

    /// The scrollbar's thumb, of `size`.
    fn scrollback_thumb(
        &self,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> super::super::Canvas {
        let mut c = super::super::Canvas::new(physical(size, scale));
        let (w, h) = (c.w as f32, c.h as f32);
        let ground = mix(p.terminal_background, p.terminal_foreground, 0.35);
        c.rounded(0.0, 0.0, w, h, w / 2.0, ground);
        c
    }

    /// The whole viewer in one buffer, its rows and thumb drawn in, as
    /// `ScrollbackLayers` shows it: to look at in tests.
    #[cfg(test)]
    pub(in crate::chrome) fn scrollback(
        &self,
        view: &ScrollbackView,
        scale: f64,
        p: &Palette,
    ) -> smithay::backend::renderer::element::memory::MemoryRenderBuffer {
        let mut c = self.scrollback_frame(view, scale, p);
        let layout = scrollback_layout(view.panel, &view.hints);
        let px = |v: f64| (v * scale).round() as i32;
        let origin = view.panel.loc - Point::from((SHADOW, SHADOW));
        let list = layout.list;
        let clip = [
            px((list.loc.x - origin.x) as f64),
            px((list.loc.y + 1 - origin.y) as f64),
            px((list.loc.x + list.size.w - origin.x) as f64),
            px((list.loc.y + list.size.h - 1 - origin.y) as f64),
        ];
        if let Some(t) = scrollback_thumb(view, &layout) {
            let thumb = self.scrollback_thumb((t.track.size.w, t.h as i32).into(), scale, p);
            let (x, y) = (
                px((t.track.loc.x - origin.x) as f64),
                px(t.top - origin.y as f64),
            );
            super::super::inbox::blit(&mut c, &thumb, x, y, clip);
        }
        if !view.ticks.is_empty() {
            let t = track(&layout);
            let at = Rectangle::new(t.loc - origin, t.size);
            self.search_ticks(&mut c, &view.ticks, at, p.terminal_background, scale, p);
        }
        let text = layout.text;
        let top = text.loc.y as f64 - view.part * row_px() as f64 + view.overscroll;
        for (i, row) in view.rows.iter().enumerate() {
            let buffer = self.scrollback_row(row, text.size.w, scale, p);
            let y = top + (i as i32 * row_px()) as f64 - origin.y as f64;
            super::super::inbox::blit(
                &mut c,
                &buffer,
                px((text.loc.x - origin.x) as f64),
                px(y),
                clip,
            );
        }
        c.into_buffer(false)
    }
}

impl ScrollbackLayers {
    /// The parts showing the viewer at `now`, front to back.
    pub(in crate::chrome) fn parts(
        &mut self,
        view: Option<ScrollbackView>,
        theme: super::super::Theme,
        scale: f64,
        now: std::time::Instant,
        painter: &Painter,
    ) -> Vec<Part> {
        let laid = view.as_ref().map(scrollback_drawn);
        self.drawn = laid.clone();
        let placed = view.as_ref().map(|view| {
            let (loc, size) = super::super::shadowed(view.panel);
            ((frame_view(view), theme, scale), loc, size)
        });
        let (rows, thumb, ticks) = (&mut self.rows, &mut self.thumb, &mut self.ticks);
        let p = theme.palette();
        let more = |_: &FrameKey| {
            let (Some(view), Some(layout)) = (&view, &laid) else {
                return Vec::new();
            };
            let mut parts = Vec::new();
            if !view.ticks.is_empty() {
                let track = track(layout);
                let key = (view.ticks.clone(), track.size, theme, scale);
                let buffer = ticks.get(key, |(t, size, ..)| {
                    let ground = p.terminal_background;
                    painter.search_ticks_buffer(t, *size, ground, scale, p)
                });
                parts.push(Part::new(buffer, track.loc, track.size, 1.0));
            }
            if let Some(t) = scrollback_thumb(view, layout) {
                let size = Size::from((t.track.size.w, t.h as i32));
                let buffer = thumb.get((size, theme, scale), |(size, ..)| {
                    painter.scrollback_thumb(*size, scale, p).into_buffer(false)
                });
                let at = Point::from((t.track.loc.x as f64, t.top));
                parts.push(Part::new(buffer, t.track.loc, size, 1.0).at(at));
            }
            let text = layout.text;
            // Clipped to the list's ground, inside its rounded corners.
            let clip = Rectangle::new(
                (text.loc.x, layout.list.loc.y + 1).into(),
                (text.size.w, layout.list.size.h - 2).into(),
            );
            let top = text.loc.y as f64 - view.part * row_px() as f64 + view.overscroll;
            for (i, row) in view.rows.iter().enumerate() {
                let size = Size::from((text.size.w, row_px()));
                let key = (row.clone(), text.size.w, theme, scale);
                let buffer = rows.get(key, size, scale, |(row, w, ..)| {
                    painter.scrollback_row(row, *w, scale, p).into_buffer(true)
                });
                let at = Point::from((text.loc.x as f64, top + (i as i32 * row_px()) as f64));
                parts.push(Part::new(&buffer, text.loc, size, 1.0).at(at).clipped(clip));
            }
            parts
        };
        let parts = self.overlay.parts(
            placed,
            now,
            false,
            |(frame, ..)| painter.scrollback_frame(frame, scale, p).into_buffer(false),
            more,
        );
        self.rows.sweep();
        // Gone for good: so are its rows.
        if view.is_none() && parts.is_empty() {
            self.rows.clear();
        }
        parts
    }
}

/// The viewer as the chrome shows it, fading in and out (see `Overlay`):
/// its frame, a buffer per row in view, the scrollbar's thumb and the
/// search's ticks over it.
#[derive(Default)]
pub(in crate::chrome) struct ScrollbackLayers {
    overlay: super::super::Overlay<FrameKey>,
    rows: super::super::layers::RowCache<(ScrollbackRow, i32, super::super::Theme, f64)>,
    thumb: super::super::Cached<(Size<i32, Logical>, super::super::Theme, f64)>,
    ticks: super::super::Cached<TicksKey>,
    /// Where the last `parts` laid the viewer out, while it showed.
    pub(in crate::chrome) drawn: Option<ScrollbackLayout>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(total: usize, first: usize) -> ScrollbackView {
        ScrollbackView {
            panel: Rectangle::new((100, 50).into(), (600, 400).into()),
            title: "Scrollback · zsh".into(),
            note: format!("{total} lines"),
            rows: Vec::new(),
            first,
            part: 0.0,
            overscroll: 0.0,
            total,
            hints: vec![
                ("Ctrl+C".into(), "copy".into()),
                ("Esc".into(), "close".into()),
            ],
            hover: None,
            search: None,
            ticks: Vec::new(),
            keys: Vec::new(),
        }
    }

    #[test]
    fn a_point_on_the_text_is_its_row_and_character() {
        let v = view(500, 40);
        let layout = scrollback_layout(v.panel, &v.hints);
        let text = layout.text;
        let adv = advance();
        let at = |row: f64, col: f64| {
            Point::from((
                text.loc.x as f64 + col * adv,
                text.loc.y as f64 + row * row_px() as f64,
            ))
        };
        assert_eq!(scrollback_point(&v, &layout, at(0.5, 3.0)), (40, 3));
        assert_eq!(scrollback_point(&v, &layout, at(2.2, 0.4)), (42, 0));
        // Above the text, a row before the first shown.
        assert_eq!(scrollback_point(&v, &layout, at(-0.5, 0.0)).0, 39);
        assert!(scrollback_edge(&layout, at(-0.5, 0.0)) < 0.0);
        assert_eq!(scrollback_edge(&layout, at(1.0, 0.0)), 0.0);
        // Scrolled half a row on, the same place is half a row further.
        let half = ScrollbackView {
            part: 0.5,
            ..v.clone()
        };
        assert_eq!(scrollback_point(&half, &layout, at(0.6, 0.0)).0, 41);
    }

    #[test]
    fn the_text_hits_and_the_hints_press_their_keys() {
        let v = view(500, 0);
        let layout = scrollback_layout(v.panel, &v.hints);
        let centre =
            |r: Rect| r.to_f64().loc + Point::from((r.size.w as f64 / 2.0, r.size.h as f64 / 2.0));
        assert_eq!(
            scrollback_hit(&v, &layout, centre(layout.text)),
            Some(ScrollbackHit::Text)
        );
        let (i, spot) = layout.hints[1];
        assert_eq!(
            scrollback_hit(&v, &layout, centre(spot)),
            Some(ScrollbackHit::Hint(i))
        );
        assert_eq!(
            scrollback_hit(&v, &layout, centre(layout.title)),
            Some(ScrollbackHit::Panel)
        );
        assert_eq!(scrollback_hit(&v, &layout, (10.0, 10.0).into()), None);
    }

    #[test]
    fn a_narrow_footer_keeps_its_last_two_hints_and_a_choice_is_a_hint_too() {
        let mut v = view(500, 0);
        v.hints = [
            ("Ctrl+C", "copy"),
            ("Enter", "copy and close"),
            ("Q", "close"),
            ("F1", "keys"),
            ("Esc / Q", "close"),
        ]
        .iter()
        .map(|(k, w)| (k.to_string(), w.to_string()))
        .collect();
        let wide = scrollback_layout(v.panel, &v.hints);
        let order = |l: &ScrollbackLayout| l.hints.iter().map(|(i, _)| *i).collect::<Vec<_>>();
        assert_eq!(order(&wide), [0, 1, 2, 3, 4]);
        let narrow = Rectangle::new(v.panel.loc, (300, 400).into());
        let layout = scrollback_layout(narrow, &v.hints);
        let shown = order(&layout);
        assert!(shown.len() < 5 && shown.ends_with(&[3, 4]), "{shown:?}");
        assert!(shown.is_sorted());
        // All in the footer's one row.
        let footer = layout.footer;
        assert!(
            layout.hints.iter().all(|(_, r)| footer.contains(r.loc)
                && r.loc.y + r.size.h <= footer.loc.y + footer.size.h)
        );
        let (i, spot) = *wide.hints.last().unwrap();
        let centre = spot.to_f64().loc + Point::from((spot.size.w as f64 / 2.0, 4.0));
        assert_eq!(
            scrollback_hit(&v, &wide, centre),
            Some(ScrollbackHit::Hint(i))
        );
    }

    #[test]
    fn the_keys_go_down_columns_side_by_side_and_need_room() {
        let big = Rectangle::new((0, 0).into(), (1400, 900).into());
        let layout = scrollback_layout(big, &[]);
        let (heading, rows) = scrollback_keys_spots(&layout, 25);
        assert_eq!(rows.len(), 25);
        assert_eq!(
            rows[0].loc,
            (heading.loc.x, heading.loc.y + keys_heading()).into()
        );
        for r in &rows {
            assert!(layout.list.contains(r.loc));
            assert!(r.loc.y + r.size.h <= layout.list.loc.y + layout.list.size.h);
        }
        // Down a column first.
        assert_eq!(rows[1].loc.x, rows[0].loc.x);
        assert!(scrollback_keys_fit(big, 25));
        // Short, they take more columns, too narrow in a small viewer.
        let short = Rectangle::new((0, 0).into(), (1600, 400).into());
        let (_, rows) = scrollback_keys_spots(&scrollback_layout(short, &[]), 25);
        let columns: std::collections::BTreeSet<i32> = rows.iter().map(|r| r.loc.x).collect();
        assert!(columns.len() > 1);
        assert!(scrollback_keys_fit(short, 25));
        let small = Rectangle::new((0, 0).into(), (600, 300).into());
        assert!(!scrollback_keys_fit(small, 25));
    }

    #[test]
    fn the_search_sits_in_the_title_row_and_takes_the_field_spot() {
        let closed = view(500, 0);
        let layout = scrollback_layout(closed.panel, &closed.hints);
        let centre =
            |r: Rect| r.to_f64().loc + Point::from((r.size.w as f64 / 2.0, r.size.h as f64 / 2.0));
        let (parts, count) = scrollback_search(&closed, &layout);
        assert_eq!(parts.len(), 1);
        assert!(count.is_none());
        let (part, open) = parts[0];
        assert_eq!(part, SearchPart::Open);
        assert!(layout.title.contains(open.loc));
        assert_eq!(
            scrollback_hit(&closed, &layout, centre(open)),
            Some(ScrollbackHit::Search(SearchPart::Open))
        );
        assert!(scrollback_field(&closed, &layout, 1.0).is_none());
        let bar = SearchBar {
            focused: true,
            ..Default::default()
        };
        let searching = ScrollbackView {
            search: Some(bar),
            ..closed.clone()
        };
        let (parts, _) = scrollback_search(&searching, &layout);
        let order: Vec<SearchPart> = parts.iter().map(|p| p.0).collect();
        use SearchPart::*;
        assert_eq!(order, [Field, Prev, Next, Close]);
        for (part, rect) in &parts {
            assert!(layout.title.contains(rect.loc));
            let hit = scrollback_hit(&searching, &layout, centre(*rect));
            assert_eq!(hit, Some(ScrollbackHit::Search(*part)));
        }
        let field = scrollback_field(&searching, &layout, 1.0).unwrap();
        assert_eq!(field.area, parts[0].1);
        // Its text starts after the magnifier, as `search_bar` paints it.
        assert_eq!(field.text, search_field_text(field.area, 1.0));
        // Clicked away, the field leaves the keyboard and the caret.
        let mut blurred = searching.clone();
        blurred.search.as_mut().unwrap().focused = false;
        assert!(scrollback_field(&blurred, &layout, 1.0).is_none());
    }

    /// With `GERDR_DUMP_DIR` set, write the viewer there as images to look
    /// at (both themes, scale 1 and 2).
    #[test]
    fn dump_scrollback() {
        use crate::chrome::Theme;
        let Some(dir) = std::env::var_os("GERDR_DUMP_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        let painter = Painter::new();
        let lines = [
            "$ python app.py",
            "Traceback (most recent call last):",
            "  File \"/srv/app/app.py\", line 12, in <module>",
            "    main()",
            "  File \"/srv/app/app.py\", line 8, in main",
            "    raise ValueError(\"bad input: ❯ ⏺ äöü\")",
            "ValueError: bad input",
            "",
            "❯ ",
        ];
        let ink = |fg: Ink, bold: bool, dim: bool| Style {
            fg: Some(fg),
            bold,
            dim,
            ground: false,
            bg: None,
        };
        let dim = Style {
            dim: true,
            ..Default::default()
        };
        let mut v = view(400, 120);
        v.rows = (0..30)
            .map(|i| ScrollbackRow {
                text: lines[i % lines.len()].into(),
                selected: match i {
                    2 => Some((7, 22, false)),
                    3..=6 => Some((0, lines[i].chars().count(), true)),
                    7 => Some((0, 3, false)),
                    _ => None,
                },
                found: match i % lines.len() {
                    2 | 4 => vec![(17..23, i == 4)],
                    _ => Vec::new(),
                },
                word: (i == 1).then_some(2..6),
                caret: (i == 1).then_some(3),
                styles: match i % lines.len() {
                    0 => vec![
                        (0..1, ink(Ink::Index(2), true, false)),
                        (2..8, ink(Ink::Index(208), false, false)),
                    ],
                    1 => vec![(0..9, ink(Ink::Index(1), true, false))],
                    2 | 4 => vec![(2..6, dim), (8..22, ink(Ink::Index(4), false, false))],
                    6 => vec![(0..10, ink(Ink::Rgb([0xe0, 0x6c, 0x75]), true, false))],
                    8 => vec![(0..1, ink(Ink::Index(13), false, true))],
                    _ => Vec::new(),
                },
            })
            .collect();
        v.part = 0.4;
        v.hover = Some(ScrollbackHit::Hint(1));
        v.search = Some(SearchBar {
            query: crate::ui::text_field::Line {
                text: "app.py".into(),
                caret: 6,
                anchor: 6,
                scroll: 0,
            },
            placeholder: "Find in the scrollback".into(),
            count: "2 of 9".into(),
            found: true,
            focused: true,
            whole: true,
        });
        v.ticks = vec![(0.1, false), (0.32, true), (0.33, false), (0.8, false)];
        // The keys listed, in place of the text.
        let keys = ScrollbackView {
            panel: Rectangle::new((100, 50).into(), (1100, 480).into()),
            rows: Vec::new(),
            ticks: Vec::new(),
            total: 0,
            search: None,
            keys: [
                ("Arrows / H J K L", "Move the caret"),
                ("Ctrl+U / Ctrl+D", "Go half a page up or down"),
                ("/ / Ctrl+F", "Find"),
                ("Double Click / Triple Click", "Select a word, or a line"),
                ("Esc", "Clear the selection or the search, then close"),
            ]
            .repeat(5)
            .iter()
            .map(|(k, w)| (k.to_string(), w.to_string()))
            .collect(),
            ..v.clone()
        };
        for (view, name, theme, scale) in [
            (&v, "scrollback", Theme::Dark, 1.0),
            (&v, "scrollback", Theme::Light, 1.0),
            (&v, "scrollback", Theme::Dark, 2.0),
            (&v, "scrollback", Theme::Light, 2.0),
            (&keys, "scrollback_keys", Theme::Dark, 1.0),
            (&keys, "scrollback_keys", Theme::Light, 2.0),
        ] {
            let v = view;
            let w = ((v.panel.size.w + 2 * SHADOW) as f64 * scale).round() as usize;
            let mut buffer = painter.scrollback(v, scale, theme.palette());
            let mut out = Vec::new();
            let _ = buffer.render().draw(|mem| {
                let h = mem.len() / 4 / w;
                out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
                for px in mem.as_chunks::<4>().0 {
                    let a = px[3] as u32;
                    // Premultiplied over a grey ground.
                    for c in [px[2], px[1], px[0]] {
                        out.push((c as u32 + 0x80 * (255 - a) / 255) as u8);
                    }
                }
                Ok::<_, ()>(Vec::new())
            });
            let file = format!("{name}_{}_{scale}.ppm", theme.name());
            let _ = std::fs::write(dir.join(file), out);
        }
    }

    #[test]
    fn styled_rows_paint_inside_their_rect_only() {
        let painter = Painter::new();
        if !painter.has_font() {
            return;
        }
        let p = super::super::super::Theme::Dark.palette();
        // Three rows too long for the rect, two of them high: the rest is cut.
        let long = "x".repeat(80);
        let ansi = format!("\x1b[1;31mbold red\x1b[0m {long}\n\x1b[2mdim\x1b[0m {long}\n{long}");
        let parsed = crate::panes::scrollback::parse_ansi(&ansi);
        assert_eq!(parsed[0].1.len(), 1);
        let rows: Vec<StyledRow> = parsed
            .iter()
            .map(|(t, s)| (t.as_str(), s.as_slice()))
            .collect();
        let rect = Rectangle::new((20, 10).into(), (120, 2 * row_px()).into());
        let mut c = super::super::super::Canvas::new((200, 100).into());
        painter.paint_styled_rows(&mut c, &rows, rect, 1.0, p);
        let inked = |x: i32, y: i32| c.px[((y * c.w + x) * 4 + 3) as usize] > 0;
        let (mut inside, mut outside) = (0, 0);
        for y in 0..c.h {
            for x in 0..c.w {
                match (rect.contains((x, y)), inked(x, y)) {
                    (true, true) => inside += 1,
                    (false, true) => outside += 1,
                    _ => {}
                }
            }
        }
        assert!(inside > 0);
        assert_eq!(outside, 0);
        // The second row is drawn too, under the first.
        assert!(
            (rect.loc.y + row_px()..rect.loc.y + 2 * row_px())
                .any(|y| (rect.loc.x..rect.loc.x + rect.size.w).any(|x| inked(x, y)))
        );
    }

    #[test]
    fn the_thumb_shows_only_for_more_than_fits_and_goes_down_with_the_list() {
        let v = view(10, 0);
        let layout = scrollback_layout(v.panel, &v.hints);
        assert!(scrollback_thumb(&v, &layout).is_none());
        let top = scrollback_thumb(&view(500, 0), &layout).unwrap();
        let fit = scrollback_fit(v.panel);
        let bottom = scrollback_thumb(&view(500, 500 - fit.page), &layout).unwrap();
        assert_eq!(top.top, top.track.loc.y as f64);
        assert_eq!(
            bottom.top + bottom.h,
            (bottom.track.loc.y + bottom.track.size.h) as f64
        );
        assert_eq!(top.last, (500 - fit.page) as f64);
    }
}
