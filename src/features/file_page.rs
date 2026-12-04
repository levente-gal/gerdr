//! A file's page (GLOSSARY "File's page"): what a file's tab shows of its
//! review on the page in each `DocMode`, worked out in one place. The
//! review draws the rows (`DiffView::page_cards`, `hidden_cards`); this
//! says which of them are the page's cards, where its dots go, which block
//! its caret is in, what chips sit on it, and what Up and Down go between.
//!
//! In Preview the page holds the review's comments: its cards show them
//! all, and only drafts get a dot. In Split each pane shows the comments
//! written in it: the page's cards are those written on the page, and its
//! dots are for the review's own. Review hides the page.

use crate::{
    chrome::{self, Hint, PageCard},
    features::doc_tab::DocMode,
    git::diff_view::{Ctx, DiffView},
    git::repos::review::MadeIn,
    text::doc_page::{self, DocPage},
    text::markdown::DocBlock,
};

/// What a page card (GLOSSARY "Page card") is of: a row of the review, or
/// a comment the review doesn't show (in Split, one written on the page).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardOf {
    Row(usize),
    Comment(usize),
    /// The comment being written.
    Draft,
}

/// What the page keeps in view as the caret moves: a block, by its index,
/// or a card, by its index among the page's cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Block(usize),
    Card(usize),
}

/// How the tab shows its file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shows {
    pub mode: DocMode,
    /// The page has the keys: in Preview, or in Split pressed on last.
    pub on_page: bool,
    /// The file is only read: no dots.
    pub only_read: bool,
}

/// What a file's page shows, as `project` works it out.
#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    /// Its page cards, in the order the review's rows have them.
    pub cards: Vec<PageCard>,
    /// What each card is of.
    pub card_of: Vec<CardOf>,
    /// What can be done to the caret's block, on it at the right: as the
    /// review offers on its cursor's lines. None while the review has the
    /// keys or a comment is being written.
    pub chips: Vec<Hint>,
    /// How high a card's row is.
    pub row_h: i32,
    /// The block the review's caret is in, and its row there (a code
    /// block's line, a table's row; none, all of it).
    pub caret: Option<usize>,
    pub caret_row: Option<usize>,
    /// The blocks that get a dot, with what their comments say.
    pub said: Vec<(usize, String)>,
    /// What the page keeps in view: on a card, the card.
    pub follow: Option<Spot>,
}

/// Which pane a comment written now is of, and which pane's comments the
/// review hides: in Split each pane shows those written in it.
pub(crate) fn sides(shows: Shows) -> (MadeIn, Option<MadeIn>) {
    let made_in = match shows.on_page {
        true => MadeIn::Preview,
        false => MadeIn::Source,
    };
    let hidden = (shows.mode == DocMode::Split).then_some(MadeIn::Preview);
    (made_in, hidden)
}

/// What `doc`'s page shows of `diff` as `shows` says, its cards' rows
/// `row_h` high. `diff` has its sides set as `sides` says.
pub(crate) fn project(diff: &DiffView, doc: &DocPage, shows: Shows, ctx: &Ctx, row_h: i32) -> Page {
    let (cards, card_of) = cards(diff, doc, shows.mode, ctx);
    let caret = caret(diff, doc);
    // Putting lines back only makes sense on the source.
    let chips = match shows.on_page && diff.editing.is_none() {
        true => (diff.cursor_buttons(&ctx.permits).into_iter())
            .filter(|h| h.button != chrome::ReposButton::Restore)
            .collect(),
        false => Vec::new(),
    };
    // On a card, the caret is the card's: past the blocks.
    let card = match shows.mode {
        DocMode::Preview => (diff.cursor_row())
            .and_then(|row| {
                (card_of.iter()).rposition(|of| matches!(of, CardOf::Row(r) if *r <= row))
            })
            .filter(|_| caret.is_none()),
        // The comment being written, written on the page.
        _ => card_of.iter().position(|of| *of == CardOf::Draft),
    };
    Page {
        cards,
        card_of,
        chips,
        row_h,
        caret,
        caret_row: caret_row(diff, doc, caret),
        said: said(diff, doc, shows),
        follow: card.map(Spot::Card).or(caret.map(Spot::Block)),
    }
}

