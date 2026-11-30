//! Pointer routing: who gets a press, a release or the wheel, and the
//! cursor's shape over gerdr's chrome (see `ui::keys` for the keys).
//!
//! Routing is a function of plain data. The shell (`Gerdr`) fills a
//! `PressInput`, `ReleaseInput`, `WheelInput` or `CursorInput` from its
//! hit tests, and runs what routing hands back, in order: `Effect`s for a
//! press or a release, `WheelTo`s for the wheel. Routing keeps the
//! pointer's own state in `Ui::mouse`: what is held and dragged, and the
//! presses counted for double clicks.

use smithay::{
    input::pointer::CursorIcon,
    utils::{Logical, Point},
};

use crate::{
    Drag, Reorder, Reorderable,
    chrome::{BarHit, PlaceholderButton},
    input::{BTN_EXTRA, BTN_LEFT, BTN_RIGHT, BTN_SIDE, MULTI_CLICK, MULTI_CLICK_SLOP, RegionHit},
    overlay::{Class, Overlay},
    panes::layout::Dir,
    ui::Ui,
};

/// Which part of gerdr's window the pointer is in, as far as routing
/// cares: the footer, else the sidebar, else the tab strip, else the apps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Apps,
    Footer,
    Sidebar,
    TabStrip,
}

/// What routing reads of the shell as a button goes down at `at`.
#[derive(Clone, Debug, Default)]
pub struct PressInput {
    pub at: Point<f64, Logical>,
    pub button: u32,
    /// A client holds the pointer (it got a press before): it gets this
    /// one too.
    pub client_grabbed: bool,
    /// A scrollbar nothing covers is at `at`: a left press holds its thumb.
    pub on_bar: bool,
    /// The shell stopped a flung list for this press (see
    /// `Gerdr::stop_flings`): the press does nothing else.
    pub flung: bool,
    /// The overlay on top at `at`.
    pub overlay_at: Option<Overlay>,
    pub zone: Zone,
    /// The pane whose unzoom button is at `at`.
    pub unzoom: Option<u32>,
    /// The divider at `at`.
    pub divider: Option<Drag>,
    /// What of the chrome is at `at` (see `Gerdr::region_hit`).
    pub region: RegionHit,
    /// The pane bar at `at`, and what of it.
    pub pane_bar: Option<(u32, BarHit)>,
    /// The placeholder button at `at`, and its pane.
    pub placeholder: Option<(u32, PlaceholderButton)>,
    /// A pane shown as a chat is at `at`.
    pub over_chat: bool,
}

/// What routing reads of the shell as a button comes up.
#[derive(Clone, Debug, Default)]
pub struct ReleaseInput {
    /// A chat's scrollbar is held (see `Chats::bar_drag`).
    pub chat_bar_drag: bool,
    /// An overlay that grabs every press is open.
    pub grabbing: bool,
    /// A client holds the pointer.
    pub client_grabbed: bool,
}

/// What routing reads of the shell as the wheel turns.
#[derive(Clone, Debug, Default)]
pub struct WheelInput {
    /// The overlay on top at the pointer.
    pub overlay_at: Option<Overlay>,
    /// The overlay on top that grabs, if one is open.
    pub grabbing: Option<Overlay>,
    pub zone: Zone,
}

/// What routing asks the shell to do, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The tooltip and the chrome's tooltip go.
    HideTips,
    /// The wait for the sidebar's strip of agents stops: a click on the
    /// AI button opens the agent picker, and the strip must not open
    /// beside it.
    StopStripWait,
    /// Hold the thumb of the scrollbar at the press.
    HoldThumb,
    /// The popups a press closes and passes close, but `Some` one and
    /// those under it (see `Gerdr::close_passed`).
    ClosePassed(Option<Overlay>),
    /// The overlay on top takes the press (see `Gerdr::overlay_press`).
    OverlayPress(Overlay),
    /// The criteria strip gives up the keys: they go where the press went.
    DropCriteriaKeys,
    GoBack,
    GoForward,
    /// Zoom pane `id`, or unzoom it.
    ToggleZoom(u32),
    FooterPress,
    RenameWorkspace(usize),
    RenameTab(usize),
    SidebarMenu,
    SidebarPress,
    /// What the press opened over the sidebar closes its strip of agents.
    SidebarCovered,
    TabStripMenu,
    TabStripPress,
    PaneBarClick(u32, BarHit),
    PaneBarMenu,
    Placeholder(u32, PlaceholderButton),
    ChatPress,
    /// The window under the press takes the focus.
    FocusUnder,
    /// The press is counted for the next double click.
    NotePress,
    /// The client under the pointer gets the button.
    ToClient,
    /// What a held press selects in text stops there.
    ReleaseTexts,
    /// A Reload held on pane `id`'s bar and let go soon reloads its page.
    Reload(u32),
    /// The chat's scrollbar is let go.
    EndChatBarDrag,
    /// The divider is let go: the final layout, and the pointer back to
    /// the client under it.
    EndDrag,
    /// What was held and dragged lands where it is.
    Drop(Reorderable),
    /// The client under the pointer gets it back.
    RefreshFocus,
}

