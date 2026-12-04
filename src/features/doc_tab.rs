//! A feature stage's file in a tab of its own: flat across the tab, not a
//! popup. The tab (`TabKind::Review`) shows the file rendered, its review,
//! or the two side by side (`DocMode::choices`); it opens on the page, where
//! the file is read and commented on as drawn. The switch in the header and
//! Ctrl+Shift+V move between them. It is the same review as ever
//! (`WorktreeDiff`, painted by the repositories panel's own `ReposLayers`),
//! and the file's page (`doc_page`) is painted by gerdr where the flat panel
//! leaves a hole (`ReposLayout::page`).
//!
//! The review owns the keys, but in Preview, where the page scrolls by them
//! and only what acts on the file reaches the review (`page_key`). A click
//! on a block of the page puts the review's caret on the line clicked, and
//! the two scroll together, each standing with the line of the file the
//! other has at its top (`DiffView::top_line`); a caret moved off the page
//! moves the page as little as shows its block. The gap between them drags
//! their split, kept in `state.json`.
//!
//! The tab is saved and comes back on its file and mode; one whose feature
//! is gone doesn't. Esc goes back to the feature's tab and closes the
//! file's, but for one with a comment being written.

use std::path::Path;

use serde::{Deserialize, Serialize};
use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};
use std::time::Instant;

use crate::{
    Drag, Gerdr, Tab, TabKind,
    chat::plan_review,
    chrome::{
        self, DOCK_MIN_WIDTH, DOCK_SHARE_MAX, DOCK_SHARE_MIN, DetailView, DocPageHit, DocPageView,
        Hint, ModeSwitch, PageCard, Rect, ReposView,
    },
    features::page_search::{self, SEARCH_KEYS, SearchCtx, SearchKey},
    features::stages::doc_review::{self, DocFile, Failed},
    git::repos::review::{self, MadeIn, Review},
    git::worktrees::diff::{ChatPlanOf, DRAFT_OPEN, DocOf, Env, Shown, WorktreeDiff},
    text::doc_page::{self, DocPage},
    text::markdown::DocBlock,
    ui::scroll::Motion,
    ui::text_field::Edit,
    ui::tooltip::Tooltip,
};

/// The key going round a file's tab's modes.
pub const PREVIEW_KEY: &str = "Ctrl+Shift+V";

/// How far, in lines, the review may move before its page follows.
const SCROLL_STILL: f64 = 0.01;
/// How far a line key moves the page, in logical pixels; a page key moves
/// it a page less this.
const LINE_STEP: f64 = 40.0;

/// What a file's tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DocMode {
    /// The file rendered, with the page holding the keys.
    #[default]
    Preview,
    /// Its review across the tab.
    Review,
    /// The two side by side, the review holding the keys.
    Split,
}

impl DocMode {
    /// All of them, in the order the switch shows them.
    pub const ALL: [DocMode; 3] = [DocMode::Preview, DocMode::Review, DocMode::Split];

    /// What the switch calls it.
    pub fn label(self) -> &'static str {
        match self {
            DocMode::Preview => "Preview",
            DocMode::Review => "Review",
            DocMode::Split => "Split",
        }
    }

    /// What `file`'s tab can show, in the order the switch shows them: a
    /// file the user reads or comments on has all, a list of changes only
    /// its review.
    pub fn choices(file: DocFile) -> &'static [DocMode] {
        match file {
            DocFile::Stage(_)
            | DocFile::ChatPlan(_)
            | DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_) => &DocMode::ALL,
            DocFile::PlanChanges | DocFile::DraftChanges(..) | DocFile::Suggestions => {
                &[DocMode::Review]
            }
        }
    }

    /// The next one round of `file`'s, on an output `wide` enough for Split
    /// or not.
    pub fn next(self, file: DocFile, wide: bool) -> DocMode {
        let round: Vec<DocMode> = (Self::choices(file).iter().copied())
            .filter(|m| wide || *m != DocMode::Split)
            .collect();
        let at = round.iter().position(|m| *m == self);
        at.map_or(round[0], |at| round[(at + 1) % round.len()])
    }

    /// What a new tab of `file` opens on: its page, read and commented on
    /// as it is drawn; a list of changes, its review.
    pub fn default_for(file: DocFile) -> DocMode {
        match file {
            DocFile::Stage(_)
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_)
            | DocFile::ChatPlan(_)
            | DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings => DocMode::Preview,
            DocFile::PlanChanges | DocFile::DraftChanges(..) | DocFile::Suggestions => {
                DocMode::Review
            }
        }
    }

    /// This one as `file`'s tab can show it: a tab saved on a mode it no
    /// longer has comes back on what it opens on.
    pub fn of(self, file: DocFile) -> DocMode {
        match Self::choices(file).contains(&self) {
            true => self,
            false => Self::default_for(file),
        }
    }
}

/// A file's tab, saved with the tabs (see `TabRecord`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocRecord {
    pub file: DocFile,
    pub mode: DocMode,
}

/// Which of a file's tab's panes has the keys in Split: the one pressed
/// on last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Review,
    Page,
}

/// What a page's card is of: a row of the review, or a comment the review
/// doesn't show (in Split, one written on the page).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardOf {
    Row(usize),
    Comment(usize),
    /// The comment being written.
    Draft,
}

/// What a file's tab holds beyond any tab's own.
pub struct ReviewTab {
    pub mode: DocMode,
    pub wd: WorktreeDiff,
    /// Where the file's page goes, as the view was laid out last: none in
    /// Review, where it hides.
    pub page: Option<Rect>,
    pub doc: DocPage,
    /// The block of the page the review's caret was in last: the page shows
    /// one it moved to.
    caret: Option<usize>,
    /// Closed by the user: it goes with its panes (see `Gerdr::prune`).
    pub closing: bool,
    /// The line of the file to show first, once its page is laid out.
    pub goto: Option<f64>,
    /// Its review's comment cards on the page, as they were last drawn:
    /// none in Review.
    cards: Vec<PageCard>,
    /// How high a card's row is.
    row_h: i32,
    /// What each card is of.
    card_of: Vec<CardOf>,
    /// What can be done to the caret's block, on it at the right: as the
    /// review offers on its cursor's lines. None while the review has
    /// the keys or a comment is being written.
    chips: Vec<Hint>,
    /// The pane with the keys, in Split.
    pub focus: Pane,
    /// The page's search, open: Review's is the review's own.
    pub search: Option<page_search::Search>,
}

impl ReviewTab {
    pub fn new(wd: WorktreeDiff, mode: DocMode) -> Self {
        ReviewTab {
            mode,
            wd,
            page: None,
            doc: DocPage::default(),
            caret: None,
            closing: false,
            goto: None,
            cards: Vec::new(),
            row_h: 0,
            card_of: Vec::new(),
            chips: Vec::new(),
            focus: Pane::Review,
            search: None,
        }
    }

    /// Whether its page has the keys: in Preview, or in Split pressed on.
    fn on_page(&self) -> bool {
        match self.mode {
            DocMode::Preview => true,
            DocMode::Split => self.focus == Pane::Page,
            DocMode::Review => false,
        }
    }

    /// How high its page is, and where each block is down it, with the
    /// cards' room: none till it is laid out.
    fn spans(&self, rect: Rect) -> Option<(f64, std::rc::Rc<Vec<(i32, i32)>>)> {
        chrome::doc_page_spans(&self.doc.blocks, rect, &self.cards, self.row_h)
    }

