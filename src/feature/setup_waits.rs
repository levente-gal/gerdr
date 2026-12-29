//! Setup waits: the work of a feature that starts once its setup ends, kept
//! in its record so it goes on after the flow daemon restarts (ADR 0045).
//! `flow::stages::after_setup` adds to them and starts them.

use serde::{Deserialize, Serialize};

use super::{Feature, Stage, Status, verify::Scope};

/// Work that can wait for a setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// The Build agent's start.
    Build,
    /// Verify's checks, these of them.
    Checks(Scope),
    /// The sandbox's start.
    Sandbox,
}

/// What waits for a feature's setup: each kind once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupWaits {
    /// Its Build agent starts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub build: bool,
    /// Its checks run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<ChecksWait>,
    /// Its sandbox starts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    /// Repositories that joined while a setup ran, by `Repo::key`: they are
    /// set up after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joined: Vec<String>,
}

/// Verify's checks waiting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecksWait {
    /// Which of them.
    pub scope: Scope,
    /// The setup they waited for failed: they run once one works.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

impl SetupWaits {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether its checks wait for a setup to end, not held by a failed one.
    pub fn checks_wait(&self) -> bool {
        self.checks.as_ref().is_some_and(|c| !c.held)
    }

    /// Whether a failed setup holds its checks.
    pub fn checks_held(&self) -> bool {
        self.checks.as_ref().is_some_and(|c| c.held)
    }

    /// `work` waits too. Checks asked for join those that wait.
    pub fn add(&mut self, work: Work) {
        match work {
            Work::Build => self.build = true,
            Work::Sandbox => self.sandbox = true,
            Work::Checks(asked) => {
                let scope = match (self.checks.take().map(|c| c.scope), asked) {
                    (None, asked) => asked,
                    (Some(Scope::Only(mut all)), Scope::Only(more)) => {
                        for key in more {
                            if !all.contains(&key) {
                                all.push(key);
                            }
                        }
                        Scope::Only(all)
                    }
                    _ => Scope::All,
                };
                self.checks = Some(ChecksWait { scope, held: false });
            }
        }
    }

    /// Nothing of `work`'s kind waits now: whether some did.
    pub fn end(&mut self, work: &Work) -> bool {
        match work {
            Work::Build => std::mem::take(&mut self.build),
            Work::Checks(_) => self.checks.take().is_some(),
            Work::Sandbox => std::mem::take(&mut self.sandbox),
        }
    }
}

impl Feature {
    /// Forget the waits that no longer apply: whether there were any. The
    /// Build agent and the checks belong to their stage, and nothing starts
    /// on a feature that isn't open.
    pub fn drop_stale_waits(&mut self) -> bool {
        let was = self.setup_waits.clone();
        if self.status != Status::Open {
            self.setup_waits = SetupWaits::default();
        } else if !was.is_empty() {
            let at = self.current();
            self.setup_waits.build &= at == Some(Stage::Build);
            self.setup_waits
                .checks
                .take_if(|_| at != Some(Stage::Verify));
        }
        self.setup_waits != was
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(names: &[&str]) -> Scope {
        Scope::Only(names.iter().map(|n| ("api".into(), (*n).into())).collect())
    }

    #[test]
    fn checks_asked_for_join_those_that_wait_and_a_full_run_wins() {
        let mut waits = SetupWaits::default();
        let scope = |w: &SetupWaits| w.checks.clone().unwrap().scope;
        waits.add(Work::Checks(only(&["a"])));
        waits.add(Work::Checks(only(&["b", "a"])));
        assert_eq!(scope(&waits), only(&["a", "b"]));
        waits.add(Work::Checks(Scope::All));
        waits.add(Work::Checks(only(&["a"])));
        assert_eq!(scope(&waits), Scope::All);
    }

    #[test]
    fn waits_go_with_their_stage_and_with_the_feature() {
        let all = SetupWaits {
            build: true,
            checks: Some(ChecksWait::default()),
            sandbox: true,
            joined: vec!["api".into()],
        };
        let mut f = crate::features::fixtures::feature("a", Vec::new(), 4);
        f.setup_waits = all.clone();
        assert!(f.drop_stale_waits());
        assert!(!f.setup_waits.build && f.setup_waits.checks.is_some());
        assert!(f.setup_waits.sandbox && !f.drop_stale_waits());
        f.status = Status::Abandoned;
        assert!(f.drop_stale_waits());
        assert!(f.setup_waits.is_empty());
    }

    #[test]
    fn waits_are_read_back_as_kept_and_none_leave_no_trace() {
        let mut f = crate::features::fixtures::feature("a", Vec::new(), 4);
        assert!(!serde_json::to_string(&f).unwrap().contains("setup_waits"));
        f.setup_waits.add(Work::Checks(only(&["a"])));
        let back: Feature = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(back.setup_waits, f.setup_waits);
    }
}
