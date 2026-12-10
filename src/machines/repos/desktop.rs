//! What a gerdr with a window adds to `repos`.

use super::*;
use crate::{Gerdr, feature::Status, features::Done};

impl Gerdr {
    /// The repositories the open project uses here, and those of the features
    /// other machines write that aren't here under the names they come as.
    fn project_repos(&self, project: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
        // A repository itself: a feature's worktree (`.git` a file) is one of
        // its, not another to pair.
        let is_repo = |dir: &Path| dir.join(".git").is_dir();
        let mut used: BTreeSet<PathBuf> = (self.workspaces.iter())
            .map(|ws| ws.dir.clone())
            .filter(|dir| is_repo(dir))
            .collect();
        let open = |f: &&crate::feature::Feature| f.status == Status::Open;
        let mains = |f: &crate::feature::Feature| -> Vec<PathBuf> {
            (f.repos.iter().map(|r| r.main.clone()))
                .chain(f.context.iter().map(|c| c.main.clone()))
                .collect()
        };
        for feature in self
            .view
            .features
            .all
            .get(project)
            .into_iter()
            .flatten()
            .filter(open)
        {
            used.extend(mains(feature).into_iter().filter(|dir| is_repo(dir)));
        }
        let seen: BTreeSet<PathBuf> = (self.viewed_of(project).iter())
            .filter(open)
            .flat_map(mains)
            .filter(|dir| !is_repo(dir))
            .collect();
        (used.into_iter().collect(), seen.into_iter().collect())
    }

    /// Now and then: on each machine connected, look for the open project's
    /// repositories under other names, once for what the project uses.
    pub(crate) fn same_repos_tick(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let (used, seen) = self.project_repos(&project);
        if used.is_empty() && seen.is_empty() {
            return;
        }
        let asked: Vec<PathBuf> = used.iter().chain(&seen).cloned().collect();
        let ids: Vec<String> = (self.machines.links.values())
            .filter_map(|link| link.work.as_ref())
            .map(|work| work.id.clone())
            .collect();
        for id in ids {
            let key = (id.clone(), project.clone());
            if self.machines.repos_looked.get(&key) == Some(&asked) {
                continue;
            }
            let (Some(work), Some(paths)) =
                (self.machines.work_of(&id), self.machine_paths(&id, None))
            else {
                continue;
            };
            let look = Look {
                reach: work.reach(),
                home_there: work.info.site.home.clone(),
                paths,
                used_here: used.clone(),
                seen: seen.clone(),
            };
            self.machines.repos_looked.insert(key, asked.clone());
            let project = project.clone();
            self.feature_work(None, move |_| Done::SameRepos {
                id,
                project,
                result: look.go(),
            });
        }
    }

    /// A look for the project's repositories on machine `id` ended: what it
    /// paired goes into the project's file, and the user hears of it.
    pub(crate) fn same_repos_found(
        &mut self,
        id: &str,
        project: &str,
        result: Result<Paired, String>,
    ) {
        let name = self.machines.machine_name(id);
        let paired = match result {
            Ok(paired) => paired,
            Err(why) => {
                tracing::warn!("{project}: looking for its repositories on {name}: {why}");
                return;
            }
        };
        let home_here = crate::home_dir()
            .map(|h| h.to_string_lossy().into_owned())
            .unwrap_or_default();
        let home_there = (self.machines.work_of(id))
            .map(|w| w.info.site.home.clone())
            .unwrap_or_default();
        let known = (self.projects.project(project))
            .and_then(|p| p.workflow.machine_folders.get(&name))
            .cloned()
            .unwrap_or_default();
        let new: Vec<(String, String)> = (paired.pairs.into_iter())
            .filter(|(here, _)| !known.contains_key(here))
            .collect();
        if !new.is_empty() {
            if self.projects.file_changed(project) {
                // Asked again once the file is read back.
                self.machines
                    .repos_looked
                    .remove(&(id.to_owned(), project.to_owned()));
                self.show_warning(format!(
                    "The project's file changed outside gerdr: reload it, and gerdr pairs its repositories on {name} again"
                ));
                return;
            }
            if let Some(p) = self.projects.project_mut(project) {
                let folders = p.workflow.machine_folders.entry(name.clone()).or_default();
                folders.extend(new.iter().cloned());
            }
            let said: Vec<String> = (new.iter())
                .map(|(here, there)| {
                    format!(
                        "{} is {}",
                        tilde(here, &home_here),
                        tilde(there, &home_there)
                    )
                })
                .collect();
            tracing::info!("{project}: paired on {name}: {new:?}");
            if self.projects.save_projects(&[project.to_owned()]) {
                self.show_success(format!(
                    "Same repositories on {name}: {}. Kept on the Project tab of its settings",
                    said.join(", ")
                ));
            } else {
                self.show_error(format!(
                    "Same repositories on {name} ({}) couldn't be saved in the project's file",
                    said.join(", ")
                ));
            }
        }
        for (folder, many) in paired.unsure {
            let list: Vec<String> = many.iter().map(|p| tilde(p, &home_there)).collect();
            tracing::info!("{project}: more than one clone of {folder} on {name}: {many:?}");
            self.show_warning(format!(
                "{} has more than one clone on {name} ({}): name one on the Project tab of its settings",
                tilde(&folder, &home_here),
                list.join(", ")
            ));
        }
    }
}
