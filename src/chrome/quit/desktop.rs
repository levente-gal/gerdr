//! What a gerdr with a window adds to `quit`.

use super::super::{
    ButtonStyle, CHECKBOX_GAP, Check, DIALOG_WIDTH, POPUP_RADIUS, Painter, Palette,
    QUIT_BUTTON_GAP, QUIT_LINE_GAP, QUIT_PADDING, ROW_HIGHLIGHT_RADIUS, SHADOW, band, checkbox_row,
    dialog_buttons, font_size, label_font_size, mix, phys, quit_body, quit_button, quit_title,
    rect_px,
};
use super::*;
use crate::geometry::{Logical, Point, Rectangle, Size};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Where the parts of the quit dialog showing `view` go, centred on an
/// output of `size`.
pub fn quit_layout(size: Size<i32, Logical>, view: &QuitView) -> QuitLayout {
    let rows = view.rows.len();
    let height = 2 * QUIT_PADDING
        + quit_title()
        + 2 * QUIT_LINE_GAP
        + quit_body()
        + rows as i32 * (checkbox_row() + ROW_GAP)
        - ROW_GAP
        + ROWS_END
        + quit_button();
    let width = DIALOG_WIDTH.min(size.w);
    let panel = Rectangle::new(
        (
            ((size.w - width) / 2).max(0),
            ((size.h - height) / 2).max(0),
        )
            .into(),
        (width, height).into(),
    );
    let (x, y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let inner = width - 2 * QUIT_PADDING;
    let title = Rectangle::new((x, y).into(), (inner, quit_title()).into());
    let body_y = y + quit_title() + QUIT_LINE_GAP;
    let body = Rectangle::new((x, body_y).into(), (inner, quit_body()).into());
    let rows_y = body_y + quit_body() + QUIT_LINE_GAP;
    let rows = (0..rows as i32)
        .map(|i| {
            let y = rows_y + i * (checkbox_row() + ROW_GAP);
            Rectangle::new((x, y).into(), (inner, checkbox_row()).into())
        })
        .collect();
    let buttons = dialog_buttons(panel, buttons(view));
    QuitLayout {
        panel,
        title,
        body,
        rows,
        buttons,
    }
}

impl Painter {
    /// The quit dialog for an output of `size`, inside a margin of `SHADOW`
    /// holding its drop shadow: the question, a checkbox row per thing to
    /// stop and "Don't ask again", and Cancel and Quit; or, switching,
    /// Cancel, Switch and Open in new gerdr.
    #[cfg(test)]
    pub(in crate::chrome) fn quit_dialog(
        &self,
        view: &QuitView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = quit_layout(size, view);
        self.quit_dialog_in(view, &layout, scale, p)
    }

    /// The quit dialog showing `view`, laid out as `layout`.
    pub(in crate::chrome) fn quit_dialog_in(
        &self,
        view: &QuitView,
        layout: &QuitLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let switching = view.switch_to.is_some();
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        let s = scale as f32;
        // Rects relative to the buffer, which starts `SHADOW` before the panel.
        let shift = |r: Rect| {
            Rectangle::new(
                r.loc + Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y)),
                r.size,
            )
        };

        let title = shift(layout.title);
        let (title_x, title_end) = phys(title, scale);
        let title_text = match &view.switch_to {
            Some(to) => format!("Switch to \u{201c}{to}\u{201d}?"),
            None => "Quit gerdr?".into(),
        };
        self.text(
            &mut c,
            &title_text,
            label_font_size(),
            title_x,
            title_end,
            band(title, scale),
            scale,
            p.text,
        );
        let body = shift(layout.body);
        let (body_x, body_end) = phys(body, scale);
        let body_text = if let Some(failed) = &view.failed {
            failed.clone()
        } else if switching {
            format!(
                "Switching stops what is checked of \u{201c}{}\u{201d}",
                view.project
            )
        } else if view.project.is_empty() {
            "Stop what is checked; the rest keeps running".to_owned()
        } else {
            format!(
                "Stop what is checked of \u{201c}{}\u{201d}; the rest keeps running",
                view.project
            )
        };
        self.text(
            &mut c,
            &body_text,
            font_size(),
            body_x,
            body_end,
            band(body, scale),
            scale,
            match view.failed {
                Some(_) => p.error,
                None => p.muted,
            },
        );

        // A row per checkbox: lit under the keyboard's cursor or the
        // pointer, its box, the label, then its detail.
        let r = ROW_HIGHLIGHT_RADIUS * s;
        for (i, (rect, row)) in layout.rows.iter().zip(&view.rows).enumerate() {
            let rect = shift(*rect);
            let hovered = view.hover == Some(QuitHit::Row(i));
            let (x, y, w, h) = rect_px(rect, scale);
            if view.cursor == i {
                c.rounded(x, y, w, h, r, p.selected);
            } else if hovered {
                c.rounded(x, y, w, h, r, mix(p.elevated, p.selected, 0.5));
            }
            let check = Rectangle::new(
                (rect.loc.x + ROW_INSET, rect.loc.y).into(),
                (rect.size.w - ROW_INSET, rect.size.h).into(),
            );
            let state = if row.checked { Check::On } else { Check::Off };
            // Never lit itself: the row is, and a lit box would melt into
            // it.
            let box_end = self.checkbox(&mut c, check, state, false, scale, p);
            let end = phys(rect, scale).1 - (ROW_INSET as f32 * s).round();
            let row_band = band(rect, scale);
            let after = self.text(
                &mut c,
                &row.label,
                font_size(),
                box_end + (CHECKBOX_GAP as f32 * s).round(),
                end,
                row_band,
                scale,
                p.text,
            );
            self.text(
                &mut c,
                &row.detail,
                font_size(),
                after + (DETAIL_GAP as f32 * s).round(),
                end,
                row_band,
                scale,
                p.placeholder,
            );
        }

        // The keys besides the buttons, at their left; then the buttons:
        // Quit or Switch in the error colour while it stops something,
        // else in the accent; Open in new gerdr, which stops nothing, in
        // the accent.
        let first = shift(layout.buttons[0]);
        let keys_row = Rectangle::new(
            (shift(layout.body).loc.x, first.loc.y).into(),
            (0, first.size.h).into(),
        );
        let keys_end = first.loc.x - QUIT_BUTTON_GAP;
        self.dialog_keys(&mut c, quit_keys(view), None, keys_row, keys_end, scale, p);
        let go = if view.stops_any() {
            ButtonStyle::Destructive
        } else {
            ButtonStyle::Primary
        };
        let labels = buttons(view);
        for (i, (rect, label)) in layout.buttons.iter().zip(labels).enumerate() {
            let style = match i {
                0 => ButtonStyle::Plain,
                1 => go,
                _ => ButtonStyle::Primary,
            };
            let state = (view.hover == Some(QuitHit::Button(i)), view.selected == i);
            self.button(&mut c, label, shift(*rect), state, style, scale, p);
        }
        c.into_buffer(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{QuitRow, QuitView, quit_layout};
    use crate::chrome::inside;
    use crate::geometry::{Logical, Size};

    fn view(rows: usize, switch: bool, new_gerdr: bool) -> QuitView {
        let row = QuitRow {
            label: String::new(),
            detail: String::new(),
            checked: false,
        };
        QuitView {
            failed: None,
            project: "aft".into(),
            rows: vec![row; rows],
            cursor: 0,
            selected: 1,
            hover: None,
            switch_to: switch.then(|| "shop".into()),
            new_gerdr,
        }
    }

    #[test]
    fn switching_has_three_buttons_unless_no_new_gerdr_can() {
        for (new_gerdr, buttons) in [(true, 3), (false, 2)] {
            let l = quit_layout((1920, 1080).into(), &view(2, true, new_gerdr));
            assert_eq!((l.rows.len(), l.buttons.len()), (2, buttons));
            assert!(l.buttons.iter().all(|b| inside(l.panel, *b)));
        }
    }

    #[test]
    fn quit_layout_is_centred_with_rows_above_the_buttons() {
        let size: Size<i32, Logical> = (1920, 1080).into();
        let l = quit_layout(size, &view(3, false, false));
        let p = l.panel;
        assert_eq!(l.buttons.len(), 2);
        assert_eq!(p.loc.x, 1920 - (p.loc.x + p.size.w));
        assert_eq!(p.loc.y, 1080 - (p.loc.y + p.size.h));
        for part in l.rows.iter().chain([&l.title, &l.body]) {
            assert!(inside(p, *part));
        }
        assert!(l.buttons.iter().all(|b| inside(p, *b)));
        assert!(
            l.buttons
                .windows(2)
                .all(|b| b[0].loc.x + b[0].size.w < b[1].loc.x)
        );
        assert!(
            l.rows
                .windows(2)
                .all(|r| r[0].loc.y + r[0].size.h < r[1].loc.y)
        );
        let last = l.rows[2];
        assert!(
            l.buttons
                .iter()
                .all(|b| b.loc.y >= last.loc.y + last.size.h)
        );
    }
}
