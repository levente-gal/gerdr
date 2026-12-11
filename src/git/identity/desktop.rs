//! What a gerdr with a window adds to `identity`.

use super::*;
use crate::{
    Gerdr,
    git::{repos::RepoEvent, runner},
};

impl Gerdr {
    /// Open the dialog on the panel's batch's repositories that failed for
    /// want of a name and email, its fields filled off the thread.
    pub fn open_identity(&mut self) {
        if self.repos.identity.is_some() {
            return;
        }
        let Some(batch) = &self.repos.batch else {
            return;
        };
        let roots = identity_roots(batch);
        if roots.is_empty() {
            return self.show_warning("Nothing failed for want of a name and email".into());
        }
        let (id, retry) = (batch.id, batch.kind.label().to_owned());
        let others: Vec<PathBuf> = (self.repos.items.iter())
            .map(|i| i.root.clone())
            .filter(|r| !roots.contains(r))
            .collect();
        self.repo_jobs.next_id += 1;
        let serial = self.repo_jobs.next_id;
        let mut dialog = IdentityDialog::new(serial, Some(id), roots.clone(), retry);
        if let Some((draft, global)) = self.repos.identity_draft.take() {
            dialog.guessed(draft);
            dialog.global = global;
        }
        self.ui.overlays.context_menu = None;
        self.stop_key_repeat();
        self.repos.identity = Some(dialog);
        if let Some(tx) = self.repos_sender() {
            std::thread::spawn(move || {
                let guess = runner::guess_identity(&roots, &others);
                let _ = tx.send(RepoEvent::IdentityGuess { serial, guess });
            });
        }
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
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
        match outcome {
            IdentityOutcome::Cancel => {
                self.repos.drop_identity();
                self.refresh_pointer_focus();
            }
            IdentityOutcome::Save { who, global } => {
                let tx = self.repos_sender();
                let Some(dialog) = self.repos.identity.as_mut() else {
                    return;
                };
                let Some(tx) = tx else {
                    dialog.error = Some("gerdr couldn't start writing them; try again.".into());
                    return;
                };
                dialog.saving = true;
                dialog.error = None;
                let (serial, roots) = (dialog.serial, dialog.roots.clone());
                std::thread::spawn(move || {
                    let result = runner::set_identity(&roots, global, &who);
                    let _ = tx.send(RepoEvent::IdentitySaved { serial, result });
                });
            }
        }
    }

    /// The name and email were written, or not: closed and the batch run
    /// again, or why shown in it.
    pub(crate) fn identity_saved(&mut self, serial: u64, result: Result<(), String>) {
        let Some(dialog) = self.repos.identity.as_mut().filter(|d| d.serial == serial) else {
            return;
        };
        dialog.saving = false;
        if let Err(why) = result {
            let why = why.trim_end_matches('.');
            dialog.error = Some(format!("git couldn't save them: {why}."));
            return;
        }
        let Some(dialog) = self.repos.identity.take() else {
            return;
        };
        self.repos.identity_draft = None;
        self.refresh_pointer_focus();
        let whom = if dialog.global {
            "every repository".to_owned()
        } else {
            match dialog.roots.as_slice() {
                [root] => repo_name(root),
                roots => format!("{} repositories", roots.len()),
            }
        };
        self.show_success(format!("Name and email saved for {whom}"));
        let current = self.repos.batch.as_ref().map(|b| b.id);
        if dialog.batch.is_some() && dialog.batch == current {
            self.retry_failed();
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
