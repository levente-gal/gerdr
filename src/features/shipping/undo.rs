//! Undoing what shipping a feature did, from Ship's page: a pushed branch
//! goes off origin, a pull request is closed, a squash not yet on origin
//! comes off the base. What went to origin's base stays: that would rewrite
//! what others may have.

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::{ShipStep, ship};

/// The question asking before undoing `step` of `repo`.
fn question(repo: &str, step: ShipStep) -> String {
    match step {
        ShipStep::Push | ShipStep::PushBranch => format!("Undo the push of {repo}?"),
        ShipStep::OpenPr => format!("Close the pull request of {repo}?"),
        ShipStep::Merge => format!("Undo the squash of {repo}?"),
        ShipStep::PushBase => format!("Undo the push of {repo}'s base?"),
        // Never offered (`ship::undo_of`): what went to GitHub stays.
        ShipStep::PushPr | ShipStep::MergePr => format!("Undo what went to {repo}'s pull request?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_undo_dialog_says_what_follows_not_its_question_again() {
        let undos = [
            ship::Undo::ClosePr {
                repo: "shop".into(),
                url: "https://x/pull/7".into(),
            },
            ship::Undo::DeleteBranch {
                repo: "shop".into(),
                sha: None,
            },
        ];
        assert_eq!(
            undos
                .iter()
                .map(|u| u.label("feature/x"))
                .collect::<Vec<_>>()
                .join("\n"),
            "Its pull request closes on GitHub: https://x/pull/7\nfeature/x goes off origin"
        );
    }
}
