//! The checks only one feature runs, and those it skips of what it borrows
//! from its projects: `Feature::checks` and `skip_checks`, in its record and
//! not in a project's settings. Verify's page asks for the first in a dialog
//! (`finding_dialog`'s), a line each; a check's card there skips it.
//!
//! What is changed applies from the next run: nothing runs here.

#[cfg(feature = "desktop")]
mod desktop;

use std::collections::BTreeMap;

use crate::{
    feature::{Feature, verify::FEATURE_KEY},
    features::record_change::RecordChange,
};

type Checks = BTreeMap<String, Vec<String>>;

/// How a feature's own checks stood before a change, for its Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Before {
    project: String,
    slug: String,
    checks: Checks,
    skip: Checks,
}

impl Before {
    fn of(feature: &Feature) -> Self {
        Self {
            project: feature.project.clone(),
            slug: feature.slug.clone(),
            checks: feature.checks.clone(),
            skip: feature.skip_checks.clone(),
        }
    }
}

/// The change that skips the check `command` `feature` borrows for
/// `repo`, or stops skipping it, from its next run.
pub(crate) fn skip_change(
    feature: &Feature,
    repo: &str,
    command: &str,
    skip: bool,
) -> RecordChange {
    let mut now = feature.skip_checks.clone();
    set_skipped(&mut now, repo, command, skip);
    RecordChange::Checks {
        checks: feature.checks.clone(),
        skip: now,
    }
}

/// Make `skips` say whether the check `command` of `repo` is skipped. A
/// repository with none left has no entry.
fn set_skipped(skips: &mut Checks, repo: &str, command: &str, skip: bool) {
    let of = skips.entry(repo.to_owned()).or_default();
    of.retain(|c| c.trim() != command);
    if skip {
        of.push(command.to_owned());
    }
    if of.is_empty() {
        skips.remove(repo);
    }
}

/// `checks`, a line each: its repository, then its command; one in the
/// feature's folder is its command alone.
fn to_lines(checks: &Checks) -> String {
    let lines: Vec<String> = (checks.iter())
        .flat_map(|(repo, commands)| {
            commands.iter().map(move |command| {
                let command = command.trim().replace('\n', " ");
                match repo.as_str() {
                    FEATURE_KEY => command,
                    repo => format!("{repo}: {command}"),
                }
            })
        })
        .collect();
    lines.join("\n")
}

/// The checks `text` lists, as `to_lines` writes them, for a feature of
/// `repos`; else why not, for a toast. A command that reads as a
/// repository's, of one that isn't there, is taken for a slip.
fn from_lines(text: &str, repos: &[String]) -> Result<Checks, String> {
    let mut checks = Checks::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let of = (repos.iter())
            .filter_map(|repo| Some((repo, line.strip_prefix(repo.as_str())?.strip_prefix(':')?)))
            // A linked project's `web:api` goes before `web`.
            .max_by_key(|(repo, _)| repo.len());
        let (repo, command) = match of {
            Some((repo, command)) => (repo.as_str(), command.trim()),
            None => match line.split_once(": ") {
                Some((repo, _)) if !repo.contains(char::is_whitespace) => {
                    return Err(format!("The feature has no repository {repo}"));
                }
                _ => (FEATURE_KEY, line),
            },
        };
        if !command.is_empty() {
            let of = checks.entry(repo.to_owned()).or_default();
            of.push(command.to_owned());
        }
    }
    Ok(checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skip_goes_by_the_commands_words_and_leaves_no_empty_list() {
        let mut skips = BTreeMap::new();
        set_skipped(&mut skips, "api", "slow", true);
        set_skipped(&mut skips, "api", "slow", true);
        set_skipped(&mut skips, "api", "fast", true);
        assert_eq!(skips["api"], ["slow", "fast"]);
        set_skipped(&mut skips, "api", "slow", false);
        assert_eq!(skips["api"], ["fast"]);
        set_skipped(&mut skips, "api", "fast", false);
        assert!(skips.is_empty());
        set_skipped(&mut skips, "web", "never", false);
        assert!(skips.is_empty());
    }

    #[test]
    fn checks_go_to_lines_and_back() {
        let repos = ["api".to_owned(), "web".to_owned(), "web:api".to_owned()];
        let text = "./e2e.sh http://x: y\n\n api: cargo test -- a::b \nweb:api: make\napi:npm t";
        let checks = from_lines(text, &repos).unwrap();
        assert_eq!(checks[FEATURE_KEY], ["./e2e.sh http://x: y"]);
        assert_eq!(checks["api"], ["cargo test -- a::b", "npm t"]);
        assert_eq!(checks["web:api"], ["make"]);
        assert_eq!(from_lines(&to_lines(&checks), &repos).unwrap(), checks);
        assert!(from_lines("", &repos).unwrap().is_empty());
        // A name misspelt isn't run as a command.
        assert!(from_lines("apu: cargo test", &repos).is_err());
    }
}
