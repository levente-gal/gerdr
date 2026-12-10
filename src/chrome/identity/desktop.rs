//! What a gerdr with a window adds to `identity`.

use super::super::{
    BUTTON_RADIUS, ButtonStyle, Canvas, DIALOG_WIDTH, POPUP_RADIUS, Painter, Palette,
    QUIT_BUTTON_GAP, QUIT_LINE_GAP, QUIT_PADDING, Rgb, SHADOW, band, dialog_buttons, focus_ring,
    label_font_size, phys, quit_body, quit_button, quit_title,
};
use super::*;
use crate::geometry::{Rectangle, Size};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Where the git identity dialog's parts go, with an error line if
/// `error`, centred on an output of `size`.
pub fn identity_layout(size: Size<i32, Logical>, error: bool) -> IdentityLayout {
    let error_h = if error {
        quit_body() + QUIT_LINE_GAP
    } else {
        0
    };
    let height = 2 * QUIT_PADDING
        + quit_title()
        + QUIT_LINE_GAP
        + quit_body()
        + QUIT_LINE_GAP
        + 3 * (quit_button() + QUIT_LINE_GAP)
        + error_h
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
    let (x, mut y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let inner = width - 2 * QUIT_PADDING;
    let mut next = |h: i32| {
        let rect = Rectangle::new((x, y).into(), (inner, h).into());
        y += h + QUIT_LINE_GAP;
        rect
    };
    let title = next(quit_title());
    let body = next(quit_body());
    let rows = [
        next(quit_button()),
        next(quit_button()),
        next(quit_button()),
    ];
    let error = error.then(|| next(quit_body()));
    let split = |row: Rect| {
        let label = Rectangle::new(row.loc, (LABEL_W, row.size.h).into());
        let field = Rectangle::new(
            (row.loc.x + LABEL_W, row.loc.y).into(),
            ((row.size.w - LABEL_W).max(0), row.size.h).into(),
        );
        (label, field)
    };
    let (name_label, name) = split(rows[0]);
    let (email_label, email) = split(rows[1]);
    let (scope_label, track) = split(rows[2]);
    let half = (track.size.w - 2 * TRACK_PAD) / 2;
    let segment = |i: i32| {
        Rectangle::new(
            (track.loc.x + TRACK_PAD + i * half, track.loc.y + TRACK_PAD).into(),
            (half, track.size.h - 2 * TRACK_PAD).into(),
        )
    };
    let buttons = dialog_buttons(panel, &IDENTITY_BUTTONS);
    IdentityLayout {
        panel,
        title,
        body,
        labels: [name_label, email_label, scope_label],
        name,
        email,
        track,
        scope: [segment(0), segment(1)],
        error,
        buttons: [buttons[0], buttons[1]],
    }
}

impl Painter {
    /// The git identity dialog for an output of `size`, inside a margin
    /// of `SHADOW` holding its drop shadow: what it is for, the name and
    /// email fields, the scope, Cancel and Save and retry.
    #[cfg(test)]
    pub(in crate::chrome) fn identity_dialog(
        &self,
        view: &IdentityView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = identity_layout(size, view.error.is_some());
        self.identity_dialog_in(view, &layout, scale, p)
    }

    /// The same, laid out as `layout`.
    pub(in crate::chrome) fn identity_dialog_in(
        &self,
        view: &IdentityView,
        layout: &IdentityLayout,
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
        line(
            &mut c,
            "Git needs your name and email",
            layout.title,
            label_font_size(),
            p.text,
        );
        line(&mut c, &view.body, layout.body, font_size(), p.muted);
        for (label, rect) in ["Name", "Email", "Save for"].into_iter().zip(layout.labels) {
            line(&mut c, label, rect, font_size(), p.muted);
        }
        let focus = view.focus;
        self.field(
            &mut c,
            &view.name,
            "Your Name",
            shift(layout.name),
            focus == IdentityFocus::Name,
            scale,
            p,
        );
        self.field(
            &mut c,
            &view.email,
            "you@example.com",
            shift(layout.email),
            focus == IdentityFocus::Email,
            scale,
            p,
        );
        let segments = [
            ("Every repository", shift(layout.scope[0])),
            (view.only.as_str(), shift(layout.scope[1])),
        ];
        let hover = match view.hover {
            Some(IdentityHit::Scope(all)) => Some(if all { 0 } else { 1 }),
            _ => None,
        };
        let on = if view.global { 0 } else { 1 };
        // The ring first: the toggle paints over its inside.
        if focus == IdentityFocus::Scope {
            focus_ring(
                &mut c,
                shift(layout.track),
                BUTTON_RADIUS,
                p.elevated,
                scale,
                p.accent,
            );
        }
        self.segmented(&mut c, shift(layout.track), &segments, on, hover, scale, p);
        if let (Some(rect), Some(error)) = (layout.error, &view.error) {
            line(&mut c, error, rect, font_size(), p.error);
        }

        // Left of the buttons, the keys besides them; then Cancel and
        // Save and retry, the default.
        let first = shift(layout.buttons[0]);
        let left = shift(layout.title).loc.x;
        let row = Rectangle::new((left, first.loc.y).into(), (0, first.size.h).into());
        self.dialog_keys(
            &mut c,
            &view.keys,
            None,
            row,
            first.loc.x - QUIT_BUTTON_GAP,
            scale,
            p,
        );
        for (i, (rect, label)) in layout.buttons.iter().zip(IDENTITY_BUTTONS).enumerate() {
            let style = if i == IDENTITY_SAVE {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Plain
            };
            let hovered = view.hover == Some(IdentityHit::Button(i));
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

    #[test]
    fn focus_steps_round_both_ways() {
        use IdentityFocus::*;
        assert_eq!(Name.step(false), Email);
        assert_eq!(Email.step(false), Scope);
        assert_eq!(Scope.step(false), Name);
        assert_eq!(Name.step(true), Scope);
        assert_eq!(Scope.step(true), Email);
        assert_eq!(Email.step(true), Name);
    }

    #[test]
    fn a_click_on_a_label_or_field_or_segment_hits_it() {
        let layout = identity_layout((1200, 800).into(), false);
        let mid = |r: Rect| Point::from((r.loc.x as f64 + 4.0, r.loc.y as f64 + 4.0));
        assert_eq!(layout.hit(mid(layout.labels[0])), Some(IdentityHit::Name));
        assert_eq!(layout.hit(mid(layout.email)), Some(IdentityHit::Email));
        assert_eq!(
            layout.hit(mid(layout.scope[0])),
            Some(IdentityHit::Scope(true))
        );
        assert_eq!(
            layout.hit(mid(layout.scope[1])),
            Some(IdentityHit::Scope(false))
        );
        assert_eq!(
            layout.hit(mid(layout.buttons[1])),
            Some(IdentityHit::Button(1))
        );
        assert_eq!(layout.hit(mid(layout.title)), None);
    }

    #[test]
    fn it_fits_a_small_output() {
        let size = Size::from((860, 500));
        let layout = identity_layout(size, true);
        assert!(layout.panel.loc.x >= 0 && layout.panel.loc.y >= 0);
        assert!(layout.panel.loc.x + layout.panel.size.w <= size.w);
        assert!(layout.panel.loc.y + layout.panel.size.h <= size.h);
        let last = layout.error.unwrap();
        assert!(last.loc.y + last.size.h <= layout.buttons[0].loc.y);
    }
}
