//! The key help: up while the prefix is armed, or pinned open (see
//! `chrome::help`); its glue to the popup router.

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

    fn is_open(&self, g: &crate::Gerdr) -> bool {
        g.key_state.prefix_armed || g.hover.help_pinned
    }
}
