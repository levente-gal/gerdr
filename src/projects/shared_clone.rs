//! Clone missing repos (see `shared`): the shared file's repositories that
//! aren't under the home yet are cloned, each in a terminal of a Clone tab
//! of the home's workspace, then set up with the project's `setup` commands
//! for that folder. A failure stays in its terminal while the others go on;
//! once all are done, the workspaces in the cloned folders open.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::shared::{self, Repo, SharedTab};
use crate::panes::desktop::shell_quote;
use crate::ui::toast::Level;
use crate::{Gerdr, WorkspaceKind};

/// The Clone tab's label.
const TAB: &str = "Clone";

/// A Clone tab at work.
pub struct Cloning {
    project: String,
    home: PathBuf,
    /// The tab (`Tab::id`).
    tab: u64,
    /// Each repository's folder, relative to the home, and the file its
    /// script writes its exit status to once done.
    repos: Vec<(PathBuf, PathBuf)>,
    since: Instant,
}

/// A new project's home repository being cloned (see
/// `Gerdr::clone_project`).
pub struct HomeClone {
    name: String,
    url: String,
    folder: PathBuf,
    /// How the clone ended, once it has.
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

/// `repos` whose folder isn't under `home`.
pub fn missing<'a>(home: &Path, repos: &'a [Repo]) -> Vec<&'a Repo> {
    repos
        .iter()
        .filter(|r| !home.join(&r.folder).exists())
        .collect()
}

/// The script that clones `repo` into the folder it runs in, sets it up
/// with `setup` and writes its exit status to `status`.
fn script(repo: &Repo, setup: &[String], status: &Path) -> String {
    let folder = shell_quote(&repo.folder.to_string_lossy());
    let mut steps = vec![format!("git clone -- {} {folder}", shell_quote(&repo.url))];
    steps.push(format!("cd {folder}"));
    steps.extend(
        setup
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
    );
    format!(
        "set -x\n{}\n{{ status=$?; set +x; }} 2>/dev/null\necho \"$status\" > {}\n",
        steps.join(" &&\n"),
        shell_quote(&status.to_string_lossy()),
    )
}

/// A status file's word: `Some(true)` for a script that went through.
fn went_through(status: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(status).ok()?;
    Some(text.trim() == "0")
}

impl Gerdr {
    /// The shown project's shared file's repositories missing under its
    /// home, and that home.
    fn missing_repos(&mut self) -> Option<(PathBuf, Vec<Repo>)> {
        let home = self.sides_home()?;
        let shared = shared::read(&home).ok()??;
        let missing = missing(&home, &shared.repos).into_iter().cloned().collect();
        Some((home, missing))
    }

    /// How many of the shown project's repositories are missing.
    pub(crate) fn missing_repo_count(&mut self) -> usize {
        self.missing_repos().map_or(0, |(_, m)| m.len())
    }

    /// Clone repository `url` into `folder`, off the UI thread (shown in
    /// the tasks panel as git runs), then start project `name` on it and
    /// clone the repositories its shared file lists.
    pub(crate) fn clone_project(&mut self, name: &str, url: &str, folder: PathBuf) {
        if let Some(c) = &self.life.home_clone {
            return self.show_warning(format!("{} is still being cloned", c.url));
        }
        let (Some(parent), Some(leaf)) = (folder.parent(), folder.file_name()) else {
            return self.show_error(format!("Can't clone into {}", folder.display()));
        };
        let (parent, leaf) = (parent.to_path_buf(), leaf.to_string_lossy().into_owned());
        let done = Arc::new(Mutex::new(None));
        let (out, from) = (done.clone(), url.to_owned());
        std::thread::spawn(move || {
            // shortcut: git's network time limit (120 s) holds for the home
            // clone; raise it if big homes time out.
            let args = ["clone", "--", from.as_str(), leaf.as_str()];
            let end = crate::git::runner::run(&parent, &args, crate::git::runner::Reach::Network);
            *out.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(end.map(|_| ()).map_err(String::from));
        });
        let place = crate::sys::paths::tilde(&folder, crate::home_dir().as_deref());
        tracing::info!("cloning {url} into {}", folder.display());
        self.show_notice(format!("Cloning {url} into {place}"));
        self.life.home_clone = Some(HomeClone {
            name: name.to_owned(),
            url: url.to_owned(),
            folder,
            done,
        });
    }

