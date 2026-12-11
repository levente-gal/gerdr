//! Forward host-window input to the focused client, except gerdr's own
//! shortcuts, clicks on the sidebar, the tab strip and the pane bars, drags of the dividers
//! (the sidebar edge and the gap between split panes), and drags of the
//! workspace rows and tabs to reorder them.
//!
//! Shortcuts follow herdr: press the prefix (Ctrl+B), release it, then one key
//! (see `keys` for the defaults, and how to change them). The prefix twice
//! sends it to the app; Esc cancels, and a key bound to nothing says so.
//! While the prefix is armed, a help panel lists the keys.
//!
//! The popups, panels and dialogs stack in one order (see `overlay`): the
//! one on top at the pointer takes the press, the hover and the cursor
//! shape, and while a dialog, the welcome screen or a panel is open, every
//! key, click and scroll goes to it. Over the welcome screen the prefix
//! still switches light/dark and quits; over a panel it also opens the
//! other panels and the help, and the key that opened the panel closes it.
//!
//! The sidebar header's project name opens the project menu, or the welcome
//! screen while no project is shown. A click on a terminal pane's bar
//! focuses the pane, and its buttons restart or stop what runs in it.
//!
//! A right press on a region opens its context menu, which then takes
//! every press and key (the arrows walk it, Enter picks, Esc closes; the
//! prefix closes it and goes on to be armed, any other key closes it and
//! goes nowhere). A double click on a workspace
//! row or a tab renames it: the keys go to the name until Enter keeps it
//! or Esc drops it. Esc otherwise takes down the tooltip and the pinned
//! help and still reaches the app; a press off the pinned help closes it
//! too. The pointer is a hand over whatever can be clicked, and an open
//! hand over what can be dragged.

use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
        KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    },
    input::{
        keyboard::FilterResult,
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::SERIAL_COUNTER,
};
use xkeysym::{KeyCode as Keycode, Keysym};

use crate::{
    Gerdr, REORDER_START, REPEAT_DELAY, REPEAT_RATE, Reorder, Reorderable,
    chrome::{self, BarHit, FieldSpot},
    geometry::{Logical, Point},
    keys::ModifiersState,
    overlay,
    ui::menu::MenuAction,
    ui::rename::RenameTarget,
    ui::text_field::{self, TextField},
    ui::{
        keys,
        pointer::{self, Grab, Owner},
    },
};

/// What a press or the pointer lands on in gerdr's own chrome, as far as
/// the press dispatch here cares: a workspace row or a tab (a double
/// click renames them), something else to click, or nothing.
/// The layouts of the regions under the pointer, as far as they were
/// worked out for one event (see `Gerdr::regions_at`).
#[derive(Default)]
pub struct Regions {
    pub sidebar: Option<chrome::SidebarLayout>,
    pub strip: Option<chrome::TabStripView>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegionHit {
    #[default]
    Nothing,
    /// A button, a card, a menu item: the pointer is a hand over it.
    Control,
    /// The row of workspace `w`.
    Workspace(usize),
    /// The tab `t` of the active workspace.
    Tab(usize),
}

pub(crate) const BTN_LEFT: u32 = 0x110;
pub(crate) const BTN_RIGHT: u32 = 0x111;
pub(crate) const BTN_MIDDLE: u32 = 0x112;
/// The mouse's back and forward (side) buttons.
pub(crate) const BTN_SIDE: u32 = 0x113;
pub(crate) const BTN_EXTRA: u32 = 0x114;
/// Presses closer together than this, in time and place, count as a
/// double (or triple) click.
pub(crate) const MULTI_CLICK: Duration = Duration::from_millis(400);
pub(crate) const MULTI_CLICK_SLOP: f64 = 4.0;

impl Gerdr {
    /// The seat's keyboard: added at startup, never taken away.
    pub(crate) fn keyboard(&self) -> smithay::input::keyboard::KeyboardHandle<Gerdr> {
        (self.seat.get_keyboard()).expect("the seat gets its keyboard at startup")
    }

    /// The seat's pointer: added at startup, never taken away.
    /// Where the pointer is.
    pub(crate) fn pointer_at(&self) -> Point<f64, Logical> {
        self.pointer().current_location().into()
    }

    pub(crate) fn pointer(&self) -> smithay::input::pointer::PointerHandle<Gerdr> {
        (self.seat.get_pointer()).expect("the seat gets its pointer at startup")
    }

