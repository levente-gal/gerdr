//! A markdown file's page in its tab (see `crate::text::doc_page`), painted in
//! the place the tab's flat panel leaves it (`ReposLayout::page`): its
//! blocks laid out by `doc_layout` in a column, scrolled; a bar left of the
//! block its review's caret is in, and a dot further left of each block
//! with comments. The review's comment cards go under the block they are
//! on (`PageCard`), the blocks after them moved down by as much (`Room`).

#[cfg(feature = "desktop")]
mod desktop;

use std::sync::Arc;

use crate::geometry::{Logical, Point, Rectangle};

use super::{DetailRow, Hint, MatchKey, Rect, ReposButton, RowMark};
use crate::text::markdown::DocBlock;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The widest the page's column goes, as the agent chat's.
const PAGE_MAX_W: i32 = 800;
/// The room around the column; left of it, the caret's bar and the
/// comments' dots.
const PAGE_PAD: i32 = 32;
/// That room as a page scrolls by it: the room above its content.
pub const DOC_PAGE_ROOM: f64 = PAGE_PAD as f64;
const CARET_BAR: i32 = 3;
const CARET_GAP: i32 = 10;
const SAID_DOT: i32 = 6;
const SAID_GAP: i32 = 22;
/// How wide the edge of a page with the keys is.
const FOCUS_EDGE: i32 = 2;
/// The room above and below a comment card on the page.
const CARD_GAP: i32 = 6;

/// A comment's card on a file's page, as its review draws it: the rows of
/// its heading and its text, or of the comment being written.
#[derive(Clone, Debug, PartialEq)]
pub struct PageCard {
    /// The block it goes under, by index; none: in the group at the page's
    /// top (comments on the whole file, or on lines no longer in it).
    pub block: Option<usize>,
    pub rows: Vec<(DetailRow, RowMark)>,
    /// The buttons on its rows, by the row's index in `rows`.
    pub buttons: Vec<(usize, Hint)>,
}

/// What a file's page shows.
#[derive(Clone, Debug)]
pub struct DocPageView {
    /// Where it goes, in output coordinates.
    pub rect: Rect,
    pub blocks: Arc<Vec<DocBlock>>,
    /// The blocks of the file as read before: shown while `blocks` are
    /// laid out.
    pub was: Option<Arc<Vec<DocBlock>>>,
    /// How far down it is scrolled, in logical pixels.
    pub top: f64,
    /// The block its review's caret is in, and those with comments, by
    /// their index in `blocks`.
    pub caret: Option<usize>,
    /// The row of the caret's block it is on: a code block's line or a
    /// table's row, as `block_rows` has them; none, all of it.
    pub caret_row: Option<usize>,
    pub said: Vec<usize>,
    /// The review's comment cards, in the order its rows have them.
    pub cards: Vec<PageCard>,
    /// What can be done to the caret's block, on its first line at the
    /// right, the first filled (`Comment`).
    pub chips: Vec<Hint>,
    /// How high a card's row is: the review's.
    pub row_h: i32,
    /// It has the keys beside its review (Split): an edge says so.
    pub focused: bool,
    /// What its search looks for (`crate::text::find`), whether only as a
    /// word of its own, and the match gone to: none while it is closed.
    pub find: Option<(String, bool, Option<MatchKey>)>,
}

impl PartialEq for DocPageView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.blocks, &other.blocks)
            && self.rect == other.rect
            && self.top == other.top
            && self.caret == other.caret
            && self.caret_row == other.caret_row
            && self.said == other.said
            && self.cards == other.cards
            && self.chips == other.chips
            && self.row_h == other.row_h
            && self.focused == other.focused
            && self.find == other.find
    }
}

/// How far the page's cards move what is laid out below them: from each
/// place down the column as laid out with no cards, by how much, and
/// where each card goes.
#[derive(Clone)]
struct Room {
    /// `(from, by)`, `from` going down.
    moved: Vec<(i32, i32)>,
    /// Each card's top, in the order of `PageCard`s.
    tops: Vec<i32>,
    /// All the cards' room.
    total: i32,
}

impl Room {
    fn of(cards: &[PageCard], row_h: i32, spans: &[(i32, i32)]) -> Room {
        let mut at: Vec<(i32, usize)> = (cards.iter().enumerate())
            .filter_map(|(k, card)| {
                let from = match card.block {
                    None => 0,
                    Some(b) => spans.get(b)?.1,
                };
                Some((from, k))
            })
            .collect();
        // Stable: a block's cards stay in their order.
        at.sort_by_key(|&(from, _)| from);
        let mut room = Room {
            moved: Vec::new(),
            tops: vec![i32::MIN; cards.len()],
            total: 0,
        };
        for (from, k) in at {
            room.tops[k] = from + room.total + CARD_GAP;
            room.total += cards[k].rows.len() as i32 * row_h + 2 * CARD_GAP;
            room.moved.push((from, room.total));
        }
        room
    }

    /// How far what was laid out at `y` moves down.
    fn by(&self, y: i32) -> i32 {
        let after = self.moved.partition_point(|&(from, _)| from <= y);
        after.checked_sub(1).map_or(0, |i| self.moved[i].1)
    }
}

/// What is at a place on a file's page.
#[derive(Clone, Debug, PartialEq)]
pub enum DocPageHit {
    /// A link, to where it points.
    Link(String),
    /// A code block's "Copy", with the lines it copies.
    Copy(String),
    /// The dot of the block with comments, by index.
    Said(usize),
    /// A comment's card, by index into `DocPageView::cards`, its row
    /// there, and on the comment being written, which of its rows (by
    /// index into its wrapped rows) and the char there.
    Card(usize, usize, Option<(usize, usize)>),
    /// A button on a card's row.
    Button(ReposButton),
    /// A block, by index, and how far down the page the place is.
    Block(usize, f64),
}

/// How wide the column of page `view` is, its left at `x`.
fn r_w(view: &DocPageView, x: i32) -> i32 {
    view.rect.size.w - 2 * (x - view.rect.loc.x)
}

/// How wide the column is on a page `w` wide.
pub fn doc_column_w(w: i32) -> i32 {
    (w - 2 * PAGE_PAD).clamp(1, PAGE_MAX_W)
}

/// How far down the page, from its content's top, output place `y` is.
fn page_y(view: &DocPageView, y: f64) -> f64 {
    y - f64::from(view.rect.loc.y + PAGE_PAD) + view.top
}
