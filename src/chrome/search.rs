//! A search over a list of text, as the repos panel's diff and the
//! scrollback viewer have one: a field in a title row, how many places it
//! found, and buttons going to the place before or the next and closing
//! it. The places found are tinted where they show, the one gone to more,
//! and ticks on the list's scrollbar say where they all are.

#[cfg(feature = "desktop")]
mod desktop;

use std::ops::Range;

use super::{
    CARET_WIDTH, FIELD_GAP, HELP_PADDING, MENU_MARK_GAP, MENU_MARK_WIDTH, PADDING,
    PROJECT_MENU_PADDING, Palette, Rect, Rgb, mix,
};
use crate::geometry::Rectangle;
use crate::ui::text_field::Line;

/// Room for how many it found, and between its buttons.
const SEARCH_COUNT: i32 = 84;
const SEARCH_GAP: i32 = 2;
/// How much of the search's colour tints a place found, and the one gone
/// to; how high a tick on the scrollbar is.
const FOUND_TINT: f32 = 0.35;
/// Text on the place gone to still reads at 4.5:1 in the light look.
const FOUND_CURRENT_TINT: f32 = 0.6;
/// How much of the accent the caret's block is, on the ground.
pub(super) const CARET_TINT: f32 = 0.6;
/// How much of the accent is in the ground under what is selected.
pub(super) const CHOSEN_TINT: f32 = 0.4;
const SEARCH_TICK: i32 = 2;

/// The search: what is typed, what it says while empty, and how many
/// places it found (`3 of 17`, `No matches`; empty with nothing typed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchBar {
    pub query: crate::ui::text_field::Line,
    pub placeholder: String,
    pub count: String,
    /// It found some.
    pub found: bool,
    /// It has the keyboard.
    pub focused: bool,
    /// It finds what is typed only as a whole word (vim's `*`).
    pub whole: bool,
}

/// A part of the search: the button opening it (while closed), its
/// field, and its buttons going to the place before or the next, and
/// closing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SearchPart {
    Open,
    Field,
    Prev,
    Next,
    Close,
}

/// What the field says at its right end while the search finds whole
/// words.
const WHOLE_TAG: &str = "Whole word";

/// The ground under a place found, on `ground`: the one gone to
/// (`current`) tinted more.
pub(super) fn found_color(ground: Rgb, current: bool, p: &Palette) -> Rgb {
    let tint = if current {
        FOUND_CURRENT_TINT
    } else {
        FOUND_TINT
    };
    mix(ground, p.warning, tint)
}

/// What the search's count says: nothing with nothing `typed`, else
/// which of the `n` places found it is at (by index), or how many.
pub fn search_count(typed: bool, n: usize, current: Option<usize>) -> String {
    match current {
        _ if !typed => String::new(),
        _ if n == 0 => "No matches".into(),
        Some(i) => format!("{} of {n}", i + 1),
        None => format!("{n} found"),
    }
}

/// Where the open search's parts go in a row from `left` to `right`,
/// `y` down and `h` high: its field, then its buttons going to the place
/// before and the next and closing it, square; and where its count goes,
/// between the field and the buttons.
pub(super) fn search_spots(
    left: i32,
    right: i32,
    y: i32,
    h: i32,
) -> (Vec<(SearchPart, Rect)>, Rect) {
    let mut parts = Vec::new();
    let mut right = right;
    for part in [SearchPart::Close, SearchPart::Next, SearchPart::Prev] {
        right -= h;
        parts.push((part, Rectangle::new((right, y).into(), (h, h).into())));
        right -= SEARCH_GAP;
    }
    right -= SEARCH_COUNT - SEARCH_GAP;
    let count = Rectangle::new((right, y).into(), (SEARCH_COUNT, h).into());
    right -= FIELD_GAP;
    let field = Rectangle::new((left, y).into(), ((right - left).max(0), h).into());
    parts.push((SearchPart::Field, field));
    parts.reverse();
    (parts, count)
}

/// Where the magnifier goes in a popup's query row `rect`: lined up with
/// the marks of the rows under it.
fn query_mark(rect: Rect) -> Rect {
    let x = rect.loc.x + PROJECT_MENU_PADDING + PADDING as i32;
    Rectangle::new(
        (x, rect.loc.y).into(),
        (MENU_MARK_WIDTH, rect.size.h).into(),
    )
}

/// Where the text of a popup's query row `rect` goes (physical pixels,
/// from and up to): after the magnifier, as `Painter::query_field` draws
/// it; for the field's `FieldSpot`.
pub(super) fn query_text(rect: Rect, scale: f64) -> (f32, f32) {
    let px = |v: i32| (v as f64 * scale).round() as f32;
    let mark = query_mark(rect);
    (
        px(mark.loc.x + MENU_MARK_WIDTH + MENU_MARK_GAP),
        px(rect.loc.x + rect.size.w - HELP_PADDING) - px(CARET_WIDTH + 1),
    )
}