    /// Where the focused terminal pane's foreground program is, as herdr
    /// last said.
    fn focused_pane_dir(&self) -> Option<std::path::PathBuf> {
        let tab = self.tab()?;
        let id = tab.focused_id()?;
        let pane = tab.panes.iter().find(|p| p.id == id)?;
        let state = self.session.pane_state(&pane.herdr.as_ref()?.pane_id)?;
        state.foreground_cwd.clone().or_else(|| state.cwd.clone())
    }

    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        self.notices.last_input = Some(Instant::now());
        // A key or a click may change the shown workspace's files, and those
        // of the repository its focused pane is in (`cd ../other`).
        if matches!(
            event,
            InputEvent::Keyboard { .. } | InputEvent::PointerButton { .. }
        ) {
            let now = Instant::now();
            if let Some(dir) = self.workspace().map(|ws| ws.dir.clone()) {
                self.git.busy(&dir, now);
            }
            if let Some(dir) = self.focused_pane_dir() {
                self.git.busy(&dir, now);
            }
        }
        match event {
            InputEvent::Keyboard { event, .. } => {
                self.key_event(event.key_code(), event.state(), Event::time_msec(&event));
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let output_geo = (self.space.output_geometry(&self.output))
                    .expect("the output is mapped at startup");
                let pos = event.position_transformed(output_geo.size) + output_geo.loc.to_f64();
                self.pointer_moved(pos.into(), event.time_msec());
            }
            InputEvent::PointerButton { event, .. } => {
                self.button_event(event.button_code(), event.state(), event.time_msec());
            }
            InputEvent::PointerAxis { event, .. } => {
                let motion = self.scroll_motion::<I>(&event);
                let source = event.source();
                let mut frame = AxisFrame::new(event.time_msec()).source(source);
                for axis in [Axis::Horizontal, Axis::Vertical] {
                    let v120 = event.amount_v120(axis);
                    let amount = event
                        .amount(axis)
                        .unwrap_or_else(|| v120.unwrap_or(0.0) * 15.0 / 120.0);
                    if amount != 0.0 {
                        frame = frame.value(axis, amount);
                        if let Some(discrete) = v120 {
                            frame = frame.v120(axis, discrete as i32);
                        }
                    }
                    if source == AxisSource::Finger && event.amount(axis) == Some(0.0) {
                        frame = frame.stop(axis);
                    }
                }
                self.wheel_event(motion, frame);
            }
            _ => {}
        }
    }

    /// A key went down or up on the host keyboard: through the seat's
    /// filter, where key routing decides whether the app gets it, then
    /// what routing asked for.
    pub(crate) fn key_event(&mut self, code: Keycode, key_state: KeyState, time: u32) {
        // A key may move a field's caret: its view follows.
        self.ui.mouse.field_scroll_due = true;
        let serial = SERIAL_COUNTER.next_serial();
        let mut effects = Vec::new();
        self.keyboard().input::<(), _>(
            self,
            code,
            key_state,
            serial,
            time,
            |state, mods, handle| {
                let pressed = key_state == KeyState::Pressed;
                if !pressed && state.key_repeat.is_some_and(|(held, _)| held == code) {
                    state.stop_key_repeat();
                }
                let sym = handle
                    .raw_latin_sym_or_raw_current_sym()
                    .unwrap_or(handle.modified_sym());
                let key = keys::Key {
                    code,
                    mods: mods.into(),
                    sym,
                    typed: handle.modified_sym(),
                    pressed,
                };
                let input = state.key_input(&key);
                let routed = keys::route(&mut state.ui, &input, key);
                effects = routed.effects;
                if routed.pass {
                    FilterResult::Forward
                } else {
                    FilterResult::Intercept(())
                }
            },
        );
        self.run_effects(effects);
        self.copy_from_field();
    }

    /// What key routing reads of the shell as `key` comes (see
    /// `ui::keys::KeyInput`).
    fn key_input(&self, key: &keys::Key) -> keys::KeyInput {
        if !key.pressed || key.sym.is_modifier_key() {
            return keys::KeyInput::default();
        }
        let open: Vec<_> = (self.open_overlays())
            .map(|o| (o, o.glue().has_keys(self)))
            .collect();
        keys::KeyInput {
            doc_cycles: self.doc_cycles(&key.mods, key.sym),
            ..keys::KeyInput::of(&self.ui, &open)
        }
    }

    /// Do what key routing asked, in order, once the keyboard is free.
    fn run_effects(&mut self, effects: Vec<keys::Effect>) {
        use keys::Effect as E;
        for effect in effects {
            match effect {
                E::PopupKey {
                    overlay,
                    code,
                    mods,
                    sym,
                    typed,
                    held,
                } => {
                    // An effect before it may have closed the popup.
                    if self.key_overlay() != Some(overlay) {
                        continue;
                    }
                    let later = if held {
                        self.held_key(code, &mods, sym, typed)
                    } else {
                        self.popup_key(&mods, sym, typed)
                    };
                    if let Some(later) = later {
                        later(self);
                    }
                }
                E::Paste => self.paste_clipboard(),
                E::Close(overlay) => overlay.glue().close(self),
                E::MakesWay(overlay, action) => overlay.glue().makes_way(self, &action),
                E::Run(action) => self.run_action(action),
                E::Warn(text) => self.show_warning(text),
                E::HideTooltip => self.ui.hover.tooltip.hide(),
                E::DropAgentStrip => self.ui.hover.drop_agent_strip(),
                E::UnpinHelp => self.ui.hover.help_pinned = false,
                E::NoteInterrupt => self.note_interrupt(),
            }
        }
    }

    /// A button went down or came up: pointer routing decides who gets
    /// it (see `ui::pointer`), then what it asked for is done, in order.
    pub(crate) fn button_event(&mut self, button: u32, state: ButtonState, time: u32) {
        let at = self.pointer_at();
        let effects = if state == ButtonState::Released {
            let input = pointer::ReleaseInput {
                grabbing: self.grabbing_overlay().is_some(),
                client_grabbed: self.pointer().is_grabbed(),
            };
            pointer::release(&mut self.ui, &input)
        } else {
            let input = self.press_input(at, button);
            pointer::press(&mut self.ui, &input)
        };
        self.run_pointer_effects(effects, at, button, state, time);
    }

