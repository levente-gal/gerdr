//! What a gerdr with a window adds to `stats`.

use super::super::{
    BUTTON_RADIUS, ButtonStyle, Canvas, HELP_PADDING, HINT_KEY_GAP, POPUP_RADIUS, Painter, Palette,
    ROW_HIGHLIGHT_RADIUS, Rgb, SHADOW, agent_icon, band, button_width, chevron_down, focus_ring,
    hint_at, hint_spots, hint_strs, icon_sdf, measure, phys, rect_px, row_button, trash,
};
use super::*;
use crate::geometry::Point;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// How wide `text` is at `size`, logical pixels; without a font, a guess.
fn width(text: &str, size: f32) -> i32 {
    measure(text, size)
        .unwrap_or(text.chars().count() as f32 * size * 0.6)
        .ceil() as i32
}

/// Where the parts of a row go: its cells, up to what its right end has.
struct RowSpots {
    cells: Vec<Rect>,
    mark: Option<Rect>,
    buttons: Vec<Rect>,
    /// Those of its controls, by the index `StatsHit::Control` has.
    controls: Vec<(usize, Rect)>,
}

fn row_spots(columns: &[StatsColumn], row: &StatsRow, rect: Rect) -> RowSpots {
    let mut right = rect.loc.x + rect.size.w - PAD;
    let h = row_button().min(rect.size.h - 2);
    let y = rect.loc.y + (rect.size.h - h) / 2;
    let mut take = |w: i32| {
        right -= w;
        let spot = Rectangle::new((right, y).into(), (w, h).into());
        right -= ROW_ACTION_PAD / 2;
        spot
    };
    let wide = |text: &str| width(text, small_font_size()) + 2 * ROW_ACTION_PAD;
    let mut buttons: Vec<Rect> = row.buttons.iter().rev().map(|b| take(wide(b))).collect();
    buttons.reverse();
    let mark = (!row.mark.0.is_empty()).then(|| take(wide(&row.mark.0)));
    let mut inner = rect;
    inner.size.w = (right + PAD - rect.loc.x).max(1);
    let cells = cells(columns, inner);
    let mut controls = Vec::new();
    for (k, control) in &row.controls {
        let Some(cell) = cells.get(*k) else {
            continue;
        };
        let spot = |x: i32, w: i32| Rectangle::new((x, y).into(), (w, h).into());
        match control {
            StatsControl::Menu => {
                controls.push((*k, spot(cell.loc.x, cell.size.w.min(MENU_BOX))));
            }
            StatsControl::Field => controls.push((*k, spot(cell.loc.x, cell.size.w))),
            StatsControl::Choice(labels, _) => {
                let wants: Vec<i32> = (labels.iter())
                    .map(|label| width(label, small_font_size()) + SEGMENT_PAD)
                    .collect();
                let all = wants.iter().sum::<i32>().max(1);
                let mut x = cell.loc.x;
                for (k, want) in wants.into_iter().enumerate() {
                    // With less room, each takes its share.
                    let w = want * all.min(cell.size.w) / all;
                    controls.push((k, spot(x, w)));
                    x += w;
                }
            }
        }
    }
    RowSpots {
        cells,
        mark,
        buttons,
        controls,
    }
}

/// The line past a row in `row`, left in its first cell `cell`, with the dot
/// of a stop on it.
fn stop_mark(c: &mut Canvas, row: Rect, cell: Rect, stop: StatsStop, scale: f64, p: &Palette) {
    let s = scale as f32;
    let (x, y, _, h) = rect_px(
        Rectangle::new(
            (cell.loc.x, row.loc.y).into(),
            (STOP_DOT, row.size.h).into(),
        ),
        scale,
    );
    let mid = y + h / 2.0;
    let dot = STOP_DOT as f32 * s;
    let top = if stop.first { mid } else { y };
    let end = if stop.last { mid } else { y + h };
    let wide = (2.0 * s).round().max(1.0);
    c.rounded(x + (dot - wide) / 2.0, top, wide, end - top, 0.0, p.border);
    if !stop.aside {
        c.rounded(x, mid - dot / 2.0, dot, dot, dot / 2.0, p.muted);
    }
}

