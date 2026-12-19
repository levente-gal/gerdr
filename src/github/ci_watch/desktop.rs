//! What a gerdr with a window adds to `ci_watch`.

use super::*;
use crate::Workspace;
use crate::{
    Gerdr, Tab,
    chrome::{CiChip, CiView},
};

impl Gerdr {
    /// Have the daemon read the shown project's GitHub state now (a GitHub
    /// round, ADR 0033): the CI card shows what it reads once it comes.
    pub fn refresh_github(&mut self) {
        if let Some(project) = self.project.clone() {
            self.flow_refresh_github(&project, false);
        }
    }

    /// The Git status was read again: a repository the CI wasn't asked
    /// about (a workspace opened, another project shown) is read now.
    pub fn ci_roots_changed(&mut self) {
        let roots = self.git.roots(&self.workspaces);
        if roots != self.ci.asked {
            self.ci.asked = roots;
            self.refresh_github();
        }
    }

    /// The shown project's GitHub state came: watched pull requests found
    /// closed are watched no more.
    pub(crate) fn ci_came(&mut self) {
        let Some(state) = self.project.as_deref().and_then(|p| self.view.github(p)) else {
            return;
        };
        let closed: Vec<(String, u64)> = (state.ci.values())
            .flat_map(|repo| {
                let key = ci::key(&repo.host, &repo.slug);
                repo.closed.iter().map(move |n| (key.clone(), *n))
            })
            .collect();
        let mut unwatched = false;
        for (key, n) in closed {
            unwatched |= self.unwatch_pr(&key, n);
        }
        if unwatched {
            self.projects.save();
        }
    }

    /// The CI of the shown project's repositories, by root, as last sent
    /// (`GithubState::ci`).
    pub(crate) fn ci_repos(&self) -> Option<&std::collections::BTreeMap<PathBuf, RepoCi>> {
        Some(&self.view.github(self.project.as_deref()?)?.ci)
    }

    /// The CI of the repository workspace `ws` is in, as last read.
    fn ci_of(&self, ws: &Workspace) -> Option<(&Path, &RepoCi)> {
        let root = self.git.status.get(&ws.dir)?.root.as_deref()?;
        Some((root, self.ci_repos()?.get(root)?))
    }

    /// The CI card of workspace `ws`, if its repository has CI to show.
    pub fn ci_view(&self, ws: &Workspace) -> Option<CiView> {
        let (_, repo) = self.ci_of(ws)?;
        let chips: Vec<CiChip> = repo
            .rows
            .iter()
            .map(|row| CiChip {
                label: ci::subject_label(&row.subject),
                state: row.state,
                title: row.title.clone(),
                watched: row.watched,
                group: row.group,
                checks: row
                    .checks
                    .iter()
                    .map(|check| (check.name.clone(), check.state))
                    .collect(),
            })
            .collect();
        (!chips.is_empty() || repo.other_prs > 0).then_some(CiView {
            chips,
            other_prs: repo.other_prs,
        })
    }

    /// The row behind chip `k` of workspace `w`'s CI card, with its
    /// repository.
    pub fn ci_row(&self, w: usize, k: usize) -> Option<(&RepoCi, &ci::CiRow)> {
        let (_, repo) = self.ci_of(self.workspaces.get(w)?)?;
        Some((repo, repo.rows.get(k)?))
    }

    /// The CI of workspace `w`'s repository.
    pub fn ci_repo(&self, w: usize) -> Option<&RepoCi> {
        Some(self.ci_of(self.workspaces.get(w)?)?.1)
    }

    /// The pull request the focused pane shows, if it is one of a
    /// repository whose CI is read: its repository's key and number, and
    /// whether it is watched. `None` too for the user's own, shown anyway.
    pub fn focused_pull_request(&self) -> Option<(String, u64, bool)> {
        let tab = self.tab()?;
        let id = tab.focused_id()?;
        let url = tab
            .panes
            .iter()
            .find(|p| p.id == id)?
            .app_command
            .as_deref()?;
        let (host, slug, n) = ci::pull_request_of(url)?;
        let repo = self.ci_repos()?.values().find(|repo| {
            repo.host.eq_ignore_ascii_case(&host) && repo.slug.eq_ignore_ascii_case(&slug)
        })?;
        let own = repo
            .rows
            .iter()
            .any(|row| row.subject == Subject::Pr(n) && !row.watched);
        let key = ci::key(&repo.host, &repo.slug);
        let watched = self
            .projects
            .ci_watched
            .get(&key)
            .is_some_and(|prs| prs.contains(&n));
        (!own).then_some((key, n, watched))
    }

