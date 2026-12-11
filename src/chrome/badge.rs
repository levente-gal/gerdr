//! What an agent's mark is, wherever it shows: its icon (see
//! `agent_icons`) at the start of its row and, in a column at the row's
//! right end, a dot for where it stands. The dot of something at work
//! blinks: it is left out of the cached buffers and composed over them on
//! its own (`blink_dot`, see `Chrome::elements`).

#[cfg(feature = "desktop")]
mod desktop;

use super::{Palette, Rect, Rgb, Standing};
use crate::agents::icons::AgentIcon;
use crate::geometry::Rectangle;
use crate::github::ci::CiState;
use crate::panes::herdr::AgentStatus;

#[cfg(feature = "desktop")]
pub(super) use desktop::*;

/// The dot's diameter, logical pixels.
pub const DOT: i32 = 7;
/// The column the dot takes at the right end of a row, logical pixels.
pub const DOT_SLOT: i32 = 14;

/// Where an agent, a test run or a CI run stands, as its dot shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dot {
    /// At work, running: blinks.
    Working,
    Blocked,
    /// Done with unseen work, passed.
    Done,
    /// Waiting for a prompt: a ring.
    Idle,
    Unknown,
    Failed,
}

impl Dot {
    pub fn of_status(status: AgentStatus) -> Self {
        match status {
            AgentStatus::Working => Self::Working,
            AgentStatus::Blocked => Self::Blocked,
            AgentStatus::Done => Self::Done,
            AgentStatus::Idle => Self::Idle,
            AgentStatus::Unknown => Self::Unknown,
        }
    }

    pub fn of_ci(state: CiState) -> Self {
        match state {
            CiState::Running => Self::Working,
            CiState::Passed => Self::Done,
            CiState::Failed => Self::Failed,
            CiState::Unknown => Self::Unknown,
        }
    }

    /// Whether it blinks, and so is composed rather than painted.
    pub fn blinks(self) -> bool {
        self == Self::Working
    }

    pub(super) fn color(self, p: &Palette) -> Rgb {
        match self {
            Self::Working => Standing::Working.color(p),
            Self::Blocked => Standing::Yours.color(p),
            Self::Done => Standing::Done.color(p),
            Self::Idle => Standing::Idle.color(p),
            Self::Unknown => p.placeholder,
            Self::Failed => Standing::Failed.color(p),
        }
    }
}

/// An agent's mark: its icon and its dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Badge {
    pub icon: AgentIcon,
    pub dot: Dot,
}

/// The square an icon `size` big takes, centred on `rect`.
fn icon_box(rect: Rect, size: i32) -> Rect {
    Rectangle::new(
        (
            rect.loc.x + (rect.size.w - size) / 2,
            rect.loc.y + (rect.size.h - size) / 2,
        )
            .into(),
        (size, size).into(),
    )
}

/// The dot's column at the right end of `line`, as high as it.
pub fn dot_slot(line: Rect) -> Rect {
    Rectangle::new(
        (line.loc.x + line.size.w - DOT_SLOT, line.loc.y).into(),
        (DOT_SLOT, line.size.h).into(),
    )
}

/// Where the dot of a row whose first line is `line` goes: centred in its
/// column at the line's right end. Whole logical pixels, so that the
/// painted row and the composed dot agree.
pub fn row_dot(line: Rect) -> Rect {
    centred_dot(dot_slot(line))
}

/// Where the blinking dot of a running mark centred on `mark` goes, as
/// a CI chip's: a `DOT` square at its middle.
pub fn centred_dot(mark: Rect) -> Rect {
    Rectangle::new(
        (
            mark.loc.x + (mark.size.w - DOT) / 2,
            mark.loc.y + (mark.size.h - DOT) / 2,
        )
            .into(),
        (DOT, DOT).into(),
    )
}

/// Signed distance to the dot `d` physical pixels across, centred on the
/// origin: a disc, or a ring for `Dot::Idle`.
pub(super) fn dot_shape(dot: Dot, x: f32, y: f32, d: f32) -> f32 {
    let r = d / 2.0;
    match dot {
        Dot::Idle => (x.hypot(y) - 0.75 * r).abs() - 0.25 * r,
        _ => x.hypot(y) - r,
    }
}
