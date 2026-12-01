//! The feature tab's steps: each change the shell makes to the tab's panel
//! and the state kept with it (ADR 0009 "Panel jobs"). `Gerdr` reads its
//! fields, but changes them only through these.

use std::time::Instant;

use smithay::utils::{Logical, Point};

use super::{Asked, CardNote, FeaturePanel, FeatureTab, RepoSource};
use crate::chrome::{self, FeatureTabHit, TabArea, TabColumn, TextSpot};
use crate::feature::AfterStep;
use crate::features::page_text::{drag_pick, press_pick};
use crate::features::stages::manual_test::Search;
use crate::ui::scroll::{Bounds, Motion};
use crate::ui::text_field::TextField;

impl FeatureTab {
    /// The panel goes, as another project shows: it is no tab's there.
    pub(crate) fn drop_panel(&mut self) {
        self.panel = None;
    }

    /// Feature `slug` of project `home` to show once `home` is entered.
    pub(crate) fn wait_for_project(&mut self, home: &str, slug: &str) {
        self.pending = Some((home.to_owned(), slug.to_owned()));
    }

    /// The feature waiting for its project, if any, waiting no more.
    pub(crate) fn take_pending(&mut self) -> Option<(String, String)> {
        self.pending.take()
    }

    /// What shipping feature `slug` of `project` closed just now, for its
    /// toast: no other feature's.
    pub(crate) fn take_just_closed(&mut self, project: &str, slug: &str) -> Option<AfterStep> {
        let (p, s, step) = self.just_closed.take()?;
        (p == project && s == slug).then_some(step)
    }

    /// Shipping closed nothing to offer back: it failed.
    pub(crate) fn forget_just_closed(&mut self) {
        self.just_closed = None;
    }

    /// What the Ship sheet of `key` asked, taken to ship.
    pub(crate) fn take_asked(&mut self, key: &(String, String)) -> Option<Asked> {
        self.asked.remove(key)
    }

    /// Keep what the Ship sheet of `key` asks, for when it is confirmed.
    pub(crate) fn keep_asked(&mut self, key: (String, String), asked: Asked) {
        self.asked.insert(key, asked);
    }

    /// What Ship sheets asked, kept only for the features `kept` says are
    /// still there.
    pub(crate) fn keep_asked_of(&mut self, kept: impl Fn(&(String, String)) -> bool) {
        self.asked.retain(|key, _| kept(key));
    }

    /// The panel of feature `slug` of `project`, open on it or parked.
    pub(crate) fn panel_of_mut(&mut self, project: &str, slug: &str) -> Option<&mut FeaturePanel> {
        match self.on_mut(project, slug) {
            Some(_) => self.panel.as_mut(),
            None => (self.parked).get_mut(&(project.to_owned(), slug.to_owned())),
        }
    }

    /// The open panel, while it is feature `slug` of `project`'s.
    pub(crate) fn on_mut(&mut self, project: &str, slug: &str) -> Option<&mut FeaturePanel> {
        (self.panel.as_mut()).filter(|p| p.project == project && p.slug == slug)
    }
}

impl FeaturePanel {
    /// The page shows again in place of the list of every key (F1).
    pub(crate) fn hide_keys(&mut self) {
        self.keys = false;
    }

    /// The list of every key shows in place of the page.
    pub(crate) fn show_keys(&mut self) {
        self.keys = true;
    }

    /// On Code review's page, the review has the keys, not the rail.
    pub(crate) fn keys_to_review(&mut self) {
        self.rail_keys = false;
    }

    /// On Code review's page, the rail has the keys, not the review.
    pub(crate) fn keys_to_rail(&mut self) {
        self.rail_keys = true;
    }

    /// Code review's page shows `view`, the tab's own keys going to it.
    pub(crate) fn show_review_view(&mut self, view: chrome::ReviewView) {
        self.review_view = Some(view);
        self.keys = false;
        self.rail_keys = false;
    }

    /// Code review's page shows what goes by where the feature stands.
    pub(crate) fn review_view_by_stand(&mut self) {
        self.review_view = None;
    }