    /// What pointer routing reads of the shell as `button` goes down at
    /// `at` (see `ui::pointer::PressInput`). A press with no client
    /// holding the pointer, and off a scrollbar, stops the lists flung.
    fn press_input(&mut self, at: Point<f64, Logical>, button: u32) -> pointer::PressInput {
        let client_grabbed = self.pointer().is_grabbed();
        let on_bar = self.on_bar(at);
        let flung = !client_grabbed && !(button == BTN_LEFT && on_bar) && self.stop_flings();
        let regions = self.regions_at(at);
        pointer::PressInput {
            at,
            button,
            client_grabbed,
            on_bar,
            flung,
            overlay_at: self.overlay_at(at),
            zone: self.zone_at(at),
            unzoom: self.unzoom_button_at(at),
            divider: self.divider_at(at),
            region: self.region_hit(at, &regions),
            pane_bar: self.pane_bar_at(at),
            placeholder: self.placeholder_drawn_at(at),
            over_chat: self.chat_at(at),
        }
    }

    /// Which part of the window `pos` is in, as pointer routing cares.
    fn zone_at(&self, pos: Point<f64, Logical>) -> pointer::Zone {
        if self.on_footer(pos) {
            pointer::Zone::Footer
        } else if pos.x < self.sidebar_width as f64 {
            pointer::Zone::Sidebar
        } else if pos.y < self.settings.tab_strip_height() as f64 {
            pointer::Zone::TabStrip
        } else {
            pointer::Zone::Apps
        }
    }

    /// Do what pointer routing asked for `button` at `at`, in order.
    fn run_pointer_effects(
        &mut self,
        effects: Vec<pointer::Effect>,
        at: Point<f64, Logical>,
        button: u32,
        state: ButtonState,
        time: u32,
    ) {
        use pointer::Effect as E;
        let (x, y) = (at.x as i32, at.y as i32);
        for effect in effects {
            match effect {
                E::HideTips => {
                    self.ui.hover.tooltip.hide();
                    self.chrome.drop_tooltip();
                }
                E::StopStripWait => self.ui.hover.strip_due = None,
                E::HoldThumb => {
                    self.press_thumb(at);
                }
                E::ClosePassed(hit) => self.close_passed(hit),
                E::OverlayPress(overlay) => self.overlay_press(overlay, at, button),
                E::DropCriteriaKeys => self.drop_criteria_keys(),
                E::GoBack => self.go_back(),
                E::GoForward => self.go_forward(),
                E::ToggleZoom(id) => self.zoom_pane(id),
                E::FooterPress => self.footer_press(at),
                E::RenameWorkspace(w) => self.start_rename(RenameTarget::Workspace(w)),
                E::RenameTab(t) => self.start_rename(RenameTarget::Tab(self.active_workspace, t)),
                E::SidebarMenu => {
                    if let Some(spec) = self.sidebar_menu(at) {
                        self.open_menu(spec);
                    }
                }
                E::SidebarPress => self.sidebar_press(x, y, button),
                E::SidebarCovered => {
                    if self.ui.overlays.sidebar_covered() {
                        self.ui.hover.drop_agent_strip();
                    }
                }
                E::TabStripMenu => {
                    if let Some(spec) = self.tab_strip_menu(at) {
                        self.open_menu(spec);
                    }
                }
                E::TabStripPress => self.tab_strip_press(x - self.sidebar_width, y, button),
                E::PaneBarClick(id, hit) => self.pane_bar_click(id, hit),
                E::PaneBarMenu => {
                    if let Some(spec) = self.pane_bar_menu(at) {
                        self.open_menu(spec);
                    }
                }
                E::Placeholder(pane, hit) => self.menu_action(match hit {
                    chrome::PlaceholderButton::Retry => MenuAction::RetryExpected(pane),
                    chrome::PlaceholderButton::Close => MenuAction::CloseExpected(pane),
                }),
                E::ChatPress => {
                    self.chat_press(at, button, |state| state.press_field(at));
                }
                E::FocusUnder => {
                    let clicked = self.space.element_under(at).map(|(w, _)| w.clone());
                    if clicked.is_some() {
                        self.focus(clicked);
                    }
                }
                E::NotePress => self.ui.mouse.last_press = Some((Instant::now(), at, button)),
                E::ToClient => {
                    let pointer = self.pointer();
                    let event = ButtonEvent {
                        button,
                        state,
                        serial: SERIAL_COUNTER.next_serial(),
                        time,
                    };
                    pointer.button(self, &event);
                    pointer.frame(self);
                }
                E::End(grab) => self.end_grab(grab),
                E::RefreshFocus => self.refresh_pointer_focus(),
            }
        }
    }

