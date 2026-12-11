//! The key names without xkb, for a gerdr with no window: it presses none,
//! but reads the settings' keys.

use std::{collections::HashMap, sync::LazyLock};

use xkeysym::Keysym;

use super::Layout;

/// The key typing `c`.
pub(super) fn typed_as(c: char) -> Keysym {
    Keysym::from_char(c)
}

/// The key called `name`, in any case: exactly so first.
pub(super) fn named(name: &str) -> Keysym {
    // xkeysym tells one name a key; these have another people write.
    let name = match name.to_ascii_lowercase().as_str() {
        "page_up" => "Prior",
        "page_down" => "Next",
        "kp_page_up" => "KP_Prior",
        "kp_page_down" => "KP_Next",
        _ => name,
    };
    // Every name, as it is and in small letters, read once: there are
    // thousands, and a web page asks for many.
    static NAMES: LazyLock<[HashMap<String, Keysym>; 2]> = LazyLock::new(|| {
        let mut names = [HashMap::new(), HashMap::new()];
        for sym in (0x20..=0xffff).map(Keysym::new) {
            if let Some(name) = bare_name(sym) {
                names[0].entry(name.to_owned()).or_insert(sym);
                names[1].entry(name.to_ascii_lowercase()).or_insert(sym);
            }
        }
        names
    });
    (NAMES[0].get(name))
        .or_else(|| NAMES[1].get(&name.to_ascii_lowercase()))
        .copied()
        .unwrap_or(Keysym::NoSymbol)
}

/// What `sym` types.
pub(super) fn char_of(sym: Keysym) -> Option<char> {
    sym.key_char()
}

/// What `sym` is called.
pub(super) fn name_of(sym: Keysym) -> String {
    bare_name(sym).map_or_else(|| format!("{:#x}", sym.raw()), str::to_owned)
}

/// `sym`'s name as xkb has it, without X11's `XK_`.
fn bare_name(sym: Keysym) -> Option<&'static str> {
    sym.name()?.strip_prefix("XK_")
}

impl Layout {
    /// No layout: only xkb reads one, so the keys are as on a US keyboard.
    pub(super) fn compile(_layout: &str, _env: bool) -> Option<Self> {
        None
    }
}
