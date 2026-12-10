//! What a gerdr with a window adds to `checkout`.

use super::super::{
    ButtonStyle, DIALOG_WIDTH, POPUP_RADIUS, Painter, Palette, QUIT_BUTTON_GAP, QUIT_LINE_GAP,
    QUIT_PADDING, SHADOW, band, dialog_buttons, hint_strs, label_font_size, phys, quit_body,
    quit_button, quit_title,
};
use super::*;
use crate::geometry::{Logical, Point, Rectangle, Size};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Where the checkout dialog's parts go, with `rows` files, centred on an
/// output of `size`: as many rows as fit.
pub fn checkout_layout(size: Size<i32, Logical>, rows: usize) -> CheckoutLayout {
    let fixed = 2 * QUIT_PADDING + quit_title() + 2 * QUIT_LINE_GAP + quit_body() + ROWS_END
        - ROW_GAP
        + quit_button();
    let fit = ((size.h - 2 * MARGIN - fixed) / (row_px() + ROW_GAP)).max(1) as usize;
    let shown = rows.min(fit).min(MAX_ROWS);
    let height = fixed + shown as i32 * (row_px() + ROW_GAP);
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
    let rows = (0..shown as i32)
        .map(|i| {
            let y = rows_y + i * (row_px() + ROW_GAP);
            Rectangle::new((x, y).into(), (inner, row_px()).into())
        })
        .collect();
    let buttons = dialog_buttons(panel, &BUTTONS);
    CheckoutLayout {
        panel,
        title,
        body,
        rows,
        buttons,
    }
}

impl Painter {
    /// The checkout dialog for an output of `size`, inside a margin of
    /// `SHADOW` holding its drop shadow: the question, a row per untracked
    /// file, name first and its folder after, and Cancel, Leave behind and
    /// Bring along.
    #[cfg(test)]
    pub(in crate::chrome) fn checkout_dialog(
        &self,
        view: &CheckoutView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = checkout_layout(size, view.rows.len());
        self.checkout_dialog_in(view, &layout, scale, p)
    }

