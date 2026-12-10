//! The key names without xkb, for a gerdr with no window: it presses none,
//! but reads the settings' keys.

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
    let called = |same: fn(&str, &str) -> bool| {
        (0x20..=0xffff)
            .map(Keysym::new)
            .find(|sym| bare_name(*sym).is_some_and(|n| same(n, name)))
    };
    called(|a, b| a == b)
        .or_else(|| called(str::eq_ignore_ascii_case))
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
