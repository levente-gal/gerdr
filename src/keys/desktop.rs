//! What a gerdr with a window reads of the keyboard: xkb's key names and the
//! layout's keys.

use smithay::input::keyboard::xkb;
use xkeysym::Keysym;

use super::Layout;

/// The key typing `c`.
pub(super) fn typed_as(c: char) -> Keysym {
    xkb::utf32_to_keysym(c as u32)
}

/// The key xkb calls `name`, in any case.
pub(super) fn named(name: &str) -> Keysym {
    match xkb::keysym_from_name(name, xkb::KEYSYM_NO_FLAGS) {
        Keysym::NoSymbol => xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE),
        sym => sym,
    }
}

/// What `sym` types.
pub(super) fn char_of(sym: Keysym) -> Option<char> {
    char::from_u32(xkb::keysym_to_utf32(sym))
}

/// What xkb calls `sym`.
pub(super) fn name_of(sym: Keysym) -> String {
    xkb::keysym_get_name(sym)
}

impl Layout {
    /// The layout xkb compiles from `layout` (and the environment's
    /// `XKB_DEFAULT_*` when `env`), as the seat's keyboard does with no
    /// names; `None` without xkb's data.
    pub(super) fn compile(layout: &str, env: bool) -> Option<Self> {
        let flags = match env {
            true => xkb::CONTEXT_NO_FLAGS,
            false => xkb::CONTEXT_NO_ENVIRONMENT_NAMES,
        };
        let context = xkb::Context::new(flags);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            layout,
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )?;
        let shift = 1 << keymap.mod_get_index(xkb::MOD_NAME_SHIFT);
        let mut codes = Vec::new();
        keymap.key_for_each(|_, code| codes.push(code));
        let layouts = keymap.num_layouts();
        // The key's own symbol in `group`; one typing something other than
        // ASCII is taken from another group typing ASCII there, as the
        // seat does for a key pressed.
        let own = |code, group| -> Option<Keysym> {
            let sym = *keymap.key_get_syms_by_level(code, group, 0).first()?;
            if sym.key_char().is_none_or(|c| c.is_ascii()) {
                return Some(sym);
            }
            let ascii = (0..layouts).filter(|g| *g != group).find_map(|g| {
                let other = *keymap.key_get_syms_by_level(code, g, 0).first()?;
                other
                    .key_char()
                    .is_some_and(|c| c.is_ascii() && !c.is_ascii_control())
                    .then_some(other)
            });
            Some(ascii.unwrap_or(sym))
        };
        let mut keys = Vec::new();
        for group in 0..layouts {
            let mut state = xkb::State::new(&keymap);
            state.update_mask(shift, 0, 0, 0, 0, group);
            for &code in &codes {
                if let Some(sym) = own(code, group) {
                    keys.push((sym, state.key_get_one_sym(code)));
                }
            }
        }
        Some(Self { keys })
    }
}