    /// The grab is let go (see `ui::pointer::release`).
    fn end_grab(&mut self, grab: Grab) {
        match grab {
            Grab::ReloadHold(id, _) => self.reload_released(id),
            Grab::Divider(_) => {
                // The final size, without Resizing, so every client applies it.
                self.arrange();
                self.refresh_pointer_focus();
            }
            Grab::Reorder(reorder) => {
                // A pane let go without moving was a click on its bar.
                match (reorder.moving, reorder.what) {
                    (false, _) => {}
                    (true, Reorderable::Pane(id)) => self.drop_pane(id, reorder.drop),
                    (true, what) => self.reorder_herdr(what),
                }
                self.refresh_pointer_focus();
            }
            Grab::Text(Owner::Scrollback) => self.ui.overlays.scrollback_release(),
            Grab::Text(Owner::PageText(_)) => self.release_page_text(),
            Grab::Text(Owner::Chat(pane_id, _)) => self.chat_text_release(&pane_id),
            Grab::Thumb(_)
            | Grab::Field(_)
            | Grab::DiffRows(_)
            | Grab::DiffEditor(_)
            | Grab::ChatBar(_) => {}
        }
    }

    /// The wheel or the touchpad moved: pointer routing says where it goes
    /// (see `ui::pointer::wheel`), tried in order. `frame` is what a client
    /// gets.
    pub(crate) fn wheel_event(
        &mut self,
        motion: Option<crate::ui::scroll::Motion>,
        frame: AxisFrame,
    ) {
        let pos = self.ui.mouse.pos;
        let input = pointer::WheelInput {
            overlay_at: self.overlay_at(pos),
            grabbing: self.grabbing_overlay(),
            zone: self.zone_at(pos),
        };
        for to in pointer::wheel(&input) {
            match to {
                pointer::WheelTo::Field => {
                    if motion.is_some_and(|motion| self.field_wheel(motion)) {
                        return;
                    }
                }
                pointer::WheelTo::Overlay(overlay) => return self.overlay_scroll(overlay, motion),
                pointer::WheelTo::Chat => {
                    if self.chat_scroll(pos, motion) {
                        return;
                    }
                }
                pointer::WheelTo::Sidebar => {
                    if let Some(motion) = motion {
                        self.sidebar_scroll(motion);
                    }
                    return;
                }
                pointer::WheelTo::Client => {
                    let pointer = self.pointer();
                    pointer.axis(self, frame);
                    pointer.frame(self);
                    return;
                }
            }
        }
    }

    /// `button` went down at `pos` on open `overlay`, the one on top
    /// there, which takes it. Only the left button does anything there,
    /// but on the popups every button reaches (the menu: a press anywhere
    /// goes to it; the repositories panel, where the right one opens a
    /// menu). A left press off the panel of one that grabs does what its
    /// `Outside` says.
    fn overlay_press(&mut self, overlay: overlay::Overlay, pos: Point<f64, Logical>, button: u32) {
        let (glue, facts) = (overlay.glue(), overlay.facts());
        if button != BTN_LEFT && !facts.all_buttons {
            return;
        }
        if button == BTN_LEFT
            && facts.grabs
            && glue
                .panel(self)
                .is_some_and(|panel| !panel.to_f64().contains(pos))
        {
            if facts.outside == overlay::Outside::Close {
                glue.close(self);
            }
            return;
        }
        glue.press(self, pos, button);
        // A click on a field focuses it, and puts the caret there.
        if button == BTN_LEFT && facts.field && glue.own_field().is_none() {
            self.press_field(pos);
        }
    }

    /// Whether a control of open `overlay` is at `pos`: the pointer is a
    /// hand over it.
    fn overlay_control_at(&self, overlay: overlay::Overlay, pos: Point<f64, Logical>) -> bool {
        overlay.glue().control_at(self, pos)
    }

    /// The client surface the pointer at `pos` is over, if one has it:
    /// none while an overlay takes the pointer there (see
    /// `Gerdr::overlay_at`), nor over gerdr's own chrome. Off an open
    /// context menu the client keeps it, though a press there closes the
    /// menu.
    fn pointer_client(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        match self.overlay_at(pos) {
            Some(o) if o.facts().class != overlay::Class::Menu => None,
            _ => self.pointer_target(pos),
        }
    }

    /// The layout of the region under `pos` (the sidebar's or the tab
    /// strip's, whichever it is in), worked out once so a motion event's
    /// hover, tooltip and cursor shape share it.
    pub fn regions_at(&self, pos: Point<f64, Logical>) -> Regions {
        let mut regions = Regions::default();
        if self.on_footer(pos) {
            return regions;
        }
        if pos.x < self.sidebar_width as f64 {
            regions.sidebar = self.sidebar_drawn().cloned();
        } else if pos.y < self.settings.tab_strip_height() as f64 {
            regions.strip = Some(self.tab_strip_view());
        }
        regions
    }

