//! What a gerdr with a window adds to `overlay`.

use super::*;
use crate::{
    Gerdr,
    chrome::FieldSpot,
    geometry::{Logical, Point},
    ui::{Ui, scroll::Motion, text_field::TextField},
};

/// What a popup's key asked for, done once the keyboard is free again:
/// a key is taken inside the keyboard's filter, where gerdr may not
/// change the focus.
pub type Later = Box<dyn FnOnce(&mut Gerdr)>;

/// Do `f` once the keyboard is free again (see `Later`).
pub fn later(f: impl FnOnce(&mut Gerdr) + 'static) -> Later {
    Box::new(f)
}

/// A popup: one per `Overlay`, a unit type in the popup's own module.
/// Its state is in the UI model (`Ui`), or, for a panel that shares a
/// struct with what sends to it, still on `Gerdr`; these are its glue to
/// the router. What isn't said does nothing.
pub trait Popup: Sync {
    /// What it is.
    fn facts(&self) -> Facts;

    /// Whether it shows, as the UI model alone tells: a tooltip about to
    /// show counts, a toast going out does not. `None`: its state is on
    /// `Gerdr` (see `is_open`).
    fn open_in(&self, _ui: &Ui) -> Option<bool> {
        None
    }

    /// Whether it shows: one whose state is on `Gerdr` says here.
    fn is_open(&self, g: &Gerdr) -> bool {
        self.open_in(&g.ui) == Some(true)
    }

    /// Whether, open, it has the keys now (a file's tab only while it
    /// has them, the criteria strip only once given them).
    fn has_keys(&self, _g: &Gerdr) -> bool {
        true
    }

    /// Whether, open, it takes the pointer at `pos`: one that grabs,
    /// anywhere.
    fn covers(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        self.facts().grabs
    }

    /// Where its panel is, for a press outside it (see `Outside`). One
    /// that grabs and has none is never pressed outside.
    fn panel(&self, _g: &Gerdr) -> Option<chrome::Rect> {
        None
    }

    /// A press of `button` at `pos`, inside it (only the left button,
    /// unless `Facts::all_buttons`).
    fn press(&self, _g: &mut Gerdr, _pos: Point<f64, Logical>, _button: u32) {}

    /// Whether one of its controls is at `pos`: the pointer is a hand
    /// over it.
    fn control_at(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        false
    }

    /// Whether the pointer at `pos` is over text it can select: an I-beam.
    fn text_cursor(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        false
    }

    /// The pointer moved to `pos` over it: what is under it lights up,
    /// and the tooltip it offers, if any.
    fn hover(&self, _g: &mut Gerdr, _pos: Point<f64, Logical>) -> Option<Tooltip> {
        None
    }

    /// The pointer is not over it (any more): nothing of it is lit.
    fn unhover(&self, _g: &mut Gerdr) {}

    /// The wheel or the touchpad moved over it (`None`: a stop): its list
    /// moves, if it has one.
    fn scroll(&self, _g: &mut Gerdr, _motion: Option<Motion>) {}

    /// A key it has: `typed` is the key as typed, with Shift and the
    /// layout. What it asks for runs `Later`.
    fn key(
        &self,
        _g: &mut Gerdr,
        _mods: &crate::keys::ModifiersState,
        _sym: xkeysym::Keysym,
        _typed: xkeysym::Keysym,
    ) -> Option<Later> {
        None
    }

    /// Close it, as its own Esc would (a dialog: cancel it; a name being
    /// typed: keep it): its toggle key, a press outside it.
    fn close(&self, _g: &mut Gerdr) {}

    /// `action` was picked with the prefix over it, and works there: it
    /// may make way for the panel asked for.
    fn makes_way(&self, _g: &mut Gerdr, _action: &Action) {}

    /// Which opening of it this is: a paste or a held key meant for one
    /// opening never reaches the next.
    fn serial(&self, _ui: &Ui) -> u64 {
        0
    }

    /// Whether it takes a paste now (see `Facts::field`).
    fn takes_paste(&self, _ui: &Ui) -> bool {
        self.facts().field
    }

    /// Whether `sym`, held, repeats: `took`, whether its text field took
    /// it. The arrows always do.
    fn repeats(&self, sym: xkeysym::Keysym, took: bool) -> bool {
        use xkeysym::Keysym;
        took || matches!(
            sym,
            Keysym::Up | Keysym::Down | Keysym::KP_Up | Keysym::KP_Down
        )
    }

    /// Where its text field with the keyboard is, and what it shows.
    fn field_spot(&self, _g: &Gerdr) -> Option<FieldSpot> {
        None
    }