    /// Watch the CI of the pull request the focused pane shows, or stop
    /// watching it.
    pub fn toggle_watch(&mut self) {
        let Some((key, n, watched)) = self.focused_pull_request() else {
            return;
        };
        if watched {
            self.unwatch(&key, n);
        } else {
            self.projects.ci_watched.entry(key).or_default().insert(n);
            self.projects.save();
            self.show_notice(format!("Watching the CI of #{n}"));
            self.refresh_github();
        }
    }

    /// Stop watching pull request `n` of repository `key`; its chip goes
    /// with the GitHub round this asks for.
    pub fn unwatch(&mut self, key: &str, n: u64) {
        if self.unwatch_pr(key, n) {
            self.projects.save();
        }
        self.refresh_github();
    }

    /// Forget pull request `n` of repository `key` as watched, saying
    /// whether it was.
    fn unwatch_pr(&mut self, key: &str, n: u64) -> bool {
        let watched = &mut self.projects.ci_watched;
        let Some(prs) = watched.get_mut(key) else {
            return false;
        };
        let was = prs.remove(&n);
        if prs.is_empty() {
            watched.remove(key);
        }
        was
    }

    /// Show page `url` in workspace `w`: the tab already showing it, else
    /// one gerdr steers showing a page of the same repository, sent there
    /// (see `web_control`), else a new tab of its own, the workspace shown
    /// either way.
    pub fn open_page(&mut self, w: usize, url: String) {
        let Some(ws) = self.workspaces.get(w) else {
            return;
        };
        let wanted = url.trim_end_matches('/');
        if let Some((t, leaf)) = showing(ws, |page| page == wanted) {
            return self.show_leaf(w, t, leaf);
        }
        if let Some(home) = repo_home(wanted)
            && let Some((t, leaf)) =
                self.steered_page(w, |page| repo_home(page).as_deref() == Some(home.as_str()))
            && self.navigate_web_pane(leaf, &url)
        {
            return self.show_leaf(w, t, leaf);
        }
        self.open_page_in_new_tab(w, url);
    }

    /// Open `url` in a new tab of workspace `w`, even when a tab already
    /// shows it.
    pub fn open_page_in_new_tab(&mut self, w: usize, url: String) {
        let Some(ws) = self.workspaces.get(w) else {
            return;
        };
        let before = (self.active_workspace, ws.active_tab);
        let ws = &mut self.workspaces[w];
        ws.tabs.push(Tab::default());
        ws.active_tab = ws.tabs.len() - 1;
        let t = ws.active_tab;
        self.active_workspace = w;
        if self.launch_into(w, t, None, &url).is_none() {
            // The new tab is gone again: back to what was shown.
            self.active_workspace = before.0;
            if let Some(ws) = self.workspaces.get_mut(w) {
                ws.active_tab = before.1.min(ws.tabs.len().saturating_sub(1));
            }
        }
        self.show_active();
    }

    /// The tab of workspace `w` and the pane in it showing a page `wanted`
    /// takes whose tab gerdr's extension follows (see `web_control`), the
    /// shown tab's first; the page is given without a trailing "/".
    fn steered_page(&self, w: usize, wanted: impl Fn(&str) -> bool) -> Option<(usize, u32)> {
        let ws = self.workspaces.get(w)?;
        let in_tab = |t: usize| {
            ws.tabs.get(t)?.panes.iter().find_map(|p| {
                let page = p.app_command.as_deref()?.trim().trim_end_matches('/');
                (self.web.control.follows(p.id) && wanted(page)).then_some((t, p.id))
            })
        };
        in_tab(ws.active_tab).or_else(|| (0..ws.tabs.len()).find_map(in_tab))
    }

    /// Show the first tab of workspace `w` showing a page of its
    /// repository's, else open the repository's page in a new one.
    pub fn focus_repo_tab(&mut self, w: usize) {
        let Some(web) = self.repo_page(w) else {
            self.show_notice("No GitHub page: the repository has no remote".into());
            return;
        };
        let home = web.trim_end_matches('/').to_ascii_lowercase();
        let of_repo = |page: &str| {
            let page = page.to_ascii_lowercase();
            page.strip_prefix(&home)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
        };
        if let Some((t, leaf)) = self.workspaces.get(w).and_then(|ws| showing(ws, of_repo)) {
            return self.show_leaf(w, t, leaf);
        }
        self.open_page(w, web);
    }