    /// What of gerdr's chrome is at `pos`, as the press dispatch and the
    /// pointer's shape care: a workspace row, a tab, something else to
    /// click, or nothing. The regions' own layouts say where things are:
    /// `regions` holds the one under `pos` when it was worked out already.
    pub fn region_hit(&self, pos: Point<f64, Logical>, regions: &Regions) -> RegionHit {
        // Over an overlay, only its own controls count.
        if let Some(overlay) = self.overlay_at(pos) {
            return if self.overlay_control_at(overlay, pos) {
                RegionHit::Control
            } else {
                RegionHit::Nothing
            };
        }
        // The footer: its chips and its count.
        if self.on_footer(pos) {
            return if self.footer_hit(pos).is_some() {
                RegionHit::Control
            } else {
                RegionHit::Nothing
            };
        }
        // The sidebar: the header and its "+", the rows and the cards.
        if pos.x < self.sidebar_width as f64 {
            let hit = match &regions.sidebar {
                Some(layout) => layout.hit(pos),
                None => self.sidebar_drawn().and_then(|layout| layout.hit(pos)),
            };
            return match hit {
                Some(chrome::SidebarHit::Row(w) | chrome::SidebarHit::Name(w)) => {
                    RegionHit::Workspace(w)
                }
                Some(_) => RegionHit::Control,
                None => RegionHit::Nothing,
            };
        }
        // The tab strip: the tabs, the "+", the chips and the theme switch.
        if pos.y < self.settings.tab_strip_height() as f64 {
            let hit = self.tab_strip_drawn().and_then(|strip| strip.hit(pos));
            return match hit {
                Some(chrome::TabHit::Tab(t)) => RegionHit::Tab(t),
                Some(_) => RegionHit::Control,
                None => RegionHit::Nothing,
            };
        }
        // Over the apps: the pane bars' buttons, a placeholder's, the one
        // unzooming a zoomed pane, a chat's.
        if matches!(self.pane_bar_at(pos), Some((_, BarHit::Button(_))))
            || self.placeholder_drawn_at(pos).is_some()
            || self.unzoom_button_at(pos).is_some()
            || self.chat_control_at(pos)
        {
            return RegionHit::Control;
        }
        RegionHit::Nothing
    }

    /// See `Mouse::is_double` (here for `repo_batches`).
    pub fn is_double(&self, pos: Point<f64, Logical>) -> bool {
        self.ui.mouse.is_double(pos)
    }

    /// Start holding the active workspace's row, the active tab or a pane,
    /// where the pointer is.
    pub(crate) fn hold(&mut self, what: Reorderable) {
        let from = self.pointer_at();
        self.ui.mouse.grab = Some(Grab::Reorder(Reorder {
            what,
            from,
            moving: false,
            drop: None,
        }));
    }