/// The page cards of `diff` on `doc`'s page in `mode`, and what each is
/// of: in Preview the review's comment rows, in Split those written on the
/// page, which the review hides; in Review none.
fn cards(diff: &DiffView, doc: &DocPage, mode: DocMode, ctx: &Ctx) -> (Vec<PageCard>, Vec<CardOf>) {
    // The row in each card the button dropping those on lines gone goes
    // on, if on one.
    let drop = diff.outdated_button();
    let cards: Vec<(Option<usize>, CardOf, _, Option<usize>)> = match mode {
        DocMode::Preview => (diff.page_cards(ctx).into_iter())
            .map(|(line, row, rows)| {
                let at = drop.as_ref().map(|(at, _)| *at);
                let at = at.filter(|at| (row..row + rows.len()).contains(at));
                (line, CardOf::Row(row), rows, at.map(|at| at - row))
            })
            .collect(),
        DocMode::Split => (diff.hidden_cards(MadeIn::Preview, ctx).into_iter())
            .map(|(line, c, rows, heads)| {
                let of = c.map_or(CardOf::Draft, CardOf::Comment);
                (line, of, rows, heads.then_some(0))
            })
            .collect(),
        DocMode::Review => Vec::new(),
    };
    let hint = diff.drop_hint();
    let card_of = cards.iter().map(|(_, of, _, _)| *of).collect();
    let cards = (cards.into_iter())
        .map(|(line, of, rows, at)| {
            // The review's buttons on the same rows; on the comment being
            // written in a card the review doesn't show (Split), its own,
            // under it.
            let mut buttons: Vec<(usize, Hint)> = match of {
                CardOf::Row(r) => diff.card_buttons(r..r + rows.len(), &ctx.permits),
                _ if rows
                    .iter()
                    .any(|(r, _)| matches!(r, chrome::DetailRow::Editor { .. })) =>
                {
                    let last = rows.len().saturating_sub(1);
                    (diff.editor_buttons().into_iter())
                        .map(|h| (last, h))
                        .collect()
                }
                _ => Vec::new(),
            };
            buttons.extend(at.map(|at| (at, hint.clone())));
            PageCard {
                block: line.and_then(|line| doc_page::pick_block(&doc.lines, line)),
                rows,
                buttons,
            }
        })
        .collect();
    (cards, card_of)
}

/// The block of `doc`'s page `diff`'s caret is in.
pub(crate) fn caret(diff: &DiffView, doc: &DocPage) -> Option<usize> {
    diff.cursor_line()
        .and_then(|line| doc_page::pick_block(&doc.lines, line))
}

/// The row of block `caret` of `doc`'s page `diff`'s caret is on: a code
/// block's line or a table's row; none, all of it.
fn caret_row(diff: &DiffView, doc: &DocPage, caret: Option<usize>) -> Option<usize> {
    let b = caret?;
    let &(first, last) = doc.lines.get(b)?;
    let line = diff.cursor_line()?.clamp(first, last);
    block_row(doc.blocks.get(b), (first, last), line)
}

/// The blocks of `doc`'s page with comments that get a dot, with what
/// they say.
fn said(diff: &DiffView, doc: &DocPage, shows: Shows) -> Vec<(usize, String)> {
    // In Split, the page's dots are for the review's own comments: its
    // cards show its.
    let side = (shows.mode == DocMode::Split).then_some(MadeIn::Source);
    // In Preview, its cards show the comments: only drafts get a dot.
    let comments = match (shows.only_read, shows.mode) {
        (true, _) => Vec::new(),
        (false, DocMode::Preview) => diff.draft_lines(),
        (false, _) => diff.comment_lines(side),
    };
    let mut said: Vec<(usize, String)> = Vec::new();
    for (line, text) in comments {
        let Some(b) = doc_page::pick_block(&doc.lines, line) else {
            continue;
        };
        match said.iter_mut().find(|(at, _)| *at == b) {
            Some((_, all)) => {
                all.push_str("\n\n");
                all.push_str(&text);
            }
            None => said.push((b, text)),
        }
    }
    said
}

