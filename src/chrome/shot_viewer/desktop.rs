//! What a gerdr with a window adds to `shot_viewer`.

use super::super::{
    ButtonStyle, POPUP_RADIUS, Painter, Palette, QUIT_BUTTON_GAP, QUIT_PADDING, SHADOW, band,
    button_width, font_size, phys, quit_button, rect_px,
};
use super::*;
use crate::geometry::Size;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Where `view`'s parts go on an output of `size`: the panel over all of
/// it but a margin, its buttons at the top right, Previous and Next only
/// with more than one screenshot.
pub fn shot_viewer_layout(view: &ShotViewerView, size: Size<i32, Logical>) -> ShotViewerLayout {
    let panel = Rectangle::new(
        (MARGIN.min(size.w / 8), MARGIN.min(size.h / 8)).into(),
        (
            (size.w - 2 * MARGIN.min(size.w / 8)).max(1),
            (size.h - 2 * MARGIN.min(size.h / 8)).max(1),
        )
            .into(),
    );
    let (x, y) = (panel.loc.x + QUIT_PADDING, panel.loc.y + QUIT_PADDING);
    let right = panel.loc.x + panel.size.w - QUIT_PADDING;
    let hits: &[ShotViewerHit] = match view.of > 1 {
        true => &[
            ShotViewerHit::Prev,
            ShotViewerHit::Next,
            ShotViewerHit::Delete,
            ShotViewerHit::Close,
        ],
        false => &[ShotViewerHit::Delete, ShotViewerHit::Close],
    };
    let mut end = right;
    let mut buttons: Vec<(ShotViewerHit, Rect)> = (hits.iter().rev())
        .map(|hit| {
            let w = button_width(hit.label());
            end -= w;
            let rect = Rectangle::new((end, y).into(), (w, quit_button()).into());
            end -= QUIT_BUTTON_GAP;
            (*hit, rect)
        })
        .collect();
    buttons.reverse();
    let title = Rectangle::new((x, y).into(), ((end - x).max(1), quit_button()).into());
    let top = y + quit_button() + QUIT_PADDING;
    let room = Rectangle::new(
        (x, top).into(),
        (
            (right - x).max(1),
            (panel.loc.y + panel.size.h - QUIT_PADDING - top).max(1),
        )
            .into(),
    );
    ShotViewerLayout {
        panel,
        title,
        image: fit(view.size, room),
        buttons,
    }
}

impl Painter {
    /// The screenshot viewer for an output of `size`, inside a margin of
    /// `SHADOW` holding its drop shadow.
    #[cfg(test)]
    pub(in crate::chrome) fn shot_viewer(
        &self,
        view: &ShotViewerView,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let layout = shot_viewer_layout(view, size);
        self.shot_viewer_in(view, &layout, scale, p)
    }

