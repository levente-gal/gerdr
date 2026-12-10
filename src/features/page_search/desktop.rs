//! What a gerdr with a window adds to `page_search`.

use super::*;
use crate::{Gerdr, chrome::TabColumn};

impl Gerdr {
    /// Whether the page on the feature tab can be searched: a stage's, not
    /// the keys list, and not Code review's under the rail, whose diff has
    /// a search of its own.
    pub(crate) fn page_searchable(&self) -> bool {
        let Some(panel) = &self.ui.overlays.feature_tab.panel else {
            return false;
        };
        let Some(feature) = self.feature(&panel.project, &panel.slug) else {
            return false;
        };
        !panel.keys && !crate::features::stages::code_review::review_page(panel, feature)
    }

    /// A key for page search on the feature tab (`page_search::key`);
    /// false when it isn't the search's. A note being written takes the
    /// keys from it.
    pub(crate) fn page_search_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> bool {
        let searchable = self.page_searchable();
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return false;
        };
        if !searchable {
            panel.stop_search_typing();
            return false;
        }
        let writing = panel.note.is_some();
        let Some(did) = key(&mut panel.search, mods, sym, typed, writing) else {
            return false;
        };
        self.page_search_did(did);
        true
    }

    /// A press on page search's bar on the feature tab (`page_search::click`).
    pub(crate) fn page_search_click(&mut self, part: chrome::SearchPart) {
        if !self.page_searchable() {
            return;
        }
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        if let Some(did) = click(&mut panel.search, part) {
            self.page_search_did(did);
        }
    }

    /// What page search did on the feature tab, finished.
    fn page_search_did(&mut self, did: Did) {
        match did {
            Did::Took => self.sync_feature_page(),
            Did::Typing => {
                self.stop_key_repeat();
                self.sync_feature_page();
            }
            Did::GoTo(back) => self.go_to_match(back),
        }
    }

    /// The places page search finds on the page with every card open,
    /// each by its key (`chrome::MatchKey`), top to bottom: what it
    /// counts and goes through. Empty while it looks for nothing.
    pub(crate) fn page_matches(&self) -> Vec<MatchKey> {
        let Some(mut view) = self.feature_tab_view() else {
            return Vec::new();
        };
        if view.marks.needle.is_empty() {
            return Vec::new();
        }
        open_every_card(&mut view);
        let layout = chrome::feature_tab_layout(&view, self.content_rect());
        chrome::match_keys(&layout.matches)
    }

    /// Go to the next match (`Some(back)`: the one before), or with `None`
    /// to the first, as typing does: its card selected and the page
    /// scrolled to it. Nothing scrolls with no match.
    pub(crate) fn go_to_match(&mut self, back: Option<bool>) {
        let keys = self.page_matches();
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        let Some(search) = panel.search.as_mut() else {
            return;
        };
        search.go(&keys, back);
        let Some(key) = search.at else {
            return self.sync_feature_page();
        };
        // A finding's card is selected; a fix round's has no selection.
        let view = key.card.and_then(|_| self.feature_tab_view());
        let finding = key
            .card
            .zip(view)
            .and_then(|(k, view)| finding_of(&view, k));
        if let (Some(n), Some(panel)) = (finding, self.ui.overlays.feature_tab.panel.as_mut()) {
            panel.select_card(n);
        }
        self.sync_feature_page();
        let Some((_, layout)) = self.feature_tab_parts() else {
            return;
        };
        let Some(m) = layout.found_at.and_then(|i| layout.matches.get(i)) else {
            return;
        };
        self.reveal_page_line(m.line);
    }

    /// Scroll the page to show line `line` of its text, as laid out now.
    pub(crate) fn reveal_page_line(&mut self, line: usize) {
        let Some((_, layout)) = self.feature_tab_parts() else {
            return;
        };
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        panel.reveal(TabColumn::Page, |pos| layout.reveal_line(line, pos));
    }
}
