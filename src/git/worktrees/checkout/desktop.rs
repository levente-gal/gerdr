//! What a gerdr with a window adds to `checkout`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Ask how worktree `wt`'s untracked `files` go when its branch is
    /// checked out in the main worktree at `main`, called `main_name`.
    pub fn ask_checkout(
        &mut self,
        wt: git::Worktree,
        main: &Path,
        main_name: String,
        files: Vec<Untracked>,
    ) {
        self.ui.overlays.context_menu = None;
        self.ui.overlays.checkout = Some(CheckoutDialog::new(wt, main, main_name, files));
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// A key while the checkout dialog has the keyboard.
    pub fn checkout_key(&mut self, mods: &ModifiersState, sym: Keysym) -> Option<Outcome> {
        self.ui.overlays.checkout.as_mut()?.key(mods, sym)
    }

    /// Do what the checkout dialog asked.
    pub fn apply_checkout(&mut self, outcome: Outcome) {
        let Some(dialog) = self.ui.overlays.checkout.take() else {
            return;
        };
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
        let files = match outcome {
            Outcome::Cancel => return,
            Outcome::Leave => Vec::new(),
            Outcome::Bring => dialog.movable().cloned().collect(),
        };
        self.checkout_worktree_at(&dialog.worktree, dialog.main_name, files);
    }

    /// The checkout dialog as the last frame drew it, while it is open.
    fn checkout_drawn(&self) -> Option<&chrome::CheckoutLayout> {
        let drawn = self.chrome.drawn().checkout.as_ref();
        drawn.filter(|_| self.ui.overlays.checkout.is_some())
    }

    /// A left click while the checkout dialog is open; `false` if it isn't.
    pub fn checkout_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some(dialog) = self.ui.overlays.checkout.as_ref() else {
            return false;
        };
        // Not drawn yet: nothing to press.
        let Some(layout) = self.checkout_drawn() else {
            return true;
        };
        if let Some(outcome) = dialog.click(layout, pos) {
            self.apply_checkout(outcome);
        }
        true
    }

    /// The pointer moved while the checkout dialog is open.
    pub fn checkout_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self
            .checkout_drawn()
            .and_then(|layout| checkout_hit(layout, pos));
        if let Some(dialog) = self.ui.overlays.checkout.as_mut() {
            dialog.hover = hit;
        }
    }

    pub fn checkout_view(&self) -> Option<CheckoutView> {
        self.ui.overlays.checkout.as_ref().map(CheckoutDialog::view)
    }
}

impl crate::overlay::Popup for CheckoutPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the checkout dialog", false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.checkout.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.checkout_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.checkout_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.checkout_drawn()
            .is_some_and(|layout| checkout_hit(layout, pos).is_some())
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.checkout_hover(pos);
        None
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.checkout_key(mods, sym)?;
        Some(crate::overlay::later(move |g| g.apply_checkout(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_checkout(Outcome::Cancel);
    }

    /// A dialog without a field never repeated a held key.
    fn repeats(&self, _sym: Keysym, _took: bool) -> bool {
        false
    }
}
