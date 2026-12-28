//! Clone missing repos (see `shared`): the shared file's repositories that
//! aren't under the home yet are cloned, each in a terminal of a Clone tab
//! of the home's workspace, then set up with the project's `setup` commands
//! for that folder. A failure stays in its terminal while the others go on;
//! once all are done, the workspaces in the cloned folders open.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::clones::{self, missing, script, went_through};
use super::opening::{Opening, Work};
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

/// A new project's home repository being cloned, in a Clone tab of a
/// terminal workspace on the folder it goes into (see
/// `Gerdr::clone_project`), so ssh can ask for a passphrase.
pub struct HomeClone {
    /// The project it is cloned for.
    project: String,
    url: String,
    folder: PathBuf,
    /// The file its script writes its exit status to.
    status: PathBuf,
    /// The Clone tab (`Tab::id`), once open.
    tab: Option<u64>,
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

    /// Start project `name` for repository `url`, cloned into `folder` in
    /// a terminal once it shows (see `HomeClone`); once cloned, the project
    /// takes its shared file and clones the repositories it lists.
    pub(crate) fn clone_project(&mut self, name: &str, url: &str, folder: PathBuf) {
        // One whose tab was closed gives way.
        if let Some(c) = &self.life.home_clone
            && c.tab.is_some_and(|t| self.tab_by_id(t).is_some())
        {
            return self.show_warning(format!("{} is still being cloned", c.url));
        }
        if folder.parent().is_none() || folder.file_name().is_none() {
            return self.show_error(format!("Can't clone into {}", folder.display()));
        }
        let id = self.add_project(name);
        let url = url.to_owned();
        self.open(Opening::with(&id, vec![Work::Clone { url, folder }]).created());
    }

