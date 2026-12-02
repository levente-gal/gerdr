//! Page search: find in the page of a stage on the feature tab. `/` or
//! Ctrl+F opens its bar over the page's column; what is typed is found
//! as it is typed (smart case, see `crate::text::find`) in every line of
//! text the page shows: its files, cards, checks and their output,
//! criteria and headings, and the activity when it is at the page's end.
//! Its matches are tinted and nothing is hidden; Enter or `n` goes to the
//! next, Shift+Enter or Shift+N to the one before, the page scrolling to
//! it, and the card it is in opens while it is the one gone to. Esc
//! clears what is typed, then closes it. `*` and `#` on the page search
//! for the text selected, else the word under the pointer (`page_text`).
//! Another stage's page closes it.
//!
//! Matches are counted with every card open (`Gerdr::page_matches`): one
//! in a folded card counts and can be gone to. The one gone to is kept as
//! the card it is in and which of that card's it is (`chrome::MatchKey`),
//! so the page changing as work runs never moves it, nor scrolls.

use smithay::input::keyboard::{Keysym, ModifiersState};

use crate::{
    Gerdr, chrome,
    chrome::{MatchKey, PageMatch, PageSection, TabColumn},
    ui::key_table::{self, Binding},
    ui::text_field::{Edit, TextField},
};

/// What its field says while empty.
pub(crate) const PLACEHOLDER: &str = "Search the page";

/// Page search on the feature tab's page, open. It stays with the panel
/// until another stage's page shows.
#[derive(Debug, Default)]
pub struct Search {
    pub query: TextField,
    /// Its field has the keys, not the page.
    pub typing: bool,
    /// It finds the query only as a word of its own: `*` and `#` searched
    /// for the word under the pointer. Typing ends it.
    pub whole: bool,
    /// The match gone to; `None` before any.
    pub at: Option<MatchKey>,
}

impl Search {
    /// What it looks for, as typed (see `crate::text::find`); empty for nothing.
    pub fn needle(&self) -> String {
        self.query.trim().to_owned()
    }

    /// Esc with something typed: nothing is, the field with the keys.
    pub(crate) fn clear(&mut self) {
        self.query.clear();
        (self.typing, self.whole, self.at) = (true, false, None);
    }

    /// A key while its field has the keys. What it did to the field.
    pub(crate) fn key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Edit {
        let edit = self.query.key(mods, sym, typed);
        if edit == Edit::Changed {
            // What is typed is found anywhere, not as a word of its own.
            (self.whole, self.at) = (false, None);
        }
        edit
    }
}

/// Which of `keys` (`chrome::match_keys` of the page's matches, every card
/// open) to go to from `at`: the next, or (`back`) the one before, round
/// the ends; the first (`back`: the last) from none, or from one no longer
/// there. `None` with none.
pub fn step(keys: &[MatchKey], at: Option<MatchKey>, back: bool) -> Option<usize> {
    let n = keys.len();
    if n == 0 {
        return None;
    }
    match at.and_then(|at| keys.iter().position(|k| *k == at)) {
        Some(i) if back => Some((i + n - 1) % n),
        Some(i) => Some((i + 1) % n),
        None if back => Some(n - 1),
        None => Some(0),
    }
}

/// What a key does to page search (`SEARCH_KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchKey {
    /// Open it, the keys in its field.
    Open,
    /// Give its field the keys again.
    Type,
    /// Empty its field.
    Clear,
    Close,
    /// Go to the next match, or (`true`) the one before.
    Next(bool),
    /// Give the keys back to the page, keeping it open.
    ToPage,
    /// Take the key and do nothing: Ctrl+F in its field.
    Hold,
}

/// Page search as its keys read it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SearchCtx {
    /// It is open.
    open: bool,
    /// Its field has the keys.
    typing: bool,
    /// Its field holds nothing.
    empty: bool,
    /// It looks for something (`Search::needle`).
    finds: bool,
    /// A card's note is being written.
    writing: bool,
}

