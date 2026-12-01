//! What linking projects and moving context repositories decide apart
//! from `Gerdr`: the shell (`gerdr_dialog`) saves, says and sets up as the
//! outcomes say.

use super::*;

impl Feature {
    /// Take in the projects linked (`made`) and the repositories joined:
    /// logged, held. Returns the keys of the repositories joined and the
    /// ignore files linking changed.
    pub(super) fn linked(
        &mut self,
        now: u64,
        made: Vec<(feature::Link, Created)>,
        repos: Vec<Repo>,
    ) -> (Vec<String>, Vec<PathBuf>) {
        let mut ignores = Vec::new();
        let mut joined = repos;
        for (link, created) in made {
            self.log(now, format!("linked project {}", link.project));
            self.links.push(link);
            ignores.extend(created.ignores);
            joined.extend(created.repos);
        }
        let keys: Vec<String> = joined.iter().map(Repo::key).collect();
        for key in &keys {
            self.log(now, format!("linked {key}"));
        }
        self.insert_repos(joined);
        (keys, ignores)
    }

    /// Stop offering context repository `key` to agents: noted removed and
    /// logged. Returns it, for the shell's Undo; `None` if it isn't context.
    pub(super) fn drop_context(&mut self, now: u64, key: &str) -> Option<feature::ContextRepo> {
        let repo = self.context.iter().find(|c| c.key() == key).cloned()?;
        self.context.retain(|c| c.key() != key);
        self.note_removed(repo.project.clone(), repo.name.clone(), now);
        self.log(now, format!("removed {key} from context"));
        Some(repo)
    }

    /// Undo `drop_context`. False when the feature has held the repository
    /// since: that is more, so it stays.
    pub(super) fn restore_context(&mut self, now: u64, repo: feature::ContextRepo) -> bool {
        let key = repo.key();
        if self.repo(&key).is_some() {
            return false;
        }
        self.log(now, format!("added {key} as context"));
        self.add_context(repo);
        true
    }
}