/// The diff rows Up and Down go between on `doc`'s page in `mode`, first
/// and last: each block's lines, each line of a code block or table on its
/// own, and in Preview each comment's heading.
pub(crate) fn stops(diff: &DiffView, doc: &DocPage, mode: DocMode) -> Vec<(usize, usize)> {
    let blocks = &doc.blocks;
    let lines = (doc.lines.iter().enumerate()).flat_map(|(b, &(first, last))| {
        let each = matches!(
            blocks.get(b),
            Some(DocBlock::Code { .. } | DocBlock::Table { .. })
        );
        // Not a code block's fences, nor a table's rule under its head.
        let skip = |n: usize| block_row(blocks.get(b), (first, last), n).is_none();
        match each {
            true => (first..=last)
                .filter(|&n| !skip(n))
                .map(|n| (n, n))
                .collect(),
            false => vec![(first, last)],
        }
    });
    let mut stops: Vec<(usize, usize)> = lines
        .filter_map(|(first, last)| {
            let a = diff.row_of_line(first)?;
            // Its last line that is a row, else its first.
            let b = (first..=last).rev().find_map(|n| diff.row_of_line(n));
            Some((a, b.unwrap_or(a).max(a)))
        })
        // In Split the review shows its own comments, not the page.
        .chain(match mode {
            DocMode::Preview => diff.comment_heads().into_iter().map(|r| (r, r)).collect(),
            _ => Vec::new(),
        })
        .collect();
    stops.sort_unstable();
    stops.dedup();
    stops
}

