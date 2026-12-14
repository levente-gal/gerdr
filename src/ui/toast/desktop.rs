//! What a gerdr with a window adds to `toast`.

use super::*;
use crate::{
    Gerdr,
    chrome::{self, Chrome},
    geometry::{Logical, Point},
};
use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

/// What a part of gerdr needs to tell the user something: the toasts, the
/// loop that times them out and the chrome that sizes their buttons. Made
/// with `ui!(gerdr)`, which borrows only those, so a method of one group of
/// `Gerdr`'s fields can take it beside `&mut gerdr.<group>`.
pub struct Ui<'a> {
    pub toasts: &'a mut VecDeque<Toast>,
    pub loop_handle: &'a LoopHandle<'static, Gerdr>,
    pub chrome: &'a Chrome,
}

impl Ui<'_> {
    /// Show `text` for `TOAST_TIME`.
    pub fn toast(&mut self, text: String, level: Level) {
        self.toast_with(text, level, None);
    }

    /// Show `text` for as long as `level` says (see `toast_time`), with a
    /// button doing `action`. It goes to the log too, so what was said
    /// can be read again.
    pub fn toast_with(&mut self, text: String, level: Level, action: Option<(String, MenuAction)>) {
        match level {
            Level::Error => tracing::warn!("toast: {text}"),
            _ => tracing::info!("toast: {text}"),
        }
        let now = Instant::now();
        let time = toast_time(level, action.is_some());
        let button_w = action
            .as_ref()
            .map_or(0, |(label, _)| self.chrome.toast_button_width(label));
        let toast = Toast::new(text, level, action, button_w, now + time);
        enqueue(self.toasts, toast, now);
        self.time_toasts(time);
    }

    /// Let go of the toasts past their time `time` from now: gone from the
    /// next frame, as every frame draws the chrome.
    fn time_toasts(&mut self, time: Duration) {
        let clear = move |_, _: &mut (), state: &mut Gerdr| {
            state.expire_toasts(Instant::now());
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(time + LEAVE_TIME), clear)
        {
            // `chrome_view` leaves it out once it is past anyway.
            tracing::warn!("timing the toast out: {err}");
        }
    }

    /// Show `text` over the apps for `TOAST_TIME`.
    pub fn show_notice(&mut self, text: String) {
        self.toast(text, Level::Info);
    }

    /// Show what went well.
    pub fn show_success(&mut self, text: String) {
        self.toast(text, Level::Success);
    }

    /// Show what needs a look but didn't fail.
    pub fn show_warning(&mut self, text: String) {
        self.toast(text, Level::Warning);
    }

    /// Show what failed.
    pub fn show_error(&mut self, text: String) {
        self.toast(text, Level::Error);
    }
}

impl Gerdr {
    /// Show `text` for `TOAST_TIME`.
    pub fn toast(&mut self, text: String, level: Level) {
        ui!(self).toast(text, level);
    }

    /// See `Ui::toast_with`.
    pub fn toast_with(&mut self, text: String, level: Level, action: Option<(String, MenuAction)>) {
        ui!(self).toast_with(text, level, action);
    }

    /// The pointer is at `pos`, or off the toasts (`None`): the toast under
    /// it waits there, the others go on with what they had left.
    pub fn toast_hover(&mut self, pos: Option<Point<f64, Logical>>) {
        let now = Instant::now();
        let over = pos
            .and_then(|pos| self.toast_drawn_at(pos))
            .map(|(i, _)| i);
        let mut longest = None;
        for (i, toast) in self.ui.toasts.iter_mut().enumerate() {
            if Some(i) == over {
                toast.pause(now);
            } else if let Some(left) = toast.resume(now) {
                longest = longest.max(Some(left));
            }
        }
        if let Some(left) = longest {
            ui!(self).time_toasts(left);
        }
    }

    /// Show `text` over the apps for `TOAST_TIME`.
    pub fn show_notice(&mut self, text: String) {
        ui!(self).show_notice(text);
    }

    /// Show what went well.
    pub fn show_success(&mut self, text: String) {
        ui!(self).show_success(text);
    }

    /// Show what needs a look but didn't fail.
    pub fn show_warning(&mut self, text: String) {
        ui!(self).show_warning(text);
    }

    /// Show what failed.
    pub fn show_error(&mut self, text: String) {
        ui!(self).show_error(text);
    }

