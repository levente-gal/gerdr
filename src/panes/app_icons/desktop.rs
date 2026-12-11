//! What a gerdr with a window adds to `app_icons`.

use super::*;

/// gerdr's own icon for the host window, straight RGBA as winit takes it.
/// Only X11 reads it; Wayland desktops find `dist/gerdr.svg` through the
/// window's app_id and `gerdr.desktop`.
pub fn window_icon() -> Option<smithay::reexports::winit::window::Icon> {
    const PX: u32 = 128;
    let tree = usvg::Tree::from_data(
        include_bytes!("../../../dist/gerdr.svg"),
        &usvg::Options::default(),
    )
    .ok()?;
    let size = tree.size();
    let fit = PX as f32 / size.width().max(size.height());
    let mut pixmap = tiny_skia::Pixmap::new(PX, PX)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(fit, fit),
        &mut pixmap.as_mut(),
    );
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    smithay::reexports::winit::window::Icon::from_rgba(rgba, PX, PX).ok()
}