/// Which row source line `n` of `block`, on lines `first` to `last`, is
/// painted as: a code block's line, a table's row. `None` for a code
/// block's fence, a table's rule, and other blocks' lines.
fn block_row(block: Option<&DocBlock>, (first, last): (usize, usize), n: usize) -> Option<usize> {
    match block? {
        DocBlock::Code { lines, .. } => {
            // Fenced: more lines in the file than the code has.
            let fenced = usize::from(last + 1 - first > lines.len());
            let i = n.checked_sub(first + fenced)?;
            (i < lines.len()).then_some(i)
        }
        DocBlock::Table { .. } => match n - first {
            0 => Some(0),
            1 => None,
            k => Some(k - 1),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::diff::LineKind;
    use crate::git::diff_view::tests::{changes, comment, ctx, sections, view};

    /// `a.rs` as a page: a heading on line 1, a paragraph on line 3.
    fn doc() -> DocPage {
        let mut doc = DocPage::default();
        doc.set_text(Ok("# a\n\nd\n"), None);
        assert_eq!(doc.lines.as_slice(), [(1, 1), (3, 3)]);
        doc
    }

    /// The review's comment on `d`, and the page's on `a`; the caret on `d`.
    /// The page `mode` shows, the page with the keys or not.
    fn projected(mode: DocMode, on_page: bool) -> (Page, Vec<(usize, usize)>) {
        let changes = changes();
        let sections = sections(&changes);
        let ctx = ctx(&sections);
        let mut on_page_comment = comment(Some((LineKind::Context, 1, "a")), "page's", None);
        on_page_comment.made_in = MadeIn::Preview;
        let review_comment = comment(Some((LineKind::Context, 3, "d")), "review's", None);
        let mut diff = view(vec![review_comment, on_page_comment], &changes);
        let shows = Shows {
            mode,
            on_page,
            only_read: false,
        };
        let (made_in, hidden) = sides(shows);
        diff.made_in = made_in;
        diff.set_hidden(hidden, &ctx);
        diff.caret_to(diff.row_of_line(3).unwrap(), 0, &ctx);
        let doc = doc();
        let page = project(&diff, &doc, shows, &ctx, 20);
        let stops = stops(&diff, &doc, mode);
        (page, stops)
    }

    #[test]
    fn preview_cards_every_comment_and_dots_only_drafts() {
        let (page, stops) = projected(DocMode::Preview, true);
        assert_eq!(page.cards.len(), 2);
        assert!(page.card_of.iter().all(|of| matches!(of, CardOf::Row(_))));
        let blocks: Vec<_> = page.cards.iter().map(|c| c.block).collect();
        assert_eq!(blocks, [Some(0), Some(1)]);
        assert!(page.said.is_empty());
        assert_eq!(page.caret, Some(1));
        assert_eq!(page.follow, Some(Spot::Block(1)));
        // Up and Down stop on the comments' headings too.
        assert_eq!(stops.len(), 4, "{stops:?}");
    }

    #[test]
    fn review_hides_the_page() {
        let (page, stops) = projected(DocMode::Review, false);
        assert!(page.cards.is_empty() && page.chips.is_empty());
        // Its dots, were it shown, would be every comment's.
        let dots: Vec<usize> = page.said.iter().map(|(b, _)| *b).collect();
        assert_eq!(dots, [0, 1]);
        assert_eq!(stops.len(), 2, "{stops:?}");
    }

    #[test]
    fn split_cards_the_pages_comments_and_dots_the_reviews() {
        for on_page in [true, false] {
            let (page, stops) = projected(DocMode::Split, on_page);
            assert_eq!(page.card_of, [CardOf::Comment(1)], "{on_page}");
            assert_eq!(page.cards[0].block, Some(0));
            let dots: Vec<usize> = page.said.iter().map(|(b, _)| *b).collect();
            assert_eq!(dots, [1]);
            assert_eq!(page.follow, Some(Spot::Block(1)));
            // No headings: the review shows its own comments.
            assert_eq!(stops.len(), 2, "{stops:?}");
        }
    }

    #[test]
    fn chips_show_only_with_the_page_holding_the_keys() {
        let (page, _) = projected(DocMode::Split, false);
        assert!(page.chips.is_empty());
        let (page, _) = projected(DocMode::Split, true);
        assert!(!page.chips.is_empty());
        assert!(
            (page.chips.iter()).all(|h| h.button != chrome::ReposButton::Restore),
            "{:?}",
            page.chips
        );
    }

    #[test]
    fn a_code_blocks_fences_and_a_tables_rule_are_no_rows() {
        let code = |n: usize| DocBlock::Code {
            lang: None,
            lines: (0..n).map(|i| i.to_string()).collect(),
            syntax: Vec::new(),
        };
        // Fenced on lines 10 and 14: code on 11 to 13.
        let fenced = code(3);
        let rows: Vec<_> = (10..=14)
            .map(|n| block_row(Some(&fenced), (10, 14), n))
            .collect();
        assert_eq!(rows, [None, Some(0), Some(1), Some(2), None]);
        // Not closed at the file's end: only its opening fence.
        let rows: Vec<_> = (10..=13)
            .map(|n| block_row(Some(&fenced), (10, 13), n))
            .collect();
        assert_eq!(rows, [None, Some(0), Some(1), Some(2)]);
        // Indented: every line is code.
        let rows: Vec<_> = (10..=11)
            .map(|n| block_row(Some(&code(2)), (10, 11), n))
            .collect();
        assert_eq!(rows, [Some(0), Some(1)]);
        let table = DocBlock::Table {
            align: Vec::new(),
            rows: Vec::new(),
        };
        let rows: Vec<_> = (18..=21)
            .map(|n| block_row(Some(&table), (18, 21), n))
            .collect();
        assert_eq!(rows, [Some(0), None, Some(1), Some(2)]);
        assert_eq!(block_row(Some(&DocBlock::Rule), (1, 1), 1), None);
    }

    #[test]
    fn each_pane_writes_its_own_and_split_hides_the_pages() {
        let shows = |mode, on_page| Shows {
            mode,
            on_page,
            only_read: false,
        };
        assert_eq!(
            sides(shows(DocMode::Preview, true)),
            (MadeIn::Preview, None)
        );
        assert_eq!(sides(shows(DocMode::Review, false)), (MadeIn::Source, None));
        assert_eq!(
            sides(shows(DocMode::Split, true)),
            (MadeIn::Preview, Some(MadeIn::Preview))
        );
        assert_eq!(
            sides(shows(DocMode::Split, false)),
            (MadeIn::Source, Some(MadeIn::Preview))
        );
    }
}
