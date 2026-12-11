//! The home setup form (see `crate::projects::home_setup::form`): a title,
//! rows that scroll (fields, ticks, repositories, steps, lines of text),
//! the key hints and the page's buttons.

use super::wrap_field::wrap_field_height_upto;
use super::{
    ButtonStyle, CHECKBOX_GAP, CHECKBOX_SIZE, Canvas, Check, DIALOG_WIDTH, FieldSpot, HELP_MARGIN,
    ListBar, POPUP_RADIUS, Painter, Palette, QUIT_LINE_GAP, QUIT_PADDING, Rect, Rgb, SHADOW, Thumb,
    band, check, checkbox_row, chevron_side, confirm_body_rows, cross, dialog_buttons, field_text,
    font_size, hint_strs, hints_height, icon_sdf, label_font_size, phys, quit_body, quit_button,
    quit_title, status_mark, trash,
};
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::panes::herdr::AgentStatus;
use crate::ui::text_field::Line;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// How wide the labels left of the fields are.
const LABEL_W: i32 = 130;
/// The gap under each row.
const ROW_GAP: i32 = 6;
/// The room either side of what a lit row holds.
const ROW_INSET: i32 = 6;
/// The most rows a file's text shows before it scrolls.
const FILE_ROWS: usize = 8;
/// The side of a row's small buttons.
const SMALL_BUTTON: i32 = 24;
/// How wide the scrollbar is.
const BAR: i32 = 4;

/// How a line of text reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupTone {
    Heading,
    Muted,
    Error,
}

/// How far a step is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupMark {
    Done,
    Now,
    Failed,
    Waiting,
}

/// A row of the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupRow {
    /// A line of text, wrapped to the form already.
    Text(String, SetupTone),
    Field {
        label: &'static str,
        line: Line,
        placeholder: String,
    },
    /// A file's text.
    File {
        line: Line,
    },
    /// Something to tick (`None`: it has no box), and what is said of it.
    /// `off`: it can't be changed. `remove`: it has a button taking it out.
    Item {
        tick: Option<bool>,
        label: String,
        detail: String,
        off: bool,
        remove: bool,
    },
    /// One of several, changed by its arrows.
    Choice {
        label: &'static str,
        value: String,
    },
    Step {
        label: String,
        mark: SetupMark,
    },
}

/// What the form shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeSetupView {
    pub title: String,
    pub rows: Vec<SetupRow>,
    /// The row with the keyboard.
    pub focus: Option<usize>,
    /// The first row shown, unless the focused one wouldn't be (`follow`).
    pub first: usize,
    pub follow: bool,
    /// What is wrong with it, a wrapped line each.
    pub error: Vec<String>,
    pub keys: Vec<(String, String)>,
    pub buttons: Vec<(&'static str, ButtonStyle)>,
    pub hover: Option<HomeSetupHit>,
}

/// What the pointer is over in the form, rows as in `HomeSetupView::rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeSetupHit {
    Field(usize),
    Item(usize),
    Remove(usize),
    /// A choice's arrow: back, or on.
    Choice(usize, bool),
    Button(usize),
}

/// Where the form's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeSetupLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The rows shown, by index.
    pub rows: Vec<(usize, Rect)>,
    /// The first row shown.
    pub first: usize,
    pub error: Option<Rect>,
    pub keys: Rect,
    pub buttons: Vec<Rect>,
    pub thumb: Option<Thumb>,
    hits: Vec<(HomeSetupHit, Rect)>,
}

/// `text` as lines that fit the form on an output of `size`.
pub fn home_setup_lines(text: &str, size: Size<i32, Logical>) -> Vec<String> {
    confirm_body_rows(text, size)
}

