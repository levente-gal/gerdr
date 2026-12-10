//! What a gerdr with a window adds to `thumb`.

use super::super::{Canvas, Painter, physical};
use super::*;
use crate::geometry::Size;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

impl Painter {
    /// A scrollbar's thumb, `size` big.
    pub(in crate::chrome) fn bar_thumb(
        &self,
        size: Size<i32, Logical>,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let mut c = Canvas::new(physical(size, scale));
        let (w, h) = (c.w as f32, c.h as f32);
        c.rounded(0.0, 0.0, w, h, w / 2.0, thumb_color(p));
        c.into_buffer(false)
    }

    /// `thumb` painted in place on `c`, whose coordinates are its own:
    /// for a surface drawn in one buffer.
    pub(in crate::chrome) fn thumb_in(
        &self,
        c: &mut Canvas,
        thumb: &Thumb,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: f64| (v * scale).round() as f32;
        let t = thumb.track;
        let (x, w) = (px(t.loc.x as f64), px(t.size.w as f64));
        let (y, h) = (px(thumb.top), px(thumb.h));
        c.rounded(x, y, w, h, w / 2.0, thumb_color(p));
    }
}
