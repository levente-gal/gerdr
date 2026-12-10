//! The key help: up while the prefix is armed, or pinned open (see
//! `chrome::help`); its glue to the popup router.

use crate::geometry::{Logical, Point};

use crate::{Gerdr, ui::tooltip::Tooltip};

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct HelpPopup;

impl crate::overlay::Popup for HelpPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the help",
            class: crate::overlay::Class::Passive,
            grabs: false,
            keys: crate::overlay::Keys::None,
            over: crate::overlay::Over::Everything,
            toggled_by: Some(crate::Action::Shortcuts),
            outside: crate::overlay::Outside::CloseAndPass,
            field: false,
            all_buttons: false,
        }
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.keys.prefix_armed || ui.hover.help_pinned)
    }

    fn covers(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.help_hit(pos).is_some()
    }

    /// A click on a key of the help does what the key does after the
    /// prefix.
    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        let press = (g.help_hit(pos)).and_then(|hit| g.ui.keys.keymap.help().press(hit));
        if let Some(press) = press {
            g.help_press(press, pos);
        }
    }

    /// Its keys and its way out.
    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.help_hit(pos)
            .is_some_and(|hit| hit != crate::chrome::HelpHit::Panel)
    }

    /// The keys of the help light up under the pointer.
    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.ui.hover.help = g.help_hit(pos);
        None
    }

    fn unhover(&self, g: &mut Gerdr) {
        g.ui.hover.help = None;
    }

    /// A press off the pinned help, on what is under it, closes it.
    fn close(&self, g: &mut Gerdr) {
        g.ui.hover.help_pinned = false;
    }
}