impl SearchCtx {
    pub(crate) fn of(search: Option<&Search>, writing: bool) -> Self {
        Self {
            open: search.is_some(),
            typing: search.is_some_and(|s| s.typing),
            empty: search.is_none_or(|s| s.query.is_empty()),
            finds: search.is_some_and(|s| !s.needle().is_empty()),
            writing,
        }
    }

    /// `/` and Ctrl+F: open it, or give its field the keys again.
    fn opens(&self) -> Option<SearchKey> {
        match (self.open, self.typing) {
            (false, _) if !self.writing => Some(SearchKey::Open),
            (true, false) => Some(SearchKey::Type),
            _ => None,
        }
    }

    /// `n` and Shift+N, as vim's: through what it found.
    fn steps(&self, back: bool) -> Option<SearchKey> {
        (self.open && !self.typing && self.finds).then_some(SearchKey::Next(back))
    }

    /// Enter and Shift+Enter in its field.
    fn enters(&self, back: bool) -> Option<SearchKey> {
        self.typing.then_some(SearchKey::Next(back))
    }

    /// Tab and Down in its field: as a list's moves, not hinted.
    fn leaves(&self) -> Option<SearchKey> {
        self.typing.then_some(SearchKey::ToPage)
    }
}

/// The keys of page search, before the page's own.
pub(crate) const SEARCH_KEYS: &[Binding<SearchCtx, SearchKey>] = &[
    Binding {
        chord: "/",
        does: |c| c.opens().filter(|k| *k == SearchKey::Open),
        footer: false,
        f1: "search the page: its matches tinted, nothing hidden",
    },
    Binding {
        chord: "/",
        does: SearchCtx::opens,
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Shift+/",
        does: SearchCtx::opens,
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Super+/",
        does: SearchCtx::opens,
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Ctrl+F",
        does: |c| match c.typing {
            true => Some(SearchKey::Hold),
            false => c.opens(),
        },
        footer: false,
        f1: "search the page, as /",
    },
    Binding {
        chord: "Enter",
        does: |c| c.enters(false),
        footer: true,
        f1: "searching: go to the next match",
    },
    Binding {
        chord: "Shift+Enter",
        does: |c| c.enters(true),
        footer: true,
        f1: "searching: go to the match before",
    },
    Binding {
        chord: "Tab",
        does: SearchCtx::leaves,
        footer: false,
        f1: "searching: back to the page, the search open",
    },
    Binding {
        chord: "Down",
        does: SearchCtx::leaves,
        footer: false,
        f1: "",
    },
    Binding {
        chord: "n",
        does: |c| c.steps(false),
        footer: true,
        f1: "go to the next match",
    },
    Binding {
        chord: "Shift+N",
        does: |c| c.steps(true),
        footer: true,
        f1: "go to the match before",
    },
    Binding {
        chord: "Esc",
        does: |c| {
            c.open.then_some(match c.empty {
                true => SearchKey::Close,
                false => SearchKey::Clear,
            })
        },
        footer: true,
        f1: "clear the search, then close it",
    },
];