    /// The pointer moved to `pos` (output coordinates) at `time`: drags
    /// follow it, what is under it lights up, and its cursor shape and the
    /// client it is over are found. Also run in place when what is under
    /// it changed without it moving.
    pub fn pointer_moved(&mut self, pos: Point<f64, Logical>, time: u32) {
        self.ui.mouse.pos = pos;
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.pointer();
        match &mut self.ui.mouse.grab {
            Some(Grab::Divider(drag)) => {
                let drag = drag.clone();
                self.drag_to(&drag, pos);
            }
            Some(Grab::Reorder(reorder)) => {
                let moved = pos - reorder.from;
                reorder.moving |= moved.x.hypot(moved.y) > REORDER_START;
                if reorder.moving {
                    let what = reorder.what;
                    self.reorder_to(what, pos);
                }
            }
            Some(Grab::Field(_)) => self.drag_field(pos),
            Some(Grab::DiffRows(_) | Grab::DiffEditor(_)) => self.repos_drag_rows(pos),
            Some(Grab::Thumb(_)) => self.drag_thumb(pos),
            Some(Grab::Text(Owner::Scrollback)) => self.scrollback_drag(pos),
            Some(Grab::Text(Owner::PageText(_))) => self.drag_page_text(pos),
            Some(Grab::Text(Owner::Chat(..))) => self.chat_text_drag(pos),
            Some(Grab::ChatBar(_)) => self.chat_drag(pos),
            Some(Grab::ReloadHold(..)) | None => {}
        }
        let (at, regions) = self.hover_at(pos);
        let covered = at.is_some();
        let under = self.pointer_client(pos);
        // Over gerdr's chrome or a divider: gerdr's cursor shape, not a client's.
        if under.is_none() {
            let over_field = at.is_some()
                && at == self.key_overlay()
                && self
                    .field_spot()
                    .is_some_and(|field| field.area.to_f64().contains(pos))
                || at.is_some_and(|o| o.glue().text_cursor(self, pos))
                || at.is_none() && self.chat_field_at(pos);
            let region = self.region_hit(pos, &regions);
            let input = pointer::CursorInput {
                over_field,
                divider: self.divider_at(pos),
                draggable: matches!(region, RegionHit::Workspace(_) | RegionHit::Tab(_))
                    || !covered && matches!(self.pane_bar_at(pos), Some((_, BarHit::Label)))
                    || self.on_thumb(pos),
                region,
            };
            let icon = pointer::cursor(&self.ui, &input);
            if pointer.current_focus().is_some() || icon != self.ui.mouse.chrome_cursor {
                self.backend.window().set_cursor_visible(true);
                self.backend.window().set_cursor(icon);
                self.ui.mouse.chrome_cursor = icon;
            }
        }
        pointer.motion(
            self,
            under.map(|(surface, at)| (surface, at.into())),
            &MotionEvent {
                location: pos.into(),
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    /// What is under a pointer at `pos` lights up, and offers its tooltip:
    /// the overlay on top there, else the region. What it is over, for the
    /// cursor.
    fn hover_at(&mut self, pos: Point<f64, Logical>) -> (Option<crate::overlay::Overlay>, Regions) {
        // The overlay on top at the pointer takes the hover from
        // everything under it; its icons have tooltips of their own.
        let at = self.overlay_at(pos);
        let overlay_tip = at.and_then(|overlay| self.overlay_hover(overlay, pos));
        // Nothing of the others stays lit (the toasts under the pointer
        // wait there, the others go on).
        self.unhover_others(at);
        // The region under the pointer lights up, with nothing open
        // over it, and may offer a tooltip. Its layout is worked
        // out once for the event.
        let covered = at.is_some();
        self.ui.hover.header = false;
        let regions = self.regions_at(pos);
        // The strip of agents closes off the sidebar (see
        // `track_agent_strip`).
        if covered || regions.sidebar.is_none() {
            self.ui.hover.strip = None;
            self.ui.hover.strip_due = None;
        }
        let on_footer = !covered && self.on_footer(pos);
        if !on_footer {
            self.footer_motion(None);
        }
        let tip = if covered {
            overlay_tip
        } else if on_footer {
            self.footer_motion(Some(pos))
        } else if let Some(layout) = &regions.sidebar {
            self.sidebar_motion(layout, pos)
        } else if let Some(view) = &regions.strip {
            self.tab_strip_motion(view, pos)
        } else {
            self.pane_bar_motion(pos).or_else(|| self.chat_tip(pos))
        };
        // So do the buttons of a terminal pane's bar.
        let free = !covered && !(self.ui.mouse.grab.as_ref()).is_some_and(Grab::holds_layout);
        self.pane_bar_hover(free.then_some(pos));
        let offered = free || covered;
        self.offer_tooltip(tip.filter(|_| offered), Instant::now());
        (at, regions)
    }

    /// A frame drew something somewhere else (see `Chrome::drawn`): what
    /// the still pointer is over is found again, with its tooltip, as a
    /// move there would.
    pub fn rehover(&mut self) {
        self.hover_at(self.ui.mouse.pos);
    }

    /// Re-run pointer focus after the windows under the cursor changed.
    pub fn refresh_pointer_focus(&mut self) {
        let pointer = self.pointer();
        let location = self.pointer_at();
        let under = self.pointer_client(location);
        let time = self.start_time.elapsed().as_millis() as u32;
        pointer.motion(
            self,
            under.map(|(surface, at)| (surface, at.into())),
            &MotionEvent {
                location: location.into(),
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
    }

    /// A key for the popup with the keys, through its own key handling.
    /// Up or Down in a field wrapped to its width goes a row first.
    fn popup_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<overlay::Later> {
        let glue = self.key_overlay()?.glue();
        if glue.field_wraps(self) && self.wrapped_step(mods, sym) {
            return None;
        }
        glue.key(self, mods, sym, typed)
    }

    /// A key `code` pressed for the popup with the keys, repeated while
    /// held as far as the popup lets it (see `Popup::repeats`).
    fn held_key(
        &mut self,
        code: Keycode,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<overlay::Later> {
        text_field::took_key();
        let out = self.popup_key(mods, sym, typed);
        let took = text_field::took_key();
        self.repeat_key(code, *mods, sym, typed, took);
        out
    }

    /// The clipboard's text read for a paste into `into`, if that popup
    /// still has the keyboard, in the same opening: typed into its focused
    /// field as the key `text_field::PASTE`, through its own key handling.
    pub fn paste_text(&mut self, into: overlay::Keyed, text: &str) {
        if self.keyed() != Some(into) {
            return;
        }
        self.ui.mouse.field_scroll_due = true;
        let mods = ModifiersState::default();
        let out = text_field::pasting(text, |key| self.popup_key(&mods, key, key));
        if let Some(later) = out {
            later(self);
        }
    }

    /// A click at `pos` on a key hint of popup `into` showing `keys`: that
    /// key pressed, through the popup's own key handling. What the pointer
    /// is over is found again, as the popup may have changed under it.
    pub fn press_hint(&mut self, into: overlay::Overlay, keys: &str, pos: Point<f64, Logical>) {
        let Some((mods, sym)) = crate::keys::hint_key(keys) else {
            return;
        };
        let glue = into.glue();
        if let Some(later) = glue.key(self, &mods, sym, sym) {
            later(self);
        }
        self.copy_from_field();
        if let Some(overlay) = self.overlay_at(pos) {
            let _ = self.overlay_hover(overlay, pos);
        }
    }

    /// Where the text field with the keyboard is, in the popup that has
    /// it, and what it shows.
    fn field_spot(&self) -> Option<FieldSpot> {
        self.key_overlay()?.glue().field_spot(self)
    }

    /// The text field with the keyboard as the pointer at `pos` finds it,
    /// and the byte of its text that starts at (see `Popup::field_line_at`).
    fn field_line_at(&self, pos: Point<f64, Logical>, held: bool) -> Option<(FieldSpot, usize)> {
        self.key_overlay()?.glue().field_line_at(self, pos, held)
    }

    /// Whether the text field with the keyboard wraps its lines to its
    /// width (`chrome::wrap_field_height`).
    fn field_wraps(&self) -> bool {
        self.key_overlay()
            .is_some_and(|o| o.glue().field_wraps(self))
    }

    /// The text field of its own shape with the keyboard, if it is one
    /// (see `Popup::own_field`).
    fn own_field(&self) -> Option<&'static dyn overlay::OwnField> {
        self.key_overlay()?.glue().own_field()
    }

    /// The wheel over a field wrapped to its width that holds more rows
    /// than it shows: its view moves by rows, its caret along onto the
    /// nearest row in view. Whether the pointer was over one.
    fn field_wheel(&mut self, motion: crate::ui::scroll::Motion) -> bool {
        if let Some(own) = self.own_field() {
            return own.wheel(self, motion);
        }
        let pos = self.ui.mouse.pos;
        let Some(spot) = self.field_spot().filter(|_| self.field_wraps()) else {
            return false;
        };
        if !spot.area.to_f64().contains(pos) {
            return false;
        }
        let by = self.motion_rows(motion, chrome::field_line() as f64);
        let Some((first, caret)) = chrome::wrap_field_wheel(&spot, by) else {
            return false;
        };
        if let Some(field) = self.field_mut() {
            let extend = !field.line().selection().is_empty();
            field.move_to(caret, extend);
            field.set_scroll(first);
        }
        self.ui.mouse.field_scroll_due = true;
        true
    }

    /// Up or Down in a field wrapped to its width: the caret goes a row up
    /// or down as it wraps, not a line. Whether it went; on its first row
    /// up or last down, the field and its overlay have the key as before.
    fn wrapped_step(&mut self, mods: &ModifiersState, sym: Keysym) -> bool {
        let up = match sym {
            Keysym::Up | Keysym::KP_Up => true,
            Keysym::Down | Keysym::KP_Down => false,
            _ => return false,
        };
        if mods.ctrl || mods.alt || mods.logo || !self.field_wraps() {
            return false;
        }
        let Some(at) = (self.field_spot()).and_then(|spot| chrome::wrap_field_step(&spot, up))
        else {
            return false;
        };
        let Some(field) = self.field_mut() else {
            return false;
        };
        field.move_to(at, mods.shift);
        self.ui.mouse.field_scroll_due = true;
        true
    }

    /// The text field with the keyboard, in the popup that has it.
    fn field_mut(&mut self) -> Option<&mut TextField> {
        self.key_overlay()?.glue().field_mut(self)
    }

    /// A left press at `pos` over an overlay, once the overlay took it (a
    /// click on a field focuses it): in the text field with the keyboard,
    /// it puts the caret there (Shift: the selection reaches there), and
    /// holding it drags a selection; a second press in a row selects a
    /// word, a third all of it.
    fn press_field(&mut self, pos: Point<f64, Logical>) {
        let Some((field, base)) = self
            .field_line_at(pos, false)
            .filter(|(field, _)| field.area.to_f64().contains(pos))
        else {
            return;
        };
        let at = base + self.chrome.caret_at(&field, pos.x, self.scale());
        let count = self.ui.mouse.press_count;
        let extend = self.keyboard().modifier_state().shift;
        if let Some(field) = self.field_mut() {
            field.click(at, extend, count);
        }
        self.hold_field(count);
    }

    /// A press held in a text field, the `count`th in a row: the first
    /// drags a selection; a word or all selected, it doesn't.
    pub(crate) fn hold_field(&mut self, count: u32) {
        match count {
            1 => self.ui.mouse.grab = Some(Grab::Field(None)),
            _ => self.ui.mouse.end(Grab::is_field),
        }
    }

    /// The pointer moved to `pos` holding a press in a text field: the
    /// selection reaches the character there, of the text in view (held
    /// past it, `field_edge_tick` scrolls).
    fn drag_field(&mut self, pos: Point<f64, Logical>) {
        self.ui.mouse.field_scroll_due = true;
        if let Some(own) = self.own_field() {
            return own.drag(self, pos);
        }
        let Some((field, base)) = self.field_line_at(pos, true) else {
            self.ui.mouse.end(Grab::is_field);
            return;
        };
        let scale = self.scale();
        let (from, to) = (field.text.0 as f64 / scale, field.text.1 as f64 / scale);
        let x = pos.x.clamp(from, to.max(from));
        let at = base + self.chrome.caret_at(&field, x, scale);
        if let Some(field) = self.field_mut() {
            field.drag_to(at);
        }
    }

    /// How far the pointer at `pos` is past the text of the field a press
    /// is held in, in logical pixels: left or above it negative, none
    /// within. A field of lines that doesn't scroll is past only to the
    /// left or right, on the line there.
    fn field_edge(&self, pos: Point<f64, Logical>) -> f64 {
        if let Some(own) = self.own_field() {
            return own.edge(self, pos);
        }
        // A field wrapped to its width scrolls by rows, held over or under it.
        if self.field_wraps() {
            return (self.field_spot()).map_or(0.0, |spot| chrome::wrap_field_edge(&spot, pos));
        }
        let Some((field, _)) = self.field_line_at(pos, true) else {
            return 0.0;
        };
        let scale = self.scale();
        let (from, to) = (field.text.0 as f64 / scale, field.text.1 as f64 / scale);
        match pos.x {
            x if x < from => x - from,
            x if x > to => x - to,
            _ => 0.0,
        }
    }

    /// While a press is held in a text field past its text, scroll on to
    /// `now`, the pointer moving or not, as fast as the pointer is far past
    /// (see `scrollback::edge_speed`): the selection goes on a character a
    /// step along the line there, or a row a step in a field of rows.
    /// Whether it scrolls.
    pub(crate) fn field_edge_tick(&mut self, now: Instant) -> bool {
        let edge = self.field_edge(self.ui.mouse.pos);
        let Some(held) = self.ui.mouse.grab.as_mut().and_then(Grab::edge) else {
            return false;
        };
        let by = crate::ui::scrolling::edge_steps(held, now, edge);
        if by != 0 {
            self.ui.mouse.field_scroll_due = true;
            if let Some(own) = self.own_field() {
                own.past(self, by);
            } else if self.field_wraps() {
                let x = self.ui.mouse.pos.x;
                let at = (self.field_spot()).and_then(|spot| chrome::wrap_field_past(&spot, by, x));
                if let (Some(at), Some(field)) = (at, self.field_mut()) {
                    field.drag_to(at);
                }
            } else if let Some((field, base)) = self.field_line_at(self.ui.mouse.pos, true) {
                let line = &field.line;
                let at = base + text_field::chars_from(line, line.caret.min(line.len()), by);
                if let Some(field) = self.field_mut() {
                    field.drag_to(at);
                }
            }
        }
        edge != 0.0
    }

    /// Keep where the view of the field with the keyboard starts as it is
    /// drawn, for the next frame (see `Line::scroll`): after a key, a paste
    /// or a press may have moved its caret (`field_scroll_due`), not every
    /// frame, as the views it takes are not cheap.
    pub(crate) fn keep_field_scroll(&mut self) {
        if !std::mem::take(&mut self.ui.mouse.field_scroll_due) {
            return;
        }
        if let Some(own) = self.own_field() {
            return own.keep_scroll(self);
        }
        let scale = self.scale();
        let wraps = self.field_wraps();
        let at = (self.field_spot()).map(|spot| match wraps {
            true => chrome::wrap_field_first(&spot),
            false => self.chrome.field_first(&spot, scale),
        });
        if let (Some(at), Some(field)) = (at, self.field_mut()) {
            field.set_scroll(at);
        }
    }

    /// Give the clipboard what a text field copied, if one did.
    fn copy_from_field(&mut self) {
        if let Some(text) = text_field::take_copied() {
            self.copy_text(text);
        }
    }

    /// Repeat a key held over a popup, as long as it is held, the way the
    /// apps' keyboards do: the host sends gerdr only the press and the
    /// release. `took` is whether a text field took it. Whether it repeats,
    /// and goes on repeating, is the popup's (see `Popup::repeats`): in the
    /// switcher any key but Esc and Enter; elsewhere the arrows and what a
    /// text field takes, until it takes it no more.
    pub fn repeat_key(
        &mut self,
        code: Keycode,
        mods: ModifiersState,
        sym: Keysym,
        typed: Keysym,
        took: bool,
    ) {
        self.stop_key_repeat();
        let Some(keyed) = self.keyed() else {
            return;
        };
        let glue = keyed.overlay.glue();
        if !glue.repeats(sym, took) || text_field::is_paste(&mods, sym) {
            return;
        }
        let interval = Duration::from_millis(1000 / u64::from(REPEAT_RATE));
        let timer = Timer::from_duration(Duration::from_millis(REPEAT_DELAY.into()));
        let repeat = self.loop_handle.insert_source(timer, move |_, _, state| {
            state.ui.mouse.field_scroll_due = true;
            if state.keyed() != Some(keyed) {
                state.key_repeat = None;
                return TimeoutAction::Drop;
            }
            text_field::took_key();
            let out = state.popup_key(&mods, sym, typed);
            let took = text_field::took_key();
            if let Some(later) = out {
                later(state);
            }
            state.copy_from_field();
            if !glue.repeats(sym, took) {
                state.key_repeat = None;
                return TimeoutAction::Drop;
            }
            TimeoutAction::ToDuration(interval)
        });
        self.key_repeat = repeat.ok().map(|token| (code, token));
    }

    /// Stop repeating the key held over an overlay.
    pub fn stop_key_repeat(&mut self) {
        if let Some((_, token)) = self.key_repeat.take() {
            self.loop_handle.remove(token);
        }
    }

    /// Release every key still down, as the host window loses focus: winit
    /// drops the releases that follow, so a key held while leaving (Super
    /// of a host shortcut) would stay down for gerdr and its apps. A held
    /// Super makes Backspace Super+Backspace, which clears Claude's input,
    /// and keeps the prefix from matching.
    pub fn release_held_keys(&mut self) {
        let keyboard = self.keyboard();
        let time = self.start_time.elapsed().as_millis() as u32;
        for code in keyboard.pressed_keys() {
            keyboard.input::<(), _>(
                self,
                code,
                KeyState::Released,
                SERIAL_COUNTER.next_serial(),
                time,
                |state, _, _| {
                    // A key gerdr kept from the apps has no press to undo there.
                    if let Some(i) = state
                        .ui
                        .keys
                        .suppressed_keys
                        .iter()
                        .position(|k| *k == code)
                    {
                        state.ui.keys.suppressed_keys.remove(i);
                        return FilterResult::Intercept(());
                    }
                    FilterResult::Forward
                },
            );
        }
        self.ui.keys.suppressed_keys.clear();
    }
}