/// Where the wheel goes, tried in order: a field or a chat that isn't at
/// the pointer passes it on; the others take it. Past the end of the
/// list, the wheel goes nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelTo {
    /// A text field holding more rows than it shows.
    Field,
    Overlay(Overlay),
    Chat,
    Sidebar,
    Client,
}

/// Route a button going down.
pub fn press(ui: &mut Ui, input: &PressInput) -> Vec<Effect> {
    use Effect as E;
    let (at, button) = (input.at, input.button);
    let left = button == BTN_LEFT;
    if input.client_grabbed {
        return vec![E::ToClient];
    }
    // A left press on a scrollbar holds its thumb, flung or not.
    if left && input.on_bar {
        return vec![E::HoldThumb, E::HideTips, E::ClosePassed(None)];
    }
    // A press while a list is flung stops it where it is, and does
    // nothing else: what is under the pointer was moving.
    if input.flung {
        return Vec::new();
    }
    let mouse = &mut ui.mouse;
    mouse.press_count = mouse.count_press(at, button);
    mouse.field_scroll_due = true;
    let double = left && mouse.is_double(at);
    let mut out = vec![E::HideTips, E::StopStripWait];
    // A field typed into in place takes only the left button: another one
    // goes to what is under it.
    let hit = input.overlay_at.filter(|o| {
        let facts = o.facts();
        left || facts.all_buttons || facts.class != Class::Inline
    });
    // A press off what closes and passes it on, on what is under it,
    // closes it and goes on.
    out.push(E::ClosePassed(hit));
    if let Some(hit) = hit {
        return taken(out, [E::OverlayPress(hit)]);
    }
    out.push(E::DropCriteriaKeys);
    // The back and forward buttons over gerdr's own parts go back and
    // forward through the tabs shown; a window gets them itself.
    if matches!(button, BTN_SIDE | BTN_EXTRA)
        && (input.zone != Zone::Apps || input.pane_bar.is_some())
    {
        let go = if button == BTN_SIDE {
            E::GoBack
        } else {
            E::GoForward
        };
        return taken(out, [go]);
    }
    // The button floating over a zoomed pane unzooms it.
    if let Some(id) = input.unzoom {
        return taken(out, left.then_some(E::ToggleZoom(id)));
    }
    if input.zone == Zone::Footer {
        return taken(out, left.then_some(E::FooterPress));
    }
    if left && let Some(drag) = input.divider.clone() {
        ui.mouse.drag = Some(drag);
        return taken(out, []);
    }
    // A second click on a workspace row or a tab renames it.
    let rename = match input.region {
        RegionHit::Workspace(w) if double => Some(E::RenameWorkspace(w)),
        RegionHit::Tab(t) if double => Some(E::RenameTab(t)),
        _ => None,
    };
    if let Some(rename) = rename {
        ui.mouse.reorder = None;
        ui.mouse.pane_drop = None;
        return taken(out, [rename]);
    }
    match input.zone {
        Zone::Sidebar => {
            let press = if button == BTN_RIGHT {
                E::SidebarMenu
            } else {
                E::SidebarPress
            };
            return taken(out, [press, E::SidebarCovered]);
        }
        Zone::TabStrip => {
            let press = if button == BTN_RIGHT {
                E::TabStripMenu
            } else {
                E::TabStripPress
            };
            return taken(out, [press]);
        }
        Zone::Apps | Zone::Footer => {}
    }
    if let Some((id, hit)) = input.pane_bar {
        let effect = match button {
            // A second click on its label zooms the pane, or unzooms it.
            BTN_LEFT if hit == BarHit::Label && double => Some(E::ToggleZoom(id)),
            BTN_LEFT => {
                // Held by its label, the pane can be dragged elsewhere (see
                // `pane_drag`); let go where it was, it was a click.
                if hit == BarHit::Label {
                    ui.mouse.reorder = Some(Reorder {
                        what: Reorderable::Pane(id),
                        from: at,
                        moving: false,
                    });
                }
                Some(E::PaneBarClick(id, hit))
            }
            BTN_RIGHT => Some(E::PaneBarMenu),
            _ => None,
        };
        return taken(out, effect);
    }
    // The Retry and Close buttons of a placeholder whose window never
    // came, or went.
    if left && let Some((pane, hit)) = input.placeholder {
        return taken(out, [E::Placeholder(pane, hit)]);
    }
    // A pane shown as a chat: the chat has the press.
    if input.over_chat {
        return taken(out, [E::ChatPress]);
    }
    // Click to focus a pane; the client gets the press.
    out.extend([E::FocusUnder, E::NotePress, E::ToClient]);
    out
}

