//! Text on the feature tab's page, selected with the pointer and copied,
//! as in the scrollback viewer: a press on it and a drag select from
//! char to char, a double click selects a word, and Ctrl+C or `y` copies
//! what is selected. `*` and `#` search the page for it (with nothing
//! selected, for the word under the pointer, as a word of its own), and
//! go to the place found after it or before it, as vim's do
//! (`page_search`).

#[cfg(feature = "desktop")]
mod desktop;

use xkeysym::Keysym;

use crate::{
    chrome::{TextPick, TextSpot},
    keys::ModifiersState,
    panes::scrollback::Grain,
    ui::key_table::{self, Binding},
};

/// What `grain` takes of `text` (the line at `at`) at `at`: the place
/// itself, the word or the gap between words there, or the whole line.
pub(crate) fn span(text: &str, at: TextSpot, grain: Grain) -> (TextSpot, TextSpot) {
    let spot = |ch| TextSpot { line: at.line, ch };
    let cs: Vec<char> = text.chars().collect();
    match grain {
        Grain::Char => (at, at),
        Grain::Line => (spot(0), spot(cs.len())),
        Grain::Word => {
            let Some(&c) = cs.get(at.ch).or(cs.last()) else {
                return (at, at);
            };
            let i = at.ch.min(cs.len() - 1);
            let word = |d: char| d.is_alphanumeric() || d == '_';
            let same = |d: char| word(d) == word(c) && d.is_whitespace() == c.is_whitespace();
            let start = (0..i).rev().find(|&j| !same(cs[j])).map_or(0, |j| j + 1);
            let end = (i..cs.len()).find(|&j| !same(cs[j])).unwrap_or(cs.len());
            (spot(start), spot(end))
        }
    }
}

/// A selection's anchor and cursor, from the span its press took (`home`)
/// to the span the pointer is on: that one's end after it, else its start.
pub(crate) fn reach(home: (TextSpot, TextSpot), to: (TextSpot, TextSpot)) -> (TextSpot, TextSpot) {
    if to.0 < home.0 {
        (home.1, to.0)
    } else {
        (home.0, to.1.max(home.1))
    }
}

/// What a press selected by, and the span it took (see `press_pick`).
pub(crate) type PickBy = (Grain, (TextSpot, TextSpot));

/// What a press at `at` on line `text` selects: from there by chars, by
/// words on a second press in a row (`count`) and by lines on a third;
/// with `shift`, the selection `had` (pressed `by`) reaches there
/// instead. Gives the selection and what its press took.
pub(crate) fn press_pick(
    had: Option<TextPick>,
    by: Option<PickBy>,
    (at, text): (TextSpot, String),
    shift: bool,
    count: u32,
) -> (TextPick, PickBy) {
    if shift && let (Some(mut pick), Some((grain, home))) = (had, by) {
        pick.said[1] = text.clone();
        (pick.anchor, pick.cursor) = reach(home, span(&text, at, grain));
        return (pick, (grain, home));
    }
    let grain = match count {
        0 | 1 => Grain::Char,
        2 => Grain::Word,
        _ => Grain::Line,
    };
    let home = span(&text, at, grain);
    let pick = TextPick {
        anchor: home.0,
        cursor: home.1,
        said: [text.clone(), text],
    };
    (pick, (grain, home))
}

/// The pointer held from a press (`by`) went to `spot` on line `said`:
/// `pick` reaches there, by what the press selected by.
pub(crate) fn drag_pick(pick: &mut TextPick, (grain, home): PickBy, spot: TextSpot, said: String) {
    (pick.anchor, pick.cursor) = reach(home, span(&said, spot, grain));
    pick.said[1] = said;
}

/// What a selection copied says it copied.
pub(crate) fn copied_note(text: &str) -> String {
    match text.lines().count() {
        n @ 2.. => format!("Copied {n} lines"),
        _ => "Copied 1 line".into(),
    }
}

/// What a key does to the text selected on the page (`PICK_KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickKey {
    Copy,
    /// Let it go.
    Unselect,
    /// Search the page for it, going to the place found after it, or
    /// (`true`) before it.
    Star(bool),
}

/// The page as the keys of its text read it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PickCtx {
    /// Text is selected.
    pub picked: bool,
    /// The page can be searched (`Gerdr::page_searchable`).
    pub search: bool,
}