    /// Clone repository `url`, the home of project `id`, just shown, into
    /// `folder`: a terminal workspace opens on the folder it goes into, for
    /// its Clone tab.
    pub(crate) fn start_home_clone(&mut self, id: &str, url: String, folder: PathBuf) {
        let (Some(parent), Some(leaf)) = (folder.parent(), folder.file_name()) else {
            return;
        };
        let (parent, leaf) = (parent.to_path_buf(), PathBuf::from(leaf));
        let dir = crate::projects::data_dir().join("clone");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            return self.show_error(format!("Couldn't make {}: {err}", dir.display()));
        }
        let status = dir.join(format!("{id}-home.status"));
        let _ = std::fs::remove_file(&status);
        let repo = Repo {
            folder: leaf,
            url: url.clone(),
        };
        let path = status.with_extension("sh");
        if let Err(err) = std::fs::write(&path, script(&repo, &[], &status)) {
            return self.show_error(format!("Couldn't write {}: {err}", path.display()));
        }
        tracing::info!("cloning {url} into {} for project {id}", folder.display());
        self.life.home_clone = Some(HomeClone {
            project: id.to_owned(),
            url,
            folder,
            status,
            tab: None,
        });
        self.open_terminal(parent);
    }

    /// The home clone's project shown: open its Clone tab, then once the
    /// clone is done, close the workspace it ran in and start the project
    /// from the clone (see `open_shared_home`).
    pub(crate) fn watch_home_clone(&mut self) {
        let Some(c) = &self.life.home_clone else {
            return;
        };
        if self.project.as_deref() != Some(c.project.as_str()) {
            return;
        }
        let Some(tab) = c.tab else {
            return self.open_home_clone_tab();
        };
        let gone = self.tab_by_id(tab).is_none();
        let end = went_through(&c.status);
        if end.is_none() && !gone {
            return;
        }
        let Some(c) = self.life.home_clone.take() else {
            return;
        };
        for ext in ["status", "sh", "pid"] {
            let _ = std::fs::remove_file(c.status.with_extension(ext));
        }
        if end != Some(true) {
            let text = if gone {
                format!("Not cloned: {}", c.url)
            } else {
                format!("Couldn't clone {}: see its Clone tab", c.url)
            };
            tracing::warn!("{text}");
            return self.show_error(text);
        }
        // Opened only to clone in: it goes, unless the user runs something
        // there now.
        if let Some((w, _)) = self.tab_by_id(tab) {
            let panes = self.workspaces[w].tabs.iter().flat_map(|t| &t.panes);
            if panes.into_iter().all(|p| self.running_in(p).is_none()) {
                self.close_workspace_now(w);
            }
        }
        match shared::read(&c.folder) {
            Ok(Some(file)) => {
                self.name_from_file(&c.project, &c.folder, &file.name);
                self.take_shared(&c.project, &file);
                let clone = !missing(&c.folder, &file.repos).is_empty();
                self.open_shared_home(&c.project, &c.folder, clone);
                // Its file opens nothing: the clone itself.
                let home = crate::sys::fs::canonical(&c.folder).unwrap_or(c.folder);
                if !clone && !self.workspaces.iter().any(|ws| ws.dir.starts_with(&home)) {
                    self.open_project(home);
                }
            }
            Ok(None) => self.open_project(c.folder),
            Err(err) => {
                tracing::warn!("{err}");
                self.show_error(err);
                self.open_project(c.folder);
            }
        }
    }

    /// Name project `id`, cloned into `folder`, as its shared file does
    /// (`name`), unless the user named it (it isn't the folder's name) or
    /// another project has that name. Its id stays: changing it would stop
    /// what runs.
    fn name_from_file(&mut self, id: &str, folder: &Path, name: &str) {
        let name = name.trim();
        let auto = folder.file_name().map(|f| f.to_string_lossy().into_owned());
        let Some(project) = self.projects.project(id) else {
            return;
        };
        if name.is_empty() || name == project.name || Some(&project.name) != auto.as_ref() {
            return;
        }
        let taken = (self.projects.projects.iter())
            .any(|p| p.id != id && p.name.trim().eq_ignore_ascii_case(name));
        if taken {
            return tracing::info!("project {id} keeps its name: another is named {name}");
        }
        self.rename_project(id, name);
    }

    /// Open the home clone's Clone tab in the workspace on the folder it
    /// goes into, once that is open.
    fn open_home_clone_tab(&mut self) {
        let Some(c) = &self.life.home_clone else {
            return;
        };
        let parent = c.folder.parent().map(Path::to_path_buf).unwrap_or_default();
        let canon = crate::sys::fs::canonical(&parent).unwrap_or(parent.clone());
        let Some(w) = (self.workspaces.iter()).position(|ws| ws.dir == parent || ws.dir == canon)
        else {
            return;
        };
        let rows = vec![vec![format!(
            "sh {}",
            shell_quote(&c.status.with_extension("sh").to_string_lossy())
        )]];
        let label = Some(TAB.into());
        let before = self.workspaces[w].tabs.len();
        self.open_shared_tab(w, &parent, &SharedTab { label, rows }, false);
        let Some(tab) = self.workspaces[w].tabs.get(before).map(|t| t.id) else {
            return self.show_error("The Clone tab didn't open".into());
        };
        self.switch_workspace(w);
        self.switch_tab(before);
        if let Some(c) = &mut self.life.home_clone {
            c.tab = Some(tab);
        }
    }

    /// Clone the shown project's missing repositories, each in a terminal
    /// of a Clone tab of the home's workspace.
    pub(crate) fn clone_missing_repos(&mut self) {
        let Some(id) = self.project.clone() else {
            return;
        };
        let home = self.shown_home().map(|(home, _)| home);
        self.clone_missing_in(&id, home, None);
    }

    /// Clone the missing repositories of project `id`'s shared file in
    /// `home`, its home, as its project press plan says (`press::clone`):
    /// only the shown project's, once a question listing what that runs
    /// was said yes to; `seen` is the `clones::digest` of the one said yes
    /// to. No toast: its Clone tab shows.
    pub(crate) fn clone_missing_in(&mut self, id: &str, home: Option<PathBuf>, seen: Option<&str>) {
        use crate::projects::press::{self, Press};
        let Some(project) = self.projects.project(id) else {
            return;
        };
        let found = clones::found(home.as_deref(), project);
        let here = self.project.as_deref() == Some(id);
        match press::clone(&self.project_sees(project), here, &found, seen) {
            Press::Refused(why) => return self.show_warning(why),
            Press::Ask {
                title, body, go, seen, ..
            } => {
                let then = crate::ui::confirm::Then::CloneMissing {
                    id: id.to_owned(),
                    home: home.unwrap_or_default(),
                    seen,
                };
                return self.ask(title, body, go, then);
            }
            Press::Go { .. } => {}
        }
        let (Some(home), clones::Found::Repos(to_clone)) = (home, found) else {
            return;
        };
        let id = id.to_owned();
        let dir = crate::projects::data_dir().join("clone");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            return self.show_error(format!("Couldn't make {}: {err}", dir.display()));
        }
        let mut rows = Vec::new();
        let mut repos = Vec::new();
        for (n, (repo, setup)) in to_clone.iter().enumerate() {
            let status = dir.join(format!("{id}-{n}.status"));
            let path = dir.join(format!("{id}-{n}.sh"));
            let _ = std::fs::remove_file(&status);
            let text = script(repo, setup, &status);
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

    /// Whether a Clone tab clones project `id`'s repositories.
    pub(crate) fn clones_in_tab(&self, id: &str) -> bool {
        (self.life.shared_clones.as_ref())
            .is_some_and(|c| c.project == id && self.tab_by_id(c.tab).is_some())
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
            for ext in ["status", "sh", "pid"] {
                let _ = std::fs::remove_file(status.with_extension(ext));
            }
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
            self.offer_copies(&c.project, &c.home);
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