    /// Its review is no longer up to date with what shows; gone when the
    /// feature moved past it (`at_it` false), to start anew.
    pub(crate) fn review_hidden(&mut self, at_it: bool) {
        self.review_shown = false;
        if !at_it {
            self.review = None;
        }
    }

    /// Its review, made as its page first shows.
    pub(crate) fn hold_review(&mut self, wd: crate::git::worktrees::diff::WorktreeDiff) {
        self.review = Some(Box::new(wd));
    }

    /// Its review goes at `rect`, worked out for `area`.
    pub(crate) fn review_laid_out(
        &mut self,
        rect: Option<chrome::Rect>,
        area: (chrome::Rect, bool),
    ) {
        self.review_rect = rect;
        self.review_area = Some(area);
    }

    /// Its review shows, the rail's area with the keys; up to date unless
    /// a diff is `open` over it. Whether it just came to show.
    pub(crate) fn review_shows(&mut self, open: bool) -> bool {
        self.focus = TabArea::Stages;
        !std::mem::replace(&mut self.review_shown, !open)
    }

    /// Its review, made or not.
    pub(crate) fn review_mut(&mut self) -> Option<&mut crate::git::worktrees::diff::WorktreeDiff> {
        self.review.as_deref_mut()
    }

    /// A press at `pos` on the bar's button `label`: whether it is the
    /// other half of a press on another button just now
    /// (`other_button_again`), kept as the last press when not.
    pub(crate) fn press_bar(&mut self, pos: Point<f64, Logical>, label: String) -> bool {
        let now = Instant::now();
        let again = (self.bar_press.as_ref())
            .is_some_and(|last| super::other_button_again(last, now, pos, &label));
        if !again {
            self.bar_press = Some((now, pos, label));
        }
        again
    }

    /// The pointer is over `hit` of the tab, or none.
    pub(crate) fn hover(&mut self, hit: Option<FeatureTabHit>) {
        self.tab_hover = hit;
    }

    /// The cards have the keyboard.
    pub(crate) fn focus_findings(&mut self) {
        self.focus = TabArea::Findings;
    }

    /// Card `i` has the keyboard.
    pub(crate) fn select_card(&mut self, i: usize) {
        self.focus = TabArea::Findings;
        self.finding = i;
    }

    /// Card `i` stays selected, after a note's saving moved it.
    pub(crate) fn keep_card(&mut self, i: usize) {
        self.finding = i;
    }

    /// Where the expanded repositories look, read.
    pub(crate) fn found_sources(&mut self, sources: Vec<RepoSource>) {
        self.sources = sources;
    }

    /// Scroll column `col` by `motion`, within `bounds`.
    pub(crate) fn scroll_by(&mut self, col: TabColumn, motion: Motion, bounds: Bounds) {
        self.scroll[col as usize].apply(motion, Instant::now(), bounds);
    }

    /// Glide column `col` `by` pixels, within `bounds`.
    pub(crate) fn glide_by(&mut self, col: TabColumn, by: f64, bounds: Bounds) {
        let scroll = &mut self.scroll[col as usize];
        let to = scroll.pos() + by;
        scroll.glide_to(to, Instant::now(), bounds);
    }

    /// Jump column `col` `by` pixels, within 0 and `room`, stopping it.
    pub(crate) fn jump_by(&mut self, col: TabColumn, by: f64, room: f64) {
        let scroll = &mut self.scroll[col as usize];
        let to = (scroll.pos() + by).clamp(0.0, room);
        scroll.jump(to);
    }

    /// Jump column `col` to where `reveal` says, given where it is, to show
    /// something; it stays, moving on as it was, when that shows already.
    /// Whether it jumped.
    pub(crate) fn reveal(
        &mut self,
        col: TabColumn,
        reveal: impl FnOnce(f64) -> Option<f64>,
    ) -> bool {
        let scroll = &mut self.scroll[col as usize];
        let Some(to) = reveal(scroll.pos()).filter(|to| *to != scroll.pos()) else {
            return false;
        };
        scroll.jump(to);
        true
    }