/// The keys of the text selected on the feature tab's page; `*` and `#`
/// search the page with nothing selected too.
pub(crate) const PICK_KEYS: &[Binding<PickCtx, PickKey>] = &[
    Binding {
        chord: "Ctrl+C",
        does: |c| c.picked.then_some(PickKey::Copy),
        footer: true,
        f1: "copy the text selected with the pointer",
    },
    Binding {
        chord: "y",
        does: |c| c.picked.then_some(PickKey::Copy),
        footer: true,
        f1: "copy it, as Ctrl+C",
    },
    Binding {
        chord: "*",
        does: |c| c.search.then_some(PickKey::Star(false)),
        footer: true,
        f1: "search for the text selected, else the word under the pointer",
    },
    Binding {
        chord: "#",
        does: |c| c.search.then_some(PickKey::Star(true)),
        footer: true,
        f1: "the same, going to the place found before it",
    },
    Binding {
        chord: "Esc",
        does: |c| c.picked.then_some(PickKey::Unselect),
        footer: true,
        f1: "let the selection go",
    },
];

/// The footer's hints for text selected on the page, which can be
/// searched or not: "Ctrl+C / y" copy, "* / #" search it, Esc unselect.
pub(crate) fn pick_hints(search: bool) -> Vec<(String, String)> {
    let ctx = PickCtx {
        picked: true,
        search,
    };
    let label = |k: &PickKey| match k {
        PickKey::Copy => "copy",
        PickKey::Unselect => "unselect",
        PickKey::Star(_) => "search it",
    };
    paired(key_table::hints(PICK_KEYS, &ctx, |k| label(k).to_owned()))
}

/// `hints` with each run of keys doing the same, by their words, as one
/// hint of their keys ("Ctrl+C / y"), as the footer lists them.
pub(crate) fn paired(hints: Vec<(&'static str, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, what) in hints {
        match out.last_mut() {
            Some((keys, said)) if *said == what => {
                keys.push_str(" / ");
                keys.push_str(key);
            }
            _ => out.push((key.to_owned(), what)),
        }
    }
    out
}

impl crate::features::FeatureTab {
    /// The press selecting the page's text is let go: a click that went
    /// nowhere selects nothing.
    pub(crate) fn release_page_text(&mut self) {
        if let Some(panel) = self.panel.as_mut()
            && panel.pick.as_ref().is_some_and(|p| p.anchor == p.cursor)
        {
            (panel.pick, panel.pick_by) = (None, None);
        }
    }
}

