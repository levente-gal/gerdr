//! The UI model's key routing: which popup, the prefix or the app gets a
//! key, worked out from plain state and facts the shell hands in, with no
//! compositor in reach. What it asks the shell to do comes back as
//! `Effect`s, run once the keyboard's filter is done (see ADR 0009).
//!
//! Shortcuts follow herdr: press the prefix (Ctrl+B), release it, then one
//! key. The prefix twice sends it to the app; Esc cancels, and a key bound
//! to nothing says so. The popup with every key (a dialog, a name being
//! typed) takes the prefix too; the menu takes every key, and the prefix
//! closes it and goes on; the welcome screen, the panels and the tabs take
//! every key but the prefix, which acts over them as far as they let it;
//! a chat takes the keys the prefix doesn't.

use smithay::input::keyboard::{Keycode, Keysym, ModifiersState};

use crate::{
    Action,
    overlay::{Keys, Overlay},
    state::KeyState,
    ui::{Ui, text_field},
};

/// A key as the keyboard's filter sees it: `sym` as its layout's unshifted
/// key, `typed` as typed.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub code: Keycode,
    pub mods: ModifiersState,
    pub sym: Keysym,
    pub typed: Keysym,
    pub pressed: bool,
}

/// A popup with the keys, and whether it takes a paste now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Top {
    pub overlay: Overlay,
    pub takes_paste: bool,
}

/// What the shell knows that routing reads, gathered as the key comes.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyInput {
    /// The popup on top with the keys.
    pub top: Option<Top>,
    /// The one that has them once the menu is closed (`top` when the menu
    /// isn't on top).
    pub below_menu: Option<Top>,
    /// Whether a popup grabbing every key is open.
    pub grabbing: bool,
    /// Whether this key moves a file's tab to its next mode (Ctrl+Shift+V
    /// there is no paste).
    pub doc_cycles: bool,
}

/// What routing asks the shell to do, in order, after the filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The popup with the keys takes the key, through its own handling:
    /// `held`, it repeats while held as far as the popup lets it.
    PopupKey {
        overlay: Overlay,
        code: Keycode,
        mods: ModifiersState,
        sym: Keysym,
        typed: Keysym,
        held: bool,
    },
    /// The clipboard's text is read for the popup with the keys.
    Paste,
    /// The popup closes (the menu, as the prefix comes; a panel, as the
    /// key that opened it comes again).
    Close(Overlay),
    /// A panel over others makes way for the one `action` asks for.
    MakesWay(Overlay, Action),
    /// What the key after the prefix picked.
    Run(Action),
    /// Why a key after the prefix does nothing.
    Warn(String),
    HideTooltip,
    DropAgentStrip,
    UnpinHelp,
    /// Ctrl+C (or Ctrl+\) went to the focused window: what it stops next
    /// stopped on purpose.
    NoteInterrupt,
}

/// Where a key went: on to the app (`pass`), or kept by gerdr; and what
/// the shell does for it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Routed {
    pub pass: bool,
    pub effects: Vec<Effect>,
}

impl Routed {
    fn pass(effects: Vec<Effect>) -> Self {
        Self {
            pass: true,
            effects,
        }
    }

    fn keep(effects: Vec<Effect>) -> Self {
        Self {
            pass: false,
            effects,
        }
    }
}

impl KeyInput {
    /// What routing reads of the popups `open`, top first, each with
    /// whether it has the keys now (see `Popup::has_keys`). The shell adds
    /// `doc_cycles`.
    pub fn of(ui: &Ui, open: &[(Overlay, bool)]) -> Self {
        let keyed = |(o, has): &&(Overlay, bool)| o.facts().keys != Keys::None && *has;
        let top = |&(overlay, _): &(Overlay, bool)| Top {
            overlay,
            takes_paste: overlay.glue().takes_paste(ui),
        };
        Self {
            top: open.iter().find(keyed).map(top),
            below_menu: (open.iter())
                .filter(|(o, _)| o.facts().keys != Keys::Menu)
                .find(keyed)
                .map(top),
            grabbing: open.iter().any(|(o, _)| o.facts().grabs),
            doc_cycles: false,
        }
    }
}

