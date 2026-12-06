//! Renaming a workspace or a tab in place: the field being edited, the
//! keys that edit it, and writing the new name where it is kept.

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use crate::{
    Gerdr,
    chrome::{self, FieldSpot},
    input::BTN_LEFT,
    ui::text_field::TextField,
};

/// What is being renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameTarget {
    Workspace(usize),
    /// Tab `t` of workspace `w`.
    Tab(usize, usize),
}

/// A rename in progress: the name typed so far.
#[derive(Clone, Debug)]
pub struct Rename {
    pub target: RenameTarget,
    pub field: TextField,
}

/// What a key asked of a rename.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Keep the name typed (Enter).
    Keep,
    /// Drop it: the name stays as it was (Esc).
    Drop,
}

/// Where a kept name goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    Workspace(usize, String),
    /// Tab `t` of workspace `w`; empty: back to its derived title.
    Tab(usize, usize, String),
    /// A workspace left without a name keeps its old one.
    Unnamed(usize),
}

impl Rename {
    /// A key while renaming: Enter keeps the name, Esc drops it, the rest
    /// edits it.
    pub fn key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Option<Outcome> {
        match sym {
            Keysym::Return | Keysym::KP_Enter => Some(Outcome::Keep),
            Keysym::Escape => Some(Outcome::Drop),
            _ => {
                self.field.key(mods, sym, typed);
                None
            }
        }
    }

    /// Where the name typed goes, kept now: trimmed.
    pub fn kept(&self) -> Kept {
        let name = self.field.trim().to_owned();
        match self.target {
            RenameTarget::Workspace(w) if name.is_empty() => Kept::Unnamed(w),
            RenameTarget::Workspace(w) => Kept::Workspace(w, name),
            RenameTarget::Tab(w, t) => Kept::Tab(w, t, name),
        }
    }
}

impl Gerdr {
    /// Start renaming `target`, its name in the field to edit.
    pub fn start_rename(&mut self, target: RenameTarget) {
        let current = match target {
            RenameTarget::Workspace(w) => self.workspaces.get(w).map(|ws| ws.name.clone()),
            RenameTarget::Tab(w, t) => self
                .workspaces
                .get(w)
                .and_then(|ws| ws.tabs.get(t))
                // A feature's panel tab and a file's tab keep their names.
                .filter(|tab| !tab.is_feature() && tab.review().is_none())
                .map(|tab| tab.label.clone().unwrap_or_default()),
        };
        let Some(current) = current else {
            return;
        };
        let mut field = TextField::from(current);
        field.select_all();
        self.ui.overlays.rename = Some(Rename { target, field });
    }

    /// A key while renaming: Enter keeps the name, Esc drops it, the rest
    /// edits it. Whether a rename took the key (every key while one runs).
    pub fn rename_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> bool {
        let Some(rename) = self.ui.overlays.rename.as_mut() else {
            return false;
        };
        match rename.key(mods, sym, typed) {
            Some(Outcome::Keep) => self.commit_rename(),
            Some(Outcome::Drop) => self.ui.overlays.rename = None,
            None => {}
        }
        true
    }

    /// A press at `pos` while renaming: a left press inside the field puts
    /// the caret there (Shift: the selection reaches there), the second in
    /// a row selects a word, the third all; held, it drags a selection.
    /// Whether the press landed in the field; any other press commits the
    /// name.
    pub fn rename_press(&mut self, pos: Point<f64, Logical>, button: u32) -> bool {
        if button != BTN_LEFT {
            return false;
        }
        let Some(field) = self
            .rename_field_spot()
            .filter(|field| field.area.to_f64().contains(pos))
        else {
            return false;
        };
        let scale = self.scale();
        let at = self.chrome.caret_at(&field, pos.x, scale);
        let extend = self.keyboard().modifier_state().shift;
        if let Some(rename) = self.ui.overlays.rename.as_mut() {
            rename.field.click(at, extend, self.ui.mouse.press_count);
        }
        self.hold_field(self.ui.mouse.press_count);
        true
    }

    /// Where the name being typed is drawn and what it shows, while the
    /// rename is on screen (a tab's only while its workspace is shown).
    pub fn rename_field_spot(&self) -> Option<FieldSpot> {
        let rename = self.ui.overlays.rename.as_ref()?;
        match rename.target {
            RenameTarget::Tab(w, _) if w == self.active_workspace => {
                let view = self.tab_strip_view();
                chrome::tab_rename_field(&view, self.tab_strip_drawn()?, self.scale())
            }
            RenameTarget::Tab(..) => None,
            RenameTarget::Workspace(w) => {
                let area = self.sidebar_drawn()?.rows.get(w)?.rename_field();
                Some(chrome::sidebar_rename_field(
                    area,
                    &rename.field.line(),
                    self.scale(),
                ))
            }
        }
    }

