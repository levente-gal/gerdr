//! What a gerdr with a window adds to `finding_dialog`.

use super::super::wrap_field::{
    byte_at, first_shown, row_of, row_step, soft_rows, wheel_rows, wrap_thumb,
};
use super::super::{
    BUTTON_RADIUS, ButtonStyle, CHECKBOX_GAP, Canvas, Check, POPUP_RADIUS, Painter, Palette,
    QUIT_BUTTON_GAP, QUIT_LINE_GAP, Rgb, SHADOW, band, caret, checkbox_row, dialog_buttons,
    label_font_size, phys, quit_body, quit_title, rect_px,
};
use super::*;
use crate::geometry::Rectangle;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Where the dialog's parts go, centred on an output of `size`.
pub fn finding_dialog_layout(
    view: &FindingDialogView,
    size: Size<i32, Logical>,
) -> FindingDialogLayout {
    let field_h = |rows: i32| rows * row_px() + 2 * FIELD_PAD;
    let fields_h: i32 = (view.fields.iter())
        .map(|f| quit_body() + QUIT_LINE_GAP + field_h(f.rows) + QUIT_LINE_GAP)
        .sum();
    let error_h = match view.error {
        Some(_) => quit_body() + QUIT_LINE_GAP,
        None => 0,
    };
    let about_h = quit_body() * super::super::confirm_body_lines(&view.about, size) as i32;
    let shot_h = match view.shot {
        Some(_) => checkbox_row() + QUIT_LINE_GAP,
        None => 0,
    };
    let height = 2 * QUIT_PADDING
        + quit_title()
        + QUIT_LINE_GAP
        + about_h
        + QUIT_LINE_GAP
        + fields_h
        + shot_h
        + error_h
        + super::super::quit_button();
    let width = DIALOG_WIDTH.min(size.w);
    let panel = Rectangle::new(
        (
            ((size.w - width) / 2).max(0),
            ((size.h - height) / 2).max(0),
        )
            .into(),
        (width, height).into(),
    );
    let (x, mut y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let inner = width - 2 * QUIT_PADDING;
    let mut next = |h: i32| {
        let rect = Rectangle::new((x, y).into(), (inner, h).into());
        y += h + QUIT_LINE_GAP;
        rect
    };
    let title = next(quit_title());
    let about = next(about_h);
    let mut labels = Vec::new();
    let mut fields = Vec::new();
    for f in &view.fields {
        labels.push(next(quit_body()));
        fields.push(next(field_h(f.rows)));
    }
    let shot = view.shot.map(|_| next(checkbox_row()));
    let error = view.error.as_ref().map(|_| next(quit_body()));
    let buttons = dialog_buttons(panel, &[view.cancel, view.action]);
    FindingDialogLayout {
        panel,
        title,
        about,
        labels,
        fields,
        error,
        shot,
        buttons: [buttons[0], buttons[1]],
    }
}

/// Where Up (`up`) or Down moves the caret of `line`, in a field on an
/// output of `size`; none on the first or the last line shown.
pub fn finding_field_step(line: &Line, up: bool, size: Size<i32, Logical>) -> Option<usize> {
    row_step(line, &soft_rows(line, text_width(size)), up)
}

/// The byte field `i`'s view starts at as it is drawn (see `Line::scroll`):
/// the field keeps it for the next frame, so this runs before one, by size.
pub fn finding_field_first(
    view: &FindingDialogView,
    i: usize,
    size: Size<i32, Logical>,
) -> Option<usize> {
    let field = view.fields.get(i)?;
    let rows = soft_rows(&field.line, text_width(size));
    Some(rows.get(first_shown(&rows, &field.line, field.rows))?.start)
}

/// The field of the dialog the pointer at `pos` is over, and what the
/// wheel turned `by` rows does to it (see `wheel_rows`): none off its
/// fields, or over one showing all its rows. Laid out as `layout`.
pub fn finding_field_wheel(
    view: &FindingDialogView,
    layout: &FindingDialogLayout,
    pos: Point<f64, Logical>,
    by: isize,
) -> Option<(usize, (usize, usize))> {
    let i = (layout.fields.iter()).position(|rect| rect.to_f64().contains(pos))?;
    let field = view.fields.get(i)?;
    let rows = soft_rows(&field.line, field_text_width(layout.fields[i]));
    Some((i, wheel_rows(&field.line, &rows, field.rows, by)?))
}

/// A press in field `i` held `by` rows past its shown ones (up negative),
/// the pointer at output x `x`: the byte the selection reaches, on the row
/// `by` from the caret's, as far as there are. Laid out as `layout`.
pub fn finding_field_past(
    view: &FindingDialogView,
    i: usize,
    layout: &FindingDialogLayout,
    by: i64,
    x: f64,
) -> Option<usize> {
    let (field, rect) = (view.fields.get(i)?, *layout.fields.get(i)?);
    let rows = soft_rows(&field.line, field_text_width(rect));
    let at = row_of(&rows, field.line.caret) as i64;
    let to = (at + by).clamp(0, rows.len() as i64 - 1) as usize;
    let x = x as f32 - (rect.loc.x as f32 + PADDING);
    Some(byte_at(&field.line, rows.get(to)?, x.max(0.0)))
}

/// The byte a click at `pos` falls on in field `i` of the dialog, laid
/// out as `layout`.
pub fn finding_field_at(
    view: &FindingDialogView,
    i: usize,
    layout: &FindingDialogLayout,
    pos: Point<f64, Logical>,
) -> Option<usize> {
    let (field, rect) = (view.fields.get(i)?, *layout.fields.get(i)?);
    let rows = soft_rows(&field.line, field_text_width(rect));
    let first = first_shown(&rows, &field.line, field.rows);
    // Off its shown rows, the nearest: a press held past them scrolls by
    // `finding_field_past`.
    let down = ((pos.y as i32 - rect.loc.y - FIELD_PAD).max(0) / row_px()) as usize;
    let down = down.min(field.rows.max(1) as usize - 1);
    let row = rows.get(first + down).or(rows.last())?;
    let x = pos.x as f32 - (rect.loc.x as f32 + PADDING);
    Some(byte_at(&field.line, row, x.max(0.0)))
}

impl Painter {
    /// A field's lines in `rect`, as `Painter::field` draws one line: the
    /// placeholder without any text, and when `focused`, the selection
    /// behind the text and the caret.
    #[allow(clippy::too_many_arguments)]
    fn lines_field(
        &self,
        c: &mut Canvas,
        field: &FindingFieldView,
        rect: Rect,
        focused: bool,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        let (x, y, w, h) = rect_px(rect, scale);
        let b = s.round().max(1.0);
        let border = if focused { p.accent } else { p.border };
        c.rounded(x, y, w, h, BUTTON_RADIUS * s, border);
        c.rounded(
            x + b,
            y + b,
            w - 2.0 * b,
            h - 2.0 * b,
            BUTTON_RADIUS * s - b,
            p.element,
        );
        let line = &field.line;
        let rows = soft_rows(line, text_width(size));
        let first = first_shown(&rows, line, field.rows);
        let caret_row = row_of(&rows, line.caret);
        let text_x = x + PADDING * s;
        let end = x + w - PADDING * s;
        let selection = line.selection();
        let shown = rows
            .iter()
            .enumerate()
            .skip(first)
            .take(field.rows as usize);
        for (k, (i, row)) in shown.enumerate() {
            let at = Rectangle::new(
                (rect.loc.x, rect.loc.y + FIELD_PAD + k as i32 * row_px()).into(),
                (rect.size.w, row_px()).into(),
            );
            let row_band = band(at, scale);
            let upto = |byte: usize| self.text_width(&line[row.start..byte], font_size(), scale);
            let (from, to) = (selection.start.max(row.start), selection.end.min(row.end));
            if focused && from < to {
                let (a, z) = (text_x + upto(from), (text_x + upto(to)).min(end));
                c.rounded(
                    a,
                    row_band.0 as f32 + 2.0 * s,
                    z - a,
                    row_band.1 as f32 - 4.0 * s,
                    2.0 * s,
                    p.selected,
                );
            }
            if line.is_empty() {
                let nudge = 2.0 * s;
                let hint = field.placeholder;
                self.text(
                    c,
                    hint,
                    font_size(),
                    text_x + nudge,
                    end,
                    row_band,
                    scale,
                    p.placeholder,
                );
            } else {
                let text = &line[row.clone()];
                self.text(c, text, font_size(), text_x, end, row_band, scale, p.text);
            }
            if focused && i == caret_row {
                caret(c, text_x + upto(line.caret), row_band, scale, p.accent);
            }
        }
        let shown = (field.rows.max(1) as usize).min(rows.len());
        if let Some(thumb) = wrap_thumb(rect, first, shown, rows.len()) {
            self.wrap_bar(c, &thumb, scale, p);
        }
    }

    /// The dialog for an output of `size`, inside a margin of `SHADOW`
    /// holding its drop shadow.
    #[cfg(test)]
    pub(in crate::chrome) fn finding_dialog(
        &self,
        view: &FindingDialogView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = finding_dialog_layout(view, size);
        self.finding_dialog_in(view, size, &layout, scale, p)
    }

    /// The same, laid out as `layout`.
    pub(in crate::chrome) fn finding_dialog_in(
        &self,
        view: &FindingDialogView,
        size: Size<i32, Logical>,
        layout: &FindingDialogLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let shift = |r: Rect| {
            Rectangle::new(
                r.loc + Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y)),
                r.size,
            )
        };
        let line = |c: &mut Canvas, text: &str, rect: Rect, size: f32, color: Rgb| {
            let rect = shift(rect);
            let (x, end) = phys(rect, scale);
            self.text(c, text, size, x, end, band(rect, scale), scale, color)
        };
        line(&mut c, &view.title, layout.title, label_font_size(), p.text);
        for (i, text) in super::super::confirm_body_rows(&view.about, size)
            .iter()
            .enumerate()
        {
            let about = layout.about;
            let at = (about.loc.x, about.loc.y + i as i32 * quit_body());
            let rect = Rectangle::new(at.into(), (about.size.w, quit_body()).into());
            line(&mut c, text, rect, font_size(), p.muted);
        }
        for (i, field) in view.fields.iter().enumerate() {
            line(&mut c, field.label, layout.labels[i], font_size(), p.muted);
            let focused = view.focus == i;
            self.lines_field(
                &mut c,
                field,
                shift(layout.fields[i]),
                focused,
                size,
                scale,
                p,
            );
        }
        if let (Some(rect), Some(on)) = (layout.shot, view.shot) {
            let rect = shift(rect);
            let state = if on { Check::On } else { Check::Off };
            let hovered = view.hover == Some(FindingDialogHit::Shot);
            let box_end = self.checkbox(&mut c, rect, state, hovered, scale, p);
            let end = phys(rect, scale).1;
            let x = box_end + (CHECKBOX_GAP as f32 * scale as f32).round();
            let at = band(rect, scale);
            let label = FINDING_DIALOG_SHOT;
            let after = self.text(&mut c, label, font_size(), x, end, at, scale, p.text);
            let from = (after as f64 / scale).round() as i32 + 2 * CHECKBOX_GAP;
            let room = Rectangle::new((from, rect.loc.y).into(), (0, rect.size.h).into());
            let keys = [(FINDING_DIALOG_SHOT_KEY, "toggle")];
            let end = rect.loc.x + rect.size.w;
            self.dialog_keys(&mut c, &keys, None, room, end, scale, p);
        }
        if let (Some(rect), Some(error)) = (layout.error, &view.error) {
            line(&mut c, error, rect, font_size(), p.error);
        }
        let first = shift(layout.buttons[0]);
        let left = shift(layout.title).loc.x;
        let row = Rectangle::new((left, first.loc.y).into(), (0, first.size.h).into());
        self.dialog_keys(
            &mut c,
            &view.keys,
            Some(view.action),
            row,
            first.loc.x - QUIT_BUTTON_GAP,
            scale,
            p,
        );
        let labels = [view.cancel, view.action];
        for (i, (rect, label)) in layout.buttons.iter().zip(labels).enumerate() {
            let style = match i == FINDING_DIALOG_ACTION {
                true => ButtonStyle::Primary,
                false => ButtonStyle::Plain,
            };
            let hovered = view.hover == Some(FindingDialogHit::Button(i));
            self.button(
                &mut c,
                label,
                shift(*rect),
                (hovered, false),
                style,
                scale,
                p,
            );
        }
        c.into_buffer(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(rows: &[i32], error: bool) -> FindingDialogView {
        FindingDialogView {
            title: "Edit r1-2".into(),
            about: "Off by one".into(),
            fields: rows
                .iter()
                .map(|rows| FindingFieldView {
                    label: "Fix",
                    line: Line::default(),
                    placeholder: "",
                    rows: *rows,
                })
                .collect(),
            focus: 0,
            action: "Save",
            cancel: "Cancel",
            error: error.then(|| "Say why.".to_owned()),
            hover: None,
            keys: Vec::new(),
            shot: None,
        }
    }

    #[test]
    fn the_screenshot_checkbox_sits_under_the_field_and_takes_clicks() {
        let size = (1920, 1080).into();
        let without = finding_dialog_layout(&view(&[6], false), size);
        let mut with = view(&[6], false);
        with.shot = Some(false);
        let with = finding_dialog_layout(&with, size);
        let shot = with.shot.unwrap();
        let taller = with.panel.size.h - without.panel.size.h;
        assert_eq!(taller, checkbox_row() + QUIT_LINE_GAP);
        assert!(shot.loc.y >= with.fields[0].loc.y + with.fields[0].size.h);
        assert!(shot.loc.y + shot.size.h <= with.buttons[0].loc.y);
        let mid = shot.to_f64().loc + Point::from((4.0, shot.size.h as f64 / 2.0));
        assert_eq!(with.hit(mid), Some(FindingDialogHit::Shot));
        assert!(without.shot.is_none());
    }

    #[test]
    fn an_about_of_several_lines_makes_the_dialog_taller() {
        let size = (1920, 1080).into();
        let one = finding_dialog_layout(&view(&[4], false), size);
        let mut three = view(&[4], false);
        three.about = "From feature/x:\nSquash into main\nPush main".into();
        let three = finding_dialog_layout(&three, size);
        assert_eq!(three.about.size.h, 3 * one.about.size.h);
        assert_eq!(three.panel.size.h - one.panel.size.h, 2 * quit_body());
        assert!(three.labels[0].loc.y >= three.about.loc.y + three.about.size.h);
    }

    #[test]
    fn a_press_held_past_a_fields_rows_goes_on_a_row_at_a_time() {
        let size: Size<i32, Logical> = (1200, 800).into();
        let text = "a\nb\nc\nd\ne";
        let with = |caret: usize| FindingDialogView {
            fields: vec![FindingFieldView {
                label: "Why",
                line: Line {
                    text: text.into(),
                    caret,
                    anchor: caret,
                    scroll: 0,
                },
                placeholder: "",
                rows: 2,
            }],
            ..view(&[2], false)
        };
        let layout = finding_dialog_layout(&with(0), size);
        let rect = layout.fields[0];
        let x = rect.loc.x as f64 + 200.0;
        // From "a", two rows down, then far past the end: "c", then "e".
        assert_eq!(finding_field_past(&with(0), 0, &layout, 2, x), Some(5));
        assert_eq!(finding_field_past(&with(4), 0, &layout, 99, x), Some(9));
        assert_eq!(finding_field_past(&with(4), 0, &layout, -99, x), Some(1));
        // Past its shown rows, by how far.
        let y = (rect.loc.y + FIELD_PAD) as f64;
        let edge = |dy: f64| finding_field_edge(&with(0), 0, &layout, (x, y + dy).into());
        assert_eq!(edge(-10.0), -10.0);
        assert_eq!(edge(5.0), 0.0);
        assert!(edge((2 * row_px()) as f64 + 4.0) > 0.0);
        // A press below its rows lands on the last shown, not past it.
        let below = (x, y + (5 * row_px()) as f64).into();
        assert_eq!(finding_field_at(&with(0), 0, &layout, below), Some(3));
    }

    #[test]
    fn up_and_down_go_through_wrapped_lines_and_stop_at_the_ends() {
        let size = (1200, 800).into();
        let line = |text: &str, caret: usize| Line {
            text: text.into(),
            caret,
            anchor: caret,
            scroll: 0,
        };
        assert_eq!(finding_field_step(&line("ab\ncd", 1), false, size), Some(4));
        assert_eq!(finding_field_step(&line("ab\ncd", 4), true, size), Some(1));
        assert_eq!(finding_field_step(&line("ab\ncd", 1), true, size), None);
        assert_eq!(finding_field_step(&line("ab\ncd", 4), false, size), None);
    }

    #[test]
    fn it_grows_with_its_fields_and_fits_a_small_output() {
        let size = (870, 600).into();
        let one = finding_dialog_layout(&view(&[3], false), size);
        let two = finding_dialog_layout(&view(&[6, 3], true), size);
        assert!(two.panel.size.h > one.panel.size.h);
        assert_eq!(two.fields.len(), 2);
        assert!(two.fields[0].size.h > two.fields[1].size.h);
        assert!(two.panel.size.h <= 600, "{}", two.panel.size.h);
        assert!(two.fields[1].loc.y < two.error.unwrap().loc.y);
        assert!(two.error.unwrap().loc.y < two.buttons[0].loc.y);
    }

    #[test]
    fn a_label_goes_to_its_field_and_buttons_are_buttons() {
        let size = (1200, 800).into();
        let l = finding_dialog_layout(&view(&[6, 3], false), size);
        let centre = |r: Rect| Point::from(((r.loc.x + 4) as f64, (r.loc.y + 4) as f64));
        assert_eq!(l.hit(centre(l.labels[1])), Some(FindingDialogHit::Field(1)));
        assert_eq!(l.hit(centre(l.fields[0])), Some(FindingDialogHit::Field(0)));
        assert_eq!(
            l.hit(centre(l.buttons[1])),
            Some(FindingDialogHit::Button(1))
        );
        assert_eq!(l.hit(Point::from((0.0, 0.0))), None);
    }
}
