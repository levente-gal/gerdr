//! What a gerdr with a window adds to `page_text`.

use super::*;
use crate::{
    Gerdr, chrome,
    chrome::{FeatureTabHit, TabColumn},
    geometry::{Logical, Point},
    ui::pointer::{Grab, Owner},
};
use std::time::Instant;

impl Gerdr {
    /// The text selected on the feature tab's page, while the page still
    /// says what it did when selected.
    pub(crate) fn picked_page_text(&self) -> Option<String> {
        self.ui.overlays.feature_tab.panel.as_ref()?.pick.as_ref()?;
        let (view, layout) = self.feature_tab_drawn()?;
        layout.picked_text(&view)
    }

    /// Whether `pos` is over text on the feature tab's page that a press
    /// selects from: not over something that acts.
    pub(crate) fn on_page_text(&self, pos: Point<f64, Logical>) -> bool {
        let Some((view, layout)) = self.feature_tab_drawn() else {
            return false;
        };
        let hit = layout.hit(&view, pos.to_i32_round());
        matches!(
            hit,
            Some(FeatureTabHit::Column(TabColumn::Page) | FeatureTabHit::Finding(_))
        ) && layout.text_at(&view, pos.to_i32_round(), false).is_some()
    }

    /// A press on the feature tab at `pos`, after it did what it does:
    /// on the page's text, it starts selecting there, by chars; a second
    /// in a row by words and a third by lines, from the one it is on; with
    /// Shift, what was selected reaches there instead. Anywhere else, what
    /// was selected goes.
    pub(crate) fn press_page_text(&mut self, pos: Point<f64, Logical>) {
        let spot = self
            .on_page_text(pos)
            .then(|| self.feature_tab_drawn())
            .flatten();
        let spot = spot.and_then(|(view, layout)| {
            let at = layout.text_at(&view, pos.to_i32_round(), false)?;
            Some((at, layout.line_text(at.line)?.to_owned()))
        });
        let shift = self
            .seat
            .get_keyboard()
            .is_some_and(|k| k.modifier_state().shift);
        let count = self.ui.mouse.press_count.max(1);
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        let on_text = spot.is_some();
        let had = panel.press_text(spot, shift, count);
        if !on_text {
            if had {
                self.sync_feature_page();
            }
            return;
        }
        self.ui.mouse.grab = Some(Grab::Text(Owner::PageText(None)));
        self.sync_feature_page();
    }

    /// The pointer moved to `pos` holding a press on the page's text: the
    /// selection reaches the char nearest it in view, by what the press
    /// selected by (see `press_page_text`). Past the page's top or bottom
    /// the page scrolls on (`page_text_edge_tick`), not the selection.
    pub(crate) fn drag_page_text(&mut self, pos: Point<f64, Logical>) {
        let Some((view, layout)) = self.feature_tab_drawn() else {
            return;
        };
        let mut at: Point<i32, Logical> = pos.to_i32_round();
        if let Some(place) = layout.columns[TabColumn::Page as usize] {
            at.y = at.y.clamp(place.loc.y, place.loc.y + place.size.h - 1);
        }
        let Some(spot) = layout.text_at(&view, at, true) else {
            return;
        };
        let Some(said) = layout.line_text(spot.line).map(str::to_owned) else {
            return;
        };
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        panel.drag_text(spot, said);
        self.sync_feature_page();
    }

