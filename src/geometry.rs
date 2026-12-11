//! Points, sizes and rectangles for everything gerdr lays out, with no
//! compositor in reach: the ones smithay has, as far as gerdr uses them,
//! and doing the same. What talks to smithay converts with `into()`.

use std::{
    fmt::Debug,
    ops::{Add, AddAssign, Sub, SubAssign},
};

#[cfg(feature = "desktop")]
mod desktop;

/// The space gerdr measures in: pixels before the output's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Logical;

/// A number to measure in. Whole numbers saturate, so a size of `i32::MAX`
/// ("no limit") never wraps.
pub trait Coordinate: Copy + Debug + Default + PartialOrd {
    fn plus(self, other: Self) -> Self;
    fn minus(self, other: Self) -> Self;
    fn to_f64(self) -> f64;
    fn from_f64(v: f64) -> Self;

    fn least(self, other: Self) -> Self {
        if self < other { self } else { other }
    }

    fn most(self, other: Self) -> Self {
        if self > other { self } else { other }
    }
}

impl Coordinate for i32 {
    fn plus(self, other: Self) -> Self {
        self.saturating_add(other)
    }

    fn minus(self, other: Self) -> Self {
        self.saturating_sub(other)
    }

    fn to_f64(self) -> f64 {
        self.into()
    }

    fn from_f64(v: f64) -> Self {
        v as Self
    }
}

impl Coordinate for f64 {
    fn plus(self, other: Self) -> Self {
        self + other
    }

    fn minus(self, other: Self) -> Self {
        self - other
    }

    fn to_f64(self) -> f64 {
        self
    }

    fn from_f64(v: f64) -> Self {
        v
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point<N, Kind> {
    pub x: N,
    pub y: N,
    kind: std::marker::PhantomData<Kind>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size<N, Kind> {
    pub w: N,
    pub h: N,
    kind: std::marker::PhantomData<Kind>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rectangle<N, Kind> {
    pub loc: Point<N, Kind>,
    pub size: Size<N, Kind>,
}

impl<N: Coordinate, Kind: Copy> Point<N, Kind> {
    pub fn new(x: N, y: N) -> Self {
        let kind = std::marker::PhantomData;
        Self { x, y, kind }
    }

    pub fn to_f64(self) -> Point<f64, Kind> {
        Point::new(self.x.to_f64(), self.y.to_f64())
    }
}

impl<Kind: Copy> Point<f64, Kind> {
    pub fn to_i32_round<N: Coordinate>(self) -> Point<N, Kind> {
        Point::new(N::from_f64(self.x.round()), N::from_f64(self.y.round()))
    }
}

impl<N: Coordinate, Kind: Copy> Size<N, Kind> {
    /// Panics in a debug build when a side is negative: a layout went wrong.
    pub fn new(w: N, h: N) -> Self {
        debug_assert!(
            w >= N::default() && h >= N::default(),
            "a size can't be negative: {:?}",
            (w, h)
        );
        let kind = std::marker::PhantomData;
        Self { w, h, kind }
    }

    pub fn to_point(self) -> Point<N, Kind> {
        Point::new(self.w, self.h)
    }

    pub fn to_f64(self) -> Size<f64, Kind> {
        Size {
            w: self.w.to_f64(),
            h: self.h.to_f64(),
            kind: self.kind,
        }
    }

    /// Whether a side is zero.
    pub fn is_empty(&self) -> bool {
        self.w == N::default() || self.h == N::default()
    }
}

impl<Kind: Copy> Size<f64, Kind> {
    pub fn downscale(self, by: f64) -> Self {
        Self::new(self.w / by, self.h / by)
    }
}

impl<N: Coordinate, Kind: Copy> Rectangle<N, Kind> {
    pub fn new(loc: Point<N, Kind>, size: Size<N, Kind>) -> Self {
        Self { loc, size }
    }

    pub fn from_size(size: Size<N, Kind>) -> Self {
        Self::new(Point::new(N::default(), N::default()), size)
    }

    pub fn zero() -> Self {
        Self::from_size(Size::new(N::default(), N::default()))
    }

    pub fn to_f64(self) -> Rectangle<f64, Kind> {
        Rectangle::new(self.loc.to_f64(), self.size.to_f64())
    }

    pub fn is_empty(&self) -> bool {
        self.size.is_empty()
    }

    /// The bottom right corner, which is outside.
    fn end(self) -> Point<N, Kind> {
        self.loc + self.size.to_point()
    }

    /// The rectangle between two corners.
    fn between(from: Point<N, Kind>, to: Point<N, Kind>) -> Self {
        let size = to - from;
        Self::new(from, Size::new(size.x, size.y))
    }

    /// Its top and left edges are inside, the bottom and right ones not.
    pub fn contains(self, point: impl Into<Point<N, Kind>>) -> bool {
        let (p, end) = (point.into(), self.end());
        p.x >= self.loc.x && p.x < end.x && p.y >= self.loc.y && p.y < end.y
    }

    /// Whether all of `other` is inside.
    pub fn contains_rect(self, other: Self) -> bool {
        let (end, theirs) = (self.end(), other.end());
        other.loc.x >= self.loc.x
            && other.loc.y >= self.loc.y
            && theirs.x <= end.x
            && theirs.y <= end.y
    }

    /// Only touching is no overlap.
    pub fn overlaps(self, other: Self) -> bool {
        let (end, theirs) = (self.end(), other.end());
        self.loc.x < theirs.x && other.loc.x < end.x && self.loc.y < theirs.y && other.loc.y < end.y
    }

    /// What both cover.
    pub fn intersection(self, other: Self) -> Option<Self> {
        let (end, theirs) = (self.end(), other.end());
        self.overlaps(other).then(|| {
            Self::between(
                Point::new(self.loc.x.most(other.loc.x), self.loc.y.most(other.loc.y)),
                Point::new(end.x.least(theirs.x), end.y.least(theirs.y)),
            )
        })
    }

    /// The smallest rectangle with both inside.
    pub fn merge(self, other: Self) -> Self {
        let (end, theirs) = (self.end(), other.end());
        Self::between(
            Point::new(self.loc.x.least(other.loc.x), self.loc.y.least(other.loc.y)),
            Point::new(end.x.most(theirs.x), end.y.most(theirs.y)),
        )
    }
}

impl<N: Coordinate, Kind: Copy> From<(N, N)> for Point<N, Kind> {
    fn from((x, y): (N, N)) -> Self {
        Self::new(x, y)
    }
}

impl<N: Coordinate, Kind: Copy> From<(N, N)> for Size<N, Kind> {
    fn from((w, h): (N, N)) -> Self {
        Self::new(w, h)
    }
}

impl<N, Kind> From<Point<N, Kind>> for (N, N) {
    fn from(point: Point<N, Kind>) -> Self {
        (point.x, point.y)
    }
}

impl<N, Kind> From<Size<N, Kind>> for (N, N) {
    fn from(size: Size<N, Kind>) -> Self {
        (size.w, size.h)
    }
}

impl<N: Coordinate, Kind: Copy> Add for Point<N, Kind> {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x.plus(other.x), self.y.plus(other.y))
    }
}

impl<N: Coordinate, Kind: Copy> Sub for Point<N, Kind> {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x.minus(other.x), self.y.minus(other.y))
    }
}