    /// The same, laid out as `layout`.
    pub(in crate::chrome) fn checkout_dialog_in(
        &self,
        view: &CheckoutView,
        layout: &CheckoutLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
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
        self.text(
            &mut c,
            &format!("Check out {} in {}?", view.branch, view.main),
            label_font_size(),
            title_x,
            title_end,
            band(title, scale),
            scale,
            p.text,
        );
        let body = shift(layout.body);
        let (body_x, body_end) = phys(body, scale);
        let some_stay = view.rows.iter().any(|r| r.clash);
        let body_text = match (view.can_bring, some_stay) {
            (true, false) => format!(
                "Bring its untracked files along to {}, or leave them in {}",
                view.main, view.worktree
            ),
            (true, true) => format!(
                "Bring its untracked files along to {}, but those marked, or leave them",
                view.main
            ),
            (false, _) => format!(
                "{} has all its untracked files already: they stay in {}",
                view.main, view.worktree
            ),
        };
        self.text(
            &mut c,
            &body_text,
            font_size(),
            body_x,
            body_end,
            band(body, scale),
            scale,
            p.muted,
        );

        // A row per file: its name, its folder dimmed, then what more there
        // is to say; the last says how many more when not all fit.
        let more = view.rows.len().saturating_sub(layout.rows.len());
        for (i, (rect, row)) in layout.rows.iter().zip(&view.rows).enumerate() {
            let rect = shift(*rect);
            let (x, end) = phys(rect, scale);
            let inset = (ROW_INSET as f32 * s).round();
            let (x, end) = (x + inset, end - inset);
            let row_band = band(rect, scale);
            if more > 0 && i + 1 == layout.rows.len() {
                let left = more + 1;
                self.text(
                    &mut c,
                    &format!("+{left} more"),
                    font_size(),
                    x,
                    end,
                    row_band,
                    scale,
                    p.placeholder,
                );
                break;
            }
            let after = self.name_first(
                &mut c,
                &row.path,
                font_size(),
                (x, end),
                row_band,
                scale,
                (p.text, p.placeholder),
            );
            let gap = (TAG_GAP as f32 * s).round();
            let mut pen = after;
            let tag = tag(row);
            if !tag.is_empty() {
                pen = self.text(
                    &mut c,
                    &tag,
                    font_size(),
                    pen + gap,
                    end,
                    row_band,
                    scale,
                    p.placeholder,
                );
            }
            if row.clash {
                self.text(
                    &mut c,
                    &format!("stays: in {} already", view.main),
                    font_size(),
                    pen + gap,
                    end,
                    row_band,
                    scale,
                    p.warning,
                );
            }
        }

        // The keys besides the buttons, at their left; then the buttons:
        // Bring along, the default, in the accent, plain and dimmed while
        // it can't be pressed (its label still readable).
        let first = shift(layout.buttons[0]);
        let keys_row = Rectangle::new(
            (shift(layout.body).loc.x, first.loc.y).into(),
            (0, first.size.h).into(),
        );
        let keys = crate::git::worktrees::checkout::keys(view.can_bring);
        let keys_end = first.loc.x - QUIT_BUTTON_GAP;
        self.dialog_keys(
            &mut c,
            &hint_strs(&keys),
            None,
            keys_row,
            keys_end,
            scale,
            p,
        );
        let last = BUTTONS.len() - 1;
        for (i, (rect, label)) in layout.buttons.iter().zip(BUTTONS).enumerate() {
            let style = match i {
                _ if i < last => ButtonStyle::Plain,
                _ if view.can_bring => ButtonStyle::Primary,
                _ => ButtonStyle::Off,
            };
            let state = (view.hover == Some(i), view.selected == i);
            self.button(&mut c, label, shift(*rect), state, style, scale, p);
        }
        c.into_buffer(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckoutRow, CheckoutView, checkout_layout, tag};
    use crate::chrome::{Painter, Theme, inside};

    #[test]
    fn rows_fit_between_the_body_and_the_buttons() {
        let l = checkout_layout((1920, 1080).into(), 3);
        assert_eq!((l.rows.len(), l.buttons.len()), (3, 3));
        assert!(l.rows.iter().chain(&l.buttons).all(|r| inside(l.panel, *r)));
        let last = l.rows[2];
        assert!(l.body.loc.y + l.body.size.h <= l.rows[0].loc.y);
        assert!(
            l.buttons
                .iter()
                .all(|b| b.loc.y >= last.loc.y + last.size.h)
        );
        // Many are capped, and fewer still on a short output.
        assert_eq!(checkout_layout((1920, 1080).into(), 40).rows.len(), 12);
        let short = checkout_layout((800, 300).into(), 40);
        assert!(short.rows.len() < 12 && !short.rows.is_empty());
        assert!(short.rows.iter().all(|r| inside(short.panel, *r)));
    }

    #[test]
    fn folders_and_links_say_so() {
        let row = |path: &str, files, link| CheckoutRow {
            path: path.into(),
            files,
            link,
            clash: false,
        };
        assert_eq!(tag(&row("dev/a.py", 1, false)), "");
        assert_eq!(tag(&row("dev/new/", 3, false)), "3 files");
        assert_eq!(tag(&row("venv", 1, true)), "link");
    }

    #[test]
    fn it_paints() {
        let painter = Painter::new();
        let row = |path: &str, clash| CheckoutRow {
            path: path.into(),
            files: 2,
            link: false,
            clash,
        };
        for (rows, can_bring) in [
            (
                vec![row("dev/measure.py", false), row("dev/new/", false)],
                true,
            ),
            (vec![row("venv", true)], false),
            (
                (0..40).map(|i| row(&format!("f{i}.py"), false)).collect(),
                true,
            ),
        ] {
            let view = CheckoutView {
                branch: "feature/optimization-performance".into(),
                main: "services-api".into(),
                worktree: "services-api-perf".into(),
                rows,
                can_bring,
                selected: 2,
                hover: Some(1),
            };
            for theme in [Theme::Dark, Theme::Light] {
                for scale in [1.0, 2.0] {
                    for size in [(1280, 720), (60, 40)] {
                        painter.checkout_dialog(&view, size.into(), scale, theme.palette());
                    }
                }
            }
        }
    }
}