    /// The web page of the repository workspace `w` is in: as its CI was
    /// read, else from its remote (remembered).
    fn repo_page(&mut self, w: usize) -> Option<String> {
        let ws = self.workspaces.get(w)?;
        if let Some((_, repo)) = self.ci_of(ws) {
            return Some(repo.web_url());
        }
        let dir = ws.dir.clone();
        self.git.repo_page(&dir)
    }

    /// Show the page a CI notification links to, in a workspace of its
    /// repository: the shown one if it is, else the first.
    pub fn open_ci_link(&mut self, link: String) {
        let of_link = |w: usize| {
            self.workspaces
                .get(w)
                .and_then(|ws| self.ci_of(ws))
                .is_some_and(|(_, repo)| link.starts_with(&repo.web_url()))
        };
        let w = if of_link(self.active_workspace) {
            Some(self.active_workspace)
        } else {
            (0..self.workspaces.len()).find(|&w| of_link(w))
        };
        match w {
            Some(w) => self.open_page(w, link),
            None => self.show_notice("No workspace of that repository is open".into()),
        }
    }
}

impl crate::state::GitWatch {
    /// The repositories `workspaces` are in, by root.
    fn roots(&self, workspaces: &[Workspace]) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = workspaces
            .iter()
            .filter_map(|ws| self.status.get(&ws.dir)?.root.clone())
            .collect();
        roots.sort();
        roots.dedup();
        roots
    }

    /// The web page of the repository the workspace folder `dir` is in,
    /// from its remote (remembered).
    fn repo_page(&mut self, dir: &Path) -> Option<String> {
        let root = (self.status.get(dir))
            .and_then(|g| g.root.clone())
            .unwrap_or_else(|| dir.to_path_buf());
        self.repo_pages
            .entry(root)
            .or_insert_with_key(|dir| git::web_url(dir))
            .clone()
    }
}

/// The tab of `ws` and the leaf in it showing a page `wanted` takes (or
/// waiting for one), if any; the page is given without a trailing "/".
pub(crate) fn showing(ws: &Workspace, wanted: impl Fn(&str) -> bool) -> Option<(usize, u32)> {
    let same = |command: &Option<String>| {
        command
            .as_deref()
            .is_some_and(|c| wanted(c.trim().trim_end_matches('/')))
    };
    ws.tabs.iter().enumerate().find_map(|(t, tab)| {
        let shown = tab
            .panes
            .iter()
            .find(|p| same(&p.app_command))
            .map(|p| p.id);
        let waiting = || {
            tab.expected
                .iter()
                .find(|e| same(&e.app_command))
                .map(|e| e.pane)
        };
        Some((t, shown.or_else(waiting)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorkspaceKind, git::GitStatus, state::GitWatch};

    #[test]
    fn the_roots_are_the_workspaces_repositories_once_each() {
        let mut git = GitWatch::default();
        let status = |root: &str| GitStatus {
            root: Some(root.into()),
            ..GitStatus::default()
        };
        git.status.insert("/r2/src".into(), status("/r2").into());
        git.status.insert("/r2".into(), status("/r2").into());
        git.status.insert("/r1".into(), status("/r1").into());
        let ws = |dir: &str| Workspace::new(dir.into(), WorkspaceKind::Terminal);
        let workspaces = [ws("/r2/src"), ws("/r1"), ws("/r2"), ws("/none")];
        let roots = git.roots(&workspaces);
        assert_eq!(roots, [PathBuf::from("/r1"), PathBuf::from("/r2")]);
    }

    #[test]
    fn a_repository_page_is_remembered_by_its_root() {
        let mut git = GitWatch::default();
        git.status.insert(
            "/r/src".into(),
            std::sync::Arc::new(GitStatus {
                root: Some("/r".into()),
                ..GitStatus::default()
            }),
        );
        let page = Some("https://github.com/o/r".to_owned());
        git.repo_pages.insert("/r".into(), page.clone());
        git.repo_pages.insert("/plain".into(), None);
        assert_eq!(git.repo_page(Path::new("/r/src")), page);
        // Outside a repository read, the folder stands for it.
        assert_eq!(git.repo_page(Path::new("/plain")), None);
    }
}