    /// Each column's scroll on to `now`. Whether any still moves.
    pub(crate) fn tick_scrolls(
        &mut self,
        now: Instant,
        bounds: impl Fn(TabColumn) -> Bounds,
    ) -> bool {
        let mut still = false;
        for col in TabColumn::ALL {
            still |= self.scroll[col as usize].tick(now, bounds(col));
        }
        still
    }

    /// A press on the page's text: the selection it starts at `spot`, or
    /// none off the text. Whether one was there before.
    pub(crate) fn press_text(
        &mut self,
        spot: Option<(TextSpot, String)>,
        shift: bool,
        count: u32,
    ) -> bool {
        let had = self.pick.take();
        let was = had.is_some();
        match spot {
            None => self.pick_by = None,
            Some(spot) => {
                let (pick, by) = press_pick(had, self.pick_by, spot, shift, count);
                (self.pick, self.pick_by) = (Some(pick), Some(by));
            }
        }
        was
    }

    /// The selection on the page's text reaches `spot`, on line `said`.
    pub(crate) fn drag_text(&mut self, spot: TextSpot, said: String) {
        if let Some(pick) = self.pick.as_mut()
            && let Some(by) = self.pick_by
        {
            drag_pick(pick, by, spot, said);
        }
    }

    /// No text is selected on the page.
    pub(crate) fn unpick_text(&mut self) {
        self.pick = None;
    }

    /// The criteria's search open, its field with the keys.
    pub(crate) fn open_search(&mut self) {
        self.search.get_or_insert_with(Search::default).typing = true;
    }

    /// The criteria's search closed: they all show again.
    pub(crate) fn close_search(&mut self) {
        self.search = None;
    }

    /// The criteria's field lets the keys go, to the criteria or the page.
    pub(crate) fn stop_search_typing(&mut self) {
        if let Some(search) = self.search.as_mut() {
            search.typing = false;
        }
    }

    /// Search the criteria for `query` (`whole`: as a word of its own), as
    /// `*` and `#` do from the page's text: the criteria have the keys, at
    /// card `card` if given.
    pub(crate) fn search_for(&mut self, query: &str, whole: bool, card: Option<usize>) {
        let search = self.search.get_or_insert_with(Default::default);
        search.query.set(query);
        (search.typing, search.whole, search.at) = (false, whole, None);
        self.pick = None;
        self.focus = TabArea::Findings;
        if let Some(card) = card {
            self.finding = card;
        }
    }

    /// The criteria's search stands at match `here`.
    pub(crate) fn search_at(&mut self, here: Option<usize>) {
        if let Some(search) = self.search.as_mut() {
            search.at = here;
        }
    }

    /// Go on to the next of the search's matches, whose cards are `cards`,
    /// from the one gone to (`here`) or afresh; `back`: the one before.
    /// The match gone to, its card selected.
    pub(crate) fn next_match(
        &mut self,
        cards: &[Option<usize>],
        here: bool,
        back: bool,
    ) -> Option<usize> {
        let selected = self.finding;
        let search = self.search.as_mut()?;
        let from = if here { search.at } else { None };
        search.at = crate::features::stages::manual_test::next_match(cards, from, selected, back);
        let at = search.at?;
        if let Some(card) = cards[at] {
            self.select_card(card);
        }
        Some(at)
    }

    /// The note being written goes, saved or not.
    pub(crate) fn drop_note(&mut self) {
        self.note = None;
    }

    /// The note being written, taken to save.
    pub(crate) fn take_note(&mut self) -> Option<(CardNote, TextField)> {
        self.note.take()
    }

    /// The note being written, to type in.
    pub(crate) fn note_mut(&mut self) -> Option<&mut (CardNote, TextField)> {
        self.note.as_mut()
    }

    /// The criteria's search, to take a key.
    pub(crate) fn search_mut(&mut self) -> Option<&mut Search> {
        self.search.as_mut()
    }

