//! A project's team settings: `.gerdr/team.toml` in its home folder, in
//! git, so every teammate's gerdr reads the same. Without the file the
//! project is one person's, and nothing team-wide runs: no ready issues
//! from the tracker, no feature records, no runs across the team.
//!
//! Read each time it is needed, from the main checkout: it is small, and
//! a pull that changes it counts at once.

use std::path::Path;

use serde::Deserialize;

/// Where the file is, under a project's home folder.
pub const FILE: &str = ".gerdr/team.toml";

/// A team's settings.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    /// The team's issues: `github:owner/repo` (`github:host/owner/repo`
    /// off github.com), or `linear:<team key>`.
    pub tracker: Tracker,
    /// The label of an issue anyone may start a feature from.
    #[serde(default = "ready_label")]
    pub ready_label: String,
    /// The label an issue gets as someone starts it; on Linear, the
    /// state it moves to.
    #[serde(default = "taken_label")]
    pub taken_label: String,
    /// Whether a shipped feature's record goes into the repository.
    #[serde(default = "yes")]
    pub records: bool,
    /// The architecture review, when the team has one.
    #[serde(default)]
    pub architecture: Option<Architecture>,
}

/// How often the team's architecture review is due, and who is nudged.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Architecture {
    /// Days between two reviews.
    pub every: u32,
    /// The teammate it falls to: their GitHub login, or Linear name.
    pub owner: String,
}

fn ready_label() -> String {
    "ready-for-agent".into()
}

fn taken_label() -> String {
    "in-progress".into()
}

fn yes() -> bool {
    true
}

/// Where a team's issues are.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Tracker {
    GitHub { host: String, slug: String },
    Linear { team: String },
}

impl TryFrom<String> for Tracker {
    type Error = String;

    fn try_from(spec: String) -> Result<Self, String> {
        let bad = || {
            format!(
                "tracker \"{spec}\" is not github:owner/repo, github:host/owner/repo or \
                 linear:<team key>"
            )
        };
        let (kind, place) = spec.split_once(':').ok_or_else(bad)?;
        let parts: Vec<&str> = place.trim().trim_matches('/').split('/').collect();
        let named = |p: &[&str]| {
            p.iter()
                .all(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        };
        match (kind.trim(), &parts[..]) {
            ("github", [owner, repo]) if named(&parts) => Ok(Tracker::GitHub {
                host: "github.com".into(),
                slug: format!("{owner}/{repo}"),
            }),
            ("github", [host, owner, repo]) if named(&parts) => Ok(Tracker::GitHub {
                host: (*host).into(),
                slug: format!("{owner}/{repo}"),
            }),
            ("linear", [team]) if named(&parts) => Ok(Tracker::Linear {
                team: (*team).into(),
            }),
            _ => Err(bad()),
        }
    }
}

/// The team settings in the project home `home`: `None` without the
/// file; an error names the file and what in it is wrong.
pub fn read(home: &Path) -> Result<Option<Team>, String> {
    let path = home.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Couldn't read {}: {err}", path.display())),
    };
    parse(&text)
        .map(Some)
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// Team settings out of `text`, as `team.toml` holds them.
pub fn parse(text: &str) -> Result<Team, String> {
    toml::from_str(text).map_err(|err| err.message().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_team_file_needs_only_its_tracker() {
        let team = parse("tracker = \"github:o/shop\"\n").unwrap();
        assert_eq!(
            team.tracker,
            Tracker::GitHub {
                host: "github.com".into(),
                slug: "o/shop".into()
            }
        );
        assert_eq!(team.ready_label, "ready-for-agent");
        assert_eq!(team.taken_label, "in-progress");
        assert!(team.records);
        assert_eq!(team.architecture, None);
    }

    #[test]
    fn a_team_file_says_it_all() {
        let team = parse(
            "tracker = \"linear:ENG\"\nready_label = \"agent\"\ntaken_label = \"In Progress\"\n\
             records = false\n[architecture]\nevery = 14\nowner = \"alice\"\n",
        )
        .unwrap();
        assert_eq!(team.tracker, Tracker::Linear { team: "ENG".into() });
        assert_eq!(
            (team.ready_label.as_str(), team.taken_label.as_str()),
            ("agent", "In Progress")
        );
        assert!(!team.records);
        assert_eq!(
            team.architecture,
            Some(Architecture {
                every: 14,
                owner: "alice".into()
            })
        );
    }

    #[test]
    fn a_tracker_is_github_or_linear_and_says_what_is_wrong() {
        let gh = |s: &str| Tracker::try_from(s.to_owned());
        assert_eq!(
            gh("github:ghe.example/o/r"),
            Ok(Tracker::GitHub {
                host: "ghe.example".into(),
                slug: "o/r".into()
            })
        );
        for bad in [
            "o/r",
            "github:o",
            "github:o/",
            "gitlab:o/r",
            "linear:",
            "linear:a b",
        ] {
            let err = gh(bad).unwrap_err();
            assert!(err.contains(bad), "{bad}: {err}");
        }
        // A typo in a key is said, not let be.
        let err = parse("tracker = \"github:o/r\"\nready = \"x\"\n").unwrap_err();
        assert!(err.contains("ready"), "{err}");
    }

    #[test]
    fn no_file_is_no_team() {
        let dir = std::env::temp_dir().join(format!("gerdr-team-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".gerdr")).unwrap();
        assert_eq!(read(&dir.join("none")), Ok(None));
        std::fs::write(dir.join(FILE), "tracker = 1\n").unwrap();
        let err = read(&dir).unwrap_err();
        assert!(err.contains("team.toml"), "{err}");
        std::fs::write(dir.join(FILE), "tracker = \"linear:ENG\"\n").unwrap();
        assert!(read(&dir).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
