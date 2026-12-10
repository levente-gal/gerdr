//! Every popup, panel and dialog gerdr shows over the apps, and the one
//! order they stack in. Input goes to what is on top, and the chrome
//! paints in the same order, so what takes a click is always what shows.
//!
//! From the top: the tooltip, the modal dialogs (quit, restart, checkout,
//! new feature, the finding dialog, name and email, connect a machine,
//! the project commands, confirm, the screenshot viewer), a name being
//! typed, the context menu, the toasts, the welcome screen, the help
//! panel, then the panels (the tasks, the machines, the project menu, the
//! worktrees popup, the repositories and inbox panels, the AI work's
//! stats, the scrollback viewer, the switcher), the criteria strip over a
//! sandbox's app, the file's tab and the feature panel, which are not over
//! the apps but in a tab of their own, and last a pane shown as a chat.
//! The toasts are over every popup but the menu and the dialogs, so what
//! a panel reports shows while it is open; the help panel is under them,
//! over the panels it may be pinned over.
//!
//! Each popup is one module: a unit type implementing [`Popup`], which
//! declares its [`Facts`] (what kind of popup it is: whether it grabs,
//! how it takes the keys, what a press outside it does) and answers for
//! its keys, presses, hover, wheel and text field. `Overlay::glue` is the
//! one place that names every popup; the router here and in `input`
//! walks `Overlay::ORDER` and asks the popups, naming none.

use smithay::utils::{Logical, Point};

use crate::{
    Action, Gerdr,
    chrome::{self, FieldSpot},
    ui::{Ui, scroll::Motion, text_field::TextField, tooltip::Tooltip},
};

/// A popup, panel or dialog over the apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Tooltip,
    Quit,
    Restart,
    Checkout,
    /// The new feature dialog (see `features`).
    NewFeature,
    /// The dialog asking for a finding's text (see `finding_dialog`).
    FindingDialog,
    /// The name and email git wants to commit (see `git_identity`).
    GitIdentity,
    /// The dialog connecting another machine (see `machines`).
    ConnectMachine,
    /// A project's Verify checks and setup commands (see
    /// `project_commands`).
    ProjectCommands,
    Confirm,
    /// A Manual test criterion's screenshots, one at a time over
    /// everything (see `shot_viewer`).
    ShotViewer,
    /// A workspace's or a tab's name being typed (see `ui::rename`).
    Rename,
    ContextMenu,
    Toasts,
    Welcome,
    /// The key help: up while the prefix is armed, or pinned open.
    Help,
    /// The background tasks, over the footer (see `tasks`).
    Tasks,
    /// The machines gerdr reaches, and what runs on them (see
    /// `machines_panel`).
    Machines,
    /// The feature panel: a feature's stages, in the pinned first tab of
    /// its workspace (see `features`, `feature_workspace`).
    Features,
    /// A feature's file in a tab of its own, its preview and review flat
    /// (see `doc_tab`).
    Doc,
    ProjectMenu,
    Worktrees,
    Repos,
    Inbox,
    /// The stats panel on the AI work (see `stats_panel`).
    AiStats,
    /// A project's settings (see `settings_panel`).
    ProjectSettings,
    Scrollback,
    Switcher,
    /// A feature's criteria, over its sandbox's app (see `criteria_strip`).
    Criteria,
    /// The focused pane shown as a chat (see `crate::chat`): its reply box
    /// has the keys when nothing over it does.
    Chat,
}

/// What kind of popup it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A modal dialog: over all but the tooltip, asking before something
    /// goes on.
    Dialog,
    /// One of the panels with a list to pick from, opened by its key.
    Panel,
    /// The welcome screen: it covers everything.
    Screen,
    /// The context menu.
    Menu,
    /// What takes no keys: the tooltip, the toasts, the help.
    Passive,
    /// What lives in a tab, or on an app, like an app would: the feature
    /// panel, the file's tab, the criteria strip.
    Tab,
    /// A field typed into in place: a name being typed, a chat's reply box.
    Inline,
}