/// The footer's hints of page search `search`, as it stands: its field's
/// while it has the keys, else those it adds to the page's.
pub(crate) fn search_hints(search: Option<&Search>) -> Vec<(String, String)> {
    let ctx = SearchCtx::of(search, false);
    let label = |k: &SearchKey| {
        match k {
            SearchKey::Next(_) => "next / previous match",
            SearchKey::Close if ctx.typing => "close",
            SearchKey::Clear if ctx.typing => "clear",
            SearchKey::Close => "close search",
            SearchKey::Clear => "clear search",
            SearchKey::Open | SearchKey::Type | SearchKey::ToPage | SearchKey::Hold => "",
        }
        .to_owned()
    };
    crate::features::page_text::paired(key_table::hints(SEARCH_KEYS, &ctx, label))
}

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

    /// Open page search, the keys in its field.
    pub(crate) fn open_page_search(&mut self) {
        if !self.page_searchable() {
            return;
        }
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.open_search();
        }
        self.stop_key_repeat();
        self.sync_feature_page();
    }

    /// Close page search: its matches go.
    pub(crate) fn close_page_search(&mut self) {
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.close_search();
        }
        self.sync_feature_page();
    }

    /// A key for page search; false when it isn't the search's. `/` and
    /// Ctrl+F open it; while its field has the keys, what is typed goes
    /// there, Enter and Shift+Enter go through its matches, Tab and Down
    /// give the keys back to the page, and Esc clears it, then closes it.
    /// With the keys on the page, `n`, Shift+N and Esc work too.
    pub(crate) fn page_search_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> bool {
        if !self.page_searchable() {
            if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                panel.stop_search_typing();
            }
            return false;
        }
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return false;
        };
        let ctx = SearchCtx::of(panel.search.as_ref(), panel.note.is_some());
        let pressed = key_table::press(SEARCH_KEYS, &ctx, mods, sym);
        let Some(search) = panel.search_mut() else {
            if pressed == Some(SearchKey::Open) {
                self.open_page_search();
                return true;
            }
            return false;
        };
        match pressed {
            Some(SearchKey::Close) => {
                self.close_page_search();
                return true;
            }
            Some(SearchKey::Clear) => {
                search.clear();
                self.sync_feature_page();
                return true;
            }
            Some(SearchKey::Type) => {
                search.typing = true;
                self.stop_key_repeat();
                return true;
            }
            Some(SearchKey::Next(back)) => {
                self.go_to_match(Some(back));
                return true;
            }
            Some(SearchKey::ToPage) => {
                search.typing = false;
                self.sync_feature_page();
                return true;
            }
            Some(SearchKey::Hold) => return true,
            Some(SearchKey::Open) | None => {}
        }
        if !search.typing {
            return false;
        }
        let edit = search.key(mods, sym, typed);
        // Chords not the field's are the tab's: Ctrl+Enter, say.
        if edit == Edit::Ignored && (mods.ctrl || mods.alt || mods.logo) {
            return false;
        }
        if edit == Edit::Changed {
            self.go_to_match(None);
        }
        true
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
        let at = match back {
            Some(back) => step(&keys, search.at, back),
            None => step(&keys, None, false),
        };
        search.at = at.map(|i| keys[i]);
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

/// Every card of `view`'s page open, as page search counts its matches.
pub(crate) fn open_every_card(view: &mut chrome::FeatureTabView) {
    for section in &mut view.page.sections {
        open_card(section);
    }
}

/// The card of `view`'s page that the match gone to (`marks.found_at`) is
/// in opened, if folded: the others stay as they are.
pub(crate) fn open_found_card(view: &mut chrome::FeatureTabView) {
    let k = view.marks.found_at.and_then(|k| k.card);
    if let Some(section) = k.and_then(|k| view.page.sections.get_mut(k)) {
        open_card(section);
    }
}

/// `section` open, if a card that folds: a finding's or a fix round's,
/// shown if folded away under its run's row.
fn open_card(section: &mut PageSection) {
    if let PageSection::Folded(inner) = section {
        *section = std::mem::replace(&mut **inner, PageSection::Heading(String::new()));
    }
    match section {
        PageSection::Finding(card) => card.collapsed = false,
        PageSection::Round(card) => card.open = true,
        _ => {}
    }
}

/// Which of the page's finding cards section `k` is, if one.
fn finding_of(view: &chrome::FeatureTabView, k: usize) -> Option<usize> {
    let sections = &view.page.sections;
    matches!(sections.get(k)?, PageSection::Finding(_)).then(|| {
        (sections[..k].iter())
            .filter(|s| matches!(s, PageSection::Finding(_)))
            .count()
    })
}

/// How many of `matches` the bar counts, and which it is at: "3 of 17".
pub(crate) fn count(keys: &[MatchKey], at: Option<MatchKey>) -> String {
    let current = at.and_then(|at| keys.iter().position(|k| *k == at));
    chrome::search_count(true, keys.len(), current)
}