/// Route `key` given what the shell knows (`input`).
pub fn route(ui: &mut Ui, input: &KeyInput, key: Key) -> Routed {
    let k = &mut ui.keys;
    if !key.pressed {
        // The release of a key gerdr kept goes nowhere either.
        if let Some(i) = k.suppressed_keys.iter().position(|c| *c == key.code) {
            k.suppressed_keys.remove(i);
            return Routed::keep(Vec::new());
        }
        return Routed::pass(Vec::new());
    }
    // Modifiers pass through so Shift can be held for the key after the
    // prefix. Ctrl pressed again after the prefix is meant for the key after it.
    if key.sym.is_modifier_key() {
        if matches!(key.sym, Keysym::Control_L | Keysym::Control_R) {
            k.ctrl_from_prefix = false;
        }
        return Routed::pass(Vec::new());
    }
    let (code, mods, sym, typed) = (key.code, key.mods, key.sym, key.typed);
    let popup_key = |overlay, held| Effect::PopupKey {
        overlay,
        code,
        mods,
        sym,
        typed,
        held,
    };
    let mut out = Vec::new();
    // A key moves what an overlay shows from under its tooltip.
    if input.grabbing {
        out.extend([Effect::HideTooltip, Effect::DropAgentStrip]);
    }
    let mut top = input.top;
    let keys = |t: Option<Top>| t.map(|t| t.overlay.facts().keys);
    // The popup with every key (a dialog, a name being typed) takes the
    // prefix too, and a paste if it has a field.
    if let Some(t) = top.filter(|t| keys(Some(*t)) == Some(Keys::All)) {
        k.suppressed_keys.push(code);
        k.prefix_armed = false;
        if text_field::is_paste(&mods, sym) && t.takes_paste {
            out.push(Effect::Paste);
        } else {
            out.push(popup_key(t.overlay, true));
        }
        return Routed::keep(out);
    }
    // The menu takes every key: what isn't one of its own closes it and
    // goes nowhere else, neither to a panel under it nor to an app. Only
    // the prefix, or the key after it, closes it and goes on, to be armed
    // or to pick an action.
    if let Some(t) = top.filter(|t| keys(Some(*t)) == Some(Keys::Menu)) {
        if k.prefix_armed || k.keymap.is_prefix(&mods, sym) {
            out.push(Effect::Close(t.overlay));
            top = input.below_menu;
        } else {
            k.suppressed_keys.push(code);
            out.push(popup_key(t.overlay, false));
            return Routed::keep(out);
        }
    }
    // A paste into a popup's text field: the clipboard's text comes back
    // as a key for it.
    if !k.prefix_armed
        && text_field::is_paste(&mods, sym)
        && !input.doc_cycles
        && top.is_some_and(|t| t.takes_paste)
    {
        k.suppressed_keys.push(code);
        out.push(Effect::Paste);
        return Routed::keep(out);
    }
    // The welcome screen, the panels and the tabs take every key,
    // repeating what their fields take while held. The prefix works there
    // too, for what the popup lets it (see `Facts::works_over`), and the
    // key that opened a panel closes it.
    if let Some(t) = top.filter(|t| keys(Some(*t)) == Some(Keys::WithPrefix)) {
        k.suppressed_keys.push(code);
        if k.prefix_armed {
            k.prefix_armed = false;
            prefix_key(k, Some(t.overlay), &mods, sym, &mut out);
        } else if k.keymap.is_prefix(&mods, sym) {
            k.prefix_armed = true;
            k.ctrl_from_prefix = mods.ctrl;
        } else {
            out.push(popup_key(t.overlay, true));
        }
        return Routed::keep(out);
    }
    if k.prefix_armed {
        k.prefix_armed = false;
        // The prefix twice sends it to the app.
        if k.keymap.is_prefix(&mods, sym) {
            return Routed::pass(out);
        }
        k.suppressed_keys.push(code);
        prefix_key(k, None, &mods, sym, &mut out);
        return Routed::keep(out);
    }
    if k.keymap.is_prefix(&mods, sym) {
        k.prefix_armed = true;
        k.ctrl_from_prefix = mods.ctrl;
        k.suppressed_keys.push(code);
        return Routed::keep(out);
    }
    // What takes the keys after the prefix (a pane shown as a chat) has
    // them, not its window, repeating what its field takes.
    if let Some(t) = top.filter(|t| keys(Some(*t)) == Some(Keys::AfterPrefix)) {
        k.suppressed_keys.push(code);
        out.extend([Effect::HideTooltip, popup_key(t.overlay, true)]);
        return Routed::keep(out);
    }
    // Esc takes down the tooltip and the pinned help, and still goes on
    // to the app: it may be what leaves a mode there.
    if sym == Keysym::Escape {
        out.extend([
            Effect::HideTooltip,
            Effect::DropAgentStrip,
            Effect::UnpinHelp,
        ]);
    }
    // What it interrupts stopped on purpose.
    if mods.ctrl && matches!(sym, Keysym::c | Keysym::C | Keysym::backslash) {
        out.push(Effect::NoteInterrupt);
    }
    Routed::pass(out)
}