impl<N: Coordinate, Kind: Copy> AddAssign for Point<N, Kind> {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl<N: Coordinate, Kind: Copy> SubAssign for Point<N, Kind> {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::{Logical, Point, Rectangle};

    /// The same answers as smithay's, for rectangles apart, touching,
    /// overlapping, inside, empty, and with a side that never ends.
    #[test]
    fn rectangles_do_as_smithays_do() {
        type Theirs = smithay::utils::Rectangle<i32, smithay::utils::Logical>;
        let sides = [-5, 0, 3, 10, i32::MAX];
        let mut all = Vec::new();
        for (x, y) in [(-5, 0), (0, 0), (3, 7), (10, 10)] {
            for w in sides.into_iter().filter(|w| *w >= 0) {
                for h in [0, 4, i32::MAX] {
                    all.push(Rectangle::<i32, Logical>::new((x, y).into(), (w, h).into()));
                }
            }
        }
        for a in &all {
            let theirs = Theirs::from(*a);
            assert_eq!(a.is_empty(), theirs.is_empty(), "{a:?}");
            for at in sides {
                let point = Point::from((at, 4));
                assert_eq!(a.contains(point), theirs.contains(point), "{a:?} {at}");
            }
            for b in &all {
                let other = Theirs::from(*b);
                let what = format!("{a:?} {b:?}");
                assert_eq!(a.contains_rect(*b), theirs.contains_rect(other), "{what}");
                assert_eq!(a.overlaps(*b), theirs.overlaps(other), "{what}");
                assert_eq!(
                    a.intersection(*b).map(Theirs::from),
                    theirs.intersection(other),
                    "{what}"
                );
                assert_eq!(Theirs::from(a.merge(*b)), theirs.merge(other), "{what}");
            }
        }
    }
}