    /// Its text field with the keyboard.
    fn field_mut<'g>(&self, _g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        None
    }

    /// Whether its text field wraps its lines to its width
    /// (`chrome::wrap_field_height`).
    fn field_wraps(&self, _g: &Gerdr) -> bool {
        false
    }

    /// Its text field as the pointer at `pos` finds it, and the byte of its
    /// text that starts at: a field of lines is the line there (`held`: a
    /// press from it is being dragged out of it).
    fn field_line_at(
        &self,
        g: &Gerdr,
        pos: Point<f64, Logical>,
        _held: bool,
    ) -> Option<(FieldSpot, usize)> {
        let spot = self.field_spot(g)?;
        if self.field_wraps(g) {
            return Some(chrome::wrap_field_spot(
                spot.area,
                &spot.line,
                pos,
                g.scale(),
            ));
        }
        Some((spot, 0))
    }

    /// A text field of its own shape, which the wheel, a held press and
    /// its view go to instead (the finding dialog's).
    fn own_field(&self) -> Option<&'static dyn OwnField> {
        None
    }
}

/// A text field that scrolls, drags and keeps its view its own way.
pub trait OwnField: Sync {
    /// The wheel over it: whether the pointer was over it.
    fn wheel(&self, g: &mut Gerdr, motion: Motion) -> bool;
    /// A held press moved to `pos`.
    fn drag(&self, g: &mut Gerdr, pos: Point<f64, Logical>);
    /// How far the pointer at `pos` is past its text (see `field_edge`).
    fn edge(&self, g: &Gerdr, pos: Point<f64, Logical>) -> f64;
    /// A held press past its text goes on `by` steps.
    fn past(&self, g: &mut Gerdr, by: i64);
    /// Keep where its view starts as it is drawn.
    fn keep_scroll(&self, g: &mut Gerdr);
}

// ---- The router: from here on, no popup is named (see the guard test). ----

impl Gerdr {
    /// Whether `overlay` shows.
    pub fn is_open(&self, overlay: Overlay) -> bool {
        overlay.glue().is_open(self)
    }

    /// The overlays open, top first.
    pub fn open_overlays(&self) -> impl Iterator<Item = Overlay> + '_ {
        Overlay::ORDER.into_iter().filter(|o| self.is_open(*o))
    }

    /// The overlay on top that grabs every key, press and scroll, if one
    /// is open.
    pub fn grabbing_overlay(&self) -> Option<Overlay> {
        self.open_overlays().find(|o| o.facts().grabs)
    }

    /// The overlay on top that has the keys, if one does.
    pub fn key_overlay(&self) -> Option<Overlay> {
        self.open_overlays()
            .find(|o| o.facts().keys != Keys::None && o.glue().has_keys(self))
    }

    /// The popup with the keys, in this opening of it.
    pub fn keyed(&self) -> Option<Keyed> {
        let overlay = self.key_overlay()?;
        Some(Keyed {
            overlay,
            serial: overlay.glue().serial(&self.ui),
        })
    }

    /// Whether open `overlay` takes the pointer at `pos`.
    pub fn overlay_covers(&self, overlay: Overlay, pos: Point<f64, Logical>) -> bool {
        overlay.glue().covers(self, pos)
    }

    /// The overlay on top at `pos`: what a press there goes to, and what
    /// takes the hover from what is under it. `None` where none is, and
    /// what is under is gerdr's chrome or a client.
    pub fn overlay_at(&self, pos: Point<f64, Logical>) -> Option<Overlay> {
        self.open_overlays().find(|o| self.overlay_covers(*o, pos))
    }

    /// The pointer moved to `pos` over `overlay`: what is under it there
    /// lights up, and the tooltip it offers, if any.
    pub fn overlay_hover(&mut self, overlay: Overlay, pos: Point<f64, Logical>) -> Option<Tooltip> {
        overlay.glue().hover(self, pos)
    }

    /// Nothing of the popups but `at` is lit: the pointer isn't on them.
    pub fn unhover_others(&mut self, at: Option<Overlay>) {
        for o in Overlay::ORDER.into_iter().filter(|o| Some(*o) != at) {
            o.glue().unhover(self);
        }
    }

    /// The wheel or the touchpad moved over `overlay`: its list moves,
    /// if it has one.
    pub fn overlay_scroll(&mut self, overlay: Overlay, motion: Option<Motion>) {
        overlay.glue().scroll(self, motion);
    }

    /// A press that went to `hit` (the popup that took it, if one): the
    /// popups it closes and passes (see `Outside::CloseAndPass`) close, but
    /// `hit` and those under it.
    pub fn close_passed(&mut self, hit: Option<Overlay>) {
        let passed: Vec<Overlay> = self
            .open_overlays()
            .filter(|o| o.facts().outside == Outside::CloseAndPass)
            .filter(|o| Some(*o) != hit && hit.is_none_or(|h| o.is_above(h)))
            .collect();
        for o in passed {
            o.glue().close(self);
        }
    }
}