/// The key pressed after the prefix, over open `over` (or over the apps):
/// what it asks for, if it works there. Esc, and the prefix again over a
/// popup, cancel; the key that opened `over` closes it; any other key
/// says why it does nothing.
fn prefix_key(
    k: &mut KeyState,
    over: Option<Overlay>,
    mods: &ModifiersState,
    sym: Keysym,
    out: &mut Vec<Effect>,
) {
    let carried = std::mem::take(&mut k.ctrl_from_prefix);
    if sym == Keysym::Escape || k.keymap.is_prefix(mods, sym) {
        return;
    }
    let (mods, action) = after_prefix(&k.keymap, mods, sym, carried);
    let keys = format!(
        "{} {}",
        k.keymap.help().prefix,
        crate::keys::chord_label(&mods, sym)
    );
    let Some(action) = action else {
        return out.push(Effect::Warn(format!("No shortcut on {keys}")));
    };
    let Some(over) = over else {
        return out.push(Effect::Run(action));
    };
    let facts = over.facts();
    if facts.toggled_by == Some(action) {
        return out.push(Effect::Close(over));
    }
    if !facts.works_over(&action) {
        return out.push(Effect::Warn(format!(
            "{keys} doesn't work over {}",
            facts.name
        )));
    }
    out.extend([Effect::MakesWay(over, action), Effect::Run(action)]);
}

