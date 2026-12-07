//! What taking repositories out of a feature, and removing a feature,
//! decide apart from `Gerdr`: the shell (`gerdr_ship`) names the
//! repositories, saves, says and probes as the outcomes say.

use super::*;

/// What taking repositories out of a feature did, by key: those gone,
/// those that failed and why, and the pull requests left out with them.
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(super) struct Removed {
    pub(super) gone: Vec<String>,
    pub(super) failed: Vec<(String, String)>,
    pub(super) left_out: Vec<String>,
}

/// What the confirm dialog before removing a feature's worktrees says.
pub(super) struct RemovalQuestion {
    pub(super) question: String,
    pub(super) go: &'static str,
    pub(super) lines: Vec<String>,
    pub(super) abandon: bool,
}

impl Feature {
    /// Why repositories `keys`, called `named`, can't leave this feature,
    /// whatever they hold: busy first, then shipped, then what
    /// `removal_refusal` says. The folders in use are the shell's to check.
    pub(super) fn repos_refusal(
        &self,
        keys: &[String],
        busy: bool,
        to_context: bool,
        named: &str,
    ) -> Option<String> {
        let title = &self.title;
        if busy {
            return Some(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        if !linkable(self) {
            return Some(format!(
                "\u{201c}{title}\u{201d} has shipped; its repositories can't change now"
            ));
        }
        let why = layout::removal_refusal(self, keys)?;
        Some(match to_context {
            true => format!("Can't make {named} context only: {why}"),
            false => format!("Can't remove {named}: {why}"),
        })
    }

    /// Repositories were taken out, or not, as `results` say: those gone
    /// leave it, kept as context when `to_context`, and logged.
    pub(super) fn repos_removed(
        &mut self,
        now: u64,
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    ) -> Removed {
        let mut removed = Removed {
            gone: Vec::new(),
            failed: Vec::new(),
            left_out: Vec::new(),
        };
        for (key, result) in results {
            match result {
                Ok(()) => removed.gone.push(key),
                Err(why) => removed.failed.push((key, why)),
            }
        }
        for key in &removed.gone {
            let held = self.repo(key).cloned().filter(|_| to_context);
            removed
                .left_out
                .extend(self.pull_of(key).map(|p| p.url.clone()));
            drop_repo(self, key, now);
            match held {
                Some(repo) => {
                    self.add_context(feature::ContextRepo {
                        name: repo.name,
                        main: repo.main,
                        project: repo.project,
                    });
                    self.log(now, format!("made {key} context only"));
                }
                None => self.log(now, format!("removed {key}")),
            }
        }
        removed
    }

    /// What to ask before removing this feature's worktrees, with `losses`
    /// going with them: an open feature is abandoned, a done one loses only
    /// its worktrees. The shell adds the workspace's line and the last.
    pub(super) fn removal_question(&self, losses: &[String]) -> RemovalQuestion {
        let title = &self.title;
        let abandon = self.status != Status::Done;
        let what = worktrees_words(self);
        let (question, go) = match abandon {
            true => (format!("Abandon \u{201c}{title}\u{201d}?"), "Abandon"),
            false => (
                format!("Remove the {what} of \u{201c}{title}\u{201d}?"),
                "Remove",
            ),
        };
        // Each on a line of its own: the dialog cuts a line to its width.
        // Abandoned, what they have is kept to come back with it.
        let lines = match abandon {
            true => vec![format!("Its {what} go; commits and changes are kept")],
            false => vec![removal_body(what, losses)],
        };
        RemovalQuestion {
            question,
            go,
            lines,
            abandon,
        }
    }
}