    /// The diff rows Up and Down go between on its page, first and last:
    /// each block's lines, each line of a code block or table on its own,
    /// and each comment's heading.
    fn page_stops(&self) -> Vec<(usize, usize)> {
        let diff = &self.wd.diff;
        let blocks = &self.doc.blocks;
        let lines = (self.doc.lines.iter().enumerate()).flat_map(|(b, &(first, last))| {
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
            .chain(match self.mode {
                DocMode::Preview => diff.comment_heads().into_iter().map(|r| (r, r)).collect(),
                _ => Vec::new(),
            })
            .collect();
        stops.sort_unstable();
        stops.dedup();
        stops
    }
}

// A diff is too much to print with a tab.
impl std::fmt::Debug for ReviewTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewTab")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// What a key does in Preview: moves the page, goes on to the review (only
/// what acts on the file), or nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageKey {
    /// The caret to the next block or card, down positive.
    Step(i32),
    /// By as many pages.
    Pages(f64),
    /// To its top, or (`true`) its end.
    End(bool),
    Review,
    Nothing,
}

/// What `sym` does in Preview: the caret goes block by block, the page
/// scrolls by the keys a browser's does, and the rest act on the file as in
/// its review, but for its search: the page has its own, which takes its
/// keys first (`Gerdr::doc_search_key`); with it closed, its `n` and Tab
/// do nothing here.
pub fn page_key(mods: &ModifiersState, sym: Keysym) -> PageKey {
    let shift = mods.shift;
    let plain = !mods.ctrl && !mods.alt && !mods.logo;
    match sym {
        _ if !plain => match (mods.ctrl, sym) {
            (true, Keysym::f | Keysym::F) => PageKey::Nothing,
            (true, Keysym::d) if !shift => PageKey::Pages(0.5),
            (true, Keysym::u) if !shift => PageKey::Pages(-0.5),
            _ => PageKey::Review,
        },
        Keysym::Up | Keysym::KP_Up | Keysym::k if !shift => PageKey::Step(-1),
        Keysym::Down | Keysym::KP_Down | Keysym::j if !shift => PageKey::Step(1),
        Keysym::Page_Up | Keysym::KP_Page_Up => PageKey::Pages(-1.0),
        Keysym::Page_Down | Keysym::KP_Page_Down => PageKey::Pages(1.0),
        Keysym::space => PageKey::Pages(if shift { -1.0 } else { 1.0 }),
        Keysym::Home | Keysym::KP_Home => PageKey::End(false),
        Keysym::End | Keysym::KP_End => PageKey::End(true),
        Keysym::slash | Keysym::n | Keysym::Tab | Keysym::ISO_Left_Tab => PageKey::Nothing,
        _ => PageKey::Review,
    }
}

/// The review's share of the tab's width in `mode`: none in Preview, all
/// of it in Review or on an output too narrow for Split, `split` in Split.
pub fn detail_share(mode: DocMode, wide: bool, split: f64) -> f64 {
    match mode {
        DocMode::Preview => 0.0,
        DocMode::Review => 1.0,
        DocMode::Split if wide => split.clamp(DOCK_SHARE_MIN, DOCK_SHARE_MAX),
        DocMode::Split => 1.0,
    }
}

/// The switch of `file`'s tab: Split only on an output `wide` enough. None
/// with nothing to go to.
pub fn mode_switch(file: DocFile, mode: DocMode, wide: bool) -> Option<ModeSwitch> {
    let shown = (DocMode::choices(file).iter().copied())
        .filter(|m| wide || *m != DocMode::Split || mode == DocMode::Split);
    let shown: Vec<DocMode> = shown.collect();
    (shown.len() > 1).then(|| ModeSwitch {
        labels: shown.iter().map(|m| m.label().to_owned()).collect(),
        on: shown.iter().position(|m| *m == mode).unwrap_or(0),
    })
}

/// The block of `tab`'s page its review's caret is in, and those with
/// comments with what they say, by their index among its blocks.
fn page_marks(tab: &ReviewTab) -> (Option<usize>, Vec<(usize, String)>) {
    let lines = &tab.doc.lines;
    let caret = (tab.wd.diff.cursor_line()).and_then(|line| doc_page::pick_block(lines, line));
    // In Split, the page's dots are for the review's own comments: its
    // cards show its.
    let side = (tab.mode == DocMode::Split).then_some(MadeIn::Source);
    // In Preview, its cards show the comments: only drafts get a dot.
    let comments = match (tab.wd.doc().is_some_and(DocOf::only_read), tab.mode) {
        (true, _) => Vec::new(),
        (false, DocMode::Preview) => tab.wd.diff.draft_lines(),
        (false, _) => tab.wd.diff.comment_lines(side),
    };
    let mut said: Vec<(usize, String)> = Vec::new();
    for (line, text) in comments {
        let Some(b) = doc_page::pick_block(lines, line) else {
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
    (caret, said)
}

/// The row of block `caret` of `tab`'s page its caret is on: a code
/// block's line or a table's row; none, all of it.
fn caret_row(tab: &ReviewTab, caret: Option<usize>) -> Option<usize> {
    let b = caret?;
    let &(first, last) = tab.doc.lines.get(b)?;
    let line = tab.wd.diff.cursor_line()?.clamp(first, last);
    block_row(tab.doc.blocks.get(b), (first, last), line)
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

impl Gerdr {
    /// The file's tab showing, if the shown tab is one.
    pub(crate) fn review_tab(&self) -> Option<&ReviewTab> {
        self.tab()?.review()
    }

    /// `review_tab`, to change.
    pub(crate) fn review_tab_mut(&mut self) -> Option<&mut ReviewTab> {
        let ws = self.workspaces.get_mut(self.active_workspace)?;
        ws.tabs.get_mut(ws.active_tab)?.review_mut()
    }

    /// What the mode switch's click means at index `i` of what it shows.
    pub(crate) fn doc_mode_at(&self, i: usize) -> Option<DocMode> {
        let label = self.doc_tab_view()?.modes?.labels.get(i)?.clone();
        DocMode::ALL.into_iter().find(|m| m.label() == label)
    }

    /// Whether the output has room for the review beside its page.
    pub(crate) fn doc_wide(&self) -> bool {
        self.output_size().w >= DOCK_MIN_WIDTH
    }

    /// What the review's views and keys need of the chrome in `mode`. Its
    /// columns are those it shows in, so going to Preview and back doesn't
    /// wrap its comments anew.
    pub(crate) fn doc_env(&self, mode: DocMode) -> Env {
        let area = self.content_rect();
        let share = match mode {
            DocMode::Preview => 1.0,
            _ => detail_share(mode, self.doc_wide(), self.doc_share),
        };
        let (left, _, right) = chrome::split_rects(area, share);
        // Its comments show on the page too: they wrap to fit its column.
        let page = match mode {
            DocMode::Preview => area,
            _ => right,
        };
        let column = Rect::new(
            page.loc,
            (chrome::doc_column_w(page.size.w), page.size.h).into(),
        );
        let cols = match mode {
            DocMode::Review => chrome::diff_only_cols(left),
            DocMode::Preview => chrome::diff_only_cols(column),
            DocMode::Split => chrome::diff_only_cols(left).min(chrome::diff_only_cols(column)),
        };
        Env {
            page: chrome::diff_only_page(area, self.settings.density),
            cols,
            density: self.settings.density,
            sheet_rows: chrome::repos_sheet_rows(area, true),
            tree_page: chrome::diff_tree_page(area, self.settings.density),
            tree_share: 0.0,
        }
    }

    /// What the shown file's tab paints, whatever is over it.
    pub(crate) fn doc_tab_view(&self) -> Option<ReposView> {
        let Some(tab) = self.review_tab() else {
            return self.inline_review_view();
        };
        let file = tab.wd.doc()?.file;
        let mut view = tab.wd.repos_view(self.doc_env(tab.mode));
        let wide = self.doc_wide();
        view.flat = true;
        view.detail_share = detail_share(tab.mode, wide, self.doc_share);
        view.modes = mode_switch(file, tab.mode, wide);
        // Preview keeps the review's title row over the page, with its
        // buttons: Approve and Send back are had there as in Review.
        if tab.mode == DocMode::Preview {
            let detail = std::mem::take(&mut view.detail);
            view.detail = DetailView {
                title: detail.title,
                title_buttons: detail.title_buttons,
                // The page's search, where the review's goes.
                search: self.doc_search_bar(tab),
                ..DetailView::default()
            };
        }
        if tab.on_page() {
            view.detail.focused = false;
        }
        // In Split, the page with the keys shows its search there instead.
        if tab.mode == DocMode::Split && tab.on_page() && tab.search.is_some() {
            view.detail.search = self.doc_search_bar(tab);
        }
        Some(view)
    }

    /// Bring the shown file's tab up to date, every frame: read when it
    /// comes to show; its page laid out where the view leaves room for it,
    /// standing where its review does.
    pub(crate) fn sync_doc_tab(&mut self) -> Option<ReposView> {
        let shown = self.tab().filter(|t| t.review().is_some()).map(|t| t.id);
        if shown != self.doc_tab_shown {
            self.doc_tab_shown = shown;
            self.doc_review_read();
            // What it says it is locked by is the latest there is.
            if let Some((project, slug)) = (self.review_tab())
                .and_then(|r| r.wd.doc())
                .map(|d| (d.project.clone(), d.slug.clone()))
            {
                self.probe_feature(&project, &slug);
            }
        }
        // No file's tab: a feature's review on its page paints the same way.
        if shown.is_none() {
            return self.sync_inline_review();
        }
        self.doc_stand();
        let workspace = self.active_workspace;
        let env = self.doc_env(self.review_tab()?.mode);
        let row_h = chrome::repos_detail_line(self.settings.density);
        let review = self.review_tab_mut()?;
        review.wd.workspace = workspace;
        review.wd.diff.made_in = match review.on_page() {
            true => MadeIn::Preview,
            false => MadeIn::Source,
        };
        // In Split each pane shows the comments written in it.
        let hidden = (review.mode == DocMode::Split).then_some(MadeIn::Preview);
        // Its lines wrap at the width it shows in, as the gap is dragged too.
        review.wd.with_diff(env, |diff, ctx| {
            diff.set_hidden(hidden, ctx);
            diff.rewrap(ctx);
        });
        let view = self.doc_tab_view()?;
        let page = chrome::repos_layout(&view, self.content_rect()).page;
        let review = self.review_tab_mut()?;
        review.page = page;
        let doc = review.wd.doc()?;
        let text = doc.text.as_deref().ok_or("The file can't be read");
        let dir = doc.path.parent().map(Path::to_path_buf);
        review.doc.set_text(text, dir.as_deref());
        // In Split, those written on the page; the review shows its own.
        // The row in each card the button dropping those on lines gone
        // goes on, if on one.
        let drop = review.wd.diff.outdated_button();
        let cards: Vec<(Option<usize>, CardOf, _, Option<usize>)> = match review.mode {
            DocMode::Preview => (review.wd.with_diff(env, |diff, ctx| diff.page_cards(ctx)))
                .into_iter()
                .map(|(line, row, rows)| {
                    let at = drop.as_ref().map(|(at, _)| *at);
                    let at = at.filter(|at| (row..row + rows.len()).contains(at));
                    (line, CardOf::Row(row), rows, at.map(|at| at - row))
                })
                .collect(),
            DocMode::Split => (review.wd)
                .with_diff(env, |diff, ctx| diff.hidden_cards(MadeIn::Preview, ctx))
                .into_iter()
                .map(|(line, c, rows, heads)| {
                    let of = c.map_or(CardOf::Draft, CardOf::Comment);
                    (line, of, rows, heads.then_some(0))
                })
                .collect(),
            DocMode::Review => Vec::new(),
        };
        let lines = review.doc.lines.clone();
        let hint = review.wd.diff.drop_hint();
        let permits = review.wd.permits();
        let diff = &review.wd.diff;
        review.card_of = cards.iter().map(|(_, of, _, _)| *of).collect();
        review.cards = (cards.into_iter())
            .map(|(line, of, rows, at)| {
                // The review's buttons on the same rows; on the comment being
                // written in a card the review doesn't show (Split), its own,
                // under it.
                let mut buttons: Vec<(usize, Hint)> = match of {
                    CardOf::Row(r) => diff.card_buttons(r..r + rows.len(), &permits),
                    _ if rows
                        .iter()
                        .any(|(r, _)| matches!(r, chrome::DetailRow::Editor { .. })) =>
                    {
                        let last = rows.len().saturating_sub(1);
                        diff.editor_buttons()
                            .into_iter()
                            .map(|h| (last, h))
                            .collect()
                    }
                    _ => Vec::new(),
                };
                buttons.extend(at.map(|at| (at, hint.clone())));
                PageCard {
                    block: line.and_then(|line| doc_page::pick_block(&lines, line)),
                    rows,
                    buttons,
                }
            })
            .collect();
        review.row_h = row_h;
        // Putting lines back only makes sense on the source.
        review.chips = match review.on_page() && review.wd.diff.editing.is_none() {
            true => (review
                .wd
                .diff
                .cursor_buttons(&review.wd.permits())
                .into_iter())
            .filter(|h| h.button != chrome::ReposButton::Restore)
            .collect(),
            false => Vec::new(),
        };
        self.sync_doc_scroll(env);
        Some(view)
    }

    /// Give pane `pane` of the shown file's tab the keys, in Split: not
    /// while a comment is being written, which stays in its pane, nor while
    /// a sheet is over the tab, whose clicks are its own.
    pub(crate) fn doc_focus(&mut self, pane: Pane) {
        let env = self.doc_env(DocMode::Split);
        if let Some(tab) = self.review_tab_mut()
            && tab.mode == DocMode::Split
            && tab.wd.diff.editing.is_none()
            && tab.wd.sheet(env).is_none()
        {
            tab.focus = pane;
        }
    }

    /// Show `mode` in the shown file's tab: not while a comment is being
    /// written, so its draft never moves between panes.
    pub(crate) fn set_doc_mode(&mut self, mode: DocMode) {
        let Some(review) = self.review_tab() else {
            return;
        };
        if review.mode == mode {
            return;
        }
        if review.wd.diff.editing.is_some() {
            return self.show_warning(DRAFT_OPEN.into());
        }
        if let Some(review) = self.review_tab_mut() {
            review.mode = mode;
        }
    }

    /// Ctrl+Shift+V in a file's tab: the next mode round.
    pub(crate) fn cycle_doc_mode(&mut self) {
        let Some(tab) = self.review_tab() else {
            return;
        };
        if let Some(doc) = tab.wd.doc() {
            self.set_doc_mode(tab.mode.next(doc.file, self.doc_wide()));
        }
    }

    /// Whether this press goes to the next of a file's tab's modes: Ctrl+Shift+V
    /// is a paste only while a comment or the search is being typed.
    pub(crate) fn doc_cycles(&self, mods: &ModifiersState, sym: Keysym) -> bool {
        let v = matches!(sym, Keysym::v | Keysym::V);
        v && mods.ctrl
            && mods.shift
            && !(mods.alt || mods.logo)
            && self
                .review_tab()
                .is_some_and(|tab| tab.wd.diff.editing.is_none() && !tab.wd.diff.search_focused())
    }

    /// Whether the shown file's tab has the keys now: a feature's review on
    /// its page once pressed on, a file's tab always.
    pub(crate) fn doc_tab_takes_keys(&self) -> bool {
        if let Some(wd) = self.inline_wd() {
            let rail = self
                .ui
                .overlays
                .feature_tab
                .panel
                .as_ref()
                .is_some_and(|p| p.rail_keys);
            return !rail || wd.sheet(self.inline_env()).is_some();
        }
        self.review_tab().is_some()
    }

    /// Whether the shown file's tab takes the pointer at `pos`.
    pub(crate) fn doc_tab_covers(&self, pos: Point<f64, Logical>) -> bool {
        match self.review_tab() {
            Some(_) => self.content_rect().to_f64().contains(pos),
            None => self.inline_wd().is_some() && self.review_area().to_f64().contains(pos),
        }
    }

    /// Show `file` of feature `slug` in its tab: one already open as it
    /// stands, a new one as `DocMode::default_for` it.
    pub fn open_doc_tab(&mut self, project: &str, slug: &str, file: DocFile) {
        self.open_doc_tab_at(project, slug, file, None);
    }

    /// `open_doc_tab`, shown from line `line` of the file, if one is asked.
    pub fn open_doc_tab_at(&mut self, project: &str, slug: &str, file: DocFile, line: Option<f64>) {
        let (doc, text) = match self.read_doc(project, slug, file) {
            Ok(read) => read,
            Err(failed) => return self.show_failed(failed),
        };
        self.close_panels_for_tab();
        self.in_feature_workspace(project, slug, |gerdr, w| {
            let t = gerdr.doc_tab_in(w, file).unwrap_or_else(|| {
                let shown = DocMode::default_for(file);
                gerdr.insert_doc_tab(w, doc, text, shown)
            });
            gerdr.switch_workspace(w);
            gerdr.switch_tab(t);
        });
        if let Some(tab) = self.review_tab_mut().filter(|_| line.is_some()) {
            tab.goto = line;
        }
        self.refresh_pointer_focus();
    }

    /// Show plan item `item_id` of pane `pane_id`'s chat in a file's tab of
    /// the pane's workspace, to comment on and send back
    /// (`chat::plan_review`): one already open as it stands.
    pub(crate) fn open_chat_plan(&mut self, pane_id: &str, item_id: &str) {
        let Some(text) = self.chat_plan_text(pane_id, item_id) else {
            return self.show_warning("That plan is gone from the chat".into());
        };
        let Some((w, _)) = self.herdr_pane_place(pane_id) else {
            return self.show_warning("That agent's pane is gone".into());
        };
        let key = plan_review::key(item_id);
        let file = DocFile::ChatPlan(key);
        let open = self.doc_tab_in(w, file);
        if open.is_none() {
            plan_review::tidy(key);
        }
        let dir =
            (self.chat_agent(pane_id).and_then(|a| a.cwd.clone())).unwrap_or_else(plan_review::dir);
        self.close_panels_for_tab();
        let t = open.unwrap_or_else(|| {
            let chat = ChatPlanOf {
                pane_id: pane_id.into(),
                item_id: item_id.into(),
                waits: self.plan_ask_waits(pane_id, item_id),
            };
            let project = self.project.clone().unwrap_or_default();
            let doc = doc_review::chat_plan_doc(&project, key, chat, &text, &dir);
            self.insert_doc_tab(w, doc, text, DocMode::default_for(file))
        });
        self.switch_workspace(w);
        self.switch_tab(t);
        self.refresh_pointer_focus();
    }

    /// The panels a tab coming to show would sit under close, the
    /// repositories panel kept as it was.
    pub(crate) fn close_panels_for_tab(&mut self) {
        self.ui.overlays.switcher = None;
        self.ui.overlays.project_menu = None;
        self.ui.overlays.tasks_panel = None;
        if self.ui.overlays.inbox.is_open() {
            self.close_inbox();
        }
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        if self.repos.worktree.is_some() {
            self.worktree_save_review();
            self.repos.close_worktree();
        }
        if let Some(panel) = self.repos.panel.take() {
            self.repos.kept = Some((self.project.clone(), panel));
        }
    }

    /// The tab of workspace `w` showing `file`, if any.
    pub(crate) fn doc_tab_in(&self, w: usize, file: DocFile) -> Option<usize> {
        let tabs = &self.workspaces.get(w)?.tabs;
        tabs.iter().position(|tab| {
            let doc = tab.review().and_then(|r| r.wd.doc());
            doc.is_some_and(|doc| doc.file == file)
        })
    }

    /// Make `doc`, read as `text`, a tab of workspace `w` in `mode`, after
    /// the others, so none is numbered again; what is shown kept shown.
    /// Where it went.
    pub(crate) fn insert_doc_tab(
        &mut self,
        w: usize,
        doc: DocOf,
        text: String,
        mode: DocMode,
    ) -> usize {
        let review = match doc.file {
            DocFile::Stage(_)
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_)
            | DocFile::ChatPlan(_) => review::load_file(&doc.comments),
            DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings
            | DocFile::PlanChanges
            | DocFile::DraftChanges(..)
            | DocFile::Suggestions => Review::default(),
        };
        let mut wd = WorktreeDiff::of_doc(doc, w, review);
        wd.set_doc(Ok(text), self.doc_env(mode));
        let ws = &mut self.workspaces[w];
        let t = ws.tabs.len();
        ws.tabs.insert(
            t,
            Tab {
                kind: TabKind::Review(Box::new(ReviewTab::new(wd, mode))),
                ..Tab::default()
            },
        );
        t
    }

    /// Bring back the file's tab `saved` as tab `t` of workspace `w`, if
    /// its feature and file are still there. Whether it came.
    pub(crate) fn restore_doc_tab(&mut self, w: usize, saved: DocRecord, t: usize) -> bool {
        // A chat's plan isn't brought back: its card opens it again, its
        // comments kept.
        if let DocFile::ChatPlan(_) | DocFile::Proposal(_) = saved.file {
            return false;
        }
        let (Some(project), Some(slug)) = (
            self.project.clone(),
            self.workspace_feature(w).map(|f| f.slug.clone()),
        ) else {
            return false;
        };
        let (doc, text) = match self.read_doc(&project, &slug, saved.file) {
            Ok(read) => read,
            // Its file gone or unreadable, the tab goes: nothing to show.
            Err(failed) => {
                let why = match failed {
                    Failed::Warning(why) | Failed::Error(why) => why,
                };
                let file = saved.file;
                tracing::info!("not bringing back the {file:?} tab of {project}/{slug}: {why}");
                return false;
            }
        };
        let at = self.insert_doc_tab(w, doc, text, saved.mode.of(saved.file));
        // In the place it was saved at, among the others.
        let ws = &mut self.workspaces[w];
        let t = t.min(ws.tabs.len() - 1);
        if at != t {
            let tab = ws.tabs.remove(at);
            ws.tabs.insert(t, tab);
        }
        true
    }

    /// The tabs of feature `slug`'s files that `done` says are done with
    /// close, but one with a comment being written: once its stage is
    /// approved its files are only read, and the stage's page opens them
    /// again. One shown leaves the feature's tab showing.
    pub(crate) fn close_done_doc_tabs(
        &mut self,
        project: &str,
        slug: &str,
        done: impl Fn(DocFile) -> bool,
    ) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let ws = &self.workspaces[w];
        let ids: Vec<u64> = (ws.tabs.iter())
            .filter(|tab| {
                tab.review().is_some_and(|r| {
                    r.wd.diff.editing.is_none() && r.wd.doc().is_some_and(|d| done(d.file))
                })
            })
            .map(|tab| tab.id)
            .collect();
        let shown = ws
            .tabs
            .get(ws.active_tab)
            .is_some_and(|t| ids.contains(&t.id));
        if shown {
            self.workspaces[w].active_tab = 0;
        }
        for id in ids {
            if let Some((w, t)) = self.tab_place(id) {
                self.close_tab_in(w, t);
            }
        }
        if shown && w == self.active_workspace {
            self.switch_tab(0);
        }
    }

    /// The file's tab `idx` of workspace `w` is closed for good: it goes
    /// once its page's window does, and what its vim edits could undo goes
    /// with it, since its agent may write the file meanwhile.
    pub(crate) fn doc_tab_closing(&mut self, w: usize, idx: usize) {
        let Some(review) = (self.workspaces.get_mut(w))
            .and_then(|ws| ws.tabs.get_mut(idx))
            .and_then(Tab::review_mut)
        else {
            return;
        };
        review.closing = true;
        let root = review.wd.root.clone();
        self.repos.cuts.retain(|d| d.root != root);
        self.repos.undone.retain(|d| d.root != root);
    }

    /// The gap between the review and its page, if it is at `pos`.
    pub(crate) fn doc_gap_at(&self, pos: Point<f64, Logical>) -> Option<Drag> {
        if self.ui.overlays.context_menu.is_some() || self.grabbing_overlay().is_some() {
            return None;
        }
        let layout = self.chrome.drawn().doc.as_ref()?;
        if layout.sheet.is_some() {
            return None;
        }
        // Beside a feature's review, its file list.
        if layout.splitter.to_f64().contains(pos) {
            return Some(Drag::ReposSplit);
        }
        let gap = layout.page_gap?.to_f64();
        let near = pos.x >= gap.loc.x - 2.0
            && pos.x <= gap.loc.x + gap.size.w + 2.0
            && pos.y >= gap.loc.y
            && pos.y <= gap.loc.y + gap.size.h;
        near.then_some(Drag::DocSplit)
    }

    /// The gap between the review and its page dragged to `pos`.
    pub(crate) fn doc_drag_to(&mut self, pos: Point<f64, Logical>) {
        let area = self.content_rect();
        let share = (pos.x - area.loc.x as f64) / area.size.w.max(1) as f64;
        self.doc_share = share.clamp(DOCK_SHARE_MIN, DOCK_SHARE_MAX);
    }

    /// Where the repositories panel goes: centred in the output; the
    /// review of a file's tab across the tab, with no panel over it.
    pub fn repos_rect(&self) -> Rect {
        match self.diff_shown() {
            Shown::ReviewTab | Shown::Inline => self.review_area(),
            Shown::Worktree | Shown::Panel | Shown::None => {
                chrome::repos_panel_rect(self.output_size())
            }
        }
    }

    /// Where a review laid flat into its tab goes: across the tab, but for
    /// a feature's on its page, under the rail.
    pub(crate) fn review_area(&self) -> Rect {
        let on_page = self
            .inline_wd()
            .and(self.ui.overlays.feature_tab.panel.as_ref());
        (on_page.and_then(|panel| panel.review_rect)).unwrap_or_else(|| self.content_rect())
    }

    /// The shown file's tab's page, as the chrome paints it: none in
    /// Review, where it hides.
    pub(crate) fn doc_page_view(&self) -> Option<DocPageView> {
        let tab = self.review_tab()?;
        let (caret, said) = page_marks(tab);
        Some(DocPageView {
            rect: tab.page?,
            blocks: tab.doc.blocks.clone(),
            was: tab.doc.was.clone(),
            top: tab.doc.top(),
            caret,
            caret_row: caret_row(tab, caret),
            said: said.into_iter().map(|(b, _)| b).collect(),
            cards: tab.cards.clone(),
            chips: tab.chips.clone(),
            row_h: tab.row_h,
            focused: tab.mode == DocMode::Split && tab.focus == Pane::Page,
            find: (tab.search.as_ref()).map(|s| (s.needle(), s.whole, s.at)),
        })
    }

    /// Stand the shown file's page and its review together: the one moved
    /// since they last stood so takes the other along, the review when
    /// both did (as a new text has the page stand where its review does).
    /// Then a caret moved to a block out of view moves the page as little
    /// as shows it, and the review stays where it is.
    fn sync_doc_scroll(&mut self, env: Env) {
        let Some(tab) = self.review_tab_mut() else {
            return;
        };
        let Some(rect) = tab.page else {
            tab.doc.stood = None;
            tab.caret = None;
            return;
        };
        // Not laid out yet, they stand together once it is.
        let Some((h, spans)) = tab.spans(rect) else {
            return;
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let lines = tab.doc.lines.clone();
        let page_line = |doc: &DocPage| doc_page::y_line(&lines, &spans, doc.top());
        if let Some(line) = tab.goto.take() {
            let review = tab.wd.with_diff(env, |diff, ctx| {
                diff.stand_at_line(line, ctx);
                diff.top_line()
            });
            let y = doc_page::line_y(&lines, &spans, line);
            tab.doc.scroll.jump(y.clamp(0.0, b.max));
            tab.doc.stood = Some((page_line(&tab.doc), review.unwrap_or(line)));
            return;
        }
        let review = tab.wd.diff.top_line();
        let moved = |was: f64, now: f64| (was - now).abs() >= SCROLL_STILL;
        let (page, review) = match (tab.doc.stood, review) {
            (Some((p, r)), Some(now)) if !moved(r, now) && moved(p, page_line(&tab.doc)) => {
                let line = page_line(&tab.doc);
                let top = tab.wd.with_diff(env, |diff, ctx| {
                    diff.stand_at_line(line, ctx);
                    diff.top_line()
                });
                (line, top.unwrap_or(line))
            }
            (Some((p, r)), Some(now)) if !moved(r, now) => (p, r),
            (_, Some(now)) => {
                let y = doc_page::line_y(&lines, &spans, now);
                tab.doc.scroll.jump(y.clamp(0.0, b.max));
                (page_line(&tab.doc), now)
            }
            (_, None) => (page_line(&tab.doc), 1.0),
        };
        tab.doc.stood = Some((page, review));
        // On a card, the caret is the card's: past the blocks.
        let card = match tab.mode {
            DocMode::Preview => (tab.wd.diff.cursor_row())
                .and_then(|row| {
                    (tab.card_of.iter()).rposition(|of| matches!(of, CardOf::Row(r) if *r <= row))
                })
                .filter(|_| page_marks(tab).0.is_none()),
            // The comment being written, written on the page.
            _ => tab.card_of.iter().position(|of| *of == CardOf::Draft),
        };
        let caret = match card {
            Some(k) => Some(spans.len() + k),
            None => page_marks(tab).0,
        };
        if std::mem::replace(&mut tab.caret, caret) == caret {
            return;
        }
        let span = match card {
            Some(k) => chrome::doc_card_spans(&tab.doc.blocks, rect, &tab.cards, tab.row_h)
                .and_then(|cards| cards.get(k).copied()),
            None => caret.and_then(|c| spans.get(c).copied()),
        };
        let Some((top, bottom)) = span else {
            return;
        };
        // The page's content starts this far down it.
        let (top, bottom) = (f64::from(top), f64::from(bottom) + chrome::DOC_PAGE_ROOM);
        let (shown, view) = (
            tab.doc.top(),
            f64::from(rect.size.h) - chrome::DOC_PAGE_ROOM,
        );
        let to = match () {
            _ if top < shown => top,
            _ if bottom > shown + view => (bottom - view).min(top),
            _ => return,
        };
        tab.doc.scroll.jump(to.clamp(0.0, b.max));
        tab.doc.stood = Some((page_line(&tab.doc), review));
    }

    /// Move the shown file's page on to `now`. Whether it still moves.
    pub(crate) fn doc_page_scroll_tick(&mut self, now: Instant) -> bool {
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        let Some(rect) = tab.page else {
            return false;
        };
        // Not laid out yet, it moves on once it is.
        let Some((h, _)) = tab.spans(rect) else {
            return true;
        };
        tab.doc
            .scroll
            .tick(now, doc_page::bounds(h, f64::from(rect.size.h)))
    }

    /// The wheel or the touchpad moved the shown file's page, if `pos` is
    /// on it. Whether it was.
    pub(crate) fn doc_page_scroll(&mut self, pos: Point<f64, Logical>, motion: Motion) -> bool {
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        let Some(rect) = tab.page.filter(|r| r.to_f64().contains(pos)) else {
            return false;
        };
        let Some((h, _)) = tab.spans(rect) else {
            return true;
        };
        doc_page::scroll(
            &mut tab.doc,
            motion,
            doc_page::bounds(h, f64::from(rect.size.h)),
        );
        true
    }

    /// A key in Preview: the page moves by it, or it goes on to the review
    /// (only what acts on the file), or it does nothing. Whether the page
    /// took it.
    pub(crate) fn doc_page_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> bool {
        if self.doc_search_key(mods, sym, typed) {
            return true;
        }
        // `*` and `#` search the source's word at the caret: not on the page.
        let plain = !(mods.ctrl || mods.alt || mods.logo);
        let star = matches!(
            typed,
            Keysym::asterisk | Keysym::KP_Multiply | Keysym::numbersign
        );
        if plain
            && star
            && self
                .review_tab()
                .is_some_and(|t| t.on_page() && t.wd.diff.editing.is_none())
        {
            return true;
        }
        let env = self.doc_env(DocMode::Preview);
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        // A comment being written takes every key.
        if !tab.on_page() || tab.wd.sheet(env).is_some() || tab.wd.diff.editing.is_some() {
            return false;
        }
        let Some(rect) = tab.page else {
            return false;
        };
        // What isn't the page's (Ctrl+Enter, say) goes on before its layout
        // is asked for: none yet, while its worker lays it out.
        let key = page_key(mods, sym);
        if key == PageKey::Review {
            return false;
        }
        let Some((h, _)) = tab.spans(rect) else {
            return true;
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let page = (f64::from(rect.size.h) - LINE_STEP).max(LINE_STEP);
        let top = tab.doc.scroll.pos();
        let to = match key {
            PageKey::Review => return false,
            PageKey::Nothing => return true,
            PageKey::Step(n) => {
                let stops = tab.page_stops();
                let at = tab.wd.diff.cursor_range();
                let to = match (n > 0, at) {
                    (_, None) => stops.first(),
                    (true, Some((_, hi))) => stops.iter().find(|&&(a, _)| a > hi),
                    (false, Some((lo, _))) => stops.iter().rev().find(|&&(_, b)| b < lo),
                };
                if let Some(&(a, b)) = to {
                    tab.wd
                        .with_diff(env, |diff, ctx| match diff.selecting_lines() {
                            // Selecting, the range reaches on to it.
                            true => diff.caret_to(if n > 0 { b } else { a }, 0, ctx),
                            // Else it is on the whole block: `c` comments on it.
                            false => {
                                diff.caret_to(a, 0, ctx);
                                diff.set_cursor(b, Some(a));
                            }
                        });
                }
                return true;
            }
            PageKey::Pages(n) => top + n * page,
            PageKey::End(end) => match end {
                true => b.max,
                false => 0.0,
            },
        };
        tab.doc
            .scroll
            .glide_to(to.clamp(0.0, b.max), Instant::now(), b);
        true
    }

    /// A key for the page's search, while the page has the keys (see
    /// `page_search::SEARCH_KEYS`): `/` and Ctrl+F open it, what is typed
    /// goes to its field, Enter, `n` and their Shift go through its
    /// matches, Esc clears it, then closes it. Whether it took the key.
    fn doc_search_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> bool {
        let env = self.doc_env(DocMode::Preview);
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        if !tab.on_page() || tab.wd.sheet(env).is_some() {
            return false;
        }
        // A comment being written has the keys, Esc and Enter too: not the search.
        if tab.wd.diff.editing.is_some() {
            if let Some(search) = tab.search.as_mut() {
                search.typing = false;
            }
            return false;
        }
        let ctx = SearchCtx::of(tab.search.as_ref());
        let pressed = crate::ui::key_table::press(SEARCH_KEYS, &ctx, mods, sym);
        let Some(search) = tab.search.as_mut() else {
            if pressed == Some(SearchKey::Open) {
                tab.search = Some(page_search::Search {
                    typing: true,
                    ..Default::default()
                });
                self.stop_key_repeat();
                return true;
            }
            return false;
        };
        match pressed {
            Some(SearchKey::Close) => tab.search = None,
            Some(SearchKey::Clear) => search.clear(),
            Some(SearchKey::Type) => {
                search.typing = true;
                self.stop_key_repeat();
            }
            Some(SearchKey::Next(back)) => self.doc_go_to_match(Some(back)),
            Some(SearchKey::ToPage) => search.typing = false,
            Some(SearchKey::Hold) => {}
            Some(SearchKey::Open) | None => {
                if !search.typing {
                    return false;
                }
                let edit = search.key(mods, sym, typed);
                // Chords not the field's are the tab's: Ctrl+Enter, say.
                if edit == Edit::Ignored && (mods.ctrl || mods.alt || mods.logo) {
                    return false;
                }
                if edit == Edit::Changed {
                    self.doc_go_to_match(None);
                }
            }
        }
        true
    }

    /// Go to the page search's next match (`Some(back)`: the one before),
    /// or with `None` to the first, as typing does: the page scrolled to
    /// show it, a third of the way down. Nothing moves with no match.
    pub(crate) fn doc_go_to_match(&mut self, back: Option<bool>) {
        let Some(view) = self.doc_page_view() else {
            return;
        };
        let found = chrome::doc_page_found(&view);
        let keys: Vec<chrome::MatchKey> = found.iter().map(|(k, _)| *k).collect();
        let Some(tab) = self.review_tab_mut() else {
            return;
        };
        let Some(search) = tab.search.as_mut() else {
            return;
        };
        let to = match back {
            Some(back) => page_search::step(&keys, search.at, back),
            None => (!keys.is_empty()).then_some(0),
        };
        search.at = to.map(|i| keys[i]);
        let (Some(i), Some(rect)) = (to, tab.page) else {
            return;
        };
        let Some((h, _)) = tab.spans(rect) else {
            return;
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let (y, top) = (found[i].1, tab.doc.scroll.pos());
        let page = f64::from(rect.size.h);
        if y < top || y > top + page - 2.0 * f64::from(tab.row_h) {
            let to = (y - page / 3.0).clamp(0.0, b.max);
            tab.doc.scroll.glide_to(to, Instant::now(), b);
        }
    }

    /// A press on the search in the title row while the page has the keys
    /// (Preview, or Split's page pressed on last): whether it was the
    /// page's; else the bar is the review's.
    pub(crate) fn doc_search_click(&mut self, part: chrome::SearchPart) -> bool {
        use chrome::SearchPart as P;
        let Some(tab) = self.review_tab_mut().filter(|t| t.on_page()) else {
            return false;
        };
        match (part, tab.search.as_mut()) {
            (P::Open, None) => {
                tab.search = Some(page_search::Search {
                    typing: true,
                    ..Default::default()
                });
            }
            // The page's closed, Split's title row shows the review's.
            (_, None) => return false,
            (P::Close, _) => tab.search = None,
            (P::Field, Some(search)) => search.typing = true,
            (P::Next | P::Prev, Some(_)) => self.doc_go_to_match(Some(part == P::Prev)),
            _ => {}
        }
        true
    }

    /// What the page's search says in the title row, as the review's says
    /// there: none while it is closed.
    fn doc_search_bar(&self, tab: &ReviewTab) -> Option<chrome::SearchBar> {
        let search = tab.search.as_ref()?;
        let view = self.doc_page_view()?;
        let keys: Vec<chrome::MatchKey> = (chrome::doc_page_found(&view).into_iter())
            .map(|(k, _)| k)
            .collect();
        Some(chrome::SearchBar {
            query: search.query.line(),
            placeholder: page_search::PLACEHOLDER.into(),
            // Nothing typed, nothing counted, as on a stage's page.
            count: match search.needle().is_empty() {
                true => String::new(),
                false => page_search::count(&keys, search.at),
            },
            found: !keys.is_empty(),
            // A comment being written has the keys (`doc_search_key`).
            focused: search.typing && tab.wd.diff.editing.is_none(),
            whole: search.whole,
        })
    }

    /// A press at `pos` on the shown file's page, if it is on it: a link
    /// opens, a code block's "Copy" copies it, and a block puts the review's
    /// caret on the line pressed. The page stays where it is, and so does
    /// the review: a double click or a drag would land on what moved under
    /// it. Whether it was on the page.
    pub(crate) fn doc_page_click(&mut self, pos: Point<f64, Logical>) -> bool {
        // A sheet over the tab takes the clicks, as it takes the keys.
        let env = self.doc_env(DocMode::Preview);
        if self.review_tab().is_some_and(|t| t.wd.sheet(env).is_some()) {
            return false;
        }
        let Some(view) = self.doc_page_view() else {
            return false;
        };
        if !view.rect.to_f64().contains(pos) {
            return false;
        }
        let Some(hit) = chrome::doc_page_hit(&view, pos) else {
            return true;
        };
        // A click off the comment being written keeps it, as in the review;
        // its card's own rows and buttons are on it.
        let on_editor = match &hit {
            DocPageHit::Card(k, ..) => (view.cards.get(*k)).is_some_and(|card| {
                (card.rows.iter()).any(|(r, _)| matches!(r, chrome::DetailRow::Editor { .. }))
            }),
            DocPageHit::Button(_) => true,
            _ => false,
        };
        let mode = self.review_tab().map_or(DocMode::Review, |t| t.mode);
        let env = self.doc_env(mode);
        if !on_editor && let Some(tab) = self.review_tab_mut() {
            tab.wd.with_diff(env, |diff, ctx| diff.save_editing(ctx));
        }
        let (b, y) = match hit {
            DocPageHit::Link(url) => {
                self.doc_page_link(url);
                return true;
            }
            DocPageHit::Copy(text) => {
                let note = crate::features::page_text::copied_note(&text);
                self.copy_text(text);
                self.show_success(note);
                return true;
            }
            DocPageHit::Card(k, i, at) => {
                self.doc_focus(Pane::Page);
                let count = self.ui.mouse.press_count.max(1);
                let mods = self.seat.get_keyboard().map(|k| k.modifier_state());
                let shift = mods.is_some_and(|m| m.shift);
                let Some(tab) = self.review_tab_mut() else {
                    return true;
                };
                // On the comment being written, the caret goes there; held,
                // it selects.
                if let Some((w, col)) = at {
                    let pressed = tab
                        .wd
                        .with_diff(env, |diff, _| diff.press_editor_wrap(w, col, shift, count));
                    self.ui.mouse.hold_diff(false, pressed && count == 1);
                    return true;
                }
                if tab.wd.diff.editing.is_none() {
                    match tab.card_of.get(k) {
                        Some(&CardOf::Row(row)) => {
                            tab.wd
                                .with_diff(env, |diff, ctx| diff.click_card(row + i, ctx));
                        }
                        // Not a row the caret can go to: written in place.
                        Some(&CardOf::Comment(c)) => {
                            tab.wd.with_diff(env, |diff, ctx| diff.edit_comment(c, ctx));
                        }
                        _ => {}
                    }
                }
                return true;
            }
            // Asked about first, on the sheet the review's title button opens.
            DocPageHit::Button(chrome::ReposButton::DropOutdated) => {
                if let Some(tab) = self.review_tab_mut()
                    && tab.wd.diff.outdated_count() > 0
                {
                    tab.wd.clearing = Some(0);
                    tab.wd.clearing_outdated = true;
                }
                return true;
            }
            // The caret block's: as on the review's cursor line.
            DocPageHit::Button(button) => {
                let click = crate::git::worktrees::diff::DiffClick::default();
                self.worktree_diff_hit(chrome::ReposHit::Button(button), click);
                return true;
            }
            // The review's own comment: the review takes the keys there.
            DocPageHit::Said(b) => {
                self.doc_focus(Pane::Review);
                (b, None)
            }
            DocPageHit::Block(b, y) => {
                self.doc_focus(Pane::Page);
                (b, Some(y))
            }
        };
        let env = self.doc_env(self.review_tab().map_or(DocMode::Review, |t| t.mode));
        let rect = view.rect;
        let Some(tab) = self.review_tab_mut() else {
            return true;
        };
        let Some((_, spans)) = tab.spans(rect) else {
            return true;
        };
        let lines = tab.doc.lines.clone();
        let line = match y {
            Some(y) => doc_page::clicked_line(&lines, &spans, b, y),
            // A dot: the line its first comment is on, which its card is under.
            None => (tab.wd.diff.comment_lines(Some(MadeIn::Source)).into_iter())
                .map(|(line, _)| line)
                .find(|&line| doc_page::pick_block(&lines, line) == Some(b))
                .unwrap_or_else(|| lines.get(b).map_or(1, |l| l.0)),
        };
        // On a block of text, the cursor takes it all, as Down does; not
        // for a dot's comment, on its line.
        let stop = (tab.page_stops().into_iter())
            .filter(|_| y.is_some())
            .find(|&(a, b)| {
                (tab.wd.diff.row_of_line(line)).is_some_and(|row| a <= row && row <= b)
            });
        let top = tab.wd.with_diff(env, |diff, ctx| {
            if let Some(row) = diff.row_of_line(line) {
                diff.caret_to(row, 0, ctx);
            }
            if let Some((a, b)) = stop.filter(|_| !diff.selecting_lines()) {
                diff.set_cursor(b, Some(a));
            }
            diff.top_line()
        });
        let page = doc_page::y_line(&lines, &spans, tab.doc.top());
        tab.doc.stood = top.map(|top| (page, top));
        tab.caret = page_marks(tab).0;
        true
    }

    /// A press on the comment being written on the shown file's page held
    /// to `pos`: its selection reaches the char there. False with it
    /// drawn on no card of the page (in Split, in the review).
    pub(crate) fn doc_page_drag(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some(view) = self.doc_page_view() else {
            return false;
        };
        let Some((w, col)) = chrome::doc_page_editor_char(&view, pos) else {
            return false;
        };
        let env = self.doc_env(self.review_tab().map_or(DocMode::Review, |t| t.mode));
        if let Some(tab) = self.review_tab_mut() {
            tab.wd
                .with_diff(env, |diff, _| diff.drag_editor_wrap(w, col));
        }
        true
    }

    /// Link `url` pressed on the shown file's page: a web page opens in a
    /// tab of the workspace, a file in Zed.
    fn doc_page_link(&mut self, url: String) {
        if crate::is_web_link(&url) {
            return self.open_page(self.active_workspace, url);
        }
        if let Some(file) = crate::text::markdown::file_target(&url, None) {
            self.open_linked_file(file);
        }
    }

    /// What the pointer at `pos` over the shown file's page offers: a dot's
    /// comments. `None` when it isn't on the page.
    pub(crate) fn doc_page_hover(&mut self, pos: Point<f64, Logical>) -> Option<Option<Tooltip>> {
        let view = self.doc_page_view()?;
        if !view.rect.to_f64().contains(pos) {
            return None;
        }
        if let Some(tab) = self.review_tab_mut() {
            tab.wd.hover = None;
        }
        let Some(DocPageHit::Said(b)) = chrome::doc_page_hit(&view, pos) else {
            return Some(None);
        };
        let said = page_marks(self.review_tab()?).1;
        let text = said.into_iter().find(|(at, _)| *at == b)?.1;
        let at = Rect::new(pos.to_i32_round(), (1, 1).into());
        Some(Some(Tooltip::new(&text, at)))
    }

    /// Whether what is at `pos` on the file's page does something when
    /// pressed: a link, a code block's Copy, a card or its button, the
    /// review's comment's dot. Not under a sheet, which takes the clicks.
    pub(crate) fn doc_page_control_at(&self, pos: Point<f64, Logical>) -> bool {
        let env = self.doc_env(DocMode::Preview);
        if self.review_tab().is_none_or(|t| t.wd.sheet(env).is_some()) {
            return false;
        }
        let hit = self.doc_page_view().and_then(|view| chrome::doc_page_hit(&view, pos));
        !matches!(hit, None | Some(DocPageHit::Block(..)))
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct DocPopup;

impl crate::overlay::Popup for DocPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            all_buttons: true,
            ..crate::overlay::Facts::tab("the file's tab", true)
        }
    }

    fn is_open(&self, g: &crate::Gerdr) -> bool {
        g.review_tab().is_some() || g.inline_wd().is_some()
    }

    fn has_keys(&self, g: &crate::Gerdr) -> bool {
        g.doc_tab_takes_keys()
    }

    /// It takes what lands in the tab, but over its page.
    fn covers(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.doc_tab_covers(pos)
    }

    /// The repositories panel laid flat: the right press opens a menu.
    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, button: u32) {
        g.repos_pointer_press(pos, button);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.repos_control_at(pos) || g.doc_page_control_at(pos)
    }

    fn hover(
        &self,
        g: &mut crate::Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.repos_hover(pos)
    }

    fn unhover(&self, g: &mut crate::Gerdr) {
        if let Some(review) = g.review_tab_mut() {
            review.wd.hover = None;
        }
    }

    /// Over the tab, its review moves.
    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.repos_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &smithay::input::keyboard::ModifiersState,
        sym: smithay::input::keyboard::Keysym,
        typed: smithay::input::keyboard::Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.repos_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_repos(outcome)))
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<crate::chrome::FieldSpot> {
        Some(crate::chrome::repos_field(
            &g.repos_view()?,
            g.repos_drawn()?,
            g.scale(),
        ))
    }

    /// The tab holds its own search.
    fn field_mut<'g>(
        &self,
        g: &'g mut crate::Gerdr,
    ) -> Option<&'g mut crate::ui::text_field::TextField> {
        g.wd_mut()?.diff.search_field_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::Stage;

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

