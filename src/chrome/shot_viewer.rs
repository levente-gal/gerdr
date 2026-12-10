//! The screenshot viewer: one of a Manual test criterion's screenshots over
//! the whole output, as big as fits, with what it is of and how many there
//! are over it (see `crate::features::stages::shot_viewer`).

#[cfg(feature = "desktop")]
mod desktop;

use std::path::PathBuf;

use super::Rect;
use crate::geometry::{Logical, Point, Rectangle};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The room left around the viewer on the output.
const MARGIN: i32 = 24;

/// What the viewer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotViewerView {
    pub path: PathBuf,
    /// Its width and height in pixels; `None` when its file can't be read.
    pub size: Option<(u32, u32)>,
    /// What it is a screenshot of: the criterion's id and title.
    pub title: String,
    /// Which of how many of the criterion's screenshots it is, from 0.
    pub at: usize,
    pub of: usize,
    pub hover: Option<ShotViewerHit>,
}

/// A button of the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotViewerHit {
    Prev,
    Next,
    Delete,
    Close,
}

impl ShotViewerHit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Prev => "Previous",
            Self::Next => "Next",
            Self::Delete => "Delete",
            Self::Close => "Close",
        }
    }
}

/// Where the viewer's parts go on an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotViewerLayout {
    pub panel: Rect,
    /// The line saying what it is, left of the buttons.
    pub title: Rect,
    /// The screenshot, as big as fits under the line, its shape kept; no
    /// bigger than its pixels.
    pub image: Rect,
    pub buttons: Vec<(ShotViewerHit, Rect)>,
}

/// A picture of `size` pixels as big as fits in `room`, centred, its shape
/// kept and no bigger than it is; one of no size, all of `room`.
fn fit(size: Option<(u32, u32)>, room: Rect) -> Rect {
    let Some((w, h)) = size.filter(|(w, h)| *w > 0 && *h > 0) else {
        return room;
    };
    let (w, h) = (w as f64, h as f64);
    let k = (room.size.w as f64 / w)
        .min(room.size.h as f64 / h)
        .min(1.0);
    let (fw, fh) = (
        ((w * k).round() as i32).max(1),
        ((h * k).round() as i32).max(1),
    );
    Rectangle::new(
        (
            room.loc.x + (room.size.w - fw) / 2,
            room.loc.y + (room.size.h - fh) / 2,
        )
            .into(),
        (fw, fh).into(),
    )
}

/// The viewer's button at `pos`, if one is.
pub fn shot_viewer_hit(
    layout: &ShotViewerLayout,
    pos: Point<f64, Logical>,
) -> Option<ShotViewerHit> {
    (layout.buttons.iter())
        .find(|(_, r)| r.to_f64().contains(pos))
        .map(|(hit, _)| *hit)
}