/// What takes a press, then the press counted: nothing reaches a client.
fn taken(mut out: Vec<Effect>, effects: impl IntoIterator<Item = Effect>) -> Vec<Effect> {
    out.extend(effects);
    out.push(Effect::NotePress);
    out
}

/// Route a button coming up.
pub fn release(ui: &mut Ui, input: &ReleaseInput) -> Vec<Effect> {
    use Effect as E;
    let mouse = &mut ui.mouse;
    mouse.field_drag = false;
    mouse.repos_rows_drag = false;
    mouse.repos_editor_drag = false;
    let mut out = vec![E::ReleaseTexts];
    if let Some((id, _)) = mouse.reload_hold.take() {
        out.push(E::Reload(id));
        return out;
    }
    if mouse.thumb_drag.take().is_some() {
        return out;
    }
    if input.chat_bar_drag {
        out.push(E::EndChatBarDrag);
        return out;
    }
    if mouse.drag.take().is_some() {
        out.push(E::EndDrag);
        return out;
    }
    if let Some(reorder) = mouse.reorder.take() {
        // A pane let go without moving was a click on its bar.
        if reorder.moving {
            out.push(E::Drop(reorder.what));
        }
        out.push(E::RefreshFocus);
        return out;
    }
    // An overlay takes every release too, but one ending a press a client
    // got before the overlay opened: that client is still grabbing the
    // pointer until it sees the release.
    if input.grabbing {
        if input.client_grabbed {
            out.extend([E::ToClient, E::RefreshFocus]);
        }
        return out;
    }
    out.push(E::ToClient);
    out
}

/// Route the wheel.
pub fn wheel(input: &WheelInput) -> Vec<WheelTo> {
    // The wheel over the menu goes to it (off it, it closes the menu, as a
    // press outside would, and scrolls nothing).
    if let Some(menu) = input.overlay_at.filter(|o| o.facts().class == Class::Menu) {
        return vec![WheelTo::Overlay(menu)];
    }
    // Over a field holding more rows than it shows, its rows move, not the
    // page it is on.
    let mut out = vec![WheelTo::Field];
    // Nothing scrolls behind an overlay; what the one on top lists moves
    // instead, if it lists anything: the one that grabs, else the one at
    // the pointer (a toast or the help moves nothing).
    if let Some(top) = input.grabbing.or(input.overlay_at) {
        out.push(WheelTo::Overlay(top));
        return out;
    }
    match input.zone {
        // Over the footer, nothing moves.
        Zone::Footer => {}
        // Over a chat, its items move; over the sidebar, its rows.
        Zone::Sidebar => out.extend([WheelTo::Chat, WheelTo::Sidebar]),
        Zone::TabStrip | Zone::Apps => out.extend([WheelTo::Chat, WheelTo::Client]),
    }
    out
}

/// What the cursor's shape over gerdr's chrome reads of the shell.
#[derive(Clone, Debug, Default)]
pub struct CursorInput {
    /// Over a text field: a text cursor.
    pub over_field: bool,
    /// The divider at the pointer.
    pub divider: Option<Drag>,
    /// Over what can be held and dragged: a workspace row, a tab, a pane
    /// by its bar's label, a scrollbar's thumb.
    pub draggable: bool,
    /// What of the chrome is at the pointer.
    pub region: RegionHit,
}