/// The magnifier in a boxed search field `rect`, and the room it takes.
fn search_mark(rect: Rect) -> Rect {
    let x = rect.loc.x + PADDING as i32 / 2;
    Rectangle::new(
        (x, rect.loc.y).into(),
        (MENU_MARK_WIDTH, rect.size.h).into(),
    )
}

/// Where the text of the search's field `rect` goes (physical pixels,
/// from and up to): after its magnifier, as `Painter::search_bar` draws
/// it; for the field's `FieldSpot`.
pub(super) fn search_field_text(rect: Rect, scale: f64) -> (f32, f32) {
    let px = |v: i32| (v as f64 * scale).round() as f32;
    let mark = search_mark(rect);
    let (x, w) = (
        px(rect.loc.x),
        px(rect.loc.x + rect.size.w) - px(rect.loc.x),
    );
    let pad = PADDING * scale as f32;
    (
        px(mark.loc.x + MENU_MARK_WIDTH + MENU_MARK_GAP / 2),
        x + w - pad - px(CARET_WIDTH + 1),
    )
}

/// Those of the places `found` inside `range` (char indices), from its
/// start.
pub(super) fn found_within(
    found: &[(Range<usize>, bool)],
    range: Range<usize>,
) -> Vec<(Range<usize>, bool)> {
    found
        .iter()
        .filter(|(r, _)| r.start >= range.start && r.end <= range.end)
        .map(|(r, on)| (r.start - range.start..r.end - range.start, *on))
        .collect()
}

/// `range` (char indices) in parts one after another, each with whether
/// it is in one of the places `found`.
pub(super) fn found_split(
    range: Range<usize>,
    found: &[(Range<usize>, bool)],
) -> Vec<(Range<usize>, bool)> {
    let mut parts = Vec::new();
    let mut at = range.start;
    for (f, _) in found {
        let (start, end) = (f.start.max(at), f.end.min(range.end));
        if start >= end {
            continue;
        }
        if at < start {
            parts.push((at..start, false));
        }
        parts.push((start..end, true));
        at = end;
    }
    if at < range.end {
        parts.push((at..range.end, false));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_text_starts_after_the_magnifier() {
        let rect = Rect::new((100, 50).into(), (400, 32).into());
        for (text, mark) in [
            (query_text(rect, 1.0), query_mark(rect)),
            (search_field_text(rect, 1.0), search_mark(rect)),
        ] {
            assert!(
                text.0 >= (mark.loc.x + mark.size.w) as f32,
                "{text:?} {mark:?}"
            );
            assert!(mark.loc.x > rect.loc.x && text.0 < text.1);
            assert!(text.1 < (rect.loc.x + rect.size.w) as f32);
        }
        // At twice the scale, twice as far.
        assert_eq!(query_text(rect, 2.0).0, 2.0 * query_text(rect, 1.0).0);
    }

    #[test]
    fn text_splits_at_the_places_found() {
        let found = [(2..4, false), (6..9, true)];
        let parts = found_split(0..10, &found);
        let want = [
            (0..2, false),
            (2..4, true),
            (4..6, false),
            (6..9, true),
            (9..10, false),
        ];
        assert_eq!(parts, want);
        // A run inside a place, and one reaching into it.
        assert_eq!(found_split(7..8, &found), [(7..8, true)]);
        assert_eq!(found_split(3..5, &found), [(3..4, true), (4..5, false)]);
        assert_eq!(found_split(0..3, &[]), [(0..3, false)]);
    }

    #[test]
    fn the_count_says_where_it_is_or_that_nothing_is_found() {
        assert_eq!(search_count(false, 0, None), "");
        assert_eq!(search_count(true, 0, None), "No matches");
        assert_eq!(search_count(true, 17, Some(2)), "3 of 17");
        assert_eq!(search_count(true, 4, None), "4 found");
    }

    #[test]
    fn the_open_search_fills_its_row_buttons_at_the_right() {
        let (parts, count) = search_spots(10, 400, 5, 28);
        let order: Vec<SearchPart> = parts.iter().map(|p| p.0).collect();
        use SearchPart::*;
        assert_eq!(order, [Field, Prev, Next, Close]);
        assert_eq!(parts[0].1.loc.x, 10);
        assert_eq!(parts[3].1.loc.x + parts[3].1.size.w, 400);
        assert!(parts[0].1.loc.x + parts[0].1.size.w < count.loc.x);
        assert!(count.loc.x + count.size.w <= parts[1].1.loc.x);
    }
}
