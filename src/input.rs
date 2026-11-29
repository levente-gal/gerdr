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

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
        KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    },
    input::{
        keyboard::{FilterResult, Keycode, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, CursorIcon, MotionEvent},
    },
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Point, SERIAL_COUNTER},
};

use crate::{
    Action, Drag, Gerdr, REORDER_START, REPEAT_DELAY, REPEAT_RATE, Reorder, Reorderable,
    chrome::{self, BarHit, FieldSpot, HelpHit},
    overlay,
    panes::layout::Dir,
    ui::menu::MenuAction,
    ui::rename::RenameTarget,
    ui::text_field::{self, TextField},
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionHit {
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

thread_local! {
    /// Whether Ctrl, held down as the prefix was armed, may be held from
    /// it still: it is, until Ctrl goes down again (see `after_prefix`).
    static CTRL_FROM_PREFIX: Cell<bool> = const { Cell::new(false) };
}

/// The prefix was armed with `mods` held: Ctrl among them may stay held
/// for the key after it.
fn arm_prefix(mods: &ModifiersState) {
    CTRL_FROM_PREFIX.set(mods.ctrl);
}

/// The action the key `sym` pressed after the prefix with `mods` held
/// picks in `keymap`, and the modifiers it is taken with. Ctrl that may
/// be held from the prefix (`carried`) picks the key alone where that
/// has an action, and Ctrl with the key only where it alone has none;
/// Ctrl pressed again after the prefix picks Ctrl with the key first.
fn after_prefix(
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

/// How a notice names the key pressed with `mods` held, like "Shift+Q"
/// (the help panel's way).
fn key_name(mods: &ModifiersState, sym: Keysym) -> String {
    crate::keys::chord_label(mods, sym)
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

impl Gerdr {
    /// The seat's keyboard: added at startup, never taken away.
    pub(crate) fn keyboard(&self) -> smithay::input::keyboard::KeyboardHandle<Gerdr> {
        (self.seat.get_keyboard()).expect("the seat gets its keyboard at startup")
    }

    /// The seat's pointer: added at startup, never taken away.
    pub(crate) fn pointer(&self) -> smithay::input::pointer::PointerHandle<Gerdr> {
        (self.seat.get_pointer()).expect("the seat gets its pointer at startup")
    }

    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        self.notices.last_input = Some(Instant::now());
        // A key or a click may change the shown workspace's files.
        if matches!(
            event,
            InputEvent::Keyboard { .. } | InputEvent::PointerButton { .. }
        ) && let Some(dir) = self.workspace().map(|ws| ws.dir.clone())
        {
            self.git.busy(&dir, Instant::now());
        }
        match event {
            InputEvent::Keyboard { event, .. } => {
                // A key may move a field's caret: its view follows.
                self.mouse.field_scroll_due = true;
                let serial = SERIAL_COUNTER.next_serial();
                let time = Event::time_msec(&event);
                let code = event.key_code();
                let key_state = event.state();
                let action = self.keyboard().input(
                    self,
                    code,
                    key_state,
                    serial,
                    time,
                    |state, mods, handle| {
                        if key_state == KeyState::Released {
                            if state
                                .key_state
                                .key_repeat
                                .is_some_and(|(held, _)| held == code)
                            {
                                state.stop_key_repeat();
                            }
                            if let Some(i) = state
                                .key_state
                                .suppressed_keys
                                .iter()
                                .position(|k| *k == code)
                            {
                                state.key_state.suppressed_keys.remove(i);
                                return FilterResult::Intercept(None);
                            }
                            return FilterResult::Forward;
                        }
                        let sym = handle
                            .raw_latin_sym_or_raw_current_sym()
                            .unwrap_or(handle.modified_sym());
                        // Modifiers pass through so Shift can be held for the key after the prefix.
                        // Ctrl pressed again after the prefix is meant for the key after it.
                        if sym.is_modifier_key() {
                            if matches!(sym, Keysym::Control_L | Keysym::Control_R) {
                                CTRL_FROM_PREFIX.set(false);
                            }
                            return FilterResult::Forward;
                        }
                        let top = state.key_overlay();
                        let keys = top.map(|o| o.facts().keys);
                        // A key moves what an overlay shows from under
                        // its tooltip.
                        if state.grabbing_overlay().is_some() {
                            state.hover.tooltip.hide();
                            state.hover.drop_agent_strip();
                        }
                        // The popup with every key (a dialog, a name being
                        // typed) takes the prefix too, and a paste if it
                        // has a field.
                        if let Some(o) = top.filter(|_| keys == Some(overlay::Keys::All)) {
                            state.key_state.suppressed_keys.push(code);
                            state.key_state.prefix_armed = false;
                            if text_field::is_paste(mods, sym) && o.glue().takes_paste(state) {
                                state.paste_clipboard();
                                return FilterResult::Intercept(None);
                            }
                            let typed = handle.modified_sym();
                            return FilterResult::Intercept(state.held_key(code, mods, sym, typed));
                        }
                        // The menu takes every key (see `menu_key`): what
                        // isn't one of its own closes it and goes nowhere
                        // else, neither to a panel under it nor to an app.
                        // Only the prefix, or the key after it, closes it and
                        // goes on, to be armed or to pick an action.
                        if let Some(o) = top.filter(|_| keys == Some(overlay::Keys::Menu)) {
                            if state.key_state.prefix_armed
                                || state.key_state.keymap.is_prefix(mods, sym)
                            {
                                o.glue().close(state);
                            } else {
                                state.key_state.suppressed_keys.push(code);
                                let typed = handle.modified_sym();
                                return FilterResult::Intercept(state.popup_key(mods, sym, typed));
                            }
                        }
                        // A paste into a popup's text field: the
                        // clipboard's text comes back as a key for it.
                        if !state.key_state.prefix_armed
                            && text_field::is_paste(mods, sym)
                            && !state.doc_cycles(mods, sym)
                            && let Some(o) = state.key_overlay()
                            && o.glue().takes_paste(state)
                        {
                            state.key_state.suppressed_keys.push(code);
                            state.paste_clipboard();
                            return FilterResult::Intercept(None);
                        }
                        // The welcome screen, the panels and the tabs take
                        // every key, repeating what their fields take while
                        // held. The prefix works there too, for what the
                        // popup lets it (see `Facts::works_over`), and the
                        // key that opened a panel closes it.
                        if let Some(top) = state.key_overlay()
                            && top.facts().keys == overlay::Keys::WithPrefix
                        {
                            state.key_state.suppressed_keys.push(code);
                            if state.key_state.prefix_armed {
                                state.key_state.prefix_armed = false;
                                let out = state.prefix_key(Some(top), mods, sym);
                                return FilterResult::Intercept(out);
                            }
                            if state.key_state.keymap.is_prefix(mods, sym) {
                                state.key_state.prefix_armed = true;
                                arm_prefix(mods);
                                return FilterResult::Intercept(None);
                            }
                            let typed = handle.modified_sym();
                            return FilterResult::Intercept(state.held_key(code, mods, sym, typed));
                        }
                        if state.key_state.prefix_armed {
                            state.key_state.prefix_armed = false;
                            // The prefix twice sends it to the app.
                            if state.key_state.keymap.is_prefix(mods, sym) {
                                return FilterResult::Forward;
                            }
                            state.key_state.suppressed_keys.push(code);
                            return FilterResult::Intercept(state.prefix_key(None, mods, sym));
                        }
                        if state.key_state.keymap.is_prefix(mods, sym) {
                            state.key_state.prefix_armed = true;
                            arm_prefix(mods);
                            state.key_state.suppressed_keys.push(code);
                            return FilterResult::Intercept(None);
                        }
                        // What takes the keys after the prefix (a pane shown
                        // as a chat) has them, not its window, repeating what
                        // its field takes.
                        if state
                            .key_overlay()
                            .is_some_and(|o| o.facts().keys == overlay::Keys::AfterPrefix)
                        {
                            state.key_state.suppressed_keys.push(code);
                            state.hover.tooltip.hide();
                            let typed = handle.modified_sym();
                            return FilterResult::Intercept(state.held_key(code, mods, sym, typed));
                        }
                        // Esc takes down the tooltip and the pinned help,
                        // and still goes on to the app: it may be what
                        // leaves a mode there.
                        if sym == Keysym::Escape {
                            state.hover.tooltip.hide();
                            state.hover.drop_agent_strip();
                            state.hover.help_pinned = false;
                        }
                        // What it interrupts stopped on purpose.
                        if mods.ctrl && matches!(sym, Keysym::c | Keysym::C | Keysym::backslash) {
                            state.note_interrupt();
                        }
                        FilterResult::Forward
                    },
                );
                if let Some(Some(later)) = action {
                    later(self);
                }
                self.copy_from_field();
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let output_geo = (self.space.output_geometry(&self.output))
                    .expect("the output is mapped at startup");
                let pos = event.position_transformed(output_geo.size) + output_geo.loc.to_f64();
                self.pointer_moved(pos, event.time_msec());
            }
            InputEvent::PointerButton { event, .. } => {
                let pointer = self.pointer();
                let serial = SERIAL_COUNTER.next_serial();
                let state = event.state();
                let location = pointer.current_location();

                if state == ButtonState::Released {
                    self.mouse.field_drag = false;
                    self.mouse.repos_rows_drag = false;
                    self.mouse.repos_editor_drag = false;
                    self.overlays.scrollback_release();
                    self.release_page_text();
                    self.chat_text_release();
                    if self.release_reload()
                        || self.mouse.thumb_drag.take().is_some()
                        || self.chats.bar_drag.take().is_some()
                    {
                        return;
                    }
                }
                if state == ButtonState::Released && self.mouse.drag.take().is_some() {
                    // The final size, without Resizing, so every client applies it.
                    self.arrange();
                    // Hand the pointer back to the client under it.
                    self.refresh_pointer_focus();
                    return;
                }
                if state == ButtonState::Released
                    && let Some(reorder) = self.mouse.reorder.take()
                {
                    // A pane let go without moving was a click on its bar.
                    if reorder.moving {
                        match reorder.what {
                            Reorderable::Pane(id) => self.drop_pane(id),
                            what => self.reorder_herdr(what),
                        }
                    }
                    self.refresh_pointer_focus();
                    return;
                }
                // An overlay takes every release too, but one ending a press a
                // client got before the overlay opened: that client is still
                // grabbing the pointer until it sees the release.
                if state == ButtonState::Released && self.grabbing_overlay().is_some() {
                    if pointer.is_grabbed() {
                        pointer.button(
                            self,
                            &ButtonEvent {
                                button: event.button_code(),
                                state,
                                serial,
                                time: event.time_msec(),
                            },
                        );
                        pointer.frame(self);
                        self.refresh_pointer_focus();
                    }
                    return;
                }
                // A left press on a scrollbar holds its thumb, flung or not.
                if state == ButtonState::Pressed
                    && !pointer.is_grabbed()
                    && event.button_code() == BTN_LEFT
                    && self.press_thumb(location)
                {
                    self.hover.tooltip.hide();
                    self.chrome.drop_tooltip();
                    self.close_passed(None);
                    return;
                }
                // A press while a list is flung stops it where it is, and
                // does nothing else: what is under the pointer was moving.
                if state == ButtonState::Pressed && !pointer.is_grabbed() && self.stop_flings() {
                    return;
                }
                if state == ButtonState::Pressed && !pointer.is_grabbed() {
                    let button = event.button_code();
                    self.mouse.press_count = self.mouse.count_press(location, button);
                    self.mouse.field_scroll_due = true;
                    let taken = self.press(location, button);
                    self.mouse.last_press = Some((Instant::now(), location, button));
                    if taken {
                        return;
                    }
                }

                pointer.button(
                    self,
                    &ButtonEvent {
                        button: event.button_code(),
                        state,
                        serial,
                        time: event.time_msec(),
                    },
                );
                pointer.frame(self);
            }
            InputEvent::PointerAxis { event, .. } => {
                let motion = self.scroll_motion::<I>(&event);
                let at = self.overlay_at(self.mouse.pos);
                // The wheel over the menu goes to it (off it, it closes
                // the menu, as a press outside would, and scrolls nothing).
                if let Some(menu) = at.filter(|o| o.facts().class == overlay::Class::Menu) {
                    return self.overlay_scroll(menu, motion);
                }
                // Over a field holding more rows than it shows, its rows
                // move, not the page it is on.
                if motion.is_some_and(|motion| self.field_wheel(motion)) {
                    return;
                }
                // Nothing scrolls behind an overlay; what the one on top
                // lists moves instead, if it lists anything: the one that
                // grabs, else the one at the pointer (the feature panel's
                // tab moves its repositories, a file's tab its review; a
                // toast or the help, nothing).
                if let Some(top) = self.grabbing_overlay().or(at) {
                    return self.overlay_scroll(top, motion);
                }
                // Over the footer, nothing moves.
                if self.on_footer(self.mouse.pos) {
                    return;
                }
                // Over a chat, its items move.
                if self.chat_scroll(self.mouse.pos, motion) {
                    return;
                }
                // Over the sidebar, its rows scroll.
                if self.mouse.pos.x < self.sidebar_width as f64 {
                    if let Some(motion) = motion {
                        self.sidebar_scroll(motion);
                    }
                    return;
                }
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
                let pointer = self.pointer();
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            _ => {}
        }
    }

    /// `button` went down at `location` with no client grabbing the
    /// pointer: an overlay or a menu takes it, else the region under it
    /// (the sidebar, the tab strip, a pane bar: a right press asks the
    /// region for its menu). Whether gerdr took the press; else it goes on
    /// to the client under it.
    fn press(&mut self, location: Point<f64, Logical>, button: u32) -> bool {
        self.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        // A press stops the wait for the strip of agents, as for the
        // tooltip: a click on the AI button opens the agent picker, and
        // the strip must not open beside it.
        self.hover.strip_due = None;
        // A field typed into in place takes only the left button: another
        // one goes to what is under it.
        let hit = self.overlay_at(location).filter(|o| {
            let facts = o.facts();
            button == BTN_LEFT || facts.all_buttons || facts.class != overlay::Class::Inline
        });
        // A press off what closes and passes it on (the name being typed
        // keeps it, the pinned help goes), on what is under it, closes it
        // and goes on.
        self.close_passed(hit);
        if let Some(hit) = hit {
            self.overlay_press(hit, location, button);
            return true;
        }
        // A press on the app or gerdr's chrome takes the keys from the
        // criteria strip: they go where the press went.
        self.drop_criteria_keys();
        // The mouse's back and forward buttons over gerdr's own parts go
        // back and forward through the tabs shown; a window under the
        // pointer (a browser, Zed) gets them itself.
        let (x, y) = (location.x as i32, location.y as i32);
        if matches!(button, BTN_SIDE | BTN_EXTRA)
            && (x < self.sidebar_width
                || y < self.settings.tab_strip_height()
                || self.on_footer(location)
                || self.pane_bar_at(location).is_some())
        {
            if button == BTN_SIDE {
                self.go_back();
            } else {
                self.go_forward();
            }
            return true;
        }
        // The button floating over a zoomed pane unzooms it.
        if let Some(id) = self.unzoom_button_at(location) {
            if button == BTN_LEFT {
                self.zoom_pane(id);
            }
            return true;
        }
        // The footer: a task opens the tasks panel.
        if self.on_footer(location) {
            if button == BTN_LEFT {
                self.footer_press(location);
            }
            return true;
        }
        if button == BTN_LEFT
            && let Some(drag) = self.divider_at(location)
        {
            self.mouse.drag = Some(drag);
            return true;
        }
        // A second click on a workspace row or a tab renames it.
        if button == BTN_LEFT && self.mouse.is_double(location) {
            let regions = self.regions_at(location);
            let target = match self.region_hit(location, &regions) {
                RegionHit::Workspace(w) => Some(RenameTarget::Workspace(w)),
                RegionHit::Tab(t) => Some(RenameTarget::Tab(self.active_workspace, t)),
                RegionHit::Control | RegionHit::Nothing => None,
            };
            if let Some(target) = target {
                self.mouse.reorder = None;
                self.mouse.pane_drop = None;
                self.start_rename(target);
                return true;
            }
        }
        if x < self.sidebar_width {
            match button {
                BTN_RIGHT => {
                    if let Some(spec) = self.sidebar_menu(location) {
                        self.open_menu(spec);
                    }
                }
                _ => self.sidebar_press(x, y, button),
            }
            // What the press opened over the sidebar closes its strip.
            if self.overlays.sidebar_covered() {
                self.hover.drop_agent_strip();
            }
            return true;
        }
        if y < self.settings.tab_strip_height() {
            match button {
                BTN_RIGHT => {
                    if let Some(spec) = self.tab_strip_menu(location) {
                        self.open_menu(spec);
                    }
                }
                _ => self.tab_strip_press(x - self.sidebar_width, y, button),
            }
            return true;
        }
        if let Some((id, hit)) = self.pane_bar_at(location) {
            match button {
                // A second click on its label zooms the pane, or unzooms it.
                BTN_LEFT if hit == BarHit::Label && self.mouse.is_double(location) => {
                    self.zoom_pane(id);
                }
                BTN_LEFT => {
                    self.pane_bar_click(id, hit);
                    // Held by its label, the pane can be dragged elsewhere
                    // (see `pane_drag`); let go where it was, it was a click.
                    if hit == BarHit::Label {
                        self.hold(Reorderable::Pane(id));
                    }
                }
                BTN_RIGHT => {
                    if let Some(spec) = self.pane_bar_menu(location) {
                        self.open_menu(spec);
                    }
                }
                _ => {}
            }
            return true;
        }
        // The Retry and Close buttons of a placeholder whose window never
        // came, or went.
        if button == BTN_LEFT
            && let Some((pane, hit)) = self.placeholder_button_at(location)
        {
            self.menu_action(match hit {
                chrome::PlaceholderButton::Retry => MenuAction::RetryExpected(pane),
                chrome::PlaceholderButton::Close => MenuAction::CloseExpected(pane),
            });
            return true;
        }
        // A pane shown as a chat: the chat has the press.
        if self.chat_press(location, button, |state| state.press_field(location)) {
            return true;
        }
        // Click to focus a pane.
        let clicked = self.space.element_under(location).map(|(w, _)| w.clone());
        if clicked.is_some() {
            self.focus(clicked);
        }
        false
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
            && glue.panel(self).is_some_and(|panel| !panel.to_f64().contains(pos))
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

    /// The key pressed after the prefix, over open `over` (or over the
    /// apps): what it asks for, if it works there (see `after_prefix`).
    /// Esc, and the prefix again over an overlay, cancel; the key that
    /// opened `over` closes it; any other key says why it does nothing.
    fn prefix_key(
        &mut self,
        over: Option<overlay::Overlay>,
        mods: &ModifiersState,
        sym: Keysym,
    ) -> Option<overlay::Later> {
        let carried = CTRL_FROM_PREFIX.replace(false);
        if sym == Keysym::Escape || self.key_state.keymap.is_prefix(mods, sym) {
            return None;
        }
        let (mods, action) = after_prefix(&self.key_state.keymap, mods, sym, carried);
        let keys = format!(
            "{} {}",
            self.key_state.keymap.help().prefix,
            key_name(&mods, sym)
        );
        let Some(action) = action else {
            self.show_warning(format!("No shortcut on {keys}"));
            return None;
        };
        let Some(over) = over else {
            return Some(overlay::later(move |g| g.run_action(action)));
        };
        let (glue, facts) = (over.glue(), over.facts());
        if facts.toggled_by == Some(action) {
            return Some(overlay::later(move |g| glue.close(g)));
        }
        if !facts.works_over(&action) {
            self.show_warning(format!("{keys} doesn't work over {}", facts.name));
            return None;
        }
        // A panel over the others may make way for the one asked.
        glue.makes_way(self, &action);
        Some(overlay::later(move |g| g.run_action(action)))
    }

    /// The pane whose placeholder's button is at `pos`, and which button,
    /// if one is.
    fn placeholder_button_at(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(u32, chrome::PlaceholderButton)> {
        let tab = self.tab()?;
        tab.expected_rects(self.content_rect())
            .into_iter()
            .find_map(|(expected, rect)| {
                let hit = chrome::placeholder_layout(rect, expected.timed_out).button_at(pos)?;
                Some((expected.pane, hit))
            })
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
            regions.sidebar = Some(self.sidebar_layout());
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
                None => self.sidebar_layout().hit(pos),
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
            let hit = match &regions.strip {
                Some(view) => self.tab_strip_hit_at(view, pos),
                None => self.tab_strip_hit_at(&self.tab_strip_view(), pos),
            };
            return match hit {
                Some(chrome::TabHit::Tab(t)) => RegionHit::Tab(t),
                Some(_) => RegionHit::Control,
                None => RegionHit::Nothing,
            };
        }
        // Over the apps: the pane bars' buttons, a placeholder's, the one
        // unzooming a zoomed pane.
        if matches!(self.pane_bar_at(pos), Some((_, BarHit::Button(_))))
            || self.placeholder_button_at(pos).is_some()
            || self.unzoom_button_at(pos).is_some()
        {
            return RegionHit::Control;
        }
        RegionHit::Nothing
    }

    /// See `Mouse::is_double` (here for `repo_batches`).
    pub fn is_double(&self, pos: Point<f64, Logical>) -> bool {
        self.mouse.is_double(pos)
    }

    /// Start holding the active workspace's row, the active tab or a pane,
    /// where the pointer is.
    pub(crate) fn hold(&mut self, what: Reorderable) {
        let from = self.pointer().current_location();
        self.mouse.reorder = Some(Reorder {
            what,
            from,
            moving: false,
        });
    }

    /// The pointer moved to `pos` (output coordinates) at `time`: drags
    /// follow it, what is under it lights up, and its cursor shape and the
    /// client it is over are found. Also run in place when what is under
    /// it changed without it moving.
    pub fn pointer_moved(&mut self, pos: Point<f64, Logical>, time: u32) {
        self.mouse.pos = pos;
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.pointer();
        if let Some(drag) = self.mouse.drag.clone() {
            self.drag_to(&drag, pos);
        }
        if let Some(reorder) = self.mouse.reorder.as_mut() {
            let moved = pos - reorder.from;
            reorder.moving |= moved.x.hypot(moved.y) > REORDER_START;
            if reorder.moving {
                let what = reorder.what;
                self.reorder_to(what, pos);
            }
        }
        if self.mouse.field_drag {
            self.drag_field(pos);
        }
        if self.mouse.repos_rows_drag || self.mouse.repos_editor_drag {
            self.repos_drag_rows(pos);
        }
        if self.overlays.scrollback_dragging() {
            self.scrollback_drag(pos);
        }
        if self.picking_page_text() {
            self.drag_page_text(pos);
        }
        if self.mouse.thumb_drag.is_some() {
            self.drag_thumb(pos);
        }
        if self.chats.bar_drag.is_some() {
            self.chat_drag(pos);
        }
        if self.chats.text_drag.is_some() {
            self.chat_text_drag(pos);
        }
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
        self.hover.header = false;
        let regions = self.regions_at(pos);
        // The strip of agents closes off the sidebar (see
        // `track_agent_strip`).
        if covered || regions.sidebar.is_none() {
            self.hover.strip = None;
            self.hover.strip_due = None;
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
        let free = !covered && self.mouse.drag.is_none() && self.mouse.reorder.is_none();
        self.pane_bar_hover(free.then_some(pos));
        let offered = free || covered;
        self.offer_tooltip(tip.filter(|_| offered), Instant::now());
        let under = self.pointer_client(pos);
        // Over gerdr's chrome or a divider: gerdr's cursor shape, not a client's.
        if under.is_none() {
            let over_field = at.is_some() && at == self.key_overlay() && self
                .field_spot()
                .is_some_and(|field| field.area.to_f64().contains(pos))
                || at.is_some_and(|o| o.glue().text_cursor(self, pos));
            let hit = self.region_hit(pos, &regions);
            // What can be held and dragged: a workspace row, a tab, a
            // pane by its bar's label, a scrollbar's thumb.
            let draggable = || {
                matches!(hit, RegionHit::Workspace(_) | RegionHit::Tab(_))
                    || !covered && matches!(self.pane_bar_at(pos), Some((_, BarHit::Label)))
                    || self.on_thumb(pos)
            };
            let icon = if over_field {
                CursorIcon::Text
            } else if self.mouse.reorder.is_some_and(|r| r.moving)
                || self.mouse.thumb_drag.is_some()
            {
                CursorIcon::Grabbing
            } else if let Some(drag) = self.mouse.drag.clone().or_else(|| self.divider_at(pos)) {
                drag_cursor(&drag)
            } else if draggable() {
                CursorIcon::Grab
            } else if hit != RegionHit::Nothing
                || self.hover.help.is_some_and(|hit| hit != HelpHit::Panel)
            {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            };
            if pointer.current_focus().is_some() || icon != self.mouse.chrome_cursor {
                self.backend.window().set_cursor_visible(true);
                self.backend.window().set_cursor(icon);
                self.mouse.chrome_cursor = icon;
            }
        }
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: pos,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    /// Re-run pointer focus after the windows under the cursor changed.
    pub fn refresh_pointer_focus(&mut self) {
        let pointer = self.pointer();
        let location = pointer.current_location();
        let under = self.pointer_client(location);
        let time = self.start_time.elapsed().as_millis() as u32;
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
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
        self.mouse.field_scroll_due = true;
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
        let pos = self.mouse.pos;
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
        self.mouse.field_scroll_due = true;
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
        self.mouse.field_scroll_due = true;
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
        let count = self.mouse.press_count;
        let extend = self.keyboard().modifier_state().shift;
        if let Some(field) = self.field_mut() {
            field.click(at, extend, count);
        }
        self.mouse.field_drag = count == 1;
    }

    /// The pointer moved to `pos` holding a press in a text field: the
    /// selection reaches the character there, of the text in view (held
    /// past it, `field_edge_tick` scrolls).
    fn drag_field(&mut self, pos: Point<f64, Logical>) {
        self.mouse.field_scroll_due = true;
        if let Some(own) = self.own_field() {
            return own.drag(self, pos);
        }
        let Some((field, base)) = self.field_line_at(pos, true) else {
            self.mouse.field_drag = false;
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
        let edge = match self.mouse.field_drag {
            true => self.field_edge(self.mouse.pos),
            false => 0.0,
        };
        let by = crate::ui::scrolling::edge_steps(&mut self.mouse.field_edge, now, edge);
        if by != 0 {
            self.mouse.field_scroll_due = true;
            if let Some(own) = self.own_field() {
                own.past(self, by);
            } else if self.field_wraps() {
                let x = self.mouse.pos.x;
                let at = (self.field_spot()).and_then(|spot| chrome::wrap_field_past(&spot, by, x));
                if let (Some(at), Some(field)) = (at, self.field_mut()) {
                    field.drag_to(at);
                }
            } else if let Some((field, base)) = self.field_line_at(self.mouse.pos, true) {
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
        if !std::mem::take(&mut self.mouse.field_scroll_due) {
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
            state.mouse.field_scroll_due = true;
            if state.keyed() != Some(keyed) {
                state.key_state.key_repeat = None;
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
                state.key_state.key_repeat = None;
                return TimeoutAction::Drop;
            }
            TimeoutAction::ToDuration(interval)
        });
        self.key_state.key_repeat = repeat.ok().map(|token| (code, token));
    }

    /// Stop repeating the key held over an overlay.
    pub fn stop_key_repeat(&mut self) {
        if let Some((_, token)) = self.key_state.key_repeat.take() {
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
                        .key_state
                        .suppressed_keys
                        .iter()
                        .position(|k| *k == code)
                    {
                        state.key_state.suppressed_keys.remove(i);
                        return FilterResult::Intercept(());
                    }
                    FilterResult::Forward
                },
            );
        }
        self.key_state.suppressed_keys.clear();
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
    fn count_press(&self, pos: Point<f64, Logical>, button: u32) -> u32 {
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
        assert_eq!(key_name(&none, Keysym::q), "Q");
        assert_eq!(key_name(&shift, Keysym::q), "Shift+Q");
        assert_eq!(key_name(&none, Keysym::Escape), "Esc");
        assert_eq!(key_name(&none, Keysym::F5), "F5");
    }
}