/// How high `row` is in rows `w` wide, without its gap.
fn row_height(row: &SetupRow, w: i32) -> i32 {
    match row {
        SetupRow::Text(_, SetupTone::Heading) => quit_body() + ROW_GAP,
        SetupRow::Text(..) => quit_body() - ROW_GAP,
        SetupRow::Field { .. } | SetupRow::Choice { .. } => quit_button(),
        SetupRow::File { line } => wrap_field_height_upto(line, w, FILE_ROWS),
        SetupRow::Item { .. } | SetupRow::Step { .. } => checkbox_row(),
    }
}

/// The field of a row in `rect`, right of its label.
fn beside_label(rect: Rect) -> Rect {
    Rectangle::new(
        (rect.loc.x + LABEL_W, rect.loc.y).into(),
        ((rect.size.w - LABEL_W).max(0), rect.size.h).into(),
    )
}

/// A small square button at the right end of `rect`, `i` from its end.
fn small_button(rect: Rect, i: i32) -> Rect {
    let side = SMALL_BUTTON.min(rect.size.h);
    Rectangle::new(
        (
            rect.loc.x + rect.size.w - (i + 1) * side,
            rect.loc.y + (rect.size.h - side) / 2,
        )
            .into(),
        (side, side).into(),
    )
}

/// Where the parts of `view` go, centred on an output of `size`.
pub fn home_setup_layout(view: &HomeSetupView, size: Size<i32, Logical>) -> HomeSetupLayout {
    let width = DIALOG_WIDTH.min(size.w);
    let inner = width - 2 * QUIT_PADDING;
    let error_h = match view.error.len() as i32 {
        0 => 0,
        lines => lines * quit_body() + QUIT_LINE_GAP,
    };
    let around = 2 * QUIT_PADDING
        + quit_title()
        + 2 * QUIT_LINE_GAP
        + error_h
        + hints_height()
        + QUIT_LINE_GAP
        + quit_button();
    let room = (size.h - 2 * HELP_MARGIN - around).max(1);
    let heights: Vec<i32> = (view.rows.iter())
        .map(|row| row_height(row, inner) + ROW_GAP)
        .collect();
    let total: i32 = heights.iter().sum();
    let list_h = total.min(room);
    let height = around + list_h;
    let panel = Rectangle::new(
        (
            ((size.w - width) / 2).max(0),
            ((size.h - height) / 2).max(0),
        )
            .into(),
        (width, height).into(),
    );
    let (x, mut y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let mut next = |h: i32, gap: i32| {
        let rect = Rectangle::new((x, y).into(), (inner, h).into());
        y += h + gap;
        rect
    };
    let title = next(quit_title(), QUIT_LINE_GAP);
    let list = next(list_h, QUIT_LINE_GAP);
    let error = (error_h > 0).then(|| next(error_h - QUIT_LINE_GAP, QUIT_LINE_GAP));
    let keys = next(hints_height(), QUIT_LINE_GAP);

    let high = |rows: std::ops::Range<usize>| heights[rows].iter().sum::<i32>();
    let end = heights.len();
    // No further than the last row filling the list.
    let last = (0..end).find(|f| high(*f..end) <= list_h).unwrap_or(0);
    let mut first = view.first.min(last);
    if let Some(focus) = view.focus.filter(|f| view.follow && *f < end) {
        // The text over it (its heading) comes along.
        let over = (focus.checked_sub(1))
            .filter(|i| matches!(view.rows[*i], SetupRow::Text(..)))
            .unwrap_or(focus);
        first = first.min(over);
        while first < focus && high(first..focus + 1) > list_h {
            first += 1;
        }
    }
    let bottom = list.loc.y + list.size.h;
    let mut rows = Vec::new();
    let mut at = list.loc.y;
    for (i, h) in heights.iter().enumerate().skip(first) {
        // One too high for the list alone is cut off at its end.
        let h = match i == first {
            true => (*h).min(list_h),
            false => *h,
        };
        if at + h > bottom {
            break;
        }
        let rect = Rectangle::new((x, at).into(), (inner, (h - ROW_GAP).max(1)).into());
        rows.push((i, rect));
        at += h;
    }
    let track = Rectangle::new(
        (panel.loc.x + width - (QUIT_PADDING + BAR) / 2, list.loc.y).into(),
        (BAR, list.size.h).into(),
    );
    let bar = ListBar {
        down: high(0..first) as f64,
        total: total as f64,
    };
    let labels: Vec<&str> = view.buttons.iter().map(|(label, _)| *label).collect();
    let buttons = dialog_buttons(panel, &labels);

    // The small buttons before the rows they are on.
    let mut hits = Vec::new();
    for &(i, rect) in &rows {
        match &view.rows[i] {
            SetupRow::Text(..) | SetupRow::Step { .. } => {}
            SetupRow::Field { .. } | SetupRow::File { .. } => {
                hits.push((HomeSetupHit::Field(i), rect))
            }
            SetupRow::Choice { .. } => {
                hits.push((HomeSetupHit::Choice(i, true), small_button(rect, 0)));
                hits.push((HomeSetupHit::Choice(i, false), small_button(rect, 1)));
            }
            SetupRow::Item { off, remove, .. } => {
                if *remove {
                    hits.push((HomeSetupHit::Remove(i), small_button(rect, 0)));
                }
                if !off {
                    hits.push((HomeSetupHit::Item(i), rect));
                }
            }
        }
    }
    hits.extend((buttons.iter().enumerate()).map(|(i, rect)| (HomeSetupHit::Button(i), *rect)));
    HomeSetupLayout {
        panel,
        title,
        rows,
        first,
        error,
        keys,
        buttons,
        thumb: Thumb::of(track, list_h as f64, bar),
        hits,
    }
}

impl HomeSetupLayout {
    /// What `pos` is over.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<HomeSetupHit> {
        (self.hits.iter())
            .find(|(_, rect)| rect.to_f64().contains(pos))
            .map(|(hit, _)| *hit)
    }

    /// What the pointer can press.
    pub fn controls(&self) -> Vec<Rect> {
        (self.hits.iter())
            .filter(|(hit, _)| !matches!(hit, HomeSetupHit::Field(_)))
            .map(|(_, rect)| *rect)
            .collect()
    }
}