/// How a popup takes the keys while it is the one on top that has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// It takes none.
    None,
    /// Every key, the prefix too (a dialog, a name being typed).
    All,
    /// Every key; the prefix, or the key after it, closes it and goes on
    /// (the context menu).
    Menu,
    /// Every key but the prefix, which acts over it (see `Over`).
    WithPrefix,
    /// The keys the prefix doesn't take first, as over the apps (a chat).
    AfterPrefix,
}

/// What a key picked with the prefix may do over a popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Nothing: it asks first.
    Nothing,
    /// Only what acts on gerdr itself (the theme, quitting).
    GerdrOnly,
    /// What acts on gerdr, the help, and the keys of the panels that open
    /// over the others (or in their place).
    Panels,
    /// Every key, as over the apps.
    Everything,
}

/// What a left press outside an open popup does to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    /// The press closes it (a dialog: cancels it) and goes nowhere else.
    Close,
    /// It stays, and the press goes nowhere: what was typed is never
    /// thrown away.
    Stay,
    /// The press closes it (a name being typed: keeps the name) and goes
    /// on to what is under it.
    CloseAndPass,
    /// Nothing: it doesn't grab, so the press is not its business.
    Nothing,
}

/// What a popup is, declared once in its module, and obeyed by the router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// What a message calls it: "the repositories panel".
    pub name: &'static str,
    pub class: Class,
    /// Whether, while it is open, every key, press and scroll goes to it,
    /// wherever the pointer is, and no client has the pointer.
    pub grabs: bool,
    pub keys: Keys,
    pub over: Over,
    /// The action whose key opens it, after the prefix: the same key over
    /// it closes it again.
    pub toggled_by: Option<Action>,
    pub outside: Outside,
    /// Whether it has a text field: it takes pastes, and a left press on
    /// it focuses the field and places the caret.
    pub field: bool,
    /// Whether every button reaches its `press`, not only the left one
    /// (the menu, the repositories panel's right press).
    pub all_buttons: bool,
}

impl Facts {
    /// A modal dialog: one with a text field stays on a press outside it,
    /// one without is cancelled.
    pub const fn dialog(name: &'static str, field: bool) -> Self {
        Self {
            name,
            class: Class::Dialog,
            grabs: true,
            keys: Keys::All,
            over: Over::Nothing,
            toggled_by: None,
            outside: if field { Outside::Stay } else { Outside::Close },
            field,
            all_buttons: false,
        }
    }

    /// A panel opened by `toggled_by`'s key, closed by it and by a press
    /// outside it.
    pub const fn panel(name: &'static str, toggled_by: Action, field: bool) -> Self {
        Self {
            name,
            class: Class::Panel,
            grabs: true,
            keys: Keys::WithPrefix,
            over: Over::Panels,
            toggled_by: Some(toggled_by),
            outside: Outside::Close,
            field,
            all_buttons: false,
        }
    }

    /// What lives in a tab or on an app: every key with the prefix works
    /// there.
    pub const fn tab(name: &'static str, field: bool) -> Self {
        Self {
            name,
            class: Class::Tab,
            grabs: false,
            keys: Keys::WithPrefix,
            over: Over::Everything,
            toggled_by: None,
            outside: Outside::Nothing,
            field,
            all_buttons: false,
        }
    }

    /// What takes no keys.
    pub const fn passive(name: &'static str) -> Self {
        Self {
            name,
            class: Class::Passive,
            grabs: false,
            keys: Keys::None,
            over: Over::Everything,
            toggled_by: None,
            outside: Outside::Nothing,
            field: false,
            all_buttons: false,
        }
    }