/// What a selection from `from` to `to` holds of line `line`, where it
/// starts: a selection across lines, its first line's part.
fn first_line_picked(line: &str, from: TextSpot, to: TextSpot) -> String {
    let end = if to.line == from.line {
        to.ch
    } else {
        usize::MAX
    };
    let picked: String = line.chars().take(end).skip(from.ch).collect();
    picked.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_click_drags_on_by_words_and_a_triple_one_by_lines() {
        let at = |line, ch| TextSpot { line, ch };
        let text = "fix the  login_page now";
        // A word, the gap between two, the whole line.
        assert_eq!(span(text, at(0, 5), Grain::Word), (at(0, 4), at(0, 7)));
        assert_eq!(span(text, at(0, 7), Grain::Word), (at(0, 7), at(0, 9)));
        assert_eq!(span(text, at(0, 12), Grain::Word), (at(0, 9), at(0, 19)));
        assert_eq!(span(text, at(0, 99), Grain::Word), (at(0, 20), at(0, 23)));
        assert_eq!(span(text, at(0, 5), Grain::Line), (at(0, 0), at(0, 23)));
        assert_eq!(span(text, at(0, 5), Grain::Char), (at(0, 5), at(0, 5)));
        assert_eq!(span("", at(0, 0), Grain::Word), (at(0, 0), at(0, 0)));
        // "the" double clicked, dragged on to "now": both words whole.
        let home = span(text, at(0, 5), Grain::Word);
        let to = span(text, at(0, 21), Grain::Word);
        assert_eq!(reach(home, to), (at(0, 4), at(0, 23)));
        // Dragged back to "fix": from its start to the end of "the".
        let to = span(text, at(0, 1), Grain::Word);
        assert_eq!(reach(home, to), (at(0, 7), at(0, 0)));
        // Back within "the", it alone.
        assert_eq!(reach(home, home), (at(0, 4), at(0, 7)));
        // By lines, to a line below: the first whole, to the other's end.
        let home = span(text, at(0, 5), Grain::Line);
        assert_eq!(
            reach(home, span("two", at(2, 1), Grain::Line)),
            (at(0, 0), at(2, 3))
        );
        // By chars, as the pointer goes.
        let home = (at(1, 3), at(1, 3));
        assert_eq!(reach(home, (at(0, 2), at(0, 2))), (at(1, 3), at(0, 2)));
        assert_eq!(reach(home, (at(1, 5), at(1, 5))), (at(1, 3), at(1, 5)));
    }

    #[test]
    fn a_copy_says_how_many_lines_it_took() {
        assert_eq!(copied_note("one"), "Copied 1 line");
        assert_eq!(copied_note("one\ntwo"), "Copied 2 lines");
    }

    #[test]
    fn the_footers_hints_press_the_keys_they_name() {
        // Each key of a hint is a keycap of its own.
        let key = |hint: &str| crate::keys::hint_key(hint).map(|(m, k)| (m.ctrl, k));
        assert_eq!(key("Ctrl+C"), Some((true, Keysym::c)));
        assert_eq!(key("y"), Some((false, Keysym::y)));
        assert!(key("*").is_some() && key("#").is_some());
        assert_eq!(key("n"), Some((false, Keysym::n)));
        assert!(key("N").is_some());
    }

    #[test]
    #[cfg(feature = "desktop")] // reads a US layout, which takes xkb
    fn the_selections_keys_are_one_table_its_footer_reads() {
        let ctxs: Vec<PickCtx> = [(false, false), (false, true), (true, false), (true, true)]
            .into_iter()
            .map(|(picked, criteria)| PickCtx {
                picked,
                search: criteria,
            })
            .collect();
        key_table::check(PICK_KEYS, &ctxs);
        let said = |hints: Vec<(String, String)>| -> Vec<String> {
            hints.into_iter().map(|(k, w)| format!("{k} {w}")).collect()
        };
        assert_eq!(
            said(pick_hints(true)),
            ["Ctrl+C / y copy", "* / # search it", "Esc unselect"]
        );
        assert_eq!(said(pick_hints(false)), ["Ctrl+C / y copy", "Esc unselect"]);
        // `*` and `#` as a press gives them on a US layout: Shift and the
        // digit's key (K8); with nothing selected they still search.
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        let star = key_table::press(PICK_KEYS, &ctxs[1], &shift, Keysym::_8);
        assert_eq!(star, Some(PickKey::Star(false)));
        let hash = key_table::press(PICK_KEYS, &ctxs[1], &shift, Keysym::_3);
        assert_eq!(hash, Some(PickKey::Star(true)));
        assert_eq!(
            key_table::press(PICK_KEYS, &ctxs[0], &shift, Keysym::_8),
            None
        );
    }

    #[test]
    fn the_tab_lets_go_of_the_page_text() {
        let mut tab = crate::features::FeatureTab::default();
        tab.release_page_text();
        let spot = |ch| TextSpot { line: 0, ch };
        let pick = |cursor| TextPick {
            anchor: spot(0),
            cursor: spot(cursor),
            said: Default::default(),
        };
        tab.panel = Some(crate::features::FeaturePanel {
            pick: Some(pick(3)),
            ..Default::default()
        });
        tab.release_page_text();
        let panel = tab.panel.as_ref().unwrap();
        assert!(panel.pick.is_some(), "a drag keeps what it picked");
        // A click that went nowhere picks nothing.
        tab.panel.as_mut().unwrap().pick = Some(pick(0));
        tab.release_page_text();
        assert!(tab.panel.as_ref().unwrap().pick.is_none());
    }
}

#[cfg(test)]
mod picked_tests {
    use super::*;

    #[test]
    fn a_selection_across_lines_searches_its_first_lines_part() {
        let spot = |line, ch| TextSpot { line, ch };
        let line = "could drop the header unseen. ";
        assert_eq!(first_line_picked(line, spot(4, 15), spot(4, 21)), "header");
        assert_eq!(
            first_line_picked(line, spot(4, 15), spot(6, 3)),
            "header unseen."
        );
    }
}
