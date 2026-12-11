//! The scrollback viewer over a terminal pane (see `crate::panes::scrollback`):
//! a title row, the pane's output in the monospace font on the terminal's
//! own colours (in those it was drawn in, as far as known), and the key
//! hints under it. Each row is a buffer of its
//! own, so scrolling only moves them. The search (see `search`) goes in
//! the title row, its ticks over the scrollbar. F1 lists the keys in
//! place of the text.

#[cfg(feature = "desktop")]
mod desktop;

use std::ops::Range;

use super::{
    Palette, Rect, SearchBar, SearchPart, font_size, line, mix, mono_font_size, small_font_size,
};
use crate::geometry::{Logical, Point, Rectangle, Size};
use crate::panes::scrollback::{Ink, Style};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The title row's height, and the footer's under the list.
fn title_px() -> i32 {
    line(font_size(), 19)
}
fn footer_px() -> i32 {
    line(small_font_size(), 21)
}
/// The room around the list inside the panel.
const PAD: i32 = 6;
/// The room between the list's edges and its text.
const TEXT_INSET: i32 = 8;
/// A row's height.
fn row_px() -> i32 {
    line(mono_font_size(), 5)
}
/// How far apart `Painter::paint_styled_rows` paints its rows.
pub(super) fn styled_row() -> i32 {
    row_px()
}
/// How far bold text is drawn again to the right, logical pixels, when
/// the monospace font has no bold face (see `Painter::has_mono_bold`).
const BOLD_SHIFT: f32 = 0.6;
/// How far dim text goes towards the ground.
const DIM: f32 = 0.4;
/// The scrollbar at the list's right, and the gap beside it (its thumb's
/// least height is every scrollbar's, see `Thumb::of`).
const SCROLLBAR: i32 = 6;
const SCROLLBAR_GAP: i32 = 4;
/// The title's room from the panel's sides.
const TITLE_INSET: i32 = 14;
/// The most the open search takes of the title row, its buttons too.
const SEARCH_MAX: i32 = 520;
/// The keys listed (F1): a row's height, the heading's over them, the
/// room for a row's keycaps before what it does, and the least width of
/// a column of them.
fn keys_row() -> i32 {
    line(small_font_size(), 13)
}
fn keys_heading() -> i32 {
    line(font_size(), 19)
}
const KEYS_CAPS: i32 = 190;
const KEYS_COLUMN: i32 = 480;

/// What the scrollback viewer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollbackView {
    /// Where it goes on the output: over its pane.
    pub panel: Rect,
    pub title: String,
    /// How long the text is, or how much of it is selected.
    pub note: String,
    /// The rows from `first`, as many as show.
    pub rows: Vec<ScrollbackRow>,
    pub first: usize,
    /// How far the first row is scrolled past, 0 to 1, and how far the rows
    /// are moved down past an end, logical pixels (see `Scroll`).
    pub part: f64,
    pub overscroll: f64,
    /// How many rows there are in all.
    pub total: usize,
    pub hints: Vec<(String, String)>,
    /// What is under the pointer.
    pub hover: Option<ScrollbackHit>,
    /// The search, in the title row in place of the title while open.
    pub search: Option<SearchBar>,
    /// Where the places it found are on the scrollbar: shares of all the
    /// rows from the top, each with whether it is the one gone to.
    pub ticks: Vec<(f64, bool)>,
    /// Every key it takes and what it does, listed in place of the text
    /// while not empty (F1).
    pub keys: Vec<(String, String)>,
}

/// A row of the viewer's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackRow {
    pub text: String,
    /// From and to which of its characters it is selected, and whether
    /// the selection goes on past its end (see `Scrollback::row_selection`).
    pub selected: Option<(usize, usize, bool)>,
    /// The places the search found on it, by character of it, each with
    /// whether it is the one gone to.
    pub found: Vec<(Range<usize>, bool)>,
    /// The part of the word at the caret on it, by character of it: what
    /// `*` searches for, underlined.
    pub word: Option<Range<usize>>,
    /// The character of it the caret is on.
    pub caret: Option<usize>,
    /// The runs of it the terminal drew other than plainly, by character
    /// of it.
    pub styles: Vec<(Range<usize>, Style)>,
}

/// A terminal row as `Painter::paint_styled_rows` paints it: its text and
/// the runs of it drawn other than plainly, by character of it.
pub type StyledRow<'a> = (&'a str, &'a [(Range<usize>, Style)]);