/// Where the parts of `view` go on an output of `size`.
pub fn stats_layout(view: &StatsView, size: Size<i32, Logical>) -> StatsLayout {
    let panel = panel_rect(size);
    let (x, top, w) = (panel.loc.x, panel.loc.y, panel.size.w);
    let right = x + w - HELP_PADDING;
    let title = Rectangle::new(
        (x + HELP_PADDING, top).into(),
        (w - 2 * HELP_PADDING, title_px()).into(),
    );
    let button_y = top + (title_px() - row_button()) / 2;
    let scope = view.scope.as_ref().map(|(name, _)| {
        let own = name.as_deref().map_or(SCOPE_MIN, |n| {
            (width(n, small_font_size()) + SEGMENT_PAD).clamp(SCOPE_MIN, SCOPE_MAX)
        });
        let all_x = right - SCOPE_ALL;
        let own_x = all_x - own;
        let seg = |x, w| Rectangle::new((x, button_y).into(), (w, row_button()).into());
        let track = seg(own_x, own + SCOPE_ALL);
        (track, [seg(own_x, own), seg(all_x, SCOPE_ALL)])
    });
    let back = view.back.then(|| {
        let bw = button_width("Back");
        Rectangle::new((right - bw, button_y).into(), (bw, row_button()).into())
    });
    let bar_top = top + title_px();
    let tab_y = bar_top + (bar_px() - row_button()) / 2;
    let tab = |i: i32| {
        Rectangle::new(
            (x + HELP_PADDING + i * TAB_SEGMENT, tab_y).into(),
            (TAB_SEGMENT, row_button()).into(),
        )
    };
    let count = view.tabs.len() as i32;
    let tabs_track = Rectangle::new(
        (x + HELP_PADDING, tab_y).into(),
        (count * TAB_SEGMENT, row_button()).into(),
    );
    let footer = Rectangle::new(
        (x, top + panel.size.h - footer_px()).into(),
        (w, footer_px()).into(),
    );
    // A rail takes the left, and the rest its right.
    let rail = (!view.rail.is_empty()).then(|| {
        Rectangle::new(
            (x + PAD, bar_top).into(),
            (RAIL.min(w / 3), (footer.loc.y - bar_top).max(1)).into(),
        )
    });
    let pages = rail.map(|rail| {
        let fits = ((rail.size.h / rail_row()).max(1) as usize).min(view.rail.len());
        let follow = (view.tab + 1).min(view.rail.len()).saturating_sub(fits);
        let first = (view.rail_first.unwrap_or(follow)).min(view.rail.len() - fits);
        let pages = (0..fits as i32)
            .map(|k| {
                Rectangle::new(
                    (rail.loc.x, rail.loc.y + k * rail_row()).into(),
                    (rail.size.w - PAD - GUTTER, rail_row()).into(),
                )
            })
            .collect();
        (first, pages)
    });
    let (rail_first, tabs) = match pages {
        Some((first, pages)) => (Some(first), (rail.unwrap_or_default(), pages)),
        None => (None, (tabs_track, (0..count).map(tab).collect())),
    };
    let left = rail.map_or(x, |r| r.loc.x + r.size.w);
    let query_x = match rail {
        Some(_) => left,
        None => tabs_track.loc.x + tabs_track.size.w + COL_GAP,
    };
    let query = Rectangle::new(
        (query_x, bar_top).into(),
        ((x + w - query_x).max(1), bar_px()).into(),
    );
    let mut list_top = bar_top + bar_px();
    let header = view.header.then(|| {
        let rect = Rectangle::new(
            (left + PAD, list_top).into(),
            ((x + w - left - 2 * PAD).max(1), head()).into(),
        );
        list_top += head();
        rect
    });
    let list = Rectangle::new(
        (left + PAD, list_top).into(),
        (
            (x + w - left - 2 * PAD).max(1),
            (footer.loc.y - list_top).max(1),
        )
            .into(),
    );
    let row_w = (list.size.w - 2 * PAD - GUTTER).max(1);
    let fits = ((list.size.h - 2 * PAD) / stats_row()).max(0) as usize;
    let rows = match view.keys.is_empty() && view.note.is_none() {
        true => (view.first..view.rows.len().min(view.first + fits))
            .enumerate()
            .map(|(k, i)| {
                let y = list.loc.y + PAD + k as i32 * stats_row();
                (
                    i,
                    Rectangle::new((list.loc.x + PAD, y).into(), (row_w, stats_row()).into()),
                )
            })
            .collect(),
        false => Vec::new(),
    };
    let deletes = (rows.iter())
        .filter(|(i, _)| view.rows[*i].delete)
        .filter_map(|&(i, row)| {
            let columns = view.columns.get(view.rows[i].set)?;
            let last = *cells(columns, row).last()?;
            let side = DELETE_BUTTON.min(row.size.h);
            let x = last.loc.x + last.size.w - side;
            let y = row.loc.y + (row.size.h - side) / 2;
            Some((i, Rectangle::new((x, y).into(), (side, side).into())))
        })
        .collect();
    let (mut buttons, mut controls) = (Vec::new(), Vec::new());
    for &(i, rect) in &rows {
        let row: &StatsRow = &view.rows[i];
        let Some(columns) = view.columns.get(row.set) else {
            continue;
        };
        let spots = row_spots(columns, row, rect);
        buttons.extend((spots.buttons.into_iter().enumerate()).map(|(k, r)| ((i, k), r)));
        // Its field is over it.
        if view.edit.as_ref().is_none_or(|e| e.row != i) {
            controls.extend(spots.controls.into_iter().map(|(k, r)| ((i, k), r)));
        }
    }
    let edit = view.edit.as_ref().and_then(|edit| {
        let (_, rect) = *rows.iter().find(|(i, _)| *i == edit.row)?;
        let row = &view.rows[edit.row];
        let columns = view.columns.get(row.set)?;
        let mut rect = *row_spots(columns, row, rect).cells.get(edit.cell)?;
        rect.loc.y += 1;
        rect.size.h -= 2;
        Some(rect)
    });
    let hint_row = Rectangle::new(
        (x + HELP_PADDING, footer.loc.y).into(),
        ((w - 2 * HELP_PADDING).max(0), footer_px()).into(),
    );
    let hints = hint_spots(&hint_strs(&view.hints), hint_row);
    let inert = (rows.iter())
        .filter(|(i, _)| view.rows.get(*i).is_some_and(|r| r.inert))
        .map(|(i, _)| *i)
        .collect();
    StatsLayout {
        panel,
        title,
        scope,
        back,
        tabs,
        rail_first,
        query,
        header,
        list,
        rows,
        inert,
        deletes,
        buttons,
        controls,
        edit,
        footer,
        hints,
    }
}