    /// Send the toasts whose button does what `used` says on their way: it
    /// was done another way (the page's button), so the button would only
    /// do it again.
    pub fn drop_toast_actions(&mut self, used: impl Fn(&MenuAction) -> bool) {
        self.drop_toasts(|t| t.action.as_ref().is_some_and(|(_, a)| used(a)));
    }

    /// Send the toasts `stale` says no longer hold on their way.
    pub fn drop_toasts(&mut self, stale: impl Fn(&Toast) -> bool) {
        let now = Instant::now();
        for toast in self.ui.toasts.iter_mut() {
            if stale(toast) && !toast.leaving(now) {
                toast.paused = None;
                toast.until = now;
            }
        }
    }

    /// The toasts offering to send feature `slug`'s fixes or write its final
    /// plan go: that was just done, or is under way.
    pub fn drop_fix_toasts(&mut self, project: &str, slug: &str) {
        self.drop_toast_actions(|a| match a {
            MenuAction::PlanFixes(p, s)
            | MenuAction::MakeFindingFixes(p, s)
            | MenuAction::WriteFinalPlan(p, s) => p == project && s == slug,
            _ => false,
        });
    }

    /// Let go of the toasts that went and had `LEAVE_TIME` to fade by `now`.
    pub fn expire_toasts(&mut self, now: Instant) {
        self.ui
            .toasts
            .retain(|toast| toast.paused.is_some() || now < toast.until + LEAVE_TIME);
    }

    /// The toasts staying as the last frame drew them, each by its id,
    /// while any shows.
    pub fn toasts_drawn(&self) -> Option<&[(u64, chrome::ToastLayout)]> {
        let drawn = self.chrome.drawn().toasts.as_deref();
        drawn.filter(|_| !self.ui.toasts.is_empty())
    }

    /// The toast at `pos`, as drawn, going ones too: where it is in the
    /// queue, and its layout.
    fn toast_drawn_at(&self, pos: Point<f64, Logical>) -> Option<(usize, chrome::ToastLayout)> {
        let drawn = self.toasts_drawn()?;
        let (id, layout) = drawn.iter().find(|(_, l)| l.panel.to_f64().contains(pos))?;
        let i = (self.ui.toasts.iter()).position(|toast| toast.id == *id)?;
        Some((i, layout.clone()))
    }

    /// The toasts in the stack, oldest first, the ones going too.
    pub fn toast_views(&self) -> Vec<ToastView> {
        let now = Instant::now();
        self.ui.toasts.iter().map(|toast| toast.view(now)).collect()
    }

    /// What a press at `pos` lands on among the toasts staying, if any:
    /// that toast goes (its "×" or anywhere on it), and its button's
    /// action comes back to run.
    pub fn toast_press(&mut self, pos: Point<f64, Logical>) -> Option<ToastHit> {
        let now = Instant::now();
        self.expire_toasts(now);
        let (i, layout) = self.toast_drawn_at(pos)?;
        // A toast fading out still takes the click, so a fast second click
        // on it doesn't fall through to what is under it.
        if self.ui.toasts[i].leaving(now) {
            return Some(ToastHit::Dismiss);
        }
        let on_button = layout
            .button
            .is_some_and(|button| button.to_f64().contains(pos));
        let toast = &mut self.ui.toasts[i];
        toast.paused = None;
        toast.until = now;
        Some(match &toast.action {
            Some((_, action)) if on_button => ToastHit::Action(action.clone()),
            _ => ToastHit::Dismiss,
        })
    }
}

impl Gerdr {
    /// Whether a toast, going ones too, is at `pos`.
    pub fn toast_at(&self, pos: Point<f64, Logical>) -> bool {
        self.toast_drawn_at(pos).is_some()
    }
}

impl crate::overlay::Popup for ToastsPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::passive("the notices")
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        // Open while any toast shows, fading ones too, so they take clicks.
        Some(!ui.toasts.is_empty())
    }

    fn covers(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.toast_at(pos)
    }

    /// A click on a toast dismisses it, on its button does what the button
    /// says.
    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        if let Some(ToastHit::Action(action)) = g.toast_press(pos) {
            g.menu_action(action);
        }
    }

    fn control_at(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        true
    }

    /// The toast under the pointer waits there; the others go on.
    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.toast_hover(Some(pos));
        None
    }

    fn unhover(&self, g: &mut Gerdr) {
        if !g.ui.toasts.is_empty() {
            g.toast_hover(None);
        }
    }
}
