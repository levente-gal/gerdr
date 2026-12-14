//! What a gerdr with a window adds to `identity`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Open the dialog on the panel's batch's repositories that failed for
    /// want of a name and email, its fields filled off the thread.
    pub fn open_identity(&mut self) {
        if super::open(self) {
            self.ui.overlays.context_menu = None;
            self.stop_key_repeat();
            // It takes the pointer from the client under it.
            self.refresh_pointer_focus();
        }
    }

    /// A key while the dialog has the keyboard.
    pub fn identity_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<IdentityOutcome> {
        self.repos.identity.as_mut()?.key(mods, sym, typed)
    }

    /// Do what the dialog asked: close it keeping what was typed, or write
    /// the name and email off the thread.
    pub fn apply_identity(&mut self, outcome: IdentityOutcome) {
        let cancel = outcome == IdentityOutcome::Cancel;
        super::apply(self, outcome);
        if cancel {
            self.refresh_pointer_focus();
        }
    }

    /// The name and email were written, or not: closed and the batch run
    /// again, or why shown in it.
    pub(crate) fn identity_saved(&mut self, serial: u64, result: Result<(), String>) {
        if super::saved(self, serial, result) {
            self.refresh_pointer_focus();
        }
    }

    /// A left click while the dialog is open.
    pub fn identity_click(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.identity_drawn().cloned() else {
            return;
        };
        let Some(dialog) = self.repos.identity.as_mut() else {
            return;
        };
        if let Some(outcome) = dialog.click(&layout, pos) {
            self.apply_identity(outcome);
        }
    }

    /// The pointer moved while the dialog is open.
    pub fn identity_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.identity_drawn().and_then(|layout| layout.hit(pos));
        if let Some(dialog) = self.repos.identity.as_mut() {
            dialog.hover = hit;
        }
    }

    /// The dialog as the last frame drew it, while it is open.
    fn identity_drawn(&self) -> Option<&chrome::IdentityLayout> {
        let drawn = self.chrome.drawn().identity.as_ref();
        drawn.filter(|_| self.repos.identity.is_some())
    }

    /// The dialog's focused field, for the pointer and pastes.
    pub(crate) fn identity_field_mut(&mut self) -> Option<&mut TextField> {
        self.repos.identity.as_mut()?.field_mut()
    }

    pub fn identity_view(&self) -> Option<IdentityView> {
        self.repos.identity.as_ref().map(IdentityDialog::view)
    }
}

impl crate::overlay::Popup for IdentityPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the name and email dialog", true)
    }

    fn is_open(&self, g: &crate::Gerdr) -> bool {
        g.repos.identity.is_some()
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.identity_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.identity_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.identity_drawn()).is_some_and(|l| l.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.identity_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.identity_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_identity(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_identity(IdentityOutcome::Cancel);
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::identity_field(&g.identity_view()?, g.identity_drawn()?, g.scale())
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.identity_field_mut()
    }
}