    /// Every frame: a press selecting the page's text held past the page's
    /// top or bottom scrolls it on that way, moving or not, faster the
    /// further past, and the selection with it. Whether it is past.
    pub(crate) fn page_text_edge_tick(&mut self, now: Instant) -> bool {
        let Some((_, layout)) = self.feature_tab_drawn() else {
            return false;
        };
        let col = TabColumn::Page as usize;
        let room = f64::from(layout.scroll_room(TabColumn::Page));
        let y: f64 = self.ui.mouse.pos.y;
        let edge = layout.columns[col].map_or(0.0, |place| {
            let (top, bottom) = (
                f64::from(place.loc.y),
                f64::from(place.loc.y + place.size.h),
            );
            match y {
                y if y < top => y - top,
                y if y > bottom => y - bottom,
                _ => 0.0,
            }
        });
        let Some(held) = self.ui.mouse.grab.as_mut().and_then(Grab::edge) else {
            return false;
        };
        let by = crate::ui::scrolling::edge_steps(held, now, edge);
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return false;
        };
        if by != 0 {
            let px = (by * i64::from(chrome::body_line())) as f64;
            if panel.reveal(TabColumn::Page, |pos| Some((pos + px).clamp(0.0, room))) {
                self.drag_page_text(self.ui.mouse.pos);
            }
        }
        edge != 0.0
    }

    /// See `Features::release_page_text`. A click on a link in a file on
    /// the page, not a drag from it, opens its web page in the feature's
    /// workspace, or its file in Zed (`open_linked_file`).
    pub(crate) fn release_page_text(&mut self) {
        let click = (self.ui.overlays.feature_tab.panel.as_ref())
            .filter(|p| p.pick.as_ref().is_none_or(|k| k.anchor == k.cursor))
            .map(|p| (p.project.clone(), p.slug.clone()));
        self.ui.overlays.feature_tab.release_page_text();
        let Some((project, slug)) = click else {
            return;
        };
        let pos = self.pointer_at().to_i32_round();
        let url = (self.feature_tab_drawn())
            .and_then(|(view, layout)| layout.link_at(&view, pos).map(str::to_owned));
        match url {
            Some(url) if crate::is_web_link(&url) => self.open_feature_page(&project, &slug, url),
            Some(url) => {
                if let Some(file) = crate::text::markdown::file_target(&url, None) {
                    self.open_linked_file(file);
                }
            }
            None => {}
        }
    }

    /// A key for the text selected on the feature tab's page: Ctrl+C and
    /// `y` copy it, Esc lets it go; and `*` and `#`, searching the page
    /// for it. False when the key isn't one of those.
    pub(crate) fn page_text_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> bool {
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_ref() else {
            return false;
        };
        let typing = panel.search.as_ref().is_some_and(|s| s.typing);
        if panel.note.is_some() || typing || panel.keys {
            return false;
        }
        let had = panel.pick.is_some();
        let picked = self.picked_page_text();
        if picked.is_none()
            && had
            && let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut()
        {
            // Its page changed under it.
            panel.unpick_text();
        }
        let ctx = PickCtx {
            picked: picked.is_some(),
            search: self.page_searchable(),
        };
        match key_table::press(PICK_KEYS, &ctx, mods, sym) {
            Some(PickKey::Copy) => {
                if let Some(text) = &picked {
                    let note = copied_note(text);
                    self.copy_text(text.clone());
                    self.show_success(note);
                }
                return true;
            }
            Some(PickKey::Unselect) => {
                if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                    panel.unpick_text();
                }
                self.sync_feature_page();
                return true;
            }
            Some(PickKey::Star(back)) => return self.star_search(back, picked),
            None => {}
        }
        // The keypad's `*`, and a `*` or `#` typed with AltGr, which no
        // chord names: matched on what they type.
        let star = [sym, typed]
            .iter()
            .any(|k| matches!(*k, Keysym::asterisk | Keysym::KP_Multiply));
        let hash = [sym, typed].contains(&Keysym::numbersign);
        if (star || hash) && !(mods.ctrl || mods.alt || mods.logo) {
            return self.star_search(hash, picked);
        }
        false
    }

    /// `*` (`back`: `#`) on the page: search it for `picked`, else for the
    /// word under the pointer as a word of its own, and go to the match
    /// after it (`back`: before it). False where the page can't be searched.
    fn star_search(&mut self, back: bool, picked: Option<String>) -> bool {
        if !self.page_searchable() {
            return false;
        }
        let Some((view, layout)) = self.feature_tab_parts() else {
            return false;
        };
        let pointer = (self.seat.get_pointer()).map(|p| Point::from(p.current_location()));
        let from = match (&picked, view.marks.pick.as_ref()) {
            // Matches are found within a line: a selection across lines
            // searches its first line's part.
            (Some(_), Some(pick)) => {
                let (from, to) = pick.ends();
                let line = layout.line_text(from.line).unwrap_or_default();
                Some((first_line_picked(line, from, to), false, from))
            }
            _ => pointer.and_then(|pos| {
                let at = layout.text_at(&view, pos.to_i32_round(), false)?;
                let text = layout.line_text(at.line)?;
                let word = crate::text::find::word_at(text, at.ch)?;
                let query: String = text.chars().skip(word.start).take(word.len()).collect();
                let spot = TextSpot {
                    line: at.line,
                    ch: word.start,
                };
                Some((query, true, spot))
            }),
        };
        let Some((query, whole, spot)) = from.filter(|(q, ..)| !q.is_empty()) else {
            self.show_notice("No word under the pointer: point at one, or select text".into());
            return true;
        };
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return true;
        };
        panel.search_for(&query, whole, None);
        // The match it was found from, as the page shows now it searches:
        // to go on from.
        let Some((_, layout)) = self.feature_tab_parts() else {
            return true;
        };
        let here = crate::features::page_search::match_at(&layout.matches, spot.line, spot.ch);
        if let Some(search) =
            (self.ui.overlays.feature_tab.panel.as_mut()).and_then(|p| p.search_mut())
        {
            search.at = here;
        }
        self.go_to_match(Some(back));
        true
    }
}
