//! The checkout dialog over everything: whether a worktree's untracked
//! files come along when its branch is checked out in the main worktree
//! (see `crate::git::worktrees::checkout`).

#[cfg(feature = "desktop")]
mod desktop;

use super::{Rect, font_size, line};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// The buttons' labels: Cancel, Leave behind, Bring along.
const BUTTONS: [&str; 3] = ["Cancel", "Leave behind", "Bring along"];
/// A file's row, the gap between rows, and the room between the last and
/// the buttons.
fn row_px() -> i32 {
    line(font_size(), 9)
}
const ROW_GAP: i32 = 2;
const ROWS_END: i32 = 16;
/// How far a row's text sits in from the row's left edge.
const ROW_INSET: i32 = 6;
/// The gap between a path and what is said after it.
const TAG_GAP: i32 = 12;
/// The room kept above and below the dialog on a short output.
const MARGIN: i32 = 40;
/// The most rows it shows; past them the last says how many more.
const MAX_ROWS: usize = 12;

/// What the checkout dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutView {
    /// The branch checked out.
    pub branch: String,
    /// The main worktree's folder's name, and the worktree's.
    pub main: String,
    pub worktree: String,
    /// The untracked files and folders, in git's order.
    pub rows: Vec<CheckoutRow>,
    /// Some can come along: the main worktree has nothing at their path.
    pub can_bring: bool,
    /// The selected button: 0 Cancel, 1 Leave behind, 2 Bring along.
    pub selected: usize,
    /// The button under the pointer.
    pub hover: Option<usize>,
}

/// An untracked file or folder of the checkout dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutRow {
    /// From the worktree's top folder; a folder ends in `/`.
    pub path: String,
    /// The untracked files in a folder.
    pub files: usize,
    /// It is a symbolic link.
    pub link: bool,
    /// The main worktree has something at its path already.
    pub clash: bool,
}

/// Where the parts of the checkout dialog go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutLayout {
    pub panel: Rect,
    pub title: Rect,
    pub body: Rect,
    /// One per row that fits, from the first; when not all do, the last
    /// says how many more there are.
    pub rows: Vec<Rect>,
    /// Cancel, Leave behind, Bring along.
    pub buttons: Vec<Rect>,
}

/// What is said after a row's path, dimmed: how many files a folder
/// holds, and that it is a link.
fn tag(row: &CheckoutRow) -> String {
    let mut tags = Vec::new();
    if row.path.ends_with('/') {
        let files = if row.files == 1 { "file" } else { "files" };
        tags.push(format!("{} {files}", row.files));
    }
    if row.link {
        tags.push("link".to_owned());
    }
    tags.join(" \u{b7} ")
}