    /// Write the name typed into the rename target, and stop renaming.
    pub fn commit_rename(&mut self) {
        let Some(rename) = self.ui.overlays.rename.take() else {
            return;
        };
        match rename.kept() {
            Kept::Workspace(w, name) => self.rename_workspace(w, name),
            Kept::Tab(w, t, name) => self.rename_tab(w, t, name),
            Kept::Unnamed(w) => {
                if let Some(old) = self.workspaces.get(w).map(|ws| ws.name.clone()) {
                    self.show_notice(format!("A workspace needs a name: it stays {old}"));
                }
            }
        }
    }

    /// Call workspace `w` `name`, here and in the project's records.
    pub fn rename_workspace(&mut self, w: usize, name: String) {
        let Some(ws) = self.workspaces.get_mut(w) else {
            return;
        };
        ws.name = name.clone();
        let id = ws.record.clone();
        if let Some(project) = self.project.clone()
            && let Some(record) = self.engine.projects.record_mut(&project, &id)
            && record.label != name
        {
            record.label = name;
            self.engine.projects.save();
        }
    }

    /// Call tab `t` of workspace `w` `name` (empty: back to its derived
    /// title), here and in the project's records.
    pub fn rename_tab(&mut self, w: usize, t: usize, name: String) {
        let Some(tab) = self.workspaces.get_mut(w).and_then(|ws| ws.tabs.get_mut(t)) else {
            return;
        };
        tab.label = (!name.is_empty()).then_some(name);
        if self.record_tabs() {
            self.engine.projects.save();
        }
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct RenamePopup;

impl crate::overlay::Popup for RenamePopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the name being typed",
            class: crate::overlay::Class::Inline,
            grabs: false,
            keys: crate::overlay::Keys::All,
            over: crate::overlay::Over::Nothing,
            toggled_by: None,
            outside: crate::overlay::Outside::CloseAndPass,
            field: true,
            all_buttons: false,
        }
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.rename.is_some())
    }

    /// Only its field: a press anywhere else keeps the name and goes on.
    fn covers(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.rename_field_spot()
            .is_some_and(|field| field.area.to_f64().contains(pos))
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, button: u32) {
        g.rename_press(pos, button);
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.rename_key(mods, sym, typed);
        None
    }

    fn close(&self, g: &mut Gerdr) {
        g.commit_rename();
    }

    /// Ctrl+V never pasted into a name being typed: it goes to the field
    /// as a key, which ignores it.
    fn takes_paste(&self, _ui: &crate::ui::Ui) -> bool {
        false
    }

    /// Only what its field took repeats, the arrows no more than the rest.
    fn repeats(&self, _sym: Keysym, took: bool) -> bool {
        took
    }

    fn field_spot(&self, g: &Gerdr) -> Option<FieldSpot> {
        g.rename_field_spot()
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.ui.overlays
            .rename
            .as_mut()
            .map(|rename| &mut rename.field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renaming(target: RenameTarget, name: &str) -> Rename {
        let mut field = TextField::from(name.to_owned());
        field.select_all();
        Rename { target, field }
    }

    fn plain(rename: &mut Rename, sym: Keysym) -> Option<Outcome> {
        rename.key(&ModifiersState::default(), sym, sym)
    }

    #[test]
    fn typing_replaces_the_name_enter_keeps_it_and_esc_drops_it() {
        let mut rename = renaming(RenameTarget::Workspace(2), "shop");
        assert_eq!(plain(&mut rename, Keysym::x), None);
        assert_eq!(plain(&mut rename, Keysym::y), None);
        assert_eq!(rename.field.trim(), "xy");
        assert_eq!(plain(&mut rename, Keysym::Return), Some(Outcome::Keep));
        assert_eq!(plain(&mut rename, Keysym::KP_Enter), Some(Outcome::Keep));
        assert_eq!(plain(&mut rename, Keysym::Escape), Some(Outcome::Drop));
        // Neither touches the name.
        assert_eq!(rename.kept(), Kept::Workspace(2, "xy".into()));
    }

    #[test]
    fn a_kept_name_is_trimmed_and_a_workspace_needs_one_but_a_tab_not() {
        let rename = renaming(RenameTarget::Workspace(1), "  web  ");
        assert_eq!(rename.kept(), Kept::Workspace(1, "web".into()));
        let rename = renaming(RenameTarget::Workspace(1), "   ");
        assert_eq!(rename.kept(), Kept::Unnamed(1));
        // An empty tab name goes back to the tab's own title.
        let rename = renaming(RenameTarget::Tab(0, 3), " ");
        assert_eq!(rename.kept(), Kept::Tab(0, 3, String::new()));
    }
}
