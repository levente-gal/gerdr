//! Home setup: make a project's home repository (ADR 0011), for a project
//! already there or a new one, and add a repository to it later (ADR 0022).
//!
//! The flow daemon does all of it (`daemon`): it looks at the folder, and
//! runs every git, `gh`, file write, clone and copy. A client sends what the
//! user chose (`Ask`) and shows where it stands (`Standing`), which the
//! daemon sends every client at each step and keeps in
//! `<data>/home-setup/<project>.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub(crate) mod add;
pub(crate) mod copy;
pub(crate) mod daemon;
#[cfg(feature = "desktop")]
pub(crate) mod desktop;
#[cfg(feature = "desktop")]
pub(crate) mod form;
pub(crate) mod found;
pub(crate) mod steps;

/// What a client asks of a project's home setup. Each is answered at once
/// (`Done` or `Refused`): what takes time comes as a `Standing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Send where it stands.
    Standing,
    /// Read what a setup would do: ends in `Standing::Review`. The project
    /// may not be in the list yet: a new one's is added as it starts.
    Look {
        /// The project's name, as the home's folder and GitHub repository
        /// are named after it.
        name: String,
        /// The folder the home is to be; none: the daemon proposes one.
        folder: Option<PathBuf>,
        /// None: the project's own, as they are found.
        repos: Option<Vec<RepoPlan>>,
    },
    /// Do `plan`, as reviewed.
    Start { plan: Box<Plan> },
    /// Go on from the step that failed; `url`: push to this repository the
    /// user made, in place of one gerdr couldn't make.
    Continue {
        #[serde(default)]
        url: Option<String>,
    },
    /// Add a repository to the home in `home`.
    Add { home: PathBuf, repo: RepoPlan },
    /// Copy these of the files offered (`Standing::Done`).
    Copy { files: Vec<CopyFile> },
    /// Look for files to copy into the fresh clones under `home`
    /// (`Standing::Done` with the offer, none found nor left standing).
    /// Nothing is done while the project has a standing.
    CopyOffer { home: PathBuf },
    /// Start an agent drafting the home's `AGENTS.md` and shared file, for
    /// the user to commit: answered at once, with its pane. `agent` is the
    /// command of one installed. Taken once the setup is done.
    Draft { agent: String },
    /// The user is done with it: drop its standing. Refused while at work.
    Dismiss,
}

/// A repository the home is to hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPlan {
    /// Its folder's name, right under the home.
    pub folder: String,
    pub from: RepoFrom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoFrom {
    /// Already in the home's folder, with this `origin`.
    Here { url: String },
    /// Cloned from a url, or a GitHub `owner/repo`.
    Clone { url: String },
    /// Made empty; `github`: with a private repository there too.
    New { github: Option<Github> },
}

/// A private GitHub repository to make.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Github {
    pub owner: String,
    pub name: String,
}

/// Who the first commit is by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// Something in the home's folder that is neither one of its repositories
/// nor a file the setup writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Right under the home.
    pub name: String,
    pub dir: bool,
    /// Committed; else ignored.
    pub commit: bool,
    /// A repository, or holds one: never committed.
    pub repo: bool,
}

/// A setup, as the user reviews it and the daemon does it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub folder: PathBuf,
    pub repos: Vec<RepoPlan>,
    pub entries: Vec<Entry>,
    /// `.gerdr/project.toml`'s text, as the user left it.
    pub project_toml: String,
    /// `AGENTS.md`'s text, as the user left it.
    pub agents_md: String,
    pub author: Author,
    /// The home's own GitHub repository: none, it stays local.
    pub github: Option<Github>,
}

/// What `Ask::Look` found: the plan it proposes, and what to tell of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub plan: Plan,
    /// The home's `.gitignore`, as `plan` would write it.
    pub gitignore: String,
    /// What of the project the shared file leaves out, a line each: shown,
    /// never committed.
    pub left_out: Vec<String>,
    /// The GitHub owners a repository can be made under, the user first.
    pub owners: Vec<String>,
    /// Why a new folder is proposed, or anything else to know before
    /// starting.
    pub notes: Vec<String>,
}

/// A step of a setup, in the order they are done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// `git init`, on `main`.
    Init,
    /// Clone or make the repository in this folder.
    Repo(String),
    /// Write the home's files.
    Files,
    Commit,
    /// Take `project.toml` into the project's settings: before GitHub, as a
    /// home GitHub refuses stays, local.
    Settings,
    /// Make its GitHub repository.
    Github,
    Push,
}

/// A file to copy from another checkout of the same repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyFile {
    pub from: PathBuf,
    pub to: PathBuf,
    pub ticked: bool,
}

/// Where a project's home setup stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// There is none.
    Idle,
    Looking,
    Review(Box<Review>),
    /// Looking couldn't be done.
    LookFailed {
        why: String,
    },
    Working(Work),
    /// Work's first step not done failed.
    Failed {
        work: Work,
        why: String,
    },
    Done {
        work: Work,
        /// Files to copy into its fresh clones, none once answered.
        offer: Vec<CopyFile>,
    },
}

/// What is being done, and how far it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub plan: Plan,
    /// Add repository's: `plan` has only what it adds.
    pub add: bool,
    /// Every step of it, and whether each is done, in order.
    pub steps: Vec<(Step, bool)>,
}

/// `project`'s home repository: its Home folder, when that is a repository
/// holding others, or one that says it is to.
pub(crate) fn home_of(project: &super::Project) -> Option<PathBuf> {
    let home = super::home::of(project)?;
    let git = |dir: &std::path::Path| dir.join(".git").is_dir();
    if !git(&home) || Some(&home) == crate::home_dir().as_ref() {
        return None;
    }
    let says = matches!(super::shared::read(&home), Ok(Some(file)) if file.home);
    let holds = || {
        (std::fs::read_dir(&home).into_iter().flatten())
            .filter_map(Result::ok)
            .any(|entry| git(&entry.path()))
    };
    (says || holds()).then_some(home)
}

#[cfg(test)]
mod tests {
    use crate::projects::fixtures::{TempDir, project};

    #[test]
    fn a_home_repository_holds_others_or_says_it_will() {
        let tmp = TempDir::new();
        let (home, plain) = (tmp.0.join("home"), tmp.0.join("plain"));
        std::fs::create_dir_all(home.join(".git")).unwrap();
        std::fs::create_dir_all(home.join("api/.git")).unwrap();
        std::fs::create_dir_all(plain.join(".git")).unwrap();
        std::fs::create_dir_all(plain.join(".gerdr")).unwrap();
        assert_eq!(super::home_of(&project(&[&home])), Some(home.clone()));
        assert_eq!(super::home_of(&project(&[&plain])), None);
        let file = plain.join(crate::projects::shared::FILE);
        std::fs::write(file, "name = \"p\"\nhome = true\n").unwrap();
        assert_eq!(super::home_of(&project(&[&plain])), Some(plain.clone()));
        assert_eq!(super::home_of(&project(&[])), None);
    }
}