    fn mods(ctrl: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            ctrl,
            shift,
            ..ModifiersState::default()
        }
    }

    #[test]
    fn the_modes_go_round_split_only_on_a_wide_output() {
        let evidence = DocFile::Evidence;
        assert_eq!(DocMode::Preview.next(evidence, true), DocMode::Review);
        assert_eq!(DocMode::Review.next(evidence, true), DocMode::Split);
        assert_eq!(DocMode::Split.next(evidence, true), DocMode::Preview);
        assert_eq!(DocMode::Review.next(evidence, false), DocMode::Preview);
        assert_eq!(DocMode::Split.next(evidence, false), DocMode::Preview);
    }

    #[test]
    fn a_stage_files_modes_go_round_from_its_preview() {
        let plan = DocFile::Stage(Stage::Plan);
        assert_eq!(DocMode::Preview.next(plan, true), DocMode::Review);
        assert_eq!(DocMode::Review.next(plan, true), DocMode::Split);
        assert_eq!(DocMode::Split.next(plan, true), DocMode::Preview);
        // Too narrow for Split: it is left out of the round.
        assert_eq!(DocMode::Review.next(plan, false), DocMode::Preview);
    }

    #[test]
    fn a_tab_saved_on_any_mode_of_a_stage_file_comes_back_on_it() {
        let brief = DocFile::Stage(Stage::Discover);
        for mode in DocMode::ALL {
            assert_eq!(mode.of(brief), mode);
        }
        assert_eq!(DocMode::Preview.of(DocFile::PlanChanges), DocMode::Review);
    }

    #[test]
    fn a_new_tab_of_a_file_to_read_or_comment_on_opens_on_its_page() {
        for file in [
            DocFile::Stage(Stage::Discover),
            DocFile::Stage(Stage::Plan),
            DocFile::FixPlan,
            DocFile::ConflictPlan(1),
            DocFile::Retro,
            DocFile::ChatPlan(7),
            DocFile::Evidence,
        ] {
            assert_eq!(DocMode::choices(file), DocMode::ALL);
            assert_eq!(DocMode::default_for(file), DocMode::Preview);
        }
        assert_eq!(DocMode::default_for(DocFile::PlanChanges), DocMode::Review);
    }

    #[test]
    fn preview_steps_scrolls_and_passes_on_what_acts_on_the_file() {
        let plain = mods(false, false);
        let shift = ModifiersState {
            shift: true,
            ..plain
        };
        // The caret, block by block.
        assert_eq!(page_key(&plain, Keysym::Down), PageKey::Step(1));
        assert_eq!(page_key(&plain, Keysym::k), PageKey::Step(-1));
        // The page's own.
        assert_eq!(page_key(&plain, Keysym::Page_Up), PageKey::Pages(-1.0));
        assert_eq!(page_key(&shift, Keysym::space), PageKey::Pages(-1.0));
        assert_eq!(page_key(&plain, Keysym::End), PageKey::End(true));
        assert_eq!(page_key(&mods(true, false), Keysym::d), PageKey::Pages(0.5));
        // What acts on the file, as in its review.
        for sym in [
            Keysym::c,
            Keysym::v,
            Keysym::Delete,
            Keysym::y,
            Keysym::Escape,
        ] {
            assert_eq!(page_key(&plain, sym), PageKey::Review, "{sym:?}");
        }
        // Shift+C and Shift+V come as `c` and `v` with Shift (K8).
        assert_eq!(page_key(&shift, Keysym::c), PageKey::Review);
        assert_eq!(page_key(&shift, Keysym::v), PageKey::Review);
        assert_eq!(page_key(&mods(true, false), Keysym::c), PageKey::Review);
        assert_eq!(page_key(&mods(true, true), Keysym::v), PageKey::Review);
        assert_eq!(
            page_key(&mods(true, false), Keysym::Return),
            PageKey::Review
        );
        // The review's search isn't the page's: its keys reach no further.
        assert_eq!(page_key(&plain, Keysym::slash), PageKey::Nothing);
        assert_eq!(page_key(&plain, Keysym::n), PageKey::Nothing);
        assert_eq!(page_key(&mods(true, false), Keysym::f), PageKey::Nothing);
    }

    #[test]
    fn the_review_takes_its_share_by_mode() {
        assert_eq!(detail_share(DocMode::Preview, true, 0.4), 0.0);
        assert_eq!(detail_share(DocMode::Review, true, 0.4), 1.0);
        assert_eq!(detail_share(DocMode::Split, true, 0.4), 0.4);
        // Kept within its bounds, and whole on a narrow output.
        assert_eq!(detail_share(DocMode::Split, true, 0.99), DOCK_SHARE_MAX);
        assert_eq!(detail_share(DocMode::Split, true, 0.01), DOCK_SHARE_MIN);
        assert_eq!(detail_share(DocMode::Split, false, 0.4), 1.0);
    }

    /// An output wide enough for Split, and one too narrow.
    const WIDE: bool = true;
    const NARROW: bool = false;

    #[test]
    fn the_switch_says_what_can_be_had() {
        let evidence = DocFile::Evidence;
        let wide = mode_switch(evidence, DocMode::Review, WIDE).unwrap();
        assert_eq!(wide.labels, ["Preview", "Review", "Split"]);
        assert_eq!(wide.on, 1);
        // No room for Split, unless it is what shows.
        let narrow = mode_switch(evidence, DocMode::Preview, NARROW).unwrap();
        assert_eq!(narrow.labels, ["Preview", "Review"]);
        let still = mode_switch(evidence, DocMode::Split, NARROW).unwrap();
        assert_eq!(still.on, 2);
    }

    #[test]
    fn a_stage_files_switch_has_all_three_split_only_when_wide() {
        let brief = DocFile::Stage(Stage::Discover);
        let wide = mode_switch(brief, DocMode::Preview, WIDE).unwrap();
        assert_eq!(wide.labels, ["Preview", "Review", "Split"]);
        assert_eq!(wide.on, 0);
        let narrow = mode_switch(brief, DocMode::Review, NARROW).unwrap();
        assert_eq!(narrow.labels, ["Preview", "Review"]);
        // Split showing when the output narrowed: the way back stays.
        let still = mode_switch(brief, DocMode::Split, NARROW).unwrap();
        assert_eq!(still.labels, ["Preview", "Review", "Split"]);
        // A list of changes has its review only: no switch.
        assert_eq!(
            mode_switch(DocFile::PlanChanges, DocMode::Review, WIDE),
            None
        );
    }

    #[test]
    fn a_tab_goes_by_what_it_holds() {
        let tab = |kind| crate::Tab {
            id: 0,
            layout: None,
            panes: Vec::new(),
            expected: Vec::new(),
            focused: None,
            recent: Vec::new(),
            label: None,
            zoom: None,
            kind,
            last_shown: None,
        };
        let panes = tab(crate::TabKind::Panes);
        assert!(panes.takes_panes() && !panes.is_feature() && panes.review().is_none());
        let feature = tab(crate::TabKind::Feature);
        assert!(!feature.takes_panes() && feature.is_feature() && feature.review().is_none());
        let review = ReviewTab::new(WorktreeDiff::default(), DocMode::Review);
        let file = tab(crate::TabKind::Review(Box::new(review)));
        assert!(!file.takes_panes() && !file.is_feature());
        assert_eq!(file.review().map(|r| r.mode), Some(DocMode::Review));
    }

    #[test]
    fn a_files_tab_is_saved_with_its_file_and_mode() {
        let record = DocRecord {
            file: DocFile::Stage(Stage::Plan),
            mode: DocMode::Split,
        };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<DocRecord>(&json).unwrap(), record);
        assert!(json.contains("\"split\""));
    }
}
