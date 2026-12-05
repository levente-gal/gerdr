//! A file's tab's steps (ADR 0009): what a key or a press on its page does
//! to the tab, and what the shell does after, as `DocEffect`s. The order the
//! keys go in lives here: a sheet over the tab first, then a comment being
//! written, which takes every key, then the page's search, then the page,
//! and what the page doesn't take goes on to the review. Presses on the
//! page answer from it as it was drawn (ADR 0007). The pointer over the page
//! and its wheel stay in the shell.

use std::time::Instant;

use smithay::input::keyboard::{Keysym, ModifiersState};
use smithay::utils::{Logical, Point};

use super::doc_tab::{DocMode, Pane, ReviewTab};
use super::file_page::{self, CardOf, Spot};
use super::page_search::{self, SEARCH_KEYS, SearchCtx, SearchKey};
use crate::chrome::{self, DocPageHit, DrawnPage, ReposButton};
use crate::git::repos::review::MadeIn;
use crate::git::worktrees::diff::{DRAFT_OPEN, Env};
use crate::text::doc_page;
use crate::ui::text_field::Edit;

/// How far, in lines, a line key moves the page, in logical pixels; a page
/// key moves it a page less this.
const LINE_STEP: f64 = 40.0;

/// What a step of a file's tab asks the shell to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocEffect {
    /// The held key stops repeating: a field took it.
    StopRepeat,
    /// A link on the page was pressed.
    OpenLink(String),
    /// A code block's "Copy": these lines to the clipboard.
    Copy(String),
    Warn(&'static str),
    /// A button on a card, done as on the review's cursor line.
    Button(ReposButton),
    /// The press held drags the selection of the comment being written.
    HoldDiff {
        editor: bool,
    },
}

/// What the shell knows of a press that its hit doesn't say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressFacts {
    /// Pressed this many times running: 2 a double click.
    pub count: u32,
    pub shift: bool,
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
/// keys first (`ReviewTab::search_key`); with it closed, its `n` and Tab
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

