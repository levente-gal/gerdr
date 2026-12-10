//! Renaming a workspace or a tab in place: the field being edited, the
//! keys that edit it, and writing the new name where it is kept.

#[cfg(feature = "desktop")]
mod desktop;

use xkeysym::Keysym;

use crate::{keys::ModifiersState, ui::text_field::TextField};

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

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct RenamePopup;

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