/// How far apart the form's rows are, for the wheel.
pub fn home_setup_row_pitch() -> f64 {
    (checkbox_row() + ROW_GAP) as f64
}

/// The form's field with the keyboard, laid out as `layout`, while it
/// shows.
pub fn home_setup_field(
    view: &HomeSetupView,
    layout: &HomeSetupLayout,
    scale: f64,
) -> Option<FieldSpot> {
    let focus = view.focus?;
    let (_, rect) = *layout.rows.iter().find(|(i, _)| *i == focus)?;
    let (area, line) = match view.rows.get(focus)? {
        SetupRow::Field { line, .. } => (beside_label(rect), line),
        SetupRow::File { line } => (rect, line),
        _ => return None,
    };
    Some(FieldSpot {
        area,
        text: field_text(area, scale),
        size: font_size(),
        line: line.clone(),
    })
}

impl Painter {
    /// The form, inside a margin of `SHADOW` holding its drop shadow, laid
    /// out as `layout`.
    pub(super) fn home_setup_in(
        &self,
        view: &HomeSetupView,
        layout: &HomeSetupLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let by = Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y));
        let shift = |r: Rect| Rectangle::new(r.loc + by, r.size);
        let line = |c: &mut Canvas, text: &str, rect: Rect, size: f32, color: Rgb| {
            let (x, end) = phys(rect, scale);
            self.text(c, text, size, x, end, band(rect, scale), scale, color)
        };
        let title = shift(layout.title);
        line(&mut c, &view.title, title, label_font_size(), p.text);
        for &(i, rect) in &layout.rows {
            self.setup_row(&mut c, view, i, shift(rect), scale, p);
        }
        if let Some(thumb) = layout.thumb {
            let thumb = Thumb {
                track: shift(thumb.track),
                top: thumb.top + by.y as f64,
                ..thumb
            };
            self.thumb_in(&mut c, &thumb, scale, p);
        }
        if let Some(rect) = layout.error {
            for (i, text) in view.error.iter().enumerate() {
                let at = (rect.loc.x, rect.loc.y + i as i32 * quit_body());
                let at = Rectangle::new(at.into(), (rect.size.w, quit_body()).into());
                line(&mut c, text, shift(at), font_size(), p.error);
            }
        }
        let keys = hint_strs(&view.keys);
        let row = shift(layout.keys);
        let end = row.loc.x + row.size.w;
        self.dialog_keys(&mut c, &keys, None, row, end, scale, p);
        for (i, (rect, (label, style))) in layout.buttons.iter().zip(&view.buttons).enumerate() {
            let hovered = view.hover == Some(HomeSetupHit::Button(i));
            let rect = shift(*rect);
            self.button(&mut c, label, rect, (hovered, false), *style, scale, p);
        }
        c.into_buffer(false)
    }

    /// Row `i` of the form in `rect`.
    fn setup_row(
        &self,
        c: &mut Canvas,
        view: &HomeSetupView,
        i: usize,
        rect: Rect,
        scale: f64,
        p: &Palette,
    ) {
        let focused = view.focus == Some(i);
        let text = |c: &mut Canvas, text: &str, rect: Rect, color: Rgb| {
            let (x, end) = phys(rect, scale);
            self.text(
                c,
                text,
                font_size(),
                x,
                end,
                band(rect, scale),
                scale,
                color,
            )
        };
        // A lit row reaches past its text on both sides.
        let lit = |c: &mut Canvas, hovered: bool| {
            let rect = Rectangle::new(
                (rect.loc.x - ROW_INSET, rect.loc.y).into(),
                (rect.size.w + 2 * ROW_INSET, rect.size.h).into(),
            );
            let hover = if hovered { 1.0 } else { 0.0 };
            self.row_highlight(c, rect, (focused, hover), scale, p);
        };
        let icon = |rect: Rect, w: i32| Rectangle::new(rect.loc, (w, rect.size.h).into());
        let s = scale as f32;
        match &view.rows[i] {
            SetupRow::Text(words, SetupTone::Heading) => {
                let (x, end) = phys(rect, scale);
                let at = band(rect, scale);
                self.bold_text(c, words, font_size(), x, end, at, scale, p.text);
            }
            SetupRow::Text(words, SetupTone::Error) => {
                text(c, words, rect, p.error);
            }
            SetupRow::Text(words, SetupTone::Muted) => {
                text(c, words, rect, p.muted);
            }
            SetupRow::Field {
                label,
                line,
                placeholder,
            } => {
                text(c, label, icon(rect, LABEL_W - ROW_INSET), p.muted);
                self.field(c, line, placeholder, beside_label(rect), focused, scale, p);
            }
            SetupRow::File { line } => self.wrap_field(c, line, "", rect, focused, scale, p),
            SetupRow::Choice { label, value } => {
                lit(c, false);
                text(c, label, icon(rect, LABEL_W - ROW_INSET), p.muted);
                text(c, value, beside_label(rect), p.text);
                for (n, on) in [(1, false), (0, true)] {
                    let at = small_button(rect, n);
                    let hovered = view.hover == Some(HomeSetupHit::Choice(i, on));
                    let color = if hovered { p.text } else { p.muted };
                    icon_sdf(c, at, scale, color, |x, y| chevron_side(!on, x, y, s));
                }
            }
            SetupRow::Item {
                tick,
                label,
                detail,
                off,
                remove,
            } => {
                let hovered = view.hover == Some(HomeSetupHit::Item(i));
                lit(c, hovered);
                let (mut x, mut end) = phys(rect, scale);
                if let Some(on) = tick {
                    let state = if *on { Check::On } else { Check::Off };
                    // The row lights up, not its box.
                    x = self.checkbox(c, rect, state, false, scale, p)
                        + (CHECKBOX_GAP as f32 * s).round();
                }
                if *remove {
                    let at = small_button(rect, 0);
                    end = phys(at, scale).0;
                    let hovered = view.hover == Some(HomeSetupHit::Remove(i));
                    let color = if hovered { p.error } else { p.muted };
                    icon_sdf(c, at, scale, color, |x, y| trash(x, y, s));
                }
                let at = band(rect, scale);
                let ink = if *off { p.muted } else { p.text };
                let after = self.text(c, label, font_size(), x, end, at, scale, ink);
                let x = after + (2.0 * CHECKBOX_GAP as f32 * s).round();
                self.text(c, detail, font_size(), x, end, at, scale, p.muted);
            }
            SetupRow::Step { label, mark } => {
                let at = icon(rect, CHECKBOX_SIZE);
                match mark {
                    SetupMark::Done => {
                        icon_sdf(c, at, scale, p.success, |x, y| check(x, y, s));
                    }
                    SetupMark::Failed => {
                        icon_sdf(c, at, scale, p.error, |x, y| cross(x, y, s));
                    }
                    SetupMark::Now => icon_sdf(c, at, scale, p.accent, |x, y| {
                        status_mark(AgentStatus::Working, x, y, s)
                    }),
                    SetupMark::Waiting => icon_sdf(c, at, scale, p.muted, |x, y| {
                        status_mark(AgentStatus::Unknown, x, y, s)
                    }),
                }
                let past = CHECKBOX_SIZE + CHECKBOX_GAP;
                let at = Rectangle::new(
                    (rect.loc.x + past, rect.loc.y).into(),
                    (rect.size.w - past, rect.size.h).into(),
                );
                let ink = match mark {
                    SetupMark::Waiting => p.muted,
                    SetupMark::Failed => p.error,
                    _ => p.text,
                };
                text(c, label, at, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(rows: usize, focus: usize) -> HomeSetupView {
        HomeSetupView {
            title: "Set up home repository".into(),
            rows: vec![
                SetupRow::Item {
                    tick: Some(false),
                    label: "docs".into(),
                    detail: String::new(),
                    off: false,
                    remove: false,
                };
                rows
            ],
            focus: Some(focus),
            first: 0,
            follow: true,
            error: vec!["That email doesn't look right.".into()],
            keys: Vec::new(),
            buttons: vec![
                ("Back", ButtonStyle::Plain),
                ("Start", ButtonStyle::Primary),
            ],
            hover: None,
        }
    }

    #[test]
    fn it_fits_a_small_output_with_the_focused_row_in_view() {
        let size = Size::from((860, 400));
        for focus in [0, 20, 39] {
            let layout = home_setup_layout(&view(40, focus), size);
            assert!(layout.panel.loc.y >= 0);
            assert!(layout.panel.loc.y + layout.panel.size.h <= size.h);
            assert!(layout.rows.iter().any(|(i, _)| *i == focus), "{focus}");
            assert!(layout.thumb.is_some());
            let (_, last) = layout.rows.last().unwrap();
            let error = layout.error.unwrap();
            assert!(last.loc.y + last.size.h <= error.loc.y);
            assert!(error.loc.y + error.size.h <= layout.keys.loc.y);
            assert!(layout.keys.loc.y + layout.keys.size.h <= layout.buttons[0].loc.y);
        }
    }

    #[test]
    fn the_wheel_goes_no_further_than_the_last_row() {
        let mut v = view(40, 0);
        (v.first, v.follow) = (99, false);
        let layout = home_setup_layout(&v, (860, 400).into());
        assert_eq!(layout.rows.last().unwrap().0, 39);
        assert!(layout.first > 0);
        // All of them fit: none to scroll.
        let layout = home_setup_layout(&view(3, 0), (860, 800).into());
        assert_eq!((layout.first, layout.thumb), (0, None));
    }
}