    /// Once the home repository is cloned: start its project, which clones
    /// the rest as it opens (see `open_pending_shared`).
    pub(crate) fn watch_home_clone(&mut self) {
        let end = (self.life.home_clone.as_ref())
            .and_then(|c| c.done.lock().unwrap_or_else(|e| e.into_inner()).take());
        let Some(end) = end else {
            return;
        };
        let Some(c) = self.life.home_clone.take() else {
            return;
        };
        if let Err(why) = end {
            tracing::warn!("cloning {}: {why}", c.url);
            return self.show_error(format!("Couldn't clone {}: {why}", c.url));
        }
        self.life.clone_all = Some(c.folder.clone());
        self.create_project_with(&c.name, Some(c.folder), WorkspaceKind::Project);
    }

    /// Clone the shown project's missing repositories, each in a terminal
    /// of a Clone tab of the home's workspace.
    pub(crate) fn clone_missing_repos(&mut self) {
        let Some(home) = self.sides_home() else {
            return self.show_warning("This project has no shared file now".into());
        };
        self.clone_missing_in(home);
    }

    /// Clone the missing repositories of the shared file in `home`, the
    /// shown project's.
    pub(crate) fn clone_missing_in(&mut self, home: PathBuf) {
        let Some(id) = self.project.clone() else {
            return;
        };
        if let Some(c) = &self.life.shared_clones
            && self.tab_by_id(c.tab).is_some()
        {
            return self.show_notice("Cloning still runs in its Clone tab".into());
        }
        let missing: Vec<Repo> = match shared::read(&home) {
            Ok(Some(file)) => missing(&home, &file.repos).into_iter().cloned().collect(),
            Ok(None) => return self.show_warning("This project has no shared file now".into()),
            Err(err) => return self.show_error(err),
        };
        if missing.is_empty() {
            return self.show_notice("Every repository of the shared file is here".into());
        }
        let dir = crate::projects::data_dir().join("clone");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            return self.show_error(format!("Couldn't make {}: {err}", dir.display()));
        }
        let setups = (self.projects.project(&id)).map(|p| p.workflow.setup.clone());
        let mut rows = Vec::new();
        let mut repos = Vec::new();
        for (n, repo) in missing.iter().enumerate() {
            let name = repo
                .folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let setup = (setups.as_ref()).and_then(|s| s.get(name.as_ref()));
            let status = dir.join(format!("{id}-{n}.status"));
            let path = dir.join(format!("{id}-{n}.sh"));
            let _ = std::fs::remove_file(&status);
            let text = script(repo, setup.map_or(&[][..], Vec::as_slice), &status);
            if let Err(err) = std::fs::write(&path, text) {
                return self.show_error(format!("Couldn't write {}: {err}", path.display()));
            }
            rows.push(vec![format!("sh {}", shell_quote(&path.to_string_lossy()))]);
            repos.push((repo.folder.clone(), status));
        }
        let w = match (self.workspaces.iter()).position(|ws| ws.dir == home) {
            Some(w) => w,
            None => {
                let open = self.new_workspace(
                    home.clone(),
                    WorkspaceKind::from_record(super::Kind::Project),
                );
                self.workspaces.push(open);
                self.workspaces.len() - 1
            }
        };
        let tab = SharedTab {
            label: Some(TAB.into()),
            rows,
        };
        // An earlier run's tab, done: this one takes its place.
        for t in (0..self.workspaces[w].tabs.len()).rev() {
            let tab = &self.workspaces[w].tabs[t];
            if tab.label.as_deref() == Some(TAB)
                && tab.panes.iter().all(|p| self.running_in(p).is_none())
            {
                self.close_tab_in(w, t);
            }
        }
        let before = self.workspaces[w].tabs.len();
        self.open_shared_tab(w, &home, &tab, false);
        let Some(opened) = self.workspaces[w].tabs.get(before) else {
            return self.show_error("The Clone tab didn't open".into());
        };
        let tab = opened.id;
        self.switch_workspace(w);
        self.switch_tab(before);
        self.prune();
        self.projects.save();
        tracing::info!("cloning {} repositories of project {id}", repos.len());
        self.life.shared_clones = Some(Cloning {
            project: id,
            home,
            tab,
            repos,
            since: Instant::now(),
        });
    }

    /// Once each repository of a Clone tab is done: open the workspaces in
    /// those that cloned, and close the tab when all went through.
    pub(crate) fn watch_clones(&mut self) {
        let Some(c) = &self.life.shared_clones else {
            return;
        };
        if self.project.as_deref() != Some(c.project.as_str()) {
            return;
        }
        let gone = self.tab_by_id(c.tab).is_none();
        let ends: Vec<Option<bool>> = c.repos.iter().map(|(_, s)| went_through(s)).collect();
        if !gone && (ends.contains(&None) || c.since.elapsed().as_secs() < 1) {
            return;
        }
        let Some(c) = self.life.shared_clones.take() else {
            return;
        };
        for (_, status) in &c.repos {
            let _ = std::fs::remove_file(status);
            let _ = std::fs::remove_file(status.with_extension("sh"));
        }
        let failed: Vec<String> = (c.repos.iter().zip(&ends))
            .filter(|(_, end)| **end != Some(true))
            .map(|((f, _), _)| f.display().to_string())
            .collect();
        let cloned: Vec<&PathBuf> = (c.repos.iter())
            .map(|(f, _)| f)
            .filter(|f| c.home.join(f).join(".git").exists())
            .collect();
        if let Ok(Some(file)) = shared::read(&c.home) {
            for ws in &file.workspaces {
                if cloned.iter().any(|f| ws.dir.starts_with(f)) && c.home.join(&ws.dir).is_dir() {
                    self.open_shared_workspace(c.home.join(&ws.dir), ws);
                }
            }
        }
        if failed.is_empty() {
            if let Some((w, t)) = self.tab_by_id(c.tab) {
                self.close_tab_in(w, t);
            }
            let names: Vec<String> = cloned.iter().map(|f| f.display().to_string()).collect();
            return self.toast_with(
                format!("Cloned and set up {}", names.join(", ")),
                Level::Success,
                None,
            );
        }
        let text = if gone {
            format!("Not cloned: {}", failed.join(", "))
        } else {
            format!(
                "{} didn't clone or set up: see its Clone tab",
                failed.join(", ")
            )
        };
        tracing::warn!("{text}");
        self.show_error(text);
    }

    /// Where tab `id` is: its workspace and place there.
    fn tab_by_id(&self, id: u64) -> Option<(usize, usize)> {
        (self.workspaces.iter().enumerate())
            .find_map(|(w, ws)| ws.tabs.iter().position(|t| t.id == id).map(|t| (w, t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(folder: &str, url: &str) -> Repo {
        Repo {
            folder: folder.into(),
            url: url.into(),
        }
    }

    #[test]
    fn a_script_clones_sets_up_and_says_how_it_went() {
        let r = repo("services/api", "git@github.com:o/api.git");
        let text = script(
            &r,
            &["uv sync".into(), " ".into(), "npm ci".into()],
            Path::new("/d/s"),
        );
        assert_eq!(
            text,
            "set -x\ngit clone -- git@github.com:o/api.git services/api &&\ncd services/api &&\n\
             uv sync &&\nnpm ci\n{ status=$?; set +x; } 2>/dev/null\necho \"$status\" > /d/s\n"
        );
    }

    #[test]
    fn a_script_runs_and_writes_its_status() {
        let t = crate::chat::live::tests::TempDir::new();
        let status = t.path().join("s");
        // No such url: git fails, and the status says so.
        let r = repo("x", &t.path().join("none").to_string_lossy());
        let path = t.path().join("c.sh");
        std::fs::write(&path, script(&r, &[], &status)).unwrap();
        let ok = std::process::Command::new("sh")
            .arg(&path)
            .current_dir(t.path())
            .output()
            .unwrap();
        assert!(ok.status.success());
        assert_eq!(went_through(&status), Some(false));
        std::fs::write(&status, "0\n").unwrap();
        assert_eq!(went_through(&status), Some(true));
        assert_eq!(went_through(&t.path().join("no")), None);
    }

    #[test]
    fn only_repos_not_there_are_missing() {
        let t = crate::chat::live::tests::TempDir::new();
        std::fs::create_dir(t.path().join("a")).unwrap();
        let repos = [repo("a", "u"), repo("b", "v")];
        let m = missing(t.path(), &repos);
        assert_eq!(m, [&repos[1]]);
    }
}
