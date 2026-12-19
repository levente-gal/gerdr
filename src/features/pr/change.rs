//! What reviewing and watching pull requests changes in a feature's
//! record, made by the flow daemon (`flow::Act::Pr`): the desktop reads
//! GitHub, moves worktrees and shows what came of it; the daemon keeps it.

use crate::feature::{self, Feature, layout, pr};

/// One change a pull request review makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PrChange {
    /// GitHub has the pull request of repository `key` as `read`: answers
    /// what to tell of it, if anything, and whether it has new commits.
    Read { key: String, read: pr::Remote },
    /// Repositories' worktrees moved to their pull requests' heads:
    /// answers what was logged of each.
    HeadMoved {
        moved: Vec<(String, layout::MovedPr)>,
    },
    /// Its pull requests ended: finish it. Answers what to tell, if it
    /// finished.
    Finish,
    /// Title it `title`: answers its title before.
    Title { title: String },
    /// Projects linked (`made`), repositories joined and pull requests
    /// `pulls` added: answers its title before and now (it follows its
    /// pull requests when they gave it).
    Added {
        made: Vec<(feature::Link, layout::Created)>,
        repos: Vec<feature::Repo>,
        pulls: Vec<pr::PullRef>,
    },
}

/// Title `f` `title`, logged: its title before.
pub(crate) fn retitle(f: &mut Feature, title: &str) -> String {
    let old = std::mem::replace(&mut f.title, title.to_owned());
    f.log(feature::now(), format!("titled \u{201c}{title}\u{201d}"));
    old
}