/// The action the key `sym` pressed after the prefix with `mods` held
/// picks in `keymap`, and the modifiers it is taken with. Ctrl that may
/// be held from the prefix (`carried`) picks the key alone where that
/// has an action, and Ctrl with the key only where it alone has none;
/// Ctrl pressed again after the prefix picks Ctrl with the key first.
pub(crate) fn after_prefix(
    keymap: &crate::keys::Keymap,
    mods: &ModifiersState,
    sym: Keysym,
    carried: bool,
) -> (ModifiersState, Option<Action>) {
    if carried && mods.ctrl {
        let alone = ModifiersState {
            ctrl: false,
            ..*mods
        };
        if let Some(action) = keymap.action(&alone, sym) {
            return (alone, Some(action));
        }
        return (alone, keymap.action(mods, sym));
    }
    (*mods, keymap.action(mods, sym))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: u32 = 30;

    fn mods(ctrl: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            ctrl,
            shift,
            ..Default::default()
        }
    }

    fn press(mods: ModifiersState, sym: Keysym) -> Key {
        Key {
            code: Keycode::new(CODE),
            mods,
            sym,
            typed: sym,
            pressed: true,
        }
    }

    fn release() -> Key {
        Key {
            pressed: false,
            ..press(ModifiersState::default(), Keysym::a)
        }
    }

    fn prefix() -> Key {
        press(mods(true, false), Keysym::b)
    }

    fn plain(sym: Keysym) -> Key {
        press(ModifiersState::default(), sym)
    }

    /// The first popup taking keys as `keys` do, with its facts.
    fn popup(keys: Keys) -> Overlay {
        Overlay::ORDER
            .into_iter()
            .find(|o| o.facts().keys == keys)
            .expect("a popup takes keys so")
    }

    fn over(overlay: Overlay, takes_paste: bool) -> KeyInput {
        let top = Some(Top {
            overlay,
            takes_paste,
        });
        KeyInput {
            top,
            below_menu: top,
            ..Default::default()
        }
    }

    /// A letter the prefix picks an action for in the default keymap, and
    /// that action.
    fn bound() -> (Keysym, Action) {
        let keymap = crate::keys::Keymap::default();
        (b'a'..=b'z')
            .map(|c| Keysym::from(u32::from(c)))
            .find_map(|sym| Some((sym, keymap.action(&ModifiersState::default(), sym)?)))
            .expect("a letter is bound")
    }

    fn unbound() -> Keysym {
        let keymap = crate::keys::Keymap::default();
        (b'a'..=b'z')
            .map(|c| Keysym::from(u32::from(c)))
            .find(|sym| keymap.action(&ModifiersState::default(), *sym).is_none())
            .expect("a letter is free")
    }

    fn key_of(overlay: Overlay, held: bool, key: Key) -> Effect {
        Effect::PopupKey {
            overlay,
            code: key.code,
            mods: key.mods,
            sym: key.sym,
            typed: key.typed,
            held,
        }
    }

    #[test]
    fn a_plain_key_goes_to_the_app_and_its_release_too() {
        let mut ui = Ui::default();
        let input = KeyInput::default();
        assert_eq!(
            route(&mut ui, &input, plain(Keysym::a)),
            Routed::pass(vec![])
        );
        assert_eq!(route(&mut ui, &input, release()), Routed::pass(vec![]));
    }

    #[test]
    fn the_prefix_then_a_key_runs_its_action_and_both_releases_are_kept() {
        let mut ui = Ui::default();
        let input = KeyInput::default();
        let (sym, action) = bound();
        assert_eq!(route(&mut ui, &input, prefix()), Routed::keep(vec![]));
        assert!(ui.keys.prefix_armed);
        assert_eq!(
            route(&mut ui, &input, plain(sym)),
            Routed::keep(vec![Effect::Run(action)])
        );
        assert!(!ui.keys.prefix_armed);
        assert_eq!(route(&mut ui, &input, release()), Routed::keep(vec![]));
        assert_eq!(route(&mut ui, &input, release()), Routed::keep(vec![]));
        assert_eq!(route(&mut ui, &input, release()), Routed::pass(vec![]));
    }

    #[test]
    fn the_prefix_twice_goes_to_the_app() {
        let mut ui = Ui::default();
        let input = KeyInput::default();
        route(&mut ui, &input, prefix());
        assert_eq!(route(&mut ui, &input, prefix()), Routed::pass(vec![]));
        assert!(!ui.keys.prefix_armed);
    }

    #[test]
    fn a_key_bound_to_nothing_after_the_prefix_says_so_and_esc_cancels() {
        let mut ui = Ui::default();
        let input = KeyInput::default();
        route(&mut ui, &input, prefix());
        let routed = route(&mut ui, &input, plain(unbound()));
        assert!(!routed.pass);
        assert!(
            matches!(&routed.effects[..], [Effect::Warn(w)] if w.starts_with("No shortcut on Ctrl+B "))
        );
        route(&mut ui, &input, prefix());
        assert_eq!(
            route(&mut ui, &input, plain(Keysym::Escape)),
            Routed::keep(vec![])
        );
    }

    #[test]
    fn ctrl_held_from_the_prefix_picks_the_key_alone_until_ctrl_goes_down_again() {
        let mut ui = Ui::default();
        let input = KeyInput::default();
        let (sym, action) = bound();
        route(&mut ui, &input, prefix());
        assert_eq!(
            route(&mut ui, &input, press(mods(true, false), sym)),
            Routed::keep(vec![Effect::Run(action)])
        );
        route(&mut ui, &input, prefix());
        route(&mut ui, &input, plain(Keysym::Control_L));
        assert!(!ui.keys.ctrl_from_prefix);
    }

    #[test]
    fn the_popup_with_every_key_takes_the_prefix_and_a_paste() {
        let mut ui = Ui::default();
        let dialog = popup(Keys::All);
        let input = over(dialog, true);
        assert_eq!(
            route(&mut ui, &input, prefix()),
            Routed::keep(vec![key_of(dialog, true, prefix())])
        );
        assert!(!ui.keys.prefix_armed);
        let paste = press(mods(true, false), Keysym::v);
        assert_eq!(
            route(&mut ui, &input, paste),
            Routed::keep(vec![Effect::Paste])
        );
        // Without a field, Ctrl+V is its key like any other.
        let input = over(dialog, false);
        assert_eq!(
            route(&mut ui, &input, paste),
            Routed::keep(vec![key_of(dialog, true, paste)])
        );
    }

    #[test]
    fn a_grabbing_popup_takes_the_tooltip_down_first() {
        let mut ui = Ui::default();
        let dialog = popup(Keys::All);
        let input = KeyInput {
            grabbing: true,
            ..over(dialog, false)
        };
        let key = plain(Keysym::a);
        assert_eq!(
            route(&mut ui, &input, key).effects,
            vec![
                Effect::HideTooltip,
                Effect::DropAgentStrip,
                key_of(dialog, true, key)
            ]
        );
    }

    #[test]
    fn the_menu_keeps_its_keys_and_the_prefix_closes_it_and_arms() {
        let mut ui = Ui::default();
        let menu = popup(Keys::Menu);
        let input = KeyInput {
            top: Some(Top {
                overlay: menu,
                takes_paste: false,
            }),
            ..Default::default()
        };
        let key = plain(Keysym::Down);
        assert_eq!(
            route(&mut ui, &input, key),
            Routed::keep(vec![key_of(menu, false, key)])
        );
        assert_eq!(
            route(&mut ui, &input, prefix()),
            Routed::keep(vec![Effect::Close(menu)])
        );
        assert!(ui.keys.prefix_armed);
    }

    #[test]
    fn the_key_after_the_prefix_closes_the_menu_and_acts_over_what_is_under() {
        let mut ui = Ui::default();
        let (menu, panel) = (popup(Keys::Menu), popup(Keys::WithPrefix));
        let input = KeyInput {
            top: Some(Top {
                overlay: menu,
                takes_paste: false,
            }),
            below_menu: Some(Top {
                overlay: panel,
                takes_paste: false,
            }),
            ..Default::default()
        };
        ui.keys.prefix_armed = true;
        let routed = route(&mut ui, &input, plain(Keysym::Escape));
        assert_eq!(routed, Routed::keep(vec![Effect::Close(menu)]));
    }

    #[test]
    fn a_paste_into_a_field_reads_the_clipboard_unless_a_file_tab_cycles() {
        let mut ui = Ui::default();
        let panel = popup(Keys::WithPrefix);
        let paste = press(mods(true, false), Keysym::v);
        assert_eq!(
            route(&mut ui, &over(panel, true), paste),
            Routed::keep(vec![Effect::Paste])
        );
        let cycles = KeyInput {
            doc_cycles: true,
            ..over(panel, true)
        };
        assert_eq!(
            route(&mut ui, &cycles, paste),
            Routed::keep(vec![key_of(panel, true, paste)])
        );
    }

    #[test]
    fn a_panel_takes_keys_and_the_prefix_acts_over_it_as_it_lets() {
        let mut ui = Ui::default();
        let panel = popup(Keys::WithPrefix);
        let input = over(panel, false);
        let key = plain(Keysym::j);
        assert_eq!(
            route(&mut ui, &input, key),
            Routed::keep(vec![key_of(panel, true, key)])
        );
        assert_eq!(route(&mut ui, &input, prefix()), Routed::keep(vec![]));
        let (sym, action) = bound();
        let effects = route(&mut ui, &input, plain(sym)).effects;
        let facts = panel.facts();
        let want = if facts.toggled_by == Some(action) {
            vec![Effect::Close(panel)]
        } else if facts.works_over(&action) {
            vec![Effect::MakesWay(panel, action), Effect::Run(action)]
        } else {
            vec![Effect::Warn(format!(
                "Ctrl+B {} doesn't work over {}",
                crate::keys::chord_label(&ModifiersState::default(), sym),
                facts.name
            ))]
        };
        assert_eq!(effects, want);
    }

    #[test]
    fn the_key_that_opened_a_panel_closes_it() {
        let mut ui = Ui::default();
        let keymap = crate::keys::Keymap::default();
        let none = ModifiersState::default();
        let (panel, sym) = Overlay::ORDER
            .into_iter()
            .filter(|o| o.facts().keys == Keys::WithPrefix)
            .find_map(|o| {
                let action = o.facts().toggled_by?;
                let sym = (0x20..0x7f)
                    .map(Keysym::from)
                    .find(|s| keymap.action(&none, *s) == Some(action))?;
                Some((o, sym))
            })
            .expect("a panel opens with a plain key after the prefix");
        let input = over(panel, false);
        route(&mut ui, &input, prefix());
        assert_eq!(
            route(&mut ui, &input, plain(sym)),
            Routed::keep(vec![Effect::Close(panel)])
        );
    }

    #[test]
    fn a_chat_takes_keys_the_prefix_does_not() {
        let mut ui = Ui::default();
        let chat = popup(Keys::AfterPrefix);
        let input = over(chat, false);
        let key = plain(Keysym::a);
        assert_eq!(
            route(&mut ui, &input, key),
            Routed::keep(vec![Effect::HideTooltip, key_of(chat, true, key)])
        );
        let (sym, action) = bound();
        route(&mut ui, &input, prefix());
        assert_eq!(
            route(&mut ui, &input, plain(sym)),
            Routed::keep(vec![Effect::Run(action)])
        );
    }

    #[test]
    fn esc_takes_the_tooltip_and_pinned_help_down_and_goes_on() {
        let mut ui = Ui::default();
        assert_eq!(
            route(&mut ui, &KeyInput::default(), plain(Keysym::Escape)),
            Routed::pass(vec![
                Effect::HideTooltip,
                Effect::DropAgentStrip,
                Effect::UnpinHelp
            ])
        );
    }

    #[test]
    fn ctrl_c_and_ctrl_backslash_go_on_and_are_noted() {
        let mut ui = Ui::default();
        for sym in [Keysym::c, Keysym::backslash] {
            assert_eq!(
                route(&mut ui, &KeyInput::default(), press(mods(true, false), sym)),
                Routed::pass(vec![Effect::NoteInterrupt])
            );
        }
    }

    #[test]
    fn ctrl_held_from_the_prefix_picks_the_key_alone_and_pressed_again_with_ctrl() {
        // After Ctrl+B, X and Ctrl+X do different things.
        let (keymap, ..) = crate::config::from_text("[keys]\nnew-tab = \"Ctrl+X\"\n");
        let none = ModifiersState::default();
        let ctrl = ModifiersState {
            ctrl: true,
            ..Default::default()
        };
        let alone = keymap.action(&none, Keysym::x);
        assert!(alone.is_some() && alone != Some(Action::NewTab));
        // Ctrl still down from the prefix: the key alone.
        assert_eq!(after_prefix(&keymap, &ctrl, Keysym::x, true), (none, alone));
        // Ctrl pressed again after the prefix: Ctrl+X.
        assert_eq!(
            after_prefix(&keymap, &ctrl, Keysym::x, false),
            (ctrl, Some(Action::NewTab))
        );
        // Ctrl let go of: the key alone, either way.
        assert_eq!(after_prefix(&keymap, &none, Keysym::x, true).1, alone);
        // A key with an action only with Ctrl takes it, Ctrl held from the
        // prefix or not.
        let config = "[keys]\nnew-tab = \"Ctrl+X\"\nclose-pane = []\n";
        let (keymap, ..) = crate::config::from_text(config);
        assert_eq!(keymap.action(&none, Keysym::x), None);
        assert_eq!(
            after_prefix(&keymap, &ctrl, Keysym::x, true).1,
            Some(Action::NewTab)
        );
    }

    #[test]
    fn notices_name_keys_as_the_help_does() {
        let none = ModifiersState::default();
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        assert_eq!(crate::keys::chord_label(&none, Keysym::q), "Q");
        assert_eq!(crate::keys::chord_label(&shift, Keysym::q), "Shift+Q");
        assert_eq!(crate::keys::chord_label(&none, Keysym::Escape), "Esc");
        assert_eq!(crate::keys::chord_label(&none, Keysym::F5), "F5");
    }

    /// The popups open in `ui`, top first, as the shell lists them for
    /// `KeyInput::of`: one whose state is in the UI model has the keys.
    fn open_in(ui: &Ui) -> Vec<(Overlay, bool)> {
        (Overlay::ORDER.into_iter())
            .filter(|o| o.glue().open_in(ui) == Some(true))
            .map(|o| (o, true))
            .collect()
    }

    fn menu() -> crate::ui::menu::ContextMenu {
        let spec = crate::ui::menu::MenuSpec {
            anchor: crate::chrome::Rect::new((0, 0).into(), (10, 10).into()),
            items: Vec::new(),
        };
        crate::ui::menu::ContextMenu::new(spec, (800, 600).into())
    }

    fn rename() -> crate::ui::rename::Rename {
        crate::ui::rename::Rename {
            target: crate::ui::rename::RenameTarget::Workspace(0),
            field: text_field::TextField::default(),
        }
    }

    fn confirm() -> crate::ui::confirm::ConfirmDialog {
        crate::ui::confirm::ConfirmDialog {
            title: "Take it over?".into(),
            body: String::new(),
            go: "Take over",
            then: crate::ui::confirm::Then::TakeOver("p".into(), "f".into()),
            other: None,
            selected: 0,
            hover: None,
        }
    }

    fn switcher() -> crate::nav::switcher::Switcher {
        crate::nav::switcher::Switcher::new(Vec::new(), false, crate::panes::launch::Place::Tab)
    }

    fn quit() -> crate::projects::quit::QuitDialog {
        crate::projects::quit::QuitDialog::quitting(Default::default(), Vec::new(), false)
    }

    /// Each popup tells from the UI model whether it shows, but those
    /// whose state is still on `Gerdr`: a panel beside what sends to it.
    #[test]
    fn only_the_popups_beside_a_sender_leave_their_state_on_gerdr() {
        let ui = Ui::default();
        let on_gerdr: Vec<Overlay> = (Overlay::ORDER.into_iter())
            .filter(|o| o.glue().open_in(&ui).is_none())
            .collect();
        use Overlay as O;
        assert_eq!(
            on_gerdr,
            [
                O::NewFeature,
                O::FindingDialog,
                O::GitIdentity,
                O::ConnectMachine,
                O::ProjectCommands,
                O::Worktrees,
                O::Repos,
                O::Inbox,
                O::Criteria,
                O::Doc,
                O::Features,
                O::Chat,
            ]
        );
        assert!(open_in(&ui).is_empty());
    }

    /// Real popups open in a `Ui` stack as `Overlay::ORDER` says, and the
    /// one on top takes the keys.
    #[test]
    fn real_popups_open_in_the_ui_stack_and_the_top_one_takes_the_keys() {
        let mut ui = Ui::default();
        // While one grabs, the tooltip and agent strip go first.
        let grabbed = |effects: Vec<Effect>| {
            Routed::keep([vec![Effect::HideTooltip, Effect::DropAgentStrip], effects].concat())
        };
        let none = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!((none.top, none.grabbing), (None, false));
        let a = plain(Keysym::a);
        assert_eq!(route(&mut ui, &none, a), Routed::pass(Vec::new()));

        // The switcher takes every key but the prefix, and a paste.
        ui.overlays.switcher = Some(switcher());
        let input = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!(
            input.top,
            Some(Top {
                overlay: Overlay::Switcher,
                takes_paste: true
            })
        );
        assert!(input.grabbing);
        assert_eq!(
            route(&mut ui, &input, a),
            grabbed(vec![key_of(Overlay::Switcher, true, a)])
        );

        // The menu over it has the keys; the prefix closes it, and the
        // switcher is what is under.
        ui.overlays.context_menu = Some(menu());
        let input = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!(input.top.map(|t| t.overlay), Some(Overlay::ContextMenu));
        assert_eq!(input.below_menu.map(|t| t.overlay), Some(Overlay::Switcher));
        assert_eq!(
            route(&mut ui, &input, prefix()),
            grabbed(vec![Effect::Close(Overlay::ContextMenu)])
        );
        ui.keys.prefix_armed = false;

        // A name being typed is over the menu, and takes no paste.
        ui.overlays.rename = Some(rename());
        let input = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!(
            input.top,
            Some(Top {
                overlay: Overlay::Rename,
                takes_paste: false
            })
        );

        // A dialog over it takes the prefix too; the quit dialog is over
        // the confirm dialog.
        ui.overlays.confirm = Some(confirm());
        let input = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!(input.top.map(|t| t.overlay), Some(Overlay::Confirm));
        assert_eq!(
            route(&mut ui, &input, prefix()),
            grabbed(vec![key_of(Overlay::Confirm, true, prefix())])
        );
        ui.overlays.quit = Some(quit());
        let input = KeyInput::of(&ui, &open_in(&ui));
        assert_eq!(input.top.map(|t| t.overlay), Some(Overlay::Quit));
    }

    /// The stacking order holds over popups open in a `Ui`: dialogs over a
    /// name being typed, over the menu, over the help, over the panels.
    #[test]
    fn popups_open_in_the_ui_stack_in_order() {
        let mut ui = Ui::default();
        ui.overlays.switcher = Some(switcher());
        ui.keys.prefix_armed = true;
        ui.overlays.context_menu = Some(menu());
        ui.overlays.rename = Some(rename());
        ui.overlays.confirm = Some(confirm());
        ui.overlays.quit = Some(quit());
        let open: Vec<Overlay> = open_in(&ui).into_iter().map(|(o, _)| o).collect();
        use Overlay as O;
        assert_eq!(
            open,
            [
                O::Quit,
                O::Confirm,
                O::Rename,
                O::ContextMenu,
                O::Help,
                O::Switcher
            ]
        );
        for pair in open.windows(2) {
            assert!(pair[0].is_above(pair[1]), "{pair:?}");
        }
    }
}
