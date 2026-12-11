//! What a gerdr with a window adds to `page_view`.

use super::*;

/// How far `col` of the tab laid out as `layout` scrolls, for its
/// `Scroll`: in pixels, a notch as the sidebar's.
pub(in crate::features) fn tab_bounds(layout: &chrome::FeatureTabLayout, col: TabColumn) -> Bounds {
    let view = layout.columns[col as usize].map_or(0, |r| r.size.h);
    Bounds {
        max: f64::from(layout.scroll_room(col)),
        notch: TAB_NOTCH,
        unit: 1.0,
        next: 1.0,
        prev: 1.0,
        view: f64::from(view),
    }
}