    /// The field typed in on the page: the note being written, else the
    /// criteria's search while it has the keys.
    pub(crate) fn typed_field_mut(&mut self) -> Option<&mut TextField> {
        match &mut self.note {
            Some((_, field)) => Some(field),
            None => (self.search.as_mut())
                .filter(|s| s.typing)
                .map(|s| &mut s.query),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::TabArea;

    fn panel(project: &str, slug: &str) -> FeaturePanel {
        FeaturePanel {
            project: project.into(),
            slug: slug.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_reveal_jumps_only_where_the_column_does_not_stand() {
        let mut p = panel("p", "a");
        assert!(!p.reveal(TabColumn::Page, |_| None));
        assert!(!p.reveal(TabColumn::Page, Some));
        assert!(p.reveal(TabColumn::Page, |_| Some(40.0)));
        assert_eq!(p.scroll[TabColumn::Page as usize].pos(), 40.0);
        p.jump_by(TabColumn::Page, 100.0, 90.0);
        assert_eq!(p.scroll[TabColumn::Page as usize].pos(), 90.0);
    }

    #[test]
    fn a_press_on_another_bar_button_just_now_is_its_other_half() {
        let mut p = panel("p", "a");
        let at = Point::from((10.0, 10.0));
        assert!(!p.press_bar(at, "Start agent".into()));
        assert!(p.press_bar(at, "Skip review".into()));
        // The first press stays the last: its own button again is no other.
        assert!(!p.press_bar(at, "Start agent".into()));
    }

    #[test]
    fn the_tab_hands_out_only_the_features_own() {
        let mut tab = FeatureTab {
            panel: Some(panel("p", "a")),
            ..Default::default()
        };
        tab.parked.insert(("p".into(), "b".into()), panel("p", "b"));
        assert!(tab.on_mut("p", "b").is_none());
        assert_eq!(
            tab.panel_of_mut("p", "a").map(|x| x.slug.clone()),
            Some("a".into())
        );
        assert_eq!(
            tab.panel_of_mut("p", "b").map(|x| x.slug.clone()),
            Some("b".into())
        );
        assert!(tab.panel_of_mut("q", "a").is_none());
        // What shipping closed is offered back only on its own toast, once.
        tab.just_closed = Some(("p".into(), "a".into(), AfterStep::Close));
        assert_eq!(tab.take_just_closed("p", "b"), None);
        tab.just_closed = Some(("p".into(), "a".into(), AfterStep::Close));
        assert_eq!(tab.take_just_closed("p", "a"), Some(AfterStep::Close));
        assert_eq!(tab.take_just_closed("p", "a"), None);
    }

    #[test]
    fn going_to_a_match_selects_its_card() {
        use crate::features::stages::manual_test::next_match;
        let mut p = panel("p", "a");
        let cards = [Some(0), None, Some(2)];
        assert_eq!(p.next_match(&cards, false, false), None, "no search open");
        p.open_search();
        p.select_card(2);
        let want = next_match(&cards, None, 2, false);
        assert_eq!(p.next_match(&cards, false, false), want);
        let at = want.expect("a match");
        assert_eq!(p.search.as_ref().and_then(|s| s.at), Some(at));
        assert_eq!(p.finding, cards[at].unwrap_or(2));
        // A match in no card leaves the selection where it is.
        let mut q = panel("p", "a");
        q.open_search();
        q.search_at(Some(0));
        let want = next_match(&cards, Some(0), 0, false);
        assert_eq!(q.next_match(&cards, true, false), want);
        if want == Some(1) {
            assert_eq!(q.finding, 0);
        }
    }

    #[test]
    fn the_typed_field_is_the_note_then_the_search_while_it_types() {
        let mut p = panel("p", "a");
        assert!(p.typed_field_mut().is_none());
        p.open_search();
        assert!(p.typed_field_mut().is_some());
        p.stop_search_typing();
        assert!(p.typed_field_mut().is_none());
        p.search_for("csv", true, Some(3));
        let s = p.search.as_ref().expect("a search");
        assert_eq!(
            (s.needle().as_str(), s.whole, s.typing),
            ("csv", true, false)
        );
        assert_eq!((p.focus, p.finding), (TabArea::Findings, 3));
    }
}