/// How many rows the list shows on an output of `size`, with the columns'
/// titles over it.
pub fn stats_page(size: Size<i32, Logical>) -> usize {
    let view = StatsView {
        header: true,
        ..StatsView::default()
    };
    let list = stats_layout(&view, size).list;
    ((list.size.h - 2 * PAD) / stats_row()).max(1) as usize
}

/// What of the panel is at `pos`, if it is on it.
pub fn stats_hit(
    view: &StatsView,
    layout: &StatsLayout,
    pos: Point<f64, Logical>,
) -> Option<StatsHit> {
    if !layout.panel.to_f64().contains(pos) {
        return None;
    }
    let on = |r: &Rect| r.to_f64().contains(pos);
    if layout.back.as_ref().is_some_and(on) {
        return Some(StatsHit::Back);
    }
    if let Some((_, [own, all])) = &layout.scope {
        if on(own) {
            return Some(StatsHit::Scope(false));
        }
        if on(all) {
            return Some(StatsHit::Scope(true));
        }
    }
    if let Some(i) = layout.tabs.1.iter().position(on) {
        return Some(StatsHit::Tab(i + layout.rail_first.unwrap_or(0)));
    }
    if on(&layout.query) {
        return Some(StatsHit::Query);
    }
    if layout.edit.as_ref().is_some_and(on) {
        return Some(StatsHit::Edit);
    }
    if let Some((i, _)) = layout.deletes.iter().find(|(_, r)| on(r)) {
        return Some(StatsHit::Delete(*i));
    }
    if let Some(((i, k), _)) = layout.buttons.iter().find(|(_, r)| on(r)) {
        return Some(StatsHit::Button(*i, *k));
    }
    if let Some(((i, k), _)) = layout.controls.iter().find(|(_, r)| on(r)) {
        return Some(StatsHit::Control(*i, *k));
    }
    if let Some((i, _)) = layout.rows.iter().find(|(_, r)| on(r)) {
        let inert = layout.inert.contains(i);
        // On the panel, but taking no press.
        return Some(if inert {
            StatsHit::Panel
        } else {
            StatsHit::Row(*i)
        });
    }
    let hints = hint_strs(&view.hints);
    if let Some(i) = hint_at(&hints, &layout.hints, pos) {
        return Some(StatsHit::Hint(i));
    }
    Some(StatsHit::Panel)
}