/// Where the viewer's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackLayout {
    pub panel: Rect,
    pub title: Rect,
    /// The list's ground, and where its rows go in it.
    pub list: Rect,
    pub text: Rect,
    pub footer: Rect,
    /// Where each of the hints that fit goes, by index.
    pub hints: Vec<(usize, Rect)>,
    /// The search's parts, as a frame drew them (see `scrollback_search`);
    /// none from `scrollback_layout`.
    pub search: Vec<Rect>,
}

/// What the pointer is over in the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbackHit {
    Text,
    Hint(usize),
    Search(SearchPart),
    /// Anywhere else on it.
    Panel,
}

impl ScrollbackHit {
    /// Whether the pointer is a hand over it: a key hint or a search
    /// button.
    pub fn is_control(self) -> bool {
        match self {
            ScrollbackHit::Hint(_) => true,
            ScrollbackHit::Search(part) => part != SearchPart::Field,
            ScrollbackHit::Text | ScrollbackHit::Panel => false,
        }
    }
}

/// Where the keys listed go in the list of a viewer laid out as
/// `layout`, `n` of them: the heading over them, and each row, down as
/// many columns side by side as they need.
pub fn scrollback_keys_spots(layout: &ScrollbackLayout, n: usize) -> (Rect, Vec<Rect>) {
    let list = layout.list;
    let inset = TITLE_INSET - PAD;
    let heading = Rectangle::new(
        (list.loc.x + inset, list.loc.y + PAD).into(),
        ((list.size.w - 2 * inset).max(1), keys_heading()).into(),
    );
    let top = heading.loc.y + keys_heading();
    let per_column = ((list.loc.y + list.size.h - PAD - top) / keys_row()).max(1) as usize;
    let columns = n.div_ceil(per_column).max(1);
    let w = heading.size.w / columns as i32;
    let rows = (0..n)
        .map(|i| {
            let (column, row) = (i / per_column, i % per_column);
            Rectangle::new(
                (
                    heading.loc.x + column as i32 * w,
                    top + row as i32 * keys_row(),
                )
                    .into(),
                (w, keys_row()).into(),
            )
        })
        .collect();
    (heading, rows)
}

/// How far `pos` is past the top of the text (negative) or its bottom
/// (positive), logical pixels; 0 within it.
pub fn scrollback_edge(layout: &ScrollbackLayout, pos: Point<f64, Logical>) -> f64 {
    let text = layout.text;
    let (top, bottom) = (text.loc.y as f64, (text.loc.y + text.size.h) as f64);
    if pos.y < top {
        pos.y - top
    } else if pos.y >= bottom {
        pos.y - bottom + 1.0
    } else {
        0.0
    }
}

/// The scrollbar's track, at the list's right.
fn track(layout: &ScrollbackLayout) -> Rect {
    let list = layout.list;
    Rectangle::new(
        (
            list.loc.x + list.size.w - SCROLLBAR_GAP - SCROLLBAR,
            list.loc.y + PAD,
        )
            .into(),
        (SCROLLBAR, (list.size.h - 2 * PAD).max(0)).into(),
    )
}

/// The scrollbar for `view`, while its text does not all show.
pub fn scrollback_thumb(view: &ScrollbackView, layout: &ScrollbackLayout) -> Option<super::Thumb> {
    let page = (layout.text.size.h / row_px()).max(1);
    let bar = super::ListBar {
        down: view.first as f64 + view.part,
        total: view.total as f64,
    };
    super::Thumb::of(track(layout), page as f64, bar)
}

/// What the frame is drawn from: the view without its rows and where they
/// stand, so scrolling leaves it be.
fn frame_view(view: &ScrollbackView) -> ScrollbackView {
    ScrollbackView {
        rows: Vec::new(),
        first: 0,
        part: 0.0,
        overscroll: 0.0,
        ticks: Vec::new(),
        ..view.clone()
    }
}

/// The colour `ink` names: the terminal's own for the first 16 of its
/// 256, xterm's for the rest.
fn ink_color(ink: Ink, p: &Palette) -> super::Rgb {
    let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
    match ink {
        Ink::Rgb(rgb) => rgb,
        Ink::Index(i) if i < 16 => p.ansi[i as usize],
        Ink::Index(i) if i < 232 => {
            let i = i - 16;
            [level(i / 36), level(i / 6 % 6), level(i % 6)]
        }
        Ink::Index(i) => {
            let v = 8 + (i - 232) * 10;
            [v, v, v]
        }
    }
}

/// The ground under the selection, on the terminal's background.
fn selection_color(p: &Palette) -> [u8; 3] {
    mix(p.terminal_background, p.accent, 0.35)
}

type FrameKey = (ScrollbackView, super::Theme, f64);
type TicksKey = (Vec<(f64, bool)>, Size<i32, Logical>, super::Theme, f64);
