//! What a gerdr with a window adds to `reach`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// The Add button of that toast: the connect dialog, filled in.
    pub(crate) fn add_machine_from(&mut self, target: String, name: String) {
        self.ui.overlays.connect.offer(target, name);
        self.open_machine_dialog();
    }
}

impl crate::machines::Machines {
    /// Now and then: offer to add each gerdr that reached this machine and that
    /// this one doesn't know, once.
    pub(crate) fn reach_tick(&mut self, ui: &mut crate::ui::toast::Ui) {
        if (self.reach_looked).is_some_and(|at| at.elapsed() < LOOK_EVERY) {
            return;
        }
        self.reach_looked = Some(Instant::now());
        let dir = dir_here();
        let found = read_dir(&dir);
        if found.is_empty() {
            return;
        }
        let own = crate::machines::views::own_id();
        let known = known_ids(self);
        for reached in to_offer(found, own.as_deref(), &known, crate::sys::clock::now_secs()) {
            mark_told(&dir, &reached.id);
            let action = MenuAction::AddMachineFrom {
                target: reached.target(),
                name: reached.name.clone(),
            };
            ui.toast_with(
                offer_text(&reached),
                crate::ui::toast::Level::Info,
                Some(("Add\u{2026}".to_owned(), action)),
            );
        }
    }
}