impl Painter {
    /// `text` in `rect` (buffer coordinates) at `size`, its end at the
    /// rect's right edge when `right`, cut with "…" where it runs past.
    #[allow(clippy::too_many_arguments)]
    fn stats_cell(
        &self,
        c: &mut Canvas,
        text: &str,
        rect: Rect,
        right: bool,
        (size, bold): (f32, bool),
        scale: f64,
        color: Rgb,
    ) {
        let (left, end) = phys(rect, scale);
        let w = match bold {
            true => self.bold_width(text, size, scale),
            false => self.text_width(text, size, scale),
        };
        let x = if right { (end - w).max(left) } else { left };
        let cell_band = band(rect, scale);
        match bold {
            true => self.bold_text(c, text, size, x, end, cell_band, scale, color),
            false => self.text(c, text, size, x, end, cell_band, scale, color),
        };
    }

    /// The stats panel for an output of `size`, inside a margin of
    /// `SHADOW` holding its drop shadow.
    #[cfg(test)]
    pub(in crate::chrome) fn stats_panel(
        &self,
        view: &StatsView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        self.stats_panel_in(view, &stats_layout(view, size), scale, p)
    }

    /// The stats panel showing `view`, laid out as `layout`.
    pub(in crate::chrome) fn stats_panel_in(
        &self,
        view: &StatsView,
        layout: &StatsLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let by = Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y));
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);

        // The title, up to the scope or Back.
        let title = shift(layout.title);
        let (left, right) = phys(title, scale);
        let title_end = match (&layout.scope, layout.back) {
            (Some((track, _)), _) => phys(shift(*track), scale).0,
            (None, Some(back)) => phys(shift(back), scale).0,
            (None, None) => right,
        } - (HELP_PADDING as f64 * scale) as f32;
        self.bold_text(
            &mut c,
            &view.title,
            label_font_size(),
            left,
            title_end,
            band(title, scale),
            scale,
            p.text,
        );
        if let (Some((track, [own, all])), Some((name, everything))) = (&layout.scope, &view.scope)
        {
            if view.focus == StatsFocus::Scope {
                focus_ring(
                    &mut c,
                    shift(*track),
                    BUTTON_RADIUS,
                    p.elevated,
                    scale,
                    p.accent,
                );
            }
            let segments = [
                (name.as_deref().unwrap_or("This project"), shift(*own)),
                ("All projects", shift(*all)),
            ];
            let hover = match view.hover {
                Some(StatsHit::Scope(all)) => Some(all as usize),
                _ => None,
            };
            // Without a project, only all of them can be shown.
            let off: &[usize] = if name.is_none() { &[0] } else { &[] };
            let on = *everything as usize;
            self.segmented_off(&mut c, shift(*track), &segments, (on, hover, off), scale, p);
        }
        if let Some(back) = layout.back {
            let hovered = view.hover == Some(StatsHit::Back);
            let style = ButtonStyle::Plain;
            self.button(
                &mut c,
                "Back",
                shift(back),
                (hovered, false),
                style,
                scale,
                p,
            );
        }

        // The tabs or the rail, and the search beside them.
        let (track, tabs) = &layout.tabs;
        let railed = layout.rail_first.is_some();
        if view.focus == StatsFocus::Tabs && !railed {
            focus_ring(
                &mut c,
                shift(*track),
                BUTTON_RADIUS,
                p.elevated,
                scale,
                p.accent,
            );
        }
        let segments: Vec<(&str, Rect)> = (view.tabs.iter())
            .zip(tabs)
            .map(|(label, rect)| (label.as_str(), shift(*rect)))
            .collect();
        let hover = match view.hover {
            Some(StatsHit::Tab(i)) => Some(i),
            _ => None,
        };
        match layout.rail_first {
            Some(first) => {
                self.stats_rail(&mut c, view, (first, shift(*track)), by, tabs, scale, p)
            }
            None => self.segmented(&mut c, shift(*track), &segments, view.tab, hover, scale, p),
        }
        self.query_field(
            &mut c,
            &view.query,
            &view.placeholder,
            shift(layout.query),
            view.searching,
            scale,
            p,
        );

        // The columns' titles.
        if let (Some(header), Some(columns)) = (layout.header, view.columns.first()) {
            let row = Rectangle::new(
                (header.loc.x + PAD, header.loc.y).into(),
                ((header.size.w - 2 * PAD - GUTTER).max(1), header.size.h).into(),
            );
            for (column, rect) in columns.iter().zip(cells(columns, row)) {
                let font = (small_font_size(), false);
                self.stats_cell(
                    &mut c,
                    &column.title,
                    shift(rect),
                    column.right,
                    font,
                    scale,
                    p.muted,
                );
            }
        }

        // The list: the keys, a note in place of rows, or the rows.
        let list = shift(layout.list);
        if !view.keys.is_empty() {
            self.stats_keys(&mut c, view, list, scale, p);
        } else if let Some((note, error)) = &view.note {
            let color = if *error { p.error } else { p.muted };
            let rect = Rectangle::new(
                (list.loc.x + HELP_PADDING, list.loc.y + PAD).into(),
                ((list.size.w - 2 * HELP_PADDING).max(1), 3 * stats_row()).into(),
            );
            if self.text_width(note, font_size(), scale)
                <= phys(rect, scale).1 - phys(rect, scale).0
            {
                self.centered(&mut c, note, font_size(), rect, scale, color);
            } else {
                self.stats_cell(
                    &mut c,
                    note,
                    rect,
                    false,
                    (font_size(), false),
                    scale,
                    color,
                );
            }
        } else {
            self.stats_rows(&mut c, view, layout, by, scale, p);
        }

        let hints = hint_strs(&view.hints);
        let spots: Vec<(usize, Rect)> = layout.hints.iter().map(|(i, r)| (*i, shift(*r))).collect();
        let hover = match view.hover {
            Some(StatsHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(&mut c, &hints, &spots, hover, scale, p);
        c.into_buffer(false)
    }

    /// The pages of the rail in `track`, from `first` on, in `pages`: the one
    /// shown lit, and ringed while the keys go there.
    #[allow(clippy::too_many_arguments)]
    fn stats_rail(
        &self,
        c: &mut Canvas,
        view: &StatsView,
        (first, track): (usize, Rect),
        by: Point<i32, Logical>,
        pages: &[Rect],
        scale: f64,
        p: &Palette,
    ) {
        for (k, (page, rect)) in view.rail[first..].iter().zip(pages).enumerate() {
            let rect = Rectangle::new(rect.loc + by, rect.size);
            let i = first + k;
            let on = i == view.tab;
            if on && view.focus == StatsFocus::Tabs {
                let radius = ROW_HIGHLIGHT_RADIUS;
                focus_ring(c, rect, radius, p.elevated, scale, p.accent);
            }
            let hover = if view.hover == Some(StatsHit::Tab(i)) {
                1.0
            } else {
                0.0
            };
            self.row_highlight(c, rect, (on, hover), scale, p);
            let inset = PAD + if page.under { RAIL_UNDER } else { 0 };
            let mut inner = rect;
            inner.loc.x += inset;
            inner.size.w = (rect.size.w - inset - PAD).max(1);
            let font = (small_font_size(), false);
            if !page.tag.is_empty() {
                self.stats_cell(c, page.tag, inner, true, font, scale, p.muted);
                let tag = width(page.tag, small_font_size()) + COL_GAP;
                inner.size.w = (inner.size.w - tag).max(1);
            }
            let color = if page.under && !on { p.muted } else { p.text };
            self.stats_cell(c, &page.label, inner, false, font, scale, color);
        }
        let bar = ListBar {
            down: (first as i32 * rail_row()) as f64,
            total: (view.rail.len() as i32 * rail_row()) as f64,
        };
        let right = track.loc.x + track.size.w - GUTTER;
        let shown = (pages.len() as i32 * rail_row()) as f64;
        if let Some(thumb) = Thumb::of(gutter_track(right, track), shown, bar) {
            self.thumb_in(c, &thumb, scale, p);
        }
        let (x, y, _, h) = rect_px(track, scale);
        let edge = x + (track.size.w as f64 * scale) as f32;
        c.rounded(edge, y, (scale as f32).round().max(1.0), h, 0.0, p.border);
    }

    /// The rows shown, the selected one lit, the one under the pointer
    /// lighter; a heading's titles muted. The scrollbar beside them while
    /// they don't all show. `by` moves the layout onto the buffer.
    fn stats_rows(
        &self,
        c: &mut Canvas,
        view: &StatsView,
        layout: &StatsLayout,
        by: Point<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) {
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);
        for &(i, rect) in &layout.rows {
            let row = &view.rows[i];
            let rect = shift(rect);
            let on_delete = view.hover == Some(StatsHit::Delete(i));
            let on_part = |h: StatsHit| matches!(h, StatsHit::Button(r, _) | StatsHit::Control(r, _) if r == i);
            let over = view.hover == Some(StatsHit::Row(i)) || view.hover.is_some_and(on_part);
            let hovered = (over || on_delete) && !row.heading && !row.inert;
            let selected = view.selected == Some(i);
            self.row_highlight(
                c,
                rect,
                (selected, if hovered { 1.0 } else { 0.0 }),
                scale,
                p,
            );
            let Some(columns) = view.columns.get(row.set) else {
                continue;
            };
            let spots = row_spots(columns, row, rect);
            let cells = row.cells.iter().zip(columns).zip(spots.cells);
            for (k, ((cell, column), mut spot)) in cells.enumerate() {
                // Its field goes there.
                let edited = (view.edit.as_ref()).is_some_and(|e| (e.row, e.cell) == (i, k));
                if edited {
                    continue;
                }
                let control = row.controls.iter().find(|(cell, _)| *cell == k);
                let boxed = spots.controls.iter().find(|(cell, _)| *cell == k);
                match (control.map(|(_, control)| control), boxed) {
                    (Some(StatsControl::Choice(labels, on)), _) => {
                        let segments: Vec<(&str, Rect)> = (labels.iter().zip(&spots.controls))
                            .map(|(label, (_, rect))| (*label, *rect))
                            .collect();
                        let Some(first) = segments.first().map(|(_, rect)| *rect) else {
                            continue;
                        };
                        let w = segments.iter().map(|(_, rect)| rect.size.w).sum::<i32>();
                        let track = Rectangle::new(first.loc, (w, first.size.h).into());
                        let hover = match view.hover {
                            Some(StatsHit::Control(r, k)) if r == i => Some(k),
                            _ => None,
                        };
                        self.segmented(c, track, &segments, *on, hover, scale, p);
                        // Its text goes after it.
                        spot.loc.x += w + COL_GAP;
                        spot.size.w = (spot.size.w - w - COL_GAP).max(1);
                    }
                    (Some(control), Some((_, rect))) => {
                        self.field_box(c, *rect, scale, p);
                        let mut end = rect.loc.x + rect.size.w;
                        if *control == StatsControl::Menu {
                            let side = rect.size.h;
                            end -= side;
                            let icon =
                                Rectangle::new((end, rect.loc.y).into(), (side, side).into());
                            icon_sdf(c, icon, scale, p.muted, |x, y| {
                                chevron_down(x, y, scale as f32)
                            });
                        }
                        spot.loc.x = rect.loc.x + ROW_ACTION_PAD;
                        spot.size.w = (end - spot.loc.x - ROW_ACTION_PAD / 2).max(1);
                    }
                    _ => {}
                }
                let (font, color) = match (row.heading || row.group, k) {
                    (true, 0) => ((small_font_size(), true), p.text),
                    (true, _) => ((small_font_size(), false), p.muted),
                    (false, k) if row.quiet.contains(&k) => ((small_font_size(), false), p.muted),
                    (false, _) => ((small_font_size(), false), p.text),
                };
                if let Some(stop) = row.stop.filter(|_| k == 0) {
                    stop_mark(c, rect, spot, stop, scale, p);
                    spot.loc.x += STOP_ROOM;
                    spot.size.w = (spot.size.w - STOP_ROOM).max(1);
                }
                if let Some((_, icon)) = row.icon.filter(|(cell, _)| *cell == k) {
                    let at = Rectangle::new(spot.loc, (CELL_ICON, spot.size.h).into());
                    agent_icon(c, at, CELL_ICON, icon, color, scale);
                    let room = CELL_ICON + ROW_ACTION_PAD / 2;
                    spot.loc.x += room;
                    spot.size.w = (spot.size.w - room).max(1);
                }
                self.stats_cell(c, cell, spot, column.right, font, scale, color);
            }
            if let Some(spot) = spots.mark {
                let color = if row.mark.1 { p.error } else { p.muted };
                self.centered(c, &row.mark.0, small_font_size(), spot, scale, color);
            }
            for (k, (label, spot)) in row.buttons.iter().zip(spots.buttons).enumerate() {
                let on = view.hover == Some(StatsHit::Button(i, k));
                if on {
                    self.button(c, "", spot, (true, false), ButtonStyle::Plain, scale, p);
                }
                let color = if on { p.text } else { p.muted };
                self.centered(c, label, small_font_size(), spot, scale, color);
            }
        }
        if let (Some(edit), Some(rect)) = (&view.edit, layout.edit) {
            let rect = shift(rect);
            self.field(c, &edit.line, &edit.placeholder, rect, true, scale, p);
        }
        // Each trash button shows on its row, not only the one pointed at.
        let s = scale as f32;
        for &(i, rect) in &layout.deletes {
            let rect = shift(rect);
            let on = view.hover == Some(StatsHit::Delete(i));
            if on {
                self.button(c, "", rect, (true, false), ButtonStyle::Plain, scale, p);
            }
            let color = if on { p.error } else { p.muted };
            icon_sdf(c, rect, scale, color, |x, y| trash(x, y, s));
        }
        if let Some(thumb) = list_thumb(view, shift(layout.list), layout.rows.len()) {
            self.thumb_in(c, &thumb, scale, p);
        }
    }

    /// The keys listed in place of the rows: a heading, then each key's
    /// keycaps and what it does, down two columns when one isn't enough.
    fn stats_keys(&self, c: &mut Canvas, view: &StatsView, list: Rect, scale: f64, p: &Palette) {
        let s = scale as f32;
        let inset = HELP_PADDING - PAD;
        let heading = Rectangle::new(
            (list.loc.x + inset, list.loc.y + PAD).into(),
            ((list.size.w - 2 * inset).max(1), keys_heading()).into(),
        );
        let (left, right) = phys(heading, scale);
        let text = view.keys_title.as_str();
        self.text(
            c,
            text,
            font_size(),
            left,
            right,
            band(heading, scale),
            scale,
            p.text,
        );
        let top = heading.loc.y + keys_heading();
        let per_column = ((list.loc.y + list.size.h - PAD - top) / keys_row()).max(1) as usize;
        let columns = view.keys.len().div_ceil(per_column).max(1);
        let w = heading.size.w / columns as i32;
        let (caps, gap) = (
            KEYS_CAPS as f32 * s / columns as f32,
            HINT_KEY_GAP as f32 * s,
        );
        for (i, (keys, what)) in view.keys.iter().enumerate() {
            let (column, row) = (i / per_column, i % per_column);
            let rect = Rectangle::new(
                (
                    heading.loc.x + column as i32 * w,
                    top + row as i32 * keys_row(),
                )
                    .into(),
                (w, keys_row()).into(),
            );
            let (left, right) = phys(rect, scale);
            let row_band = band(rect, scale);
            let end = self.keycaps(c, keys, left, row_band, scale, p);
            let x = (left + caps).max(end + gap);
            self.text(
                c,
                what,
                small_font_size(),
                x,
                right - gap,
                row_band,
                scale,
                p.text,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(rows: usize) -> StatsView {
        let col = |w| StatsColumn {
            title: "x".into(),
            width: w,
            right: false,
        };
        StatsView {
            tabs: STATS_TABS.map(String::from).to_vec(),
            scope: Some((Some("gerdr".into()), false)),
            header: true,
            columns: vec![vec![col(0), col(100), col(60)]],
            rows: (0..rows)
                .map(|i| StatsRow {
                    set: 0,
                    cells: vec![i.to_string()],
                    delete: i == 1,
                    ..StatsRow::default()
                })
                .collect(),
            hints: vec![
                ("Ctrl+R".into(), "rebuild".into()),
                ("Esc".into(), "close".into()),
            ],
            ..StatsView::default()
        }
    }

    fn mid(r: Rect) -> Point<f64, Logical> {
        Point::from((
            r.loc.x as f64 + r.size.w as f64 / 2.0,
            r.loc.y as f64 + r.size.h as f64 / 2.0,
        ))
    }

    #[test]
    fn it_fits_a_small_output_and_keeps_its_rows_inside() {
        for size in [(870, 600), (1920, 1080), (700, 420)] {
            let size = Size::from(size);
            let layout = stats_layout(&view(200), size);
            assert!(super::super::super::inside(
                Rectangle::from_size(size),
                layout.panel
            ));
            assert!(layout.panel.size.w <= STATS_MAX_WIDTH);
            assert!(!layout.rows.is_empty());
            let last = layout.rows.last().unwrap().1;
            // Enter never acts on a row out of sight: those shown are inside.
            assert!(last.loc.y + last.size.h <= layout.list.loc.y + layout.list.size.h);
            assert_eq!(layout.rows.len(), stats_page(size));
        }
    }

    #[test]
    fn each_part_is_hit_where_it_is() {
        let v = view(3);
        let layout = stats_layout(&v, (1200, 800).into());
        let (_, [own, all]) = layout.scope.unwrap();
        assert_eq!(
            stats_hit(&v, &layout, mid(own)),
            Some(StatsHit::Scope(false))
        );
        assert_eq!(
            stats_hit(&v, &layout, mid(all)),
            Some(StatsHit::Scope(true))
        );
        assert_eq!(
            stats_hit(&v, &layout, mid(layout.tabs.1[2])),
            Some(StatsHit::Tab(2))
        );
        assert_eq!(
            stats_hit(&v, &layout, mid(layout.query)),
            Some(StatsHit::Query)
        );
        assert_eq!(
            stats_hit(&v, &layout, mid(layout.rows[1].1)),
            Some(StatsHit::Row(1))
        );
        let (i, hint) = layout.hints[0];
        assert_eq!(stats_hit(&v, &layout, mid(hint)), Some(StatsHit::Hint(i)));
        assert_eq!(
            stats_hit(&v, &layout, mid(layout.title)),
            Some(StatsHit::Panel)
        );
        assert_eq!(stats_hit(&v, &layout, Point::from((1.0, 1.0))), None);
    }

    #[test]
    fn a_note_or_the_keys_take_the_rows_place() {
        let mut v = view(3);
        v.note = Some(("Reading…".into(), false));
        assert!(stats_layout(&v, (1200, 800).into()).rows.is_empty());
        v.note = None;
        v.keys = vec![("F1".into(), "List these keys".into())];
        assert!(stats_layout(&v, (1200, 800).into()).rows.is_empty());
    }

    #[test]
    fn the_columns_fill_the_row_the_wide_one_taking_the_rest() {
        let v = view(1);
        let row = Rectangle::new((0, 0).into(), (500, 28).into());
        let rects = cells(&v.columns[0], row);
        assert_eq!(rects[1].size.w, 100);
        assert_eq!(rects[2].size.w, 60);
        let end = rects[2].loc.x + rects[2].size.w;
        assert_eq!(end, row.size.w - PAD);
        assert_eq!(rects[0].loc.x, PAD);
    }

    #[test]
    fn the_field_shows_only_while_searching() {
        let mut v = view(1);
        assert!(stats_field(&v, &stats_layout(&v, (1200, 800).into()), 1.0).is_none());
        v.searching = true;
        let spot = stats_field(&v, &stats_layout(&v, (1200, 800).into()), 1.0).unwrap();
        assert_eq!(spot.area, stats_layout(&v, (1200, 800).into()).query);
    }
}
