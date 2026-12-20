//! Undoing what followed shipping a feature: its workspace closing comes
//! back with its tabs (Zed and apps; terminals and what ran in them are
//! gone), its worktrees removed come back on their commits, set up again,
//! with its workspace. Offered by the toast saying it happened, Ship's page
//! (Alt+Z), and, for worktrees, the launcher. An abandoned feature comes back
//! the same way, open again, with what it had uncommitted (`layout::keep`).

#[cfg(feature = "desktop")]
mod desktop;

use crate::features::shipping::change::ShipChange;
use crate::{
    feature::{self, AfterDone, AfterStep},
    ui::menu::MenuAction,
};

/// Why `step`, as it last followed shipping `feature`, can't be undone; none
/// when it can.
pub fn after_refusal(feature: &feature::Feature, step: AfterStep) -> Option<String> {
    let title = &feature.title;
    if feature.after_done(step).is_none() {
        return Some(match step {
            AfterStep::Close => {
                format!("\u{201c}{title}\u{201d} has no closed workspace to bring back")
            }
            AfterStep::CloseTabs => {
                format!("\u{201c}{title}\u{201d} has no closed tabs to bring back")
            }
            AfterStep::Remove => {
                format!("\u{201c}{title}\u{201d} has no removed worktrees to bring back")
            }
        });
    }
    match step {
        AfterStep::Close | AfterStep::CloseTabs
            if feature.after_done(AfterStep::Remove).is_some() =>
        {
            Some(format!(
                "The worktrees of \u{201c}{title}\u{201d} are gone: restore them first"
            ))
        }
        AfterStep::Remove if feature.writer.is_some() => Some(format!(
            "\u{201c}{title}\u{201d} is written on another machine: restore it there"
        )),
        _ => None,
    }
}

/// The button a toast saying `step` happened has, to undo it.
fn toast_button(project: &str, slug: &str, step: AfterStep) -> (String, MenuAction) {
    let label = match step {
        AfterStep::Close | AfterStep::CloseTabs => "Reopen",
        AfterStep::Remove => "Restore",
    };
    (
        label.to_owned(),
        MenuAction::UndoAfterShip(project.to_owned(), slug.to_owned(), step),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::{feature, repo};

    fn done(step: AfterStep) -> AfterDone {
        AfterDone {
            at: 1,
            step,
            tabs: Vec::new(),
            heads: Vec::new(),
            undone: None,
        }
    }

    #[test]
    fn closed_tabs_come_back_until_the_worktrees_went() {
        let mut f = feature("s", vec![repo("api", true)], 1);
        assert!(after_refusal(&f, AfterStep::CloseTabs).is_some());
        f.after_ran(done(AfterStep::CloseTabs));
        assert_eq!(after_refusal(&f, AfterStep::CloseTabs), None);
        // Not a closed workspace: that one has nothing to bring back.
        assert!(after_refusal(&f, AfterStep::Close).is_some());
        f.after_ran(done(AfterStep::Remove));
        let why = after_refusal(&f, AfterStep::CloseTabs).unwrap_or_default();
        assert!(why.ends_with("restore them first"), "{why}");
        let said = serde_json::to_string(&AfterStep::CloseTabs).unwrap_or_default();
        assert_eq!(said, "\"close-tabs\"");
    }
}
