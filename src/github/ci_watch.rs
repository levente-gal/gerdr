//! The CI of the shown project's repositories, in gerdr: read now and
//! then (see `ci`), shown as a card under each workspace of a repository,
//! notified of when a row finishes. Its pages open in tabs of the
//! workspace whose card was clicked (see `Gerdr::open_page`). A pull
//! request is watched from the tab strip's button while the focused pane
//! shows it.

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub(crate) use desktop::showing;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

use calloop::channel;

use crate::{
    git,
    github::ci::{self, CiState, RepoCi, Subject},
};

/// What a round of reading the CI hands to the event loop: per repository
/// root, its CI or why it couldn't be read.
pub type CiRead = Vec<(PathBuf, Result<RepoCi, String>)>;

/// The repository page `url` is of, lowercase: its scheme, host, owner and
/// name (`https://github.com/cli/cli` of `https://github.com/cli/cli/pull/1`).
fn repo_home(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let path = rest.split(['?', '#']).next()?;
    let mut parts = path.split('/');
    let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
    if [host, owner, name].iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(format!("{scheme}://{host}/{owner}/{name}").to_ascii_lowercase())
}

/// What a tooltip says `state` is.
pub fn ci_state_word(state: CiState) -> &'static str {
    match state {
        CiState::Running => "Running",
        CiState::Passed => "Passed",
        CiState::Failed => "Failed",
        CiState::Unknown => "No runs",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_of_the_repository_its_path_starts_with() {
        let home = Some("https://github.com/cli/cli".to_owned());
        assert_eq!(repo_home("https://github.com/Cli/cli/pull/3"), home);
        assert_eq!(repo_home("https://github.com/cli/cli?tab=x"), home);
        assert_eq!(repo_home("https://github.com/cli/cli"), home);
        assert_eq!(repo_home("https://github.com/cli"), None);
        assert_eq!(repo_home("https://github.com/cli/"), None);
    }
}