    /// Whether `action`, picked with the prefix, works over it.
    pub fn works_over(&self, action: &Action) -> bool {
        match self.over {
            Over::Nothing => false,
            Over::GerdrOnly => matches!(action, Action::ToggleTheme | Action::Quit),
            Over::Panels => matches!(
                action,
                Action::ToggleTheme
                    | Action::Quit
                    | Action::Shortcuts
                    | Action::Projects
                    | Action::Inbox
                    | Action::AiStats
                    | Action::ProjectSettings
                    | Action::Tasks
                    | Action::Machines
                    | Action::Features
                    | Action::Repos
                    | Action::Worktrees
            ),
            Over::Everything => true,
        }
    }
}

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
        _mods: &smithay::input::keyboard::ModifiersState,
        _sym: smithay::input::keyboard::Keysym,
        _typed: smithay::input::keyboard::Keysym,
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
    fn repeats(&self, sym: smithay::input::keyboard::Keysym, took: bool) -> bool {
        use smithay::input::keyboard::Keysym;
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

impl Overlay {
    /// Every overlay, top first.
    pub const ORDER: [Self; 30] = [
        Self::Tooltip,
        Self::Quit,
        Self::Restart,
        Self::Checkout,
        Self::NewFeature,
        Self::FindingDialog,
        Self::GitIdentity,
        Self::ConnectMachine,
        Self::ProjectCommands,
        Self::Confirm,
        Self::ShotViewer,
        // Under the dialogs, over the menu: what is typed stays its own.
        Self::Rename,
        Self::ContextMenu,
        Self::Toasts,
        Self::Welcome,
        Self::Help,
        Self::Tasks,
        Self::Machines,
        Self::ProjectMenu,
        Self::Worktrees,
        Self::Repos,
        Self::Inbox,
        // Under the panels its prefix keys open over it.
        Self::AiStats,
        Self::ProjectSettings,
        Self::Scrollback,
        Self::Switcher,
        // On the app it is about, under every popup.
        Self::Criteria,
        // In their tabs, under every popup: a feature's code review over the
        // tab it is laid into.
        Self::Doc,
        Self::Features,
        // In a pane, under everything.
        Self::Chat,
    ];

    /// Its glue: the one place every popup is named.
    pub fn glue(self) -> &'static dyn Popup {
        match self {
            Self::Tooltip => &crate::ui::tooltip::TooltipPopup,
            Self::Quit => &crate::projects::quit::QuitPopup,
            Self::Restart => &crate::projects::restart::RestartPopup,
            Self::Checkout => &crate::git::worktrees::checkout::CheckoutPopup,
            Self::NewFeature => &crate::features::gerdr_dialog::NewFeaturePopup,
            Self::FindingDialog => &crate::features::stages::finding_dialog::FindingPopup,
            Self::GitIdentity => &crate::git::identity::IdentityPopup,
            Self::ConnectMachine => &crate::machines::ConnectPopup,
            Self::ProjectCommands => &crate::projects::commands::CommandsPopup,
            Self::Confirm => &crate::ui::confirm::ConfirmPopup,
            Self::ShotViewer => &crate::features::stages::shot_viewer::ShotViewerPopup,
            Self::Rename => &crate::ui::rename::RenamePopup,
            Self::ContextMenu => &crate::ui::menu::MenuPopup,
            Self::Toasts => &crate::ui::toast::ToastsPopup,
            Self::Welcome => &crate::projects::welcome::WelcomePopup,
            Self::Help => &crate::ui::help::HelpPopup,
            Self::Tasks => &crate::ui::tasks::TasksPopup,
            Self::Machines => &crate::machines::panel::MachinesPopup,
            Self::Features => &crate::features::gerdr_tab::FeaturesPopup,
            Self::Doc => &crate::features::doc_tab::DocPopup,
            Self::ProjectMenu => &crate::projects::menu::ProjectMenuPopup,
            Self::Worktrees => &crate::git::worktrees::WorktreesPopup,
            Self::Repos => &crate::git::repos::batches::ReposPopup,
            Self::Inbox => &crate::inbox::panel::InboxPopup,
            Self::AiStats => &crate::ai_work::panel::AiStatsPopup,
            Self::ProjectSettings => &crate::projects::settings_panel::SettingsPopup,
            Self::Scrollback => &crate::panes::scrollback::panel::ScrollbackPopup,
            Self::Switcher => &crate::nav::switcher::SwitcherPopup,
            Self::Criteria => &crate::features::stages::criteria_strip::CriteriaPopup,
            Self::Chat => &crate::chat::view::ChatPopup,
        }
    }

    /// What it is (see `Facts`).
    pub fn facts(self) -> Facts {
        self.glue().facts()
    }

    /// What a message calls it: "the repositories panel".
    pub fn name(self) -> &'static str {
        self.facts().name
    }

    /// Whether it is over `other`.
    pub fn is_above(self, other: Self) -> bool {
        let rank = |o: Self| Self::ORDER.iter().position(|x| *x == o);
        rank(self) < rank(other)
    }
}