    /// The same, laid out as `layout`.
    pub(in crate::chrome) fn shot_viewer_in(
        &self,
        view: &ShotViewerView,
        layout: &ShotViewerLayout,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let panel = layout.panel;
        let mut c = self.popup(panel.size, POPUP_RADIUS, scale, p);
        // Rects relative to the buffer, which starts `SHADOW` before the panel.
        let shift = |r: Rect| {
            Rectangle::new(
                r.loc + Point::from((SHADOW - panel.loc.x, SHADOW - panel.loc.y)),
                r.size,
            )
        };
        let title = shift(layout.title);
        let place = format!("{} of {}", view.at + 1, view.of);
        let place_w = (self.text_width(&place, font_size(), scale) / scale as f32).ceil() as i32;
        // The title gets up to half the line, the place and keys the rest.
        let title_w =
            (self.text_width(&view.title, font_size(), scale) / scale as f32).ceil() as i32 + 1;
        let title_end = title.loc.x + title_w.min(title.size.w / 2);
        let (x, _) = phys(title, scale);
        let end = (title_end as f64 * scale).round() as f32;
        self.text(
            &mut c,
            &view.title,
            font_size(),
            x,
            end,
            band(title, scale),
            scale,
            p.text,
        );
        let place_rect = Rectangle::new(
            (title_end + QUIT_BUTTON_GAP, title.loc.y).into(),
            (place_w + 1, title.size.h).into(),
        );
        let (px, pend) = phys(place_rect, scale);
        self.text(
            &mut c,
            &place,
            font_size(),
            px,
            pend,
            band(place_rect, scale),
            scale,
            p.muted,
        );
        // Its keys after that, as far as they fit before its buttons.
        let hints: &[(&str, &str)] = match view.of > 1 {
            true => &[
                ("Left", "previous"),
                ("Right", "next"),
                ("Del", "delete"),
                ("Esc", "close"),
            ],
            false => &[("Del", "delete"), ("Esc", "close")],
        };
        let keys_x = place_rect.loc.x + place_rect.size.w + 2 * QUIT_BUTTON_GAP;
        let row = Rectangle::new((keys_x, title.loc.y).into(), (0, title.size.h).into());
        let first =
            (layout.buttons.first()).map_or(title.loc.x + title.size.w, |(_, r)| shift(*r).loc.x);
        self.dialog_keys(&mut c, hints, None, row, first - QUIT_BUTTON_GAP, scale, p);
        for (hit, rect) in &layout.buttons {
            let style = match hit {
                ShotViewerHit::Close => ButtonStyle::Primary,
                _ => ButtonStyle::Plain,
            };
            let lit = (view.hover == Some(*hit), false);
            self.button(&mut c, hit.label(), shift(*rect), lit, style, scale, p);
        }
        let image = shift(layout.image);
        let (ix, iy, iw, ih) = rect_px(image, scale);
        let picture = (view.size.is_some())
            .then(|| {
                crate::features::stages::shot_images::picture(
                    &view.path,
                    iw.max(ih).round() as usize,
                )
            })
            .flatten();
        match picture {
            Some(picture) => {
                let side = image.size.w.max(image.size.h);
                c.picture_sized(&picture, image, scale, p.text, side);
                let b = (scale as f32).round().max(1.0) as i32;
                c.outline(ix as i32, iy as i32, iw as i32, ih as i32, b, p.border);
            }
            None => {
                let text = "This screenshot's file is gone";
                let w =
                    (self.text_width(text, font_size(), scale) / scale as f32).ceil() as i32 + 1;
                let line = Rectangle::new(
                    (
                        image.loc.x + (image.size.w - w) / 2,
                        image.loc.y + image.size.h / 2 - quit_button() / 2,
                    )
                        .into(),
                    (w, quit_button()).into(),
                );
                let (lx, lend) = phys(line, scale);
                self.text(
                    &mut c,
                    text,
                    font_size(),
                    lx,
                    lend,
                    band(line, scale),
                    scale,
                    p.muted,
                );
            }
        }
        c.into_buffer(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::inside;

    fn view(size: Option<(u32, u32)>, of: usize) -> ShotViewerView {
        ShotViewerView {
            path: "/nonexistent/AC-1-1.png".into(),
            size,
            title: "AC-1 · Export holds both invoices".into(),
            at: 0,
            of,
            hover: None,
        }
    }

    #[test]
    fn the_screenshot_fills_what_it_can_its_shape_kept_and_no_bigger_than_it_is() {
        let output: Size<i32, Logical> = (1920, 1080).into();
        let big = shot_viewer_layout(&view(Some((3840, 2160)), 2), output);
        assert!(inside(big.panel, big.image) && inside(big.panel, big.title));
        assert!(big.image.loc.y >= big.title.loc.y + big.title.size.h);
        let (w, h) = (big.image.size.w as f64, big.image.size.h as f64);
        assert!((w / h - 16.0 / 9.0).abs() < 0.01);
        let small = shot_viewer_layout(&view(Some((400, 300)), 1), output);
        assert_eq!((small.image.size.w, small.image.size.h), (400, 300));
        // Previous and Next only with more than one, all right of the line.
        let hits = |l: &ShotViewerLayout| l.buttons.iter().map(|(h, _)| *h).collect::<Vec<_>>();
        assert_eq!(hits(&small), [ShotViewerHit::Delete, ShotViewerHit::Close]);
        assert_eq!(
            hits(&big),
            [
                ShotViewerHit::Prev,
                ShotViewerHit::Next,
                ShotViewerHit::Delete,
                ShotViewerHit::Close
            ]
        );
        for (hit, rect) in &big.buttons {
            assert!(rect.loc.x >= big.title.loc.x + big.title.size.w);
            let middle = (rect.loc.x as f64 + 2.0, rect.loc.y as f64 + 2.0).into();
            assert_eq!(shot_viewer_hit(&big, middle), Some(*hit));
        }
        assert_eq!(shot_viewer_hit(&big, (5.0, 5.0).into()), None);
    }
}