/// The cursor's shape over gerdr's chrome: a hand over what can be
/// clicked, an open hand over what can be dragged, a closed one while it
/// is.
pub fn cursor(ui: &Ui, input: &CursorInput) -> CursorIcon {
    let mouse = &ui.mouse;
    if input.over_field {
        CursorIcon::Text
    } else if mouse.reorder.is_some_and(|r| r.moving) || mouse.thumb_drag.is_some() {
        CursorIcon::Grabbing
    } else if let Some(drag) = mouse.drag.as_ref().or(input.divider.as_ref()) {
        drag_cursor(drag)
    } else if input.draggable {
        CursorIcon::Grab
    } else if input.region != RegionHit::Nothing {
        CursorIcon::Pointer
    } else {
        CursorIcon::Default
    }
}

fn drag_cursor(drag: &Drag) -> CursorIcon {
    match drag {
        Drag::Sidebar
        | Drag::ReposSplit
        | Drag::DocSplit
        | Drag::Split {
            dir: Dir::Right, ..
        } => CursorIcon::ColResize,
        Drag::Split { dir: Dir::Down, .. } => CursorIcon::RowResize,
    }
}

impl crate::state::Mouse {
    /// Whether a press at `pos` now, after the last one, makes a double
    /// click: soon after it, close to it, and with the left button.
    pub fn is_double(&self, pos: Point<f64, Logical>) -> bool {
        self.last_press.is_some_and(|(when, from, button)| {
            button == BTN_LEFT
                && when.elapsed() < MULTI_CLICK
                && (from.x - pos.x).abs() < MULTI_CLICK_SLOP
                && (from.y - pos.y).abs() < MULTI_CLICK_SLOP
        })
    }
    /// How many left presses in a row the one at `pos` is, a moment apart
    /// and in about one place: the second selects a word in a text field,
    /// the third all of it.
    pub(crate) fn count_press(&self, pos: Point<f64, Logical>, button: u32) -> u32 {
        match self.last_press {
            Some((when, from, b))
                if b == button
                    && when.elapsed() < MULTI_CLICK
                    && (from.x - pos.x).abs() < MULTI_CLICK_SLOP
                    && (from.y - pos.y).abs() < MULTI_CLICK_SLOP =>
            {
                self.press_count + 1
            }
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Instant;

    use super::Effect as E;

    fn at(x: f64, y: f64) -> Point<f64, Logical> {
        (x, y).into()
    }

    fn left(x: f64, y: f64) -> PressInput {
        PressInput {
            at: at(x, y),
            button: BTN_LEFT,
            ..PressInput::default()
        }
    }

    /// The effects before what takes a press off a scrollbar: the tips go,
    /// and the popups that pass the press on close.
    fn lead(hit: Option<Overlay>) -> Vec<Effect> {
        vec![E::HideTips, E::StopStripWait, E::ClosePassed(hit)]
    }

    /// `lead` for a press no overlay took, then `then`.
    fn chrome(then: &[Effect]) -> Vec<Effect> {
        let mut out = lead(None);
        out.push(E::DropCriteriaKeys);
        out.extend_from_slice(then);
        out
    }

    #[test]
    fn a_client_holding_the_pointer_gets_every_press() {
        let mut ui = Ui::default();
        let input = PressInput {
            client_grabbed: true,
            on_bar: true,
            overlay_at: Some(Overlay::Switcher),
            ..left(5.0, 5.0)
        };
        assert_eq!(press(&mut ui, &input), [E::ToClient]);
        assert_eq!(ui.mouse.press_count, 0, "not counted");
    }

    #[test]
    fn a_left_press_on_a_scrollbar_holds_its_thumb_and_a_flung_list_stops() {
        let mut ui = Ui::default();
        let bar = PressInput {
            on_bar: true,
            flung: true,
            ..left(5.0, 5.0)
        };
        assert_eq!(
            press(&mut ui, &bar),
            [E::HoldThumb, E::HideTips, E::ClosePassed(None)]
        );
        // The right button on a bar doesn't hold it; a flung list stops,
        // and nothing else happens.
        let right = PressInput {
            button: BTN_RIGHT,
            ..bar
        };
        assert_eq!(press(&mut ui, &right), []);
        assert!(ui.mouse.last_press.is_none());
    }

    #[test]
    fn the_overlay_on_top_takes_the_press_but_an_inline_field_only_the_left_one() {
        let mut ui = Ui::default();
        let on_panel = PressInput {
            overlay_at: Some(Overlay::Switcher),
            button: BTN_RIGHT,
            ..left(5.0, 5.0)
        };
        let mut want = lead(Some(Overlay::Switcher));
        want.extend([E::OverlayPress(Overlay::Switcher), E::NotePress]);
        assert_eq!(press(&mut ui, &on_panel), want);
        // A right press on the name being typed goes to what is under it,
        // closing it on the way (it closes and passes).
        let on_name = PressInput {
            overlay_at: Some(Overlay::Rename),
            zone: Zone::Sidebar,
            button: BTN_RIGHT,
            ..left(5.0, 5.0)
        };
        assert_eq!(
            press(&mut ui, &on_name),
            chrome(&[E::SidebarMenu, E::SidebarCovered, E::NotePress])
        );
        let mut want = lead(Some(Overlay::Rename));
        want.extend([E::OverlayPress(Overlay::Rename), E::NotePress]);
        let left_on_name = PressInput {
            button: BTN_LEFT,
            ..on_name
        };
        assert_eq!(press(&mut ui, &left_on_name), want);
    }

    #[test]
    fn back_and_forward_go_through_the_tabs_over_the_chrome_only() {
        let mut ui = Ui::default();
        for (zone, bar, wants) in [
            (Zone::Sidebar, None, true),
            (Zone::TabStrip, None, true),
            (Zone::Footer, None, true),
            (Zone::Apps, Some((3, BarHit::Label)), true),
            (Zone::Apps, None, false),
        ] {
            let input = PressInput {
                button: BTN_SIDE,
                zone,
                pane_bar: bar,
                ..left(5.0, 5.0)
            };
            let routed = press(&mut ui, &input);
            assert_eq!(routed.contains(&E::GoBack), wants, "{zone:?} {bar:?}");
            // Over a window it goes on to the window.
            assert_eq!(routed.contains(&E::ToClient), !wants, "{zone:?} {bar:?}");
        }
        let forward = PressInput {
            button: BTN_EXTRA,
            zone: Zone::TabStrip,
            ..left(5.0, 5.0)
        };
        assert_eq!(
            press(&mut ui, &forward),
            chrome(&[E::GoForward, E::NotePress])
        );
    }

    #[test]
    fn the_unzoom_button_and_the_footer_take_every_button_and_act_on_the_left() {
        let mut ui = Ui::default();
        let unzoom = PressInput {
            unzoom: Some(4),
            zone: Zone::Footer,
            ..left(5.0, 5.0)
        };
        assert_eq!(
            press(&mut ui, &unzoom),
            chrome(&[E::ToggleZoom(4), E::NotePress])
        );
        let right = PressInput {
            button: BTN_RIGHT,
            ..unzoom.clone()
        };
        assert_eq!(press(&mut ui, &right), chrome(&[E::NotePress]));
        let footer = PressInput {
            unzoom: None,
            ..unzoom
        };
        assert_eq!(
            press(&mut ui, &footer),
            chrome(&[E::FooterPress, E::NotePress])
        );
    }

    #[test]
    fn a_divider_held_then_let_go_lays_out_again() {
        let mut ui = Ui::default();
        let input = PressInput {
            divider: Some(Drag::Sidebar),
            zone: Zone::Sidebar,
            ..left(200.0, 50.0)
        };
        assert_eq!(press(&mut ui, &input), chrome(&[E::NotePress]));
        assert_eq!(ui.mouse.drag, Some(Drag::Sidebar));
        assert_eq!(cursor(&ui, &CursorInput::default()), CursorIcon::ColResize);
        let up = release(&mut ui, &ReleaseInput::default());
        assert_eq!(up, [E::ReleaseTexts, E::EndDrag]);
        assert_eq!(ui.mouse.drag, None);
    }

    #[test]
    fn a_second_click_on_a_row_or_a_tab_renames_it() {
        let mut ui = Ui::default();
        let row = PressInput {
            region: RegionHit::Workspace(2),
            zone: Zone::Sidebar,
            ..left(20.0, 80.0)
        };
        // The first is a press on the sidebar.
        assert_eq!(
            press(&mut ui, &row),
            chrome(&[E::SidebarPress, E::SidebarCovered, E::NotePress])
        );
        assert_eq!(ui.mouse.press_count, 1);
        // The shell notes it (`Effect::NotePress`).
        ui.mouse.last_press = Some((Instant::now(), row.at, BTN_LEFT));
        ui.mouse.reorder = Some(Reorder {
            what: Reorderable::Workspace,
            from: row.at,
            moving: false,
        });
        assert_eq!(
            press(&mut ui, &row),
            chrome(&[E::RenameWorkspace(2), E::NotePress])
        );
        assert_eq!(ui.mouse.press_count, 2);
        assert!(ui.mouse.reorder.is_none(), "the row isn't held any more");
        let tab = PressInput {
            region: RegionHit::Tab(1),
            zone: Zone::TabStrip,
            ..row
        };
        assert_eq!(
            press(&mut ui, &tab),
            chrome(&[E::RenameTab(1), E::NotePress])
        );
        // On a control, the second click is a click.
        let control = PressInput {
            region: RegionHit::Control,
            ..tab
        };
        assert_eq!(
            press(&mut ui, &control),
            chrome(&[E::TabStripPress, E::NotePress])
        );
    }

    #[test]
    fn a_pane_held_by_its_label_drops_once_moved_and_else_was_a_click() {
        let mut ui = Ui::default();
        let label = PressInput {
            pane_bar: Some((7, BarHit::Label)),
            ..left(400.0, 60.0)
        };
        assert_eq!(
            press(&mut ui, &label),
            chrome(&[E::PaneBarClick(7, BarHit::Label), E::NotePress])
        );
        let held = ui.mouse.reorder.expect("held by its label");
        assert_eq!(held.what, Reorderable::Pane(7));
        assert_eq!(cursor(&ui, &CursorInput::default()), CursorIcon::Default);
        // Let go where it was: no drop.
        let up = release(&mut ui, &ReleaseInput::default());
        assert_eq!(up, [E::ReleaseTexts, E::RefreshFocus]);
        // Moved far enough (see `Gerdr::pointer_moved`): it drops.
        assert_eq!(press(&mut ui, &label).last(), Some(&E::NotePress));
        ui.mouse.reorder.as_mut().unwrap().moving = true;
        assert_eq!(cursor(&ui, &CursorInput::default()), CursorIcon::Grabbing);
        let up = release(&mut ui, &ReleaseInput::default());
        assert_eq!(
            up,
            [
                E::ReleaseTexts,
                E::Drop(Reorderable::Pane(7)),
                E::RefreshFocus
            ]
        );
        // A second click on the label zooms; a button only clicks.
        ui.mouse.last_press = Some((Instant::now(), label.at, BTN_LEFT));
        assert_eq!(
            press(&mut ui, &label),
            chrome(&[E::ToggleZoom(7), E::NotePress])
        );
        let right = PressInput {
            button: BTN_RIGHT,
            ..label
        };
        assert_eq!(
            press(&mut ui, &right),
            chrome(&[E::PaneBarMenu, E::NotePress])
        );
    }

    #[test]
    fn a_placeholder_a_chat_and_else_the_window_take_a_press_over_the_apps() {
        let mut ui = Ui::default();
        let retry = PressInput {
            placeholder: Some((3, PlaceholderButton::Retry)),
            over_chat: true,
            ..left(400.0, 300.0)
        };
        assert_eq!(
            press(&mut ui, &retry),
            chrome(&[E::Placeholder(3, PlaceholderButton::Retry), E::NotePress])
        );
        let chat = PressInput {
            placeholder: None,
            ..retry
        };
        assert_eq!(press(&mut ui, &chat), chrome(&[E::ChatPress, E::NotePress]));
        let window = PressInput {
            over_chat: false,
            ..chat
        };
        assert_eq!(
            press(&mut ui, &window),
            chrome(&[E::FocusUnder, E::NotePress, E::ToClient])
        );
    }

    #[test]
    fn a_release_ends_the_first_hold_it_finds() {
        let mut ui = Ui::default();
        ui.mouse.field_drag = true;
        ui.mouse.repos_rows_drag = true;
        ui.mouse.reload_hold = Some((5, Instant::now()));
        ui.mouse.drag = Some(Drag::ReposSplit);
        let up = release(&mut ui, &ReleaseInput::default());
        assert_eq!(up, [E::ReleaseTexts, E::Reload(5)]);
        assert!(!ui.mouse.field_drag && !ui.mouse.repos_rows_drag);
        assert!(ui.mouse.drag.is_some(), "one release, one hold");
        let chat_bar = ReleaseInput {
            chat_bar_drag: true,
            ..ReleaseInput::default()
        };
        assert_eq!(
            release(&mut ui, &chat_bar),
            [E::ReleaseTexts, E::EndChatBarDrag]
        );
        assert_eq!(
            release(&mut ui, &ReleaseInput::default()),
            [E::ReleaseTexts, E::EndDrag]
        );
    }

    #[test]
    fn a_grabbing_overlay_keeps_releases_but_one_a_client_waits_for() {
        let mut ui = Ui::default();
        let grabbing = ReleaseInput {
            grabbing: true,
            ..ReleaseInput::default()
        };
        assert_eq!(release(&mut ui, &grabbing), [E::ReleaseTexts]);
        let client = ReleaseInput {
            client_grabbed: true,
            ..grabbing
        };
        assert_eq!(
            release(&mut ui, &client),
            [E::ReleaseTexts, E::ToClient, E::RefreshFocus]
        );
        assert_eq!(
            release(&mut ui, &ReleaseInput::default()),
            [E::ReleaseTexts, E::ToClient]
        );
    }

    #[test]
    fn the_wheel_goes_down_its_ladder() {
        use WheelTo as W;
        let menu = WheelInput {
            overlay_at: Some(Overlay::ContextMenu),
            grabbing: Some(Overlay::Switcher),
            ..WheelInput::default()
        };
        assert_eq!(wheel(&menu), [W::Overlay(Overlay::ContextMenu)]);
        let grabbing = WheelInput {
            overlay_at: Some(Overlay::Toasts),
            ..menu
        };
        assert_eq!(wheel(&grabbing), [W::Field, W::Overlay(Overlay::Switcher)]);
        let at = WheelInput {
            grabbing: None,
            ..grabbing
        };
        assert_eq!(wheel(&at), [W::Field, W::Overlay(Overlay::Toasts)]);
        for (zone, want) in [
            (Zone::Footer, vec![W::Field]),
            (Zone::Sidebar, vec![W::Field, W::Chat, W::Sidebar]),
            (Zone::TabStrip, vec![W::Field, W::Chat, W::Client]),
            (Zone::Apps, vec![W::Field, W::Chat, W::Client]),
        ] {
            let input = WheelInput {
                zone,
                ..WheelInput::default()
            };
            assert_eq!(wheel(&input), want, "{zone:?}");
        }
    }

    #[test]
    fn the_cursor_shows_what_the_pointer_can_do() {
        let mut ui = Ui::default();
        let over = |f: fn(&mut CursorInput)| {
            let mut input = CursorInput::default();
            f(&mut input);
            input
        };
        assert_eq!(cursor(&ui, &CursorInput::default()), CursorIcon::Default);
        let control = over(|i| i.region = RegionHit::Control);
        assert_eq!(cursor(&ui, &control), CursorIcon::Pointer);
        let row = over(|i| {
            i.region = RegionHit::Workspace(0);
            i.draggable = true;
        });
        assert_eq!(cursor(&ui, &row), CursorIcon::Grab);
        let split = over(|i| {
            i.draggable = true;
            i.divider = Some(Drag::Split {
                path: vec![],
                dir: Dir::Down,
            });
        });
        assert_eq!(cursor(&ui, &split), CursorIcon::RowResize);
        ui.mouse.thumb_drag = Some(crate::ui::scrollbars::ThumbDrag {
            bar: crate::ui::scrollbars::Bar::Sidebar,
            grab: 3.0,
        });
        assert_eq!(cursor(&ui, &split), CursorIcon::Grabbing);
        let field = over(|i| {
            i.over_field = true;
            i.draggable = true;
        });
        assert_eq!(cursor(&ui, &field), CursorIcon::Text);
    }

    #[test]
    fn presses_count_on_while_close_and_soon_with_one_button() {
        let mut mouse = crate::state::Mouse::default();
        let at: Point<f64, Logical> = (10.0, 10.0).into();
        assert!(!mouse.is_double(at));
        assert_eq!(mouse.count_press(at, BTN_LEFT), 1);
        mouse.last_press = Some((Instant::now(), at, BTN_LEFT));
        mouse.press_count = 2;
        assert!(mouse.is_double(at));
        assert_eq!(mouse.count_press(at, BTN_LEFT), 3);
        // Another button, or far off, starts again.
        assert_eq!(mouse.count_press(at, BTN_LEFT + 1), 1);
        let far: Point<f64, Logical> = (10.0 + MULTI_CLICK_SLOP + 1.0, 10.0).into();
        assert!(!mouse.is_double(far));
        assert_eq!(mouse.count_press(far, BTN_LEFT), 1);
    }
}