/// A popup with the keys, in one opening of it: what a paste or a held
/// key is meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyed {
    pub overlay: Overlay,
    serial: u64,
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

/// Whether `action` opens one of the panels: what a panel over the
/// others makes way for (see `Popup::makes_way`).
pub(crate) fn opens_panel(action: &Action) -> bool {
    matches!(
        action,
        Action::Projects
            | Action::Inbox
            | Action::AiStats
            | Action::ProjectSettings
            | Action::Repos
            | Action::Worktrees
            | Action::Switcher
            | Action::Scrollback
            | Action::Features
            | Action::Machines
    )
}

/// How far apart `rows`, laid out one under the other, are: from the top
/// of one to the next, or the height of the one there is.
pub(crate) fn row_pitch(rows: &[chrome::Rect]) -> f64 {
    match rows {
        [first, second, ..] => (second.loc.y - first.loc.y) as f64,
        [only] => only.size.h as f64,
        [] => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_as_far_apart_as_they_are_laid_out() {
        let row = |y| chrome::Rect::new((0, y).into(), (100, 28).into());
        assert_eq!(row_pitch(&[row(10), row(42), row(74)]), 32.0);
        assert_eq!(row_pitch(&[row(10)]), 28.0);
        assert_eq!(row_pitch(&[]), 1.0);
    }

    #[test]
    fn every_overlay_stacks_once() {
        for (i, o) in Overlay::ORDER.iter().enumerate() {
            assert!(!Overlay::ORDER[i + 1..].contains(o), "{o:?} twice");
        }
    }

    #[test]
    fn dialogs_are_over_the_toasts_and_the_toasts_over_the_panels() {
        assert!(Overlay::Quit.is_above(Overlay::Toasts));
        assert!(Overlay::Confirm.is_above(Overlay::ContextMenu));
        assert!(Overlay::ContextMenu.is_above(Overlay::Toasts));
        assert!(Overlay::Toasts.is_above(Overlay::Help));
        for o in Overlay::ORDER {
            if o.facts().class == Class::Dialog {
                assert!(o.is_above(Overlay::Rename), "{o:?}");
            }
            if o.facts().class == Class::Panel {
                assert!(Overlay::Toasts.is_above(o));
                assert!(Overlay::Help.is_above(o));
                assert!(Overlay::Welcome.is_above(o));
            }
        }
        assert_eq!(Overlay::ORDER.last(), Some(&Overlay::Chat));
    }

    /// The checklist's overlay rules (O1, O3, K2's close), as facts every
    /// popup declares, checked over every one.
    #[test]
    fn every_popup_declares_facts_its_class_allows() {
        let mut toggles = Vec::new();
        for o in Overlay::ORDER {
            let f = o.facts();
            assert!(f.name.starts_with("the "), "{o:?}: {}", f.name);
            if f.grabs {
                assert_ne!(f.keys, Keys::None, "{o:?} grabs but takes no keys");
            }
            match f.class {
                Class::Dialog => {
                    assert!(f.grabs && f.keys == Keys::All, "{o:?}");
                    assert_eq!(f.over, Over::Nothing, "{o:?}: a dialog asks first");
                    assert_eq!(f.toggled_by, None, "{o:?}");
                    // What was typed is never thrown away by a press off it.
                    let outside = if f.field {
                        Outside::Stay
                    } else {
                        Outside::Close
                    };
                    assert_eq!(f.outside, outside, "{o:?}");
                }
                Class::Panel => {
                    assert!(f.grabs && f.keys == Keys::WithPrefix, "{o:?}");
                    assert_eq!(f.over, Over::Panels, "{o:?}");
                    assert!(f.toggled_by.is_some(), "{o:?} closes on its own key");
                    assert_eq!(f.outside, Outside::Close, "{o:?}");
                }
                Class::Screen => {
                    assert!(f.grabs, "{o:?}");
                    assert_eq!(f.over, Over::GerdrOnly, "{o:?}");
                }
                Class::Menu => {
                    assert_eq!(f.keys, Keys::Menu, "{o:?}");
                    assert_eq!(f.outside, Outside::Close, "{o:?}");
                }
                Class::Passive => {
                    assert!(!f.grabs && f.keys == Keys::None, "{o:?}");
                }
                Class::Tab => {
                    assert!(!f.grabs, "{o:?}");
                    assert_eq!(f.over, Over::Everything, "{o:?}");
                }
                Class::Inline => {
                    assert!(!f.grabs && f.field, "{o:?}");
                }
            }
            if let Some(action) = f.toggled_by {
                assert!(!toggles.contains(&action), "{o:?}: {action:?} twice");
                toggles.push(action);
            }
        }
        assert_eq!(Overlay::Repos.facts().toggled_by, Some(Action::Repos));
        assert_eq!(Overlay::AiStats.facts().toggled_by, Some(Action::AiStats));
        assert_eq!(Overlay::Rename.facts().outside, Outside::CloseAndPass);
    }

    #[test]
    fn over_a_popup_the_prefix_acts_as_its_class_lets_it() {
        let welcome = Overlay::Welcome.facts();
        assert!(welcome.works_over(&Action::ToggleTheme));
        assert!(welcome.works_over(&Action::Quit));
        assert!(!welcome.works_over(&Action::Projects));
        assert!(!welcome.works_over(&Action::Repos));
        let panel = Overlay::Switcher.facts();
        assert!(panel.works_over(&Action::Inbox));
        assert!(panel.works_over(&Action::Shortcuts));
        assert!(!panel.works_over(&Action::LastProject));
        assert!(!panel.works_over(&Action::NewTab));
        assert!(!panel.works_over(&Action::Switcher));
        assert!(!Overlay::Quit.facts().works_over(&Action::Quit));
        assert!(Overlay::Features.facts().works_over(&Action::NewTab));
    }

    /// Input and the router name no popup: each popup answers for itself
    /// (see `Popup`), and `Overlay::glue` is the one place naming them all.
    #[test]
    fn the_router_names_no_popup() {
        let named = |text: &str| -> Vec<String> {
            let mut found = Vec::new();
            for (i, line) in text.lines().enumerate() {
                for pat in ["Overlay::", "O::"] {
                    let mut rest = line;
                    while let Some(at) = rest.find(pat) {
                        let after = &rest[at + pat.len()..];
                        // `IO::X` is not `O::X`.
                        let glued = rest[..at]
                            .chars()
                            .next_back()
                            .is_some_and(|c| c.is_alphanumeric() || c == '_');
                        let word: String =
                            after.chars().take_while(|c| c.is_alphanumeric()).collect();
                        let variant =
                            word.chars().next().is_some_and(char::is_uppercase) && word != "ORDER";
                        if variant && !glued {
                            found.push(format!("{}: {}", i + 1, line.trim()));
                        }
                        rest = after;
                    }
                }
            }
            found
        };
        let input = include_str!("input.rs");
        let input = input.split("#[cfg(test)]").next().unwrap();
        assert_eq!(named(input), Vec::<String>::new(), "input.rs");
        let this = include_str!("overlay.rs");
        let router = this
            .split("// ---- The router")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .unwrap();
        assert_eq!(named(router), Vec::<String>::new(), "overlay.rs's router");
    }
}