/// The match of `matches` a `*` from `line` at char `ch` starts on: the
/// one there.
pub(crate) fn match_at(matches: &[PageMatch], line: usize, ch: usize) -> Option<MatchKey> {
    let i = (matches.iter()).position(|m| m.line == line && m.range.start == ch)?;
    chrome::match_keys(matches).get(i).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(card: Option<usize>, nth: usize) -> MatchKey {
        MatchKey { card, nth }
    }

    #[test]
    fn stepping_goes_round_the_ends_and_starts_afresh_off_any() {
        let keys = [key(None, 0), key(Some(1), 0), key(Some(1), 1)];
        assert_eq!(step(&keys, None, false), Some(0));
        assert_eq!(step(&keys, None, true), Some(2));
        assert_eq!(step(&keys, Some(keys[2]), false), Some(0));
        assert_eq!(step(&keys, Some(keys[0]), true), Some(2));
        assert_eq!(step(&keys, Some(keys[1]), false), Some(2));
        // One gone from the page: from the start again.
        assert_eq!(step(&keys, Some(key(Some(4), 0)), false), Some(0));
        assert_eq!(step(&[], None, false), None);
    }

    #[test]
    fn the_count_says_where_it_is_of_how_many() {
        let keys = [key(None, 0), key(Some(0), 0)];
        assert_eq!(count(&keys, Some(keys[1])), "2 of 2");
        assert_eq!(count(&keys, None), "2 found");
        assert_eq!(count(&[], None), "No matches");
    }

    /// The search closed, open and typing (empty or not), and open with
    /// the keys on the page (empty, finding, or only spaces).
    fn searches() -> Vec<Option<Search>> {
        let with = |text: &str, typing: bool| {
            let mut search = Search {
                typing,
                ..Search::default()
            };
            search.query.set(text);
            Some(search)
        };
        vec![
            None,
            with("", true),
            with("csv", true),
            with("", false),
            with("csv", false),
            with("  ", false),
        ]
    }

    #[test]
    fn its_keys_are_one_table_its_footer_reads() {
        let hints = |search: Option<Search>| -> Vec<String> {
            (search_hints(search.as_ref()).into_iter())
                .map(|(k, w)| format!("{k} {w}"))
                .collect()
        };
        let [closed, typing, typed, open, found, spaces] = searches().try_into().unwrap();
        // Closed, its button and F1 say how to open it.
        assert!(hints(closed).is_empty());
        assert_eq!(
            hints(typing),
            ["Enter / Shift+Enter next / previous match", "Esc close"]
        );
        assert_eq!(
            hints(typed),
            ["Enter / Shift+Enter next / previous match", "Esc clear"]
        );
        assert_eq!(hints(open), ["Esc close search"]);
        assert_eq!(
            hints(found),
            ["n / Shift+N next / previous match", "Esc clear search"]
        );
        assert_eq!(hints(spaces), ["Esc clear search"]);
        let press = |search: Option<Search>, writing, chord: &str| {
            let (mods, sym) = crate::keys::hint_key(chord).unwrap();
            let ctx = SearchCtx::of(search.as_ref(), writing);
            key_table::press(SEARCH_KEYS, &ctx, &mods, sym)
        };
        let [closed, typing, typed, open, found, _] = searches().try_into().unwrap();
        assert_eq!(press(closed, true, "/"), None, "a note is written");
        assert_eq!(press(typing, false, "Ctrl+F"), Some(SearchKey::Hold));
        assert_eq!(
            press(typed, false, "Shift+Enter"),
            Some(SearchKey::Next(true))
        );
        assert_eq!(press(open, false, "Ctrl+F"), Some(SearchKey::Type));
        assert_eq!(press(found, false, "Shift+N"), Some(SearchKey::Next(true)));
        let [closed, typing, ..]: [Option<Search>; 6] = searches().try_into().unwrap();
        assert_eq!(press(closed, false, "Super+/"), Some(SearchKey::Open));
        assert_eq!(press(typing, false, "Tab"), Some(SearchKey::ToPage));
        // Enter with the keys on the page is the page's primary.
        let [.., found, _]: [Option<Search>; 6] = searches().try_into().unwrap();
        assert_eq!(press(found, false, "Enter"), None);
    }
}
