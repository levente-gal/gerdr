//! A markdown file's page in its tab (see `crate::text::doc_page`), painted in
//! the place the tab's flat panel leaves it (`ReposLayout::page`): its
//! blocks laid out by `doc_layout` in a column, scrolled; a bar left of the
//! block its review's caret is in, and a dot further left of each block
//! with comments. The review's comment cards go under the block they are
//! on (`PageCard`), the blocks after them moved down by as much (`Room`).

use std::{ops::Range, sync::Arc};

use crate::geometry::{Logical, Point, Rectangle};
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

use super::doc_layout::{self, DocPiece};
use super::features::body_line;
use super::{
    Canvas, DetailRow, Hint, MatchKey, Painter, Palette, Rect, ReposButton, RowMark, physical,
};
use crate::text::markdown::DocBlock;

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

/// A place the page's search found: in its text, a line laid out (by
/// index into its pieces); on a card, its row. By char index.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    key: MatchKey,
    on: FoundOn,
    range: Range<usize>,
    /// How far down the page, cards' room and all.
    y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FoundOn {
    Piece(usize),
    Card(usize, usize),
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

    fn spans(&self, spans: &[(i32, i32)]) -> doc_layout::BlockSpans {
        let moved = spans.iter().map(|&(top, bottom)| {
            let by = self.by(top);
            (top + by, bottom + by)
        });
        std::rc::Rc::new(moved.collect())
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

/// A file's page `view` laid out: its column's left and width in output
/// coordinates, and the blocks laid out for it: `Err` with what is shown
/// till they are (`doc_layout::laid_later`).
#[derive(Clone)]
struct PageLaid {
    x: i32,
    laid: Result<doc_layout::Laid, doc_layout::Laid>,
    /// Moving what `laid` has down for the cards: none till it is laid out.
    room: Room,
}

/// The rows of the block laid out from `top` to `bottom`, top and height
/// each: a code block's lines, a table's rows; none for other blocks.
fn block_rows(pieces: &[(Rect, DocPiece)], (top, bottom): (i32, i32)) -> Vec<(i32, i32)> {
    let mut rows: Vec<(i32, i32)> = (pieces.iter())
        .filter(|(r, piece)| {
            (top..bottom).contains(&r.loc.y)
                && matches!(piece, DocPiece::CodeLine(..) | DocPiece::Cell { .. })
        })
        .map(|(r, _)| (r.loc.y, r.size.h))
        .collect();
    rows.sort_unstable();
    // A row's cells, one row.
    rows.dedup_by_key(|r| r.0);
    rows
}

/// How wide the column of page `view` is, its left at `x`.
fn r_w(view: &DocPageView, x: i32) -> i32 {
    view.rect.size.w - 2 * (x - view.rect.loc.x)
}

/// Where `view`'s caret chips go, laid out by `laid` and moved by `room`,
/// in the column's coordinates (`x` its left): on the caret's row of its
/// block, right of the column where the page has room, else over its end.
fn chip_spots(view: &DocPageView, x: i32, laid: &doc_layout::Laid, room: &Room) -> Vec<Rect> {
    let Some(&(top, bottom)) = view.caret.and_then(|b| laid.spans.get(b)) else {
        return Vec::new();
    };
    if view.chips.is_empty() {
        return Vec::new();
    }
    let rows = block_rows(&laid.pieces, (top, bottom));
    let (y, _) = (view.caret_row.and_then(|i| rows.get(i).copied())).unwrap_or((top, 0));
    let w = r_w(view, x);
    let widths: i32 = (view.chips.iter())
        .map(|h| super::repos::row_chip_width(h) + super::repos::ROW_CHIP_GAP)
        .sum();
    let margin = view.rect.loc.x + view.rect.size.w - (x + w);
    let end = w + (CARET_GAP + widths).min(margin - CARET_GAP);
    // Centred on the block's first line of text.
    let y = y + room.by(top) + (body_line() - view.row_h) / 2;
    let row = Rectangle::new((0, y).into(), (end, view.row_h).into());
    super::repos::page_chips(row, &view.chips)
}

/// What `view`'s search finds, laid out by `laid` and moved by `room`, top
/// to bottom: in its text and in its cards' comments. Keyed by the card
/// each is on (none: the page's text) and which of that one's it is.
fn found(view: &DocPageView, laid: &doc_layout::Laid, room: &Room) -> Vec<Found> {
    let Some((needle, whole, _)) = view.find.as_ref().filter(|f| !f.0.is_empty()) else {
        return Vec::new();
    };
    let mut found: Vec<(FoundOn, Range<usize>, i32)> = Vec::new();
    for (i, (rect, piece)) in laid.pieces.iter().enumerate() {
        let Some((text, ..)) = super::features::doc_text(piece) else {
            continue;
        };
        let y = rect.loc.y + room.by(rect.loc.y);
        for range in crate::text::find::find(text, needle, *whole) {
            found.push((FoundOn::Piece(i), range, y));
        }
    }
    for (k, (card, &top)) in view.cards.iter().zip(&room.tops).enumerate() {
        for (i, (row, _)) in card.rows.iter().enumerate() {
            let DetailRow::Comment { text, .. } = row else {
                continue;
            };
            let y = top + i as i32 * view.row_h;
            for range in crate::text::find::find(text, needle, *whole) {
                found.push((FoundOn::Card(k, i), range, y));
            }
        }
    }
    // Stable: a line's in their order along it.
    found.sort_by_key(|(_, _, y)| *y);
    let mut nth: std::collections::HashMap<Option<usize>, usize> = Default::default();
    (found.into_iter())
        .map(|(on, range, y)| {
            let card = match on {
                FoundOn::Piece(_) => None,
                FoundOn::Card(k, _) => Some(k),
            };
            let n = nth.entry(card).or_default();
            *n += 1;
            Found {
                key: MatchKey { card, nth: *n - 1 },
                on,
                range,
                y,
            }
        })
        .collect()
}

/// What `view`'s search finds, top to bottom, each by its key and how far
/// down the page it is, cards' room and all: none till it is laid out.
pub fn doc_page_found(view: &DocPageView) -> Vec<(MatchKey, f64)> {
    let PageLaid { laid, room, .. } = laid(view);
    let Ok(laid) = laid else {
        return Vec::new();
    };
    (found(view, &laid, &room).into_iter())
        .map(|f| (f.key, f64::from(f.y)))
        .collect()
}

impl DrawnPage {
    /// What `find` finds on the page as drawn, as `doc_page_found` has it,
    /// without laying it out again (ADR 0007).
    pub fn found(&self, find: (String, bool, Option<MatchKey>)) -> Vec<(MatchKey, f64)> {
        let PageLaid { laid, room, .. } = &self.laid;
        let Ok(laid) = laid else {
            return Vec::new();
        };
        let view = DocPageView {
            find: Some(find),
            ..self.view.clone()
        };
        (found(&view, laid, room).into_iter())
            .map(|f| (f.key, f64::from(f.y)))
            .collect()
    }
}

/// On `card`'s row `i`, a row of the comment being written, which of its
/// rows it is and the char at `x`, the column's left at `col_x`.
fn editor_at(card: &PageCard, i: usize, col_x: i32, x: f64) -> Option<(usize, usize)> {
    let (row, _) = card.rows.get(i)?;
    let row_x = super::repos::page_card_x(Rectangle::new((col_x, 0).into(), (0, 0).into()));
    let col = super::repos::editor_col(row, row_x, x)?;
    let w = (card.rows[..i].iter())
        .filter(|(r, _)| matches!(r, DetailRow::Editor { .. }))
        .count();
    Some((w, col))
}

/// Where a press on the comment being written on `view`, held, is at
/// `pos`: the row of it nearest (above its rows the first, below the
/// last) and the char at `pos.x` there; none with it on no card.
pub fn doc_page_editor_char(page: &DrawnPage, pos: Point<f64, Logical>) -> Option<(usize, usize)> {
    let view = &page.view;
    let PageLaid { x, room, .. } = &page.laid;
    let x = *x;
    let y = page_y(view, pos.y);
    let (k, card) = (view.cards.iter().enumerate()).find(|(_, c)| {
        c.rows
            .iter()
            .any(|(r, _)| matches!(r, DetailRow::Editor { .. }))
    })?;
    let rows: Vec<usize> = (card.rows.iter().enumerate())
        .filter(|(_, (r, _))| matches!(r, DetailRow::Editor { .. }))
        .map(|(i, _)| i)
        .collect();
    let top = f64::from(room.tops[k]);
    let h = f64::from(view.row_h.max(1));
    let i = (rows.iter().copied())
        .find(|&i| y < top + (i + 1) as f64 * h)
        .or(rows.last().copied())?;
    editor_at(card, i, x, pos.x)
}

/// How wide the column is on a page `w` wide.
pub fn doc_column_w(w: i32) -> i32 {
    (w - 2 * PAGE_PAD).clamp(1, PAGE_MAX_W)
}

fn laid(view: &DocPageView) -> PageLaid {
    lay(
        view.rect,
        &view.blocks,
        view.was.as_ref(),
        &view.cards,
        view.row_h,
    )
}

/// `blocks` laid out on a page `rect` with `cards`, their rows `row_h`
/// high; `was` shown till they are.
fn lay(
    r: Rect,
    blocks: &Arc<Vec<DocBlock>>,
    was: Option<&Arc<Vec<DocBlock>>>,
    cards: &[PageCard],
    row_h: i32,
) -> PageLaid {
    let w = doc_column_w(r.size.w);
    let laid = doc_layout::laid_later(blocks, was, w);
    let room = match &laid {
        Ok(laid) => Room::of(cards, row_h, &laid.spans),
        Err(_) => Room::of(&[], 0, &[]),
    };
    PageLaid {
        x: r.loc.x + (r.size.w - w) / 2,
        laid,
        room,
    }
}

/// A file's page as the last frame drew it, laid out: what a press, the
/// pointer over it, or a drag on it answer from (ADR 0007).
#[derive(Clone)]
pub struct DrawnPage {
    pub view: DocPageView,
    laid: PageLaid,
}

impl DrawnPage {
    pub fn of(view: DocPageView) -> DrawnPage {
        let laid = laid(&view);
        DrawnPage { view, laid }
    }
}

// What it was laid out from says what it is: its layout is too much to print.
impl PartialEq for DrawnPage {
    fn eq(&self, other: &Self) -> bool {
        self.view == other.view
    }
}

impl std::fmt::Debug for DrawnPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawnPage")
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

/// How high `blocks` are, all of them, on a page `rect`, and where each of
/// them is down it: what its scrolling and its review's go by. `None` till
/// they are laid out.
pub fn doc_page_spans(
    blocks: &Arc<Vec<DocBlock>>,
    rect: Rect,
    cards: &[PageCard],
    row_h: i32,
) -> Option<(f64, doc_layout::BlockSpans)> {
    let PageLaid { laid, room, .. } = lay(rect, blocks, None, cards, row_h);
    let laid = laid.ok()?;
    let h = laid.h + room.total + 2 * PAGE_PAD;
    Some((f64::from(h), room.spans(&laid.spans)))
}

/// Where each of `cards` is down a page `rect`, top and bottom, as
/// `doc_page_spans` has its blocks: none till it is laid out.
pub fn doc_card_spans(
    blocks: &Arc<Vec<DocBlock>>,
    rect: Rect,
    cards: &[PageCard],
    row_h: i32,
) -> Option<Vec<(i32, i32)>> {
    let PageLaid { laid, room, .. } = lay(rect, blocks, None, cards, row_h);
    laid.ok()?;
    let spans = (room.tops.iter().zip(cards))
        .map(|(&top, card)| (top, top + card.rows.len() as i32 * row_h))
        .collect();
    Some(spans)
}

/// How far down the page, from its content's top, output place `y` is.
fn page_y(view: &DocPageView, y: f64) -> f64 {
    y - f64::from(view.rect.loc.y + PAGE_PAD) + view.top
}

/// What is at `pos` on `view`.
pub fn doc_page_hit(page: &DrawnPage, pos: Point<f64, Logical>) -> Option<DocPageHit> {
    let view = &page.view;
    if !view.rect.to_f64().contains(pos) {
        return None;
    }
    let PageLaid { x, laid, room } = &page.laid;
    let x = *x;
    // What shows till the file is laid out is another's: nothing to press.
    let laid = laid.as_ref().ok()?;
    let y = page_y(view, pos.y);
    let at = Point::from(((pos.x - f64::from(x)) as i32, y.floor() as i32));
    let chip =
        (view.chips.iter().zip(chip_spots(view, x, laid, room))).find(|(_, r)| r.contains(at));
    if let Some((hint, _)) = chip {
        return Some(DocPageHit::Button(hint.button));
    }
    for (rect, piece) in laid.pieces.iter() {
        let rect = Rectangle::new(
            (rect.loc.x, rect.loc.y + room.by(rect.loc.y)).into(),
            rect.size,
        );
        if !rect.contains(at) {
            continue;
        }
        match piece {
            DocPiece::CodeHead { text, .. } if doc_layout::copy_spot(rect).contains(at) => {
                return Some(DocPageHit::Copy(text.clone()));
            }
            DocPiece::Text {
                text,
                runs,
                font,
                bold,
                ..
            } => {
                let along = (at.x - rect.loc.x) as f32;
                if let Some(url) = doc_layout::link_at(text, runs, *font, *bold, along) {
                    return Some(DocPageHit::Link(url.to_owned()));
                }
            }
            _ => {}
        }
    }
    let y_in = |&(top, bottom): &(i32, i32)| f64::from(top) <= y && y < f64::from(bottom);
    let card = (room.tops.iter().zip(&view.cards))
        .position(|(&top, card)| y_in(&(top, top + card.rows.len() as i32 * view.row_h)));
    if let Some(k) = card {
        let card = &view.cards[k];
        let i = ((y - f64::from(room.tops[k])) / f64::from(view.row_h.max(1))) as usize;
        let w = r_w(view, x);
        let row = Rectangle::new(
            (0, room.tops[k] + i as i32 * view.row_h).into(),
            (w, view.row_h).into(),
        );
        let hints: Vec<Hint> = card
            .buttons
            .iter()
            .filter(|(j, _)| *j == i)
            .map(|(_, h)| h.clone())
            .collect();
        let pressed = (card.rows.get(i))
            .map(|(detail, _)| super::repos::page_card_chips(detail, row, &hints))
            .and_then(|chips| (hints.iter().zip(chips)).find(|(_, chip)| chip.contains(at)));
        return Some(match pressed {
            Some((hint, _)) => DocPageHit::Button(hint.button),
            None => DocPageHit::Card(k, i, editor_at(card, i, x, pos.x)),
        });
    }
    let block = room.spans(&laid.spans).iter().position(y_in)?;
    let left = pos.x < f64::from(x);
    match left && view.said.contains(&block) {
        true => Some(DocPageHit::Said(block)),
        false => Some(DocPageHit::Block(block, y)),
    }
}

impl Painter {
    /// File page `view`, in a buffer its size.
    pub(super) fn doc_page(
        &self,
        view: &DocPageView,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let r = view.rect;
        let mut c = Canvas::new(physical(r.size, scale));
        c.fill(0, 0, c.w, c.h, p.elevated);
        let PageLaid { x, laid, room } = laid(view);
        // What shows till the file is laid out is another's: its blocks
        // aren't the ones the marks are on.
        let (laid, marks) = match laid {
            Ok(laid) => (laid, true),
            Err(shown) => (shown, false),
        };
        let px = |v: f64| (v * scale).round() as i32;
        // The column's top, in the buffer's logical pixels.
        let (cx, cy) = (x - r.loc.x, PAGE_PAD - view.top.round() as i32);
        let shown: Range<i32> = -cy..r.size.h - cy;
        let found = match marks {
            true => found(view, &laid, &room),
            false => Vec::new(),
        };
        let at_key = view.find.as_ref().and_then(|f| f.2);
        for (i, (rect, piece)) in laid.pieces.iter().enumerate() {
            let y = rect.loc.y + room.by(rect.loc.y);
            if y + rect.size.h < shown.start || y > shown.end {
                continue;
            }
            let at = Rectangle::new((rect.loc.x + cx, y + cy).into(), rect.size);
            // What the search found on it, tinted under its text.
            if let Some(line) = super::features::doc_text(piece) {
                for f in found.iter().filter(|f| f.on == FoundOn::Piece(i)) {
                    let color = super::search::found_color(p.elevated, at_key == Some(f.key), p);
                    super::features::text_ground(&mut c, at, line, f.range.clone(), color, scale);
                }
            }
            self.doc_piece(&mut c, at, piece, scale, p);
        }
        let spans = room.spans(&laid.spans);
        let span = |b: usize| spans.get(b).map(|&(top, bottom)| (top + cy, bottom - top));
        let w = r_w(view, x);
        for (k, (card, &top)) in view
            .cards
            .iter()
            .zip(&room.tops)
            .enumerate()
            .filter(|_| marks)
        {
            for (i, (row, mark)) in card.rows.iter().enumerate() {
                let y = top + cy + i as i32 * view.row_h;
                if y + view.row_h < 0 || y > r.size.h {
                    continue;
                }
                let at = Rectangle::new((cx, y).into(), (w, view.row_h).into());
                let hints: Vec<Hint> = (card.buttons.iter())
                    .filter(|(j, _)| *j == i)
                    .map(|(_, h)| h.clone())
                    .collect();
                let on = |f: &&Found| matches!(f.on, FoundOn::Card(a, b) if (a, b) == (k, i));
                let tints = (found.iter().filter(on))
                    .map(|f| (f.range.clone(), at_key == Some(f.key)))
                    .collect();
                self.page_card_row(&mut c, (row, *mark), (&hints, tints), at, scale, p);
            }
        }
        let caret = view.caret.filter(|_| marks);
        if let Some(&(top, bottom)) = caret.and_then(|b| laid.spans.get(b)) {
            let bar = f64::from(cx - CARET_GAP - CARET_BAR);
            let rows = block_rows(&laid.pieces, (top, bottom));
            let (y, h) =
                (view.caret_row.and_then(|i| rows.get(i).copied())).unwrap_or((top, bottom - top));
            let top = y + room.by(top) + cy;
            let (w, h) = (f64::from(CARET_BAR), f64::from(h));
            let (x, y) = (px(bar), px(f64::from(top)));
            c.rounded(
                x as f32,
                y as f32,
                px(w) as f32,
                px(h) as f32,
                px(w / 2.0) as f32,
                p.accent,
            );
        }
        if marks {
            let spots = chip_spots(view, x, &laid, &room);
            let spots: Vec<Rect> = (spots.into_iter())
                .map(|r| Rectangle::new((r.loc.x + cx, r.loc.y + cy).into(), r.size))
                .collect();
            self.page_chips(&mut c, &view.chips, &spots, scale, p);
        }
        let said = view.said.iter().filter(|_| marks);
        for (top, _) in said.filter_map(|&b| span(b)) {
            let d = f64::from(SAID_DOT);
            let x = f64::from(cx - SAID_GAP);
            let y = f64::from(top) + (f64::from(body_line()) - d) / 2.0;
            let (x, y, d) = (px(x) as f32, px(y) as f32, px(d) as f32);
            // The other pane's: its card is there.
            c.rounded(x, y, d, d, d / 2.0, p.muted);
        }
        if view.focused {
            c.fill(0, 0, px(f64::from(FOCUS_EDGE)).max(1), c.h, p.accent);
        }
        c.into_buffer(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(md: &str) -> DocPageView {
        DocPageView {
            rect: Rectangle::new((100, 50).into(), (600, 400).into()),
            blocks: Arc::new(crate::text::markdown::blocks(md)),
            was: None,
            top: 0.0,
            caret: None,
            caret_row: None,
            said: vec![1],
            cards: Vec::new(),
            chips: Vec::new(),
            row_h: 20,
            focused: false,
            find: None,
        }
    }

    #[test]
    fn a_place_on_the_page_is_a_block_its_dot_or_a_link() {
        let v = view("# Head\n\nSee [the site](https://x.y) now.\n");
        let (_, spans) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        let x = 100.0 + 32.0;
        let y = |b: usize, off: i32| f64::from(50 + PAGE_PAD + spans[b].0 + off);
        assert!(matches!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((x + 4.0, y(0, 2)))),
            Some(DocPageHit::Block(0, _))
        ));
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((x - 20.0, y(1, 2)))),
            Some(DocPageHit::Said(1))
        );
        let link = (1..400)
            .map(|dx| {
                doc_page_hit(
                    &DrawnPage::of(v.clone()),
                    Point::from((x + f64::from(dx), y(1, 4))),
                )
            })
            .find(|hit| matches!(hit, Some(DocPageHit::Link(_))));
        assert_eq!(link, Some(Some(DocPageHit::Link("https://x.y".into()))));
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((10.0, 10.0))),
            None
        );
    }

    #[test]
    fn a_page_scrolled_down_finds_what_is_under_it_then() {
        let mut v = view("one\n\ntwo\n");
        let (_, spans) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        v.top = f64::from(spans[1].0);
        let hit = doc_page_hit(
            &DrawnPage::of(v.clone()),
            Point::from((300.0, f64::from(50 + PAGE_PAD + 2))),
        );
        assert!(matches!(hit, Some(DocPageHit::Block(1, _))));
    }

    #[test]
    fn a_card_under_a_block_moves_those_after_it_down_and_is_pressed_on() {
        let mut v = view("one\n\ntwo\n");
        v.said.clear();
        let (h, spans) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        let row = (DetailRow::Note("said".into()), RowMark::default());
        v.cards = vec![PageCard {
            block: Some(0),
            rows: vec![row.clone(), row],
            buttons: Vec::new(),
        }];
        let room = 2 * v.row_h + 2 * CARD_GAP;
        let (h2, moved) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        assert_eq!(h2, h + f64::from(room));
        assert_eq!(moved[0], spans[0]);
        assert_eq!(moved[1], (spans[1].0 + room, spans[1].1 + room));
        let cards = doc_card_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        assert_eq!(
            cards,
            [(spans[0].1 + CARD_GAP, spans[0].1 + CARD_GAP + 2 * v.row_h)]
        );
        let y = f64::from(50 + PAGE_PAD + cards[0].0 + 2);
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((300.0, y))),
            Some(DocPageHit::Card(0, 0, None))
        );
        let y = f64::from(50 + PAGE_PAD + moved[1].0 + 2);
        assert!(matches!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((300.0, y))),
            Some(DocPageHit::Block(1, _))
        ));
    }

    #[test]
    fn a_cards_button_is_pressed_where_it_is_drawn() {
        let mut v = view("one\n");
        let hint = Hint {
            button: ReposButton::DropOutdated,
            label: "Drop 1 outdated".into(),
            key: String::new(),
            disabled: None,
            style: Default::default(),
        };
        let head = DetailRow::Note("Comments on lines no longer in the file".into());
        v.cards = vec![PageCard {
            block: None,
            rows: vec![(head.clone(), RowMark::default())],
            buttons: vec![(0, hint.clone())],
        }];
        let PageLaid { x, room, .. } = laid(&v);
        let w = r_w(&v, x);
        let row = Rectangle::new((0, room.tops[0]).into(), (w, v.row_h).into());
        let chip = super::super::repos::page_card_chips(&head, row, &[hint])[0];
        let on = |px: i32, py: i32| {
            let pos = Point::from((f64::from(x + px), f64::from(50 + PAGE_PAD + py)));
            doc_page_hit(&DrawnPage::of(v.clone()), pos)
        };
        let (cx, cy) = (chip.loc.x + chip.size.w / 2, chip.loc.y + chip.size.h / 2);
        assert_eq!(
            on(cx, cy),
            Some(DocPageHit::Button(ReposButton::DropOutdated))
        );
        assert_eq!(on(2, cy), Some(DocPageHit::Card(0, 0, None)));
    }

    #[test]
    fn the_carets_chips_are_pressed_where_drawn_right_of_its_block() {
        let mut v = view("one\n\ntwo\n");
        let hint = |button: ReposButton| Hint {
            button,
            label: button.label().into(),
            key: String::new(),
            disabled: None,
            style: Default::default(),
        };
        v.caret = Some(1);
        v.chips = vec![hint(ReposButton::Comment), hint(ReposButton::CopyLines)];
        let PageLaid { x, laid, room } = laid(&v);
        let Ok(laid) = laid else {
            panic!("not laid out")
        };
        let spots = chip_spots(&v, x, &laid, &room);
        assert_eq!(spots.len(), 2);
        let (_, spans) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        // On the caret's block, past the column's text.
        assert!(spots[0].loc.y >= spans[1].0 && spots[0].loc.y < spans[1].1);
        assert!(spots[0].loc.x < spots[1].loc.x);
        let at = |r: Rect| {
            let c = (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
            Point::from((f64::from(x + c.0), f64::from(50 + PAGE_PAD + c.1)))
        };
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), at(spots[0])),
            Some(DocPageHit::Button(ReposButton::Comment))
        );
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), at(spots[1])),
            Some(DocPageHit::Button(ReposButton::CopyLines))
        );
        // Inside the page, wide or narrow.
        assert!(x + spots[1].loc.x + spots[1].size.w <= v.rect.loc.x + v.rect.size.w);
        v.chips.clear();
        assert!(matches!(
            doc_page_hit(&DrawnPage::of(v.clone()), at(spots[0])),
            Some(DocPageHit::Block(1, _)) | None
        ));
    }

    #[test]
    fn a_press_on_the_comment_being_written_finds_its_row_and_char() {
        let mut v = view("one\n");
        v.said.clear();
        let editor = |text: &str, first: bool| DetailRow::Editor {
            text: text.into(),
            caret: None,
            selection: 0..0,
            first,
            last: !first,
            within: None,
        };
        let plain = RowMark::default();
        v.cards = vec![PageCard {
            block: Some(0),
            rows: vec![
                (DetailRow::Note("Your comment".into()), plain),
                (editor("abcdef", true), plain),
                (editor("ghijkl", false), plain),
                (DetailRow::Note("Enter saves".into()), plain),
            ],
            buttons: Vec::new(),
        }];
        let PageLaid { x, room, .. } = laid(&v);
        let y = |i: i32| f64::from(50 + PAGE_PAD + room.tops[0] + i * v.row_h + 2);
        let far = f64::from(x + 400);
        // Its second row, past its text: the end.
        let hit = doc_page_hit(&DrawnPage::of(v.clone()), Point::from((far, y(2))));
        let Some(DocPageHit::Card(0, 2, Some((1, col)))) = hit else {
            panic!("{hit:?}");
        };
        assert!(col >= 6);
        // Its start, on the first.
        let hit = doc_page_hit(&DrawnPage::of(v.clone()), Point::from((f64::from(x), y(1))));
        assert_eq!(hit, Some(DocPageHit::Card(0, 1, Some((0, 0)))));
        // Off its rows, on its card: no char.
        assert_eq!(
            doc_page_hit(&DrawnPage::of(v.clone()), Point::from((far, y(0)))),
            Some(DocPageHit::Card(0, 0, None))
        );
        // Held below it, the last row; above it, the first.
        assert_eq!(
            doc_page_editor_char(&DrawnPage::of(v.clone()), Point::from((f64::from(x), y(9)))),
            Some((1, 0))
        );
        assert_eq!(
            doc_page_editor_char(
                &DrawnPage::of(v.clone()),
                Point::from((f64::from(x), y(-3)))
            ),
            Some((0, 0))
        );
    }

    #[test]
    fn the_search_finds_down_the_page_in_its_text_and_its_cards() {
        let mut v = view("one cat\n\ntwo cat cat\n");
        let row = |text: &str| {
            let comment = DetailRow::Comment {
                text: text.into(),
                first: false,
                last: true,
                tone: None,
                within: None,
            };
            (comment, RowMark::default())
        };
        v.cards = vec![PageCard {
            block: Some(0),
            rows: vec![
                (DetailRow::Note("Your comment".into()), RowMark::default()),
                row("a Cat"),
            ],
            buttons: Vec::new(),
        }];
        v.find = Some(("cat".into(), false, None));
        let found = doc_page_found(&v);
        let keys: Vec<_> = found.iter().map(|(k, _)| (k.card, k.nth)).collect();
        // The first block's, its card's, then the second block's two.
        assert_eq!(keys, [(None, 0), (Some(0), 0), (None, 1), (None, 2)]);
        assert!(found.windows(2).all(|w| w[0].1 <= w[1].1));
        // Smart case: a capital finds only capitals.
        v.find = Some(("Cat".into(), false, None));
        assert_eq!(doc_page_found(&v).len(), 1);
        v.find = None;
        assert!(doc_page_found(&v).is_empty());
    }

    #[test]
    fn cards_on_no_block_go_first_and_move_every_block() {
        let mut v = view("one\n");
        let (_, spans) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        v.cards = vec![PageCard {
            block: None,
            rows: vec![(DetailRow::Note("file".into()), RowMark::default())],
            buttons: Vec::new(),
        }];
        let (_, moved) = doc_page_spans(&v.blocks, v.rect, &v.cards, v.row_h).unwrap();
        assert_eq!(moved[0].0, spans[0].0 + v.row_h + 2 * CARD_GAP);
    }
}
