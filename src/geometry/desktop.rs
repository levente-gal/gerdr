//! To and from smithay's types, for the window.

use smithay::{input::keyboard, utils};

use super::{Coordinate, Logical, Point, Rectangle, Size};
use crate::keys::ModifiersState;

impl<N: Coordinate> From<utils::Point<N, utils::Logical>> for Point<N, Logical> {
    fn from(point: utils::Point<N, utils::Logical>) -> Self {
        Self::new(point.x, point.y)
    }
}

impl<N: Coordinate> From<Point<N, Logical>> for utils::Point<N, utils::Logical> {
    fn from(point: Point<N, Logical>) -> Self {
        Self::new(point.x, point.y)
    }
}

impl<N: Coordinate> From<utils::Size<N, utils::Logical>> for Size<N, Logical> {
    fn from(size: utils::Size<N, utils::Logical>) -> Self {
        Self::new(size.w, size.h)
    }
}

impl<N: Coordinate + utils::Coordinate> From<Size<N, Logical>> for utils::Size<N, utils::Logical> {
    fn from(size: Size<N, Logical>) -> Self {
        Self::new(size.w, size.h)
    }
}

impl<N: Coordinate + utils::Coordinate> From<Rectangle<N, Logical>>
    for utils::Rectangle<N, utils::Logical>
{
    fn from(rect: Rectangle<N, Logical>) -> Self {
        Self::new(rect.loc.into(), rect.size.into())
    }
}

impl From<&keyboard::ModifiersState> for ModifiersState {
    fn from(mods: &keyboard::ModifiersState) -> Self {
        Self {
            ctrl: mods.ctrl,
            alt: mods.alt,
            shift: mods.shift,
            logo: mods.logo,
        }
    }
}