impl ReviewTab {
    /// A key while the tab has the keys, its page as last drawn: what it
    /// did, or `None` when it is the review's to take.
    pub(crate) fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        page: Option<&DrawnPage>,
        env: Env,
    ) -> Option<Vec<DocEffect>> {
        if let Some(effects) = self.search_key(mods, sym, typed, page, env) {
            return Some(effects);
        }
        // A sheet over the tab, or a comment being written, takes every key.
        if !self.on_page() || self.wd.sheet(env).is_some() || self.wd.diff.editing.is_some() {
            return None;
        }
        // `*` and `#` search the source's word at the caret: not on the page.
        let plain = !(mods.ctrl || mods.alt || mods.logo);
        let star = matches!(
            typed,
            Keysym::asterisk | Keysym::KP_Multiply | Keysym::numbersign
        );
        if plain && star {
            return Some(Vec::new());
        }
        let rect = self.page?;
        // What isn't the page's (Ctrl+Enter, say) goes on before its layout
        // is asked for: none yet, while its worker lays it out.
        let key = page_key(mods, sym);
        if key == PageKey::Review {
            return None;
        }
        let Some((h, _)) = self.spans(rect) else {
            return Some(Vec::new());
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let step = (f64::from(rect.size.h) - LINE_STEP).max(LINE_STEP);
        let to = match key {
            PageKey::Review => return None,
            PageKey::Nothing => return Some(Vec::new()),
            PageKey::Step(n) => {
                self.step(n, env);
                return Some(Vec::new());
            }
            PageKey::Pages(n) => self.doc.scroll.pos() + n * step,
            PageKey::End(end) => match end {
                true => b.max,
                false => 0.0,
            },
        };
        (self.doc.scroll).glide_to(to.clamp(0.0, b.max), Instant::now(), b);
        Some(Vec::new())
    }

    /// The caret to the next block or card down the page (`n` positive),
    /// or up it: the whole block, so `c` comments on it; selecting, the
    /// range reaches on to it.
    fn step(&mut self, n: i32, env: Env) {
        let stops = self.page_stops();
        let at = self.wd.diff.cursor_range();
        let to = match (n > 0, at) {
            (_, None) => stops.first(),
            (true, Some((_, hi))) => stops.iter().find(|&&(a, _)| a > hi),
            (false, Some((lo, _))) => stops.iter().rev().find(|&&(_, b)| b < lo),
        };
        let Some(&(a, b)) = to else {
            return;
        };
        self.wd
            .with_diff(env, |diff, ctx| match diff.selecting_lines() {
                true => diff.caret_to(if n > 0 { b } else { a }, 0, ctx),
                false => {
                    diff.caret_to(a, 0, ctx);
                    diff.set_cursor(b, Some(a));
                }
            });
    }

    /// A key for the page's search, while the page has the keys (see
    /// `page_search::SEARCH_KEYS`): `/` and Ctrl+F open it, what is typed
    /// goes to its field, Enter, `n` and their Shift go through its
    /// matches, Esc clears it, then closes it. `None` when it isn't the
    /// search's.
    fn search_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        page: Option<&DrawnPage>,
        env: Env,
    ) -> Option<Vec<DocEffect>> {
        if !self.on_page() || self.wd.sheet(env).is_some() {
            return None;
        }
        // A comment being written has the keys, Esc and Enter too: not the search.
        if self.wd.diff.editing.is_some() {
            if let Some(search) = self.search.as_mut() {
                search.typing = false;
            }
            return None;
        }
        let ctx = SearchCtx::of(self.search.as_ref());
        let pressed = crate::ui::key_table::press(SEARCH_KEYS, &ctx, mods, sym);
        let Some(search) = self.search.as_mut() else {
            if pressed != Some(SearchKey::Open) {
                return None;
            }
            self.search = Some(page_search::Search {
                typing: true,
                ..Default::default()
            });
            return Some(vec![DocEffect::StopRepeat]);
        };
        let mut effects = Vec::new();
        match pressed {
            Some(SearchKey::Close) => self.search = None,
            Some(SearchKey::Clear) => search.clear(),
            Some(SearchKey::Type) => {
                search.typing = true;
                effects.push(DocEffect::StopRepeat);
            }
            Some(SearchKey::Next(back)) => self.go_to_match(Some(back), page),
            Some(SearchKey::ToPage) => search.typing = false,
            Some(SearchKey::Hold) => {}
            Some(SearchKey::Open) | None => {
                if !search.typing {
                    return None;
                }
                let edit = search.key(mods, sym, typed);
                // Chords not the field's are the tab's: Ctrl+Enter, say.
                if edit == Edit::Ignored && (mods.ctrl || mods.alt || mods.logo) {
                    return None;
                }
                if edit == Edit::Changed {
                    self.go_to_match(None, page);
                }
            }
        }
        Some(effects)
    }

    /// Go to the page search's next match (`Some(back)`: the one before),
    /// or with `None` to the first, as typing does: the page scrolled to
    /// show it, a third of the way down. The matches are those of `page`
    /// as drawn, for what is searched now. Nothing moves with no match.
    pub(crate) fn go_to_match(&mut self, back: Option<bool>, page: Option<&DrawnPage>) {
        let (Some(page), Some(search)) = (page, self.search.as_mut()) else {
            return;
        };
        let found = page.found((search.needle(), search.whole, search.at));
        let keys: Vec<chrome::MatchKey> = found.iter().map(|(k, _)| *k).collect();
        let to = match back {
            Some(back) => page_search::step(&keys, search.at, back),
            None => (!keys.is_empty()).then_some(0),
        };
        search.at = to.map(|i| keys[i]);
        let (Some(i), Some(rect)) = (to, self.page) else {
            return;
        };
        let Some((h, _)) = self.spans(rect) else {
            return;
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let (y, top) = (found[i].1, self.doc.scroll.pos());
        let page = f64::from(rect.size.h);
        if y < top || y > top + page - 2.0 * f64::from(self.shows.row_h) {
            let to = (y - page / 3.0).clamp(0.0, b.max);
            self.doc.scroll.glide_to(to, Instant::now(), b);
        }
    }

    /// A press on its page, drawn as `page`, on `hit` (`None`: on none of
    /// it): a link opens, a code block's "Copy" copies it, and a block puts
    /// the review's caret on the line pressed. The page stays where it is,
    /// and so does the review: a double click or a drag would land on what
    /// moved under it. `None` under a sheet, which takes the clicks.
    pub(crate) fn press(
        &mut self,
        hit: Option<DocPageHit>,
        facts: PressFacts,
        page: &DrawnPage,
        env: Env,
    ) -> Option<Vec<DocEffect>> {
        if self.wd.sheet(env).is_some() {
            return None;
        }
        let Some(hit) = hit else {
            return Some(Vec::new());
        };
        let view = &page.view;
        // A click off the comment being written keeps it, as in the review;
        // its card's own rows and buttons are on it.
        let on_editor = match &hit {
            DocPageHit::Card(k, ..) => (view.cards.get(*k)).is_some_and(|card| {
                (card.rows.iter()).any(|(r, _)| matches!(r, chrome::DetailRow::Editor { .. }))
            }),
            DocPageHit::Button(_) => true,
            _ => false,
        };
        if !on_editor {
            self.wd.with_diff(env, |diff, ctx| diff.save_editing(ctx));
        }
        let (b, y) = match hit {
            DocPageHit::Link(url) => return Some(vec![DocEffect::OpenLink(url)]),
            DocPageHit::Copy(text) => return Some(vec![DocEffect::Copy(text)]),
            DocPageHit::Card(k, i, at) => return Some(self.press_card(k, i, at, facts, env)),
            // Asked about first, on the sheet the review's title button opens.
            DocPageHit::Button(ReposButton::DropOutdated) => {
                if self.wd.diff.outdated_count() > 0 {
                    self.wd.clearing = Some(0);
                    self.wd.clearing_outdated = true;
                }
                return Some(Vec::new());
            }
            // The caret block's: as on the review's cursor line.
            DocPageHit::Button(button) => return Some(vec![DocEffect::Button(button)]),
            // The review's own comment: the review takes the keys there.
            DocPageHit::Said(b) => {
                self.focus_pane(Pane::Review, env);
                (b, None)
            }
            DocPageHit::Block(b, y) => {
                self.focus_pane(Pane::Page, env);
                (b, Some(y))
            }
        };
        self.press_block(b, y, view.rect, env);
        Some(Vec::new())
    }

    /// A press on row `i` of card `k`, at `at` on the comment being written.
    fn press_card(
        &mut self,
        k: usize,
        i: usize,
        at: Option<(usize, usize)>,
        facts: PressFacts,
        env: Env,
    ) -> Vec<DocEffect> {
        self.focus_pane(Pane::Page, env);
        let PressFacts { count, shift } = facts;
        let count = count.max(1);
        // On the comment being written, the caret goes there; held, it selects.
        if let Some((w, col)) = at {
            let pressed =
                (self.wd).with_diff(env, |diff, _| diff.press_editor_wrap(w, col, shift, count));
            return vec![DocEffect::HoldDiff {
                editor: pressed && count == 1,
            }];
        }
        if self.wd.diff.editing.is_none() {
            match self.shows.card_of.get(k) {
                Some(&CardOf::Row(row)) => {
                    (self.wd).with_diff(env, |diff, ctx| diff.click_card(row + i, ctx));
                }
                // Not a row the caret can go to: written in place.
                Some(&CardOf::Comment(c)) => {
                    (self.wd).with_diff(env, |diff, ctx| diff.edit_comment(c, ctx));
                }
                _ => {}
            }
        }
        Vec::new()
    }

    /// A press on block `b` of the page in `rect`, `y` down it (`None`: on
    /// its dot): the review's caret to the line there.
    fn press_block(&mut self, b: usize, y: Option<f64>, rect: chrome::Rect, env: Env) {
        let Some((_, spans)) = self.spans(rect) else {
            return;
        };
        let lines = self.doc.lines.clone();
        let line = match y {
            Some(y) => doc_page::clicked_line(&lines, &spans, b, y),
            // A dot: the line its first comment is on, which its card is under.
            None => (self.wd.diff.comment_lines(Some(MadeIn::Source)).into_iter())
                .map(|(line, _)| line)
                .find(|&line| doc_page::pick_block(&lines, line) == Some(b))
                .unwrap_or_else(|| lines.get(b).map_or(1, |l| l.0)),
        };
        // On a block of text, the cursor takes it all, as Down does; not
        // for a dot's comment, on its line.
        let stop = (self.page_stops().into_iter())
            .filter(|_| y.is_some())
            .find(|&(a, b)| {
                (self.wd.diff.row_of_line(line)).is_some_and(|row| a <= row && row <= b)
            });
        let top = self.wd.with_diff(env, |diff, ctx| {
            if let Some(row) = diff.row_of_line(line) {
                diff.caret_to(row, 0, ctx);
            }
            if let Some((a, b)) = stop.filter(|_| !diff.selecting_lines()) {
                diff.set_cursor(b, Some(a));
            }
            diff.top_line()
        });
        let page = doc_page::y_line(&lines, &spans, self.doc.top());
        self.doc.stood = top.map(|top| (page, top));
        self.followed = file_page::caret(&self.wd.diff, &self.doc).map(Spot::Block);
    }

    /// A press on the comment being written on its page, drawn as `page`,
    /// held to `pos`: its selection reaches the char there. False with it
    /// drawn on no card of the page (in Split, in the review).
    pub(crate) fn drag(&mut self, page: &DrawnPage, pos: Point<f64, Logical>, env: Env) -> bool {
        let Some((w, col)) = chrome::doc_page_editor_char(page, pos) else {
            return false;
        };
        (self.wd).with_diff(env, |diff, _| diff.drag_editor_wrap(w, col));
        true
    }

    /// Give pane `pane` the keys, in Split: not while a comment is being
    /// written, which stays in its pane, nor while a sheet is over the tab,
    /// whose clicks are its own.
    pub(crate) fn focus_pane(&mut self, pane: Pane, env: Env) {
        if self.mode == DocMode::Split
            && self.wd.diff.editing.is_none()
            && self.wd.sheet(env).is_none()
        {
            self.focus = pane;
        }
    }

    /// Show `mode`: not while a comment is being written, so its draft
    /// never moves between panes.
    pub(crate) fn set_mode(&mut self, mode: DocMode) -> Vec<DocEffect> {
        if self.mode == mode {
            return Vec::new();
        }
        if self.wd.diff.editing.is_some() {
            return vec![DocEffect::Warn(DRAFT_OPEN)];
        }
        self.mode = mode;
        Vec::new()
    }

    /// Whether this press goes to the next of its modes: Ctrl+Shift+V is a
    /// paste only while a comment or the search is being typed.
    pub(crate) fn cycles(&self, mods: &ModifiersState, sym: Keysym) -> bool {
        let v = matches!(sym, Keysym::v | Keysym::V);
        v && mods.ctrl
            && mods.shift
            && !(mods.alt || mods.logo)
            && self.wd.diff.editing.is_none()
            && !self.wd.diff.search_focused()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::Rect;
    use crate::git::worktrees::diff::tests::{ENV, doc};

    fn mods(ctrl: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            ctrl,
            shift,
            ..ModifiersState::default()
        }
    }

    /// Discover's brief in its tab in `mode`, its page laid out as a frame
    /// does (`Gerdr::sync_doc_tab`): a heading, then a paragraph.
    fn tab(mode: DocMode) -> ReviewTab {
        let mut tab = ReviewTab::new(doc(), mode);
        tab.page = Some(Rect::new((0, 0).into(), (900, 600).into()));
        project(&mut tab);
        tab
    }

    /// What the tab shows worked out again, as every frame does.
    fn project(tab: &mut ReviewTab) {
        let shows = tab.shows();
        let (made_in, hidden) = file_page::sides(shows);
        tab.wd.diff.made_in = made_in;
        tab.wd.with_diff(ENV, |diff, ctx| {
            diff.set_hidden(hidden, ctx);
            diff.rewrap(ctx);
        });
        let text = tab.wd.doc().and_then(|d| d.text.clone()).unwrap();
        tab.doc.set_text(Ok(&text), None);
        let ReviewTab { wd, doc, .. } = tab;
        tab.shows = wd.with_diff(ENV, |diff, ctx| {
            file_page::project(diff, doc, shows, ctx, 20)
        });
    }

    /// The page as a frame draws it.
    fn drawn(tab: &ReviewTab) -> DrawnPage {
        DrawnPage::of(tab.page_view().unwrap())
    }

    fn key(tab: &mut ReviewTab, mods: ModifiersState, sym: Keysym) -> Option<Vec<DocEffect>> {
        let page = drawn(tab);
        tab.key(&mods, sym, sym, Some(&page), ENV)
    }

    fn press(tab: &mut ReviewTab, hit: DocPageHit) -> Option<Vec<DocEffect>> {
        let page = drawn(tab);
        let facts = PressFacts {
            count: 1,
            shift: false,
        };
        tab.press(Some(hit), facts, &page, ENV)
    }

    /// A comment being written on the caret's block, `text` typed in it.
    fn write(tab: &mut ReviewTab, text: &str) {
        assert_eq!(key(tab, mods(false, false), Keysym::Down), Some(vec![]));
        assert_eq!(key(tab, mods(false, false), Keysym::c), None);
        let done = tab.wd.key(&mods(false, false), Keysym::c, Keysym::c, ENV);
        assert!(done.is_none(), "{done:?}");
        for ch in text.chars() {
            let sym = Keysym::from_char(ch);
            tab.wd.key(&mods(false, false), sym, sym, ENV);
        }
        assert!(tab.wd.diff.editing.is_some());
        project(tab);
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
    fn a_sheet_over_the_tab_takes_its_keys_first() {
        let mut tab = tab(DocMode::Preview);
        tab.wd.help = Some(0);
        for sym in [Keysym::Down, Keysym::slash, Keysym::asterisk, Keysym::End] {
            assert_eq!(key(&mut tab, mods(false, false), sym), None, "{sym:?}");
        }
        assert!(tab.search.is_none());
        assert_eq!(press(&mut tab, DocPageHit::Block(0, 0.0)), None);
    }

    #[test]
    fn a_comment_being_written_takes_every_key() {
        let mut tab = tab(DocMode::Preview);
        write(&mut tab, "hi");
        for sym in [Keysym::Down, Keysym::slash, Keysym::asterisk, Keysym::space] {
            assert_eq!(key(&mut tab, mods(false, false), sym), None, "{sym:?}");
        }
        assert!(tab.search.is_none());
        // Its Ctrl+Shift+V is a paste.
        assert!(!tab.cycles(&mods(true, true), Keysym::V));
    }

    #[test]
    fn the_search_typed_in_beats_the_page_but_chords_go_on() {
        let mut tab = tab(DocMode::Preview);
        let at = tab.wd.diff.cursor_range();
        assert_eq!(
            key(&mut tab, mods(false, false), Keysym::slash),
            Some(vec![DocEffect::StopRepeat])
        );
        assert_eq!(key(&mut tab, mods(false, false), Keysym::j), Some(vec![]));
        assert_eq!(tab.search.as_ref().unwrap().needle(), "j");
        assert_eq!(tab.wd.diff.cursor_range(), at);
        // Ctrl+Enter is the tab's.
        assert_eq!(key(&mut tab, mods(true, false), Keysym::Return), None);
        // Ctrl+Shift+V goes round the modes while the search is the page's.
        assert!(tab.cycles(&mods(true, true), Keysym::V));
    }

    #[test]
    fn typing_in_the_page_search_goes_to_its_first_match_on_the_drawn_page() {
        let mut tab = tab(DocMode::Preview);
        key(&mut tab, mods(false, false), Keysym::slash);
        for ch in "password".chars() {
            key(&mut tab, mods(false, false), Keysym::from_char(ch));
        }
        assert!(tab.search.as_ref().unwrap().at.is_some());
        // Nothing found, nothing to go to.
        key(&mut tab, mods(false, false), Keysym::z);
        assert_eq!(tab.search.as_ref().unwrap().at, None);
    }

    #[test]
    fn star_does_nothing_on_the_page() {
        let mut tab = tab(DocMode::Preview);
        let at = tab.wd.diff.cursor_range();
        assert_eq!(
            key(&mut tab, mods(false, false), Keysym::asterisk),
            Some(vec![])
        );
        assert_eq!(
            key(&mut tab, mods(false, false), Keysym::numbersign),
            Some(vec![])
        );
        assert_eq!(tab.wd.diff.cursor_range(), at);
        assert!(
            tab.wd
                .diff
                .search_field_mut()
                .is_none_or(|f| f.line().is_empty())
        );
    }

    #[test]
    fn up_and_down_go_block_by_block_and_reach_on_while_selecting() {
        let mut tab = tab(DocMode::Preview);
        let stops = tab.page_stops();
        assert_eq!(stops.len(), 2, "{stops:?}");
        key(&mut tab, mods(false, false), Keysym::Down);
        let (a, b) = stops[0];
        assert_eq!(tab.wd.diff.cursor_range(), Some((a, b)));
        key(&mut tab, mods(false, false), Keysym::j);
        assert_eq!(tab.wd.diff.cursor_range(), Some(stops[1]));
        key(&mut tab, mods(false, false), Keysym::Up);
        assert_eq!(tab.wd.diff.cursor_range(), Some(stops[0]));
        // Selecting lines, the range reaches on to the next block's end.
        tab.wd.key(&mods(false, true), Keysym::V, Keysym::V, ENV);
        assert!(tab.wd.diff.selecting_lines());
        key(&mut tab, mods(false, false), Keysym::Down);
        let (lo, hi) = tab.wd.diff.cursor_range().unwrap();
        assert!(lo <= stops[0].0 && hi == stops[1].1, "{lo}..{hi}");
    }

    #[test]
    fn what_isnt_the_pages_goes_to_the_review_laid_out_or_not() {
        let mut tab = tab(DocMode::Preview);
        assert_eq!(key(&mut tab, mods(false, false), Keysym::c), None);
        assert_eq!(key(&mut tab, mods(true, false), Keysym::Return), None);
        // Before the page has a place.
        tab.page = None;
        assert_eq!(
            tab.key(&mods(false, false), Keysym::c, Keysym::c, None, ENV),
            None
        );
        // In Review, every key is the review's.
        let mut review = self::tab(DocMode::Review);
        assert_eq!(
            review.key(&mods(false, false), Keysym::Down, Keysym::Down, None, ENV),
            None
        );
    }

    #[test]
    fn a_click_on_a_cards_row_puts_the_caret_there() {
        let mut tab = tab(DocMode::Preview);
        write(&mut tab, "hi");
        // Saved by a click on the page off it.
        assert_eq!(press(&mut tab, DocPageHit::Block(0, 0.0)), Some(vec![]));
        assert!(tab.wd.diff.editing.is_none());
        assert_eq!(tab.wd.diff.review.comments.len(), 1);
        project(&mut tab);
        let k = (tab.shows.card_of.iter())
            .position(|c| matches!(c, CardOf::Row(_)))
            .expect("a card of a row");
        let Some(&CardOf::Row(row)) = tab.shows.card_of.get(k) else {
            unreachable!()
        };
        assert_eq!(press(&mut tab, DocPageHit::Card(k, 0, None)), Some(vec![]));
        assert_eq!(tab.wd.diff.cursor_range().map(|(_, hi)| hi), Some(row));
    }

    #[test]
    fn a_press_on_the_comment_being_written_holds_to_select() {
        let mut tab = tab(DocMode::Preview);
        write(&mut tab, "hi");
        let k = (tab.page_view().unwrap().cards.iter())
            .position(|c| {
                (c.rows.iter()).any(|(r, _)| matches!(r, chrome::DetailRow::Editor { .. }))
            })
            .expect("the card being written");
        let effects = press(&mut tab, DocPageHit::Card(k, 0, Some((0, 1))));
        assert_eq!(effects, Some(vec![DocEffect::HoldDiff { editor: true }]));
        assert!(tab.wd.diff.editing.is_some());
    }

    #[test]
    fn links_and_copies_go_to_the_shell() {
        let mut tab = tab(DocMode::Preview);
        let url = DocPageHit::Link("https://example.com".into());
        assert_eq!(
            press(&mut tab, url),
            Some(vec![DocEffect::OpenLink("https://example.com".into())])
        );
        assert_eq!(
            press(&mut tab, DocPageHit::Copy("x".into())),
            Some(vec![DocEffect::Copy("x".into())])
        );
        let button = DocPageHit::Button(ReposButton::SaveComment);
        assert_eq!(
            press(&mut tab, button),
            Some(vec![DocEffect::Button(ReposButton::SaveComment)])
        );
    }

    #[test]
    fn a_dot_gives_the_review_the_keys_and_a_block_the_page() {
        let mut tab = tab(DocMode::Split);
        press(&mut tab, DocPageHit::Block(1, 0.0));
        assert_eq!(tab.focus, Pane::Page);
        press(&mut tab, DocPageHit::Said(1));
        assert_eq!(tab.focus, Pane::Review);
    }

    #[test]
    fn split_keeps_its_pane_while_writing_or_under_a_sheet() {
        let mut tab = tab(DocMode::Split);
        tab.wd.help = Some(0);
        tab.focus_pane(Pane::Page, ENV);
        assert_eq!(tab.focus, Pane::Review);
        tab.wd.help = None;
        tab.focus = Pane::Page;
        write(&mut tab, "hi");
        tab.focus_pane(Pane::Review, ENV);
        assert_eq!(tab.focus, Pane::Page);
        // Nor does the mode change under it.
        assert_eq!(
            tab.set_mode(DocMode::Review),
            vec![DocEffect::Warn(DRAFT_OPEN)]
        );
        assert_eq!(tab.mode, DocMode::Split);
    }
}
