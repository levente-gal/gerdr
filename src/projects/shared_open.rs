//! Starting a project from its shared file (see `shared`): a new project
//! made on a folder holding `.gerdr/project.toml` takes the file's start
//! and stop commands, tickets and workflow keys, and once shown opens its
//! workspaces with their tabs, each laid out as the file's rows say.

use std::path::{Path, PathBuf};

use super::shared::{self, SHELL, Shared, SharedTab, SharedWorkspace, ZED};
use crate::{Expected, Gerdr, TOP_RATIO, Tab, WorkspaceKind, panes::layout::Dir};

/// What a leaf of a shared tab shows.
#[derive(Debug, PartialEq, Eq)]
enum Leaf<'a> {
    Zed,
    Page(&'a str),
    /// A terminal running the command, if any.
    Terminal(Option<&'a str>),
}

fn leaf(text: &str) -> Leaf<'_> {
    match text.trim() {
        ZED => Leaf::Zed,
        SHELL | "" => Leaf::Terminal(None),
        page if page.starts_with("https://") || page.starts_with("http://") => Leaf::Page(page),
        command => Leaf::Terminal(Some(command)),
    }
}

/// The splits that lay out a grid of rows `lens` long, its leaves numbered
/// row by row: each row's first leaf split off the row above's, then each
/// leaf off the one before it, sharing the room evenly. A first row of
/// `top` (Zed's) takes `TOP_RATIO` of the height.
fn grid_splits(lens: &[usize], top: bool) -> Vec<(usize, usize, Dir, f64)> {
    let firsts: Vec<usize> = lens
        .iter()
        .scan(0, |at, len| {
            let first = *at;
            *at += len;
            Some(first)
        })
        .collect();
    let k = lens.len();
    let mut splits = Vec::new();
    for r in 1..k {
        let ratio = if r == 1 && top {
            TOP_RATIO
        } else {
            1.0 / (k - r + 1) as f64
        };
        splits.push((firsts[r - 1], firsts[r], Dir::Down, ratio));
    }
    for (r, &n) in lens.iter().enumerate() {
        for j in 1..n {
            let at = firsts[r] + j;
            splits.push((at - 1, at, Dir::Right, 1.0 / (n - j + 1) as f64));
        }
    }
    splits
}

impl Gerdr {
    /// Project `id`, just made, takes what `shared` says of the whole
    /// project: its start and stop commands, tickets and workflow keys.
    pub(crate) fn take_shared(&mut self, id: &str, shared: &Shared) {
        let Some(mut project) = self.projects.project(id).cloned() else {
            return tracing::warn!("no project {id} to start from its shared file");
        };
        project.take_shared(shared);
        if let Err(why) = self.save_settings(&project) {
            tracing::warn!("{why}");
            self.show_error(why);
        }
    }

    /// Keep project `id`'s home `home`, with its shared file, for the first
    /// window that shows it: what the file lists opens then
    /// (`restore_saved`), or `home` as a workspace of `kind`.
    pub(crate) fn keep_unopened(&mut self, id: &str, home: &Path, kind: WorkspaceKind) {
        let home = crate::sys::fs::canonical(home).unwrap_or(home.to_owned());
        if let Some(project) = self.projects.project_mut(id) {
            project.add_unopened(&home, kind.to_record());
            self.projects.save();
        }
    }

    /// Open the workspaces the shared file in `home` lists in project `id`,
    /// shown; with `clone`, the repositories missing are cloned too, once
    /// the question listing what that runs is said yes to.
    pub(crate) fn open_shared_home(&mut self, id: &str, home: &Path, clone: bool) {
        let home = crate::sys::fs::canonical(home).unwrap_or(home.to_owned());
        // Read again: it is the one the project starts from now.
        let shared = match shared::read(&home) {
            Ok(Some(shared)) => shared,
            Ok(None) => return tracing::warn!("{} is gone", home.join(shared::FILE).display()),
            Err(err) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
        };
        let mut missing = Vec::new();
        for ws in &shared.workspaces {
            let dir = home.join(&ws.dir);
            if !dir.is_dir() {
                missing.push(ws.label.clone());
                continue;
            }
            self.open_shared_workspace(dir, ws);
        }
        if let Some(first) = (self.workspaces.iter()).position(|ws| ws.dir.starts_with(&home)) {
            self.switch_workspace(first);
        }
        if clone {
            return self.clone_missing_in(id, Some(home), None);
        }
        if missing.is_empty() {
            return;
        }
        tracing::warn!("{} not there yet", missing.join(", "));
        let repos = super::clones::missing(&home, &shared.repos).len();
        if repos > 0 {
            let text = format!(
                "{} not there yet: clone the repos they're in",
                missing.join(", ")
            );
            let clone = (
                "Clone".to_owned(),
                crate::ui::menu::MenuAction::CloneMissing,
            );
            return self.toast_with(text, crate::ui::toast::Level::Warning, Some(clone));
        }
        self.show_warning(format!(
            "{} not there yet: clone {} into {}",
            missing.join(", "),
            if missing.len() == 1 { "it" } else { "them" },
            crate::sys::paths::tilde(&home, crate::home_dir().as_deref()),
        ));
    }

    /// Open workspace `ws` of a shared file on `dir`, with its tabs, unless
    /// one is open there already.
    pub(super) fn open_shared_workspace(&mut self, dir: PathBuf, ws: &SharedWorkspace) {
        let dir = crate::sys::fs::canonical(&dir).unwrap_or(dir);
        let kind = WorkspaceKind::from_record(ws.kind);
        // The run consoles' one is no workspace of the file's.
        let mine = |open: &&crate::Workspace| !open.record.starts_with("run:");
        if (self.workspaces.iter().filter(mine)).any(|open| open.dir == dir && open.kind == kind) {
            return;
        }
        let mut open = self.new_workspace(dir.clone(), kind);
        if !ws.label.is_empty() {
            open.name = ws.label.clone();
        }
        let record = open.record.clone();
        if let Some(r) = (self.project.clone())
            .and_then(|id| self.projects.project_mut(&id))
            .and_then(|p| p.workspaces.iter_mut().find(|r| r.id == record))
        {
            r.label = open.name.clone();
            r.venv = ws.venv.clone();
        }
        self.workspaces.push(open);
        let w = self.workspaces.len() - 1;
        let mut zed = false;
        // One the file gives no tab opens as any does, or it is pruned at once.
        let first = [first_tab(kind)];
        let tabs = if ws.tabs.is_empty() {
            &first[..]
        } else {
            &ws.tabs[..]
        };
        for tab in tabs {
            zed |= self.open_shared_tab(w, &dir, tab, true);
        }
        if zed {
            self.launch_next_zed();
        }
        self.prune();
        self.projects.save();
    }

    /// Add `tab` of a shared file to workspace `w` on `dir`: its leaves laid
    /// out, then each started, its terminals pinned to their leaves if
    /// `pin`. Whether it holds a Zed to launch.
    pub(super) fn open_shared_tab(
        &mut self,
        w: usize,
        dir: &Path,
        tab: &SharedTab,
        pin: bool,
    ) -> bool {
        let rows: Vec<&Vec<String>> = tab.rows.iter().filter(|r| !r.is_empty()).collect();
        let texts: Vec<&String> = rows.iter().flat_map(|r| r.iter()).collect();
        let leaves: Vec<Leaf> = texts.iter().map(|l| leaf(l)).collect();
        if leaves.is_empty() {
            return false;
        }
        let ids: Vec<u32> = leaves.iter().map(|_| self.new_pane_id()).collect();
        let lens: Vec<usize> = rows.iter().map(|r| r.len()).collect();
        let top = rows[0].len() == 1 && leaves[0] == Leaf::Zed && rows.len() > 1;
        let mut layout = crate::panes::layout::Node::Leaf(ids[0]);
        for (a, b, split, ratio) in grid_splits(&lens, top) {
            layout.split(ids[a], ids[b], split, ratio);
        }
        let ws = &mut self.workspaces[w];
        ws.tabs.push(Tab {
            layout: Some(layout),
            label: tab.label.clone(),
            ..Default::default()
        });
        let t = ws.tabs.len() - 1;
        let mut zed = false;
        let mut pins = Vec::new();
        let mut runs = false;
        for ((leaf, &id), text) in leaves.iter().zip(&ids).zip(&texts) {
            match leaf {
                Leaf::Zed => {
                    let mut expected =
                        Expected::new(None, crate::panes::launch::ZED_APP_ID, id, false);
                    expected.app_command = Some(self.zed_on(dir));
                    self.workspaces[w].tabs[t].expected.push(expected);
                    zed = true;
                }
                Leaf::Page(url) => {
                    // A page that didn't open is out of the layout already.
                    self.launch_into(w, t, Some(id), url);
                }
                Leaf::Terminal(command) => {
                    // A run command: its pane waits as a shell, for the
                    // daemon to run it there (ADR 0029).
                    let ours = command.filter(|c| pin && self.is_run_command_in(dir, c));
                    runs |= ours.is_some();
                    let command = command.filter(|_| ours.is_none());
                    let run = Some((dir.to_path_buf(), command.map(str::to_owned)));
                    match self.start_terminal_running(w, Some(t), Dir::Right, run) {
                        Some((pid, herdr)) => {
                            if let Some(pane) = herdr.as_ref().filter(|_| pin) {
                                pins.push((pane.pane_id.clone(), text.trim().to_owned()));
                            }
                            (self.workspaces[w].tabs[t].expected)
                                .push(Expected::terminal(pid, id, false, herdr))
                        }
                        None => {
                            tracing::warn!("a terminal of {} didn't start", dir.display());
                            crate::panes::layout::remove(
                                &mut self.workspaces[w].tabs[t].layout,
                                id,
                            );
                        }
                    }
                }
            }
        }
        self.pin_panes(w, pins);
        if runs && let Some(project) = self.project.clone() {
            self.runs_start_soon(&project);
        }
        zed
    }

    /// Pin workspace `w`'s herdr panes to the shared file's leaves they
    /// were started from (see `PaneRecord::shared`).
    fn pin_panes(&mut self, w: usize, pins: Vec<(String, String)>) {
        let id = self.workspaces[w].record.clone();
        let Some(record) = (self.project.clone()).and_then(|p| self.projects.record_mut(&p, &id))
        else {
            return;
        };
        for (pane, leaf) in pins {
            match record.panes.iter_mut().find(|p| p.pane_id == pane) {
                Some(p) => p.shared = Some(leaf),
                None => record.panes.push(super::PaneRecord {
                    pane_id: pane,
                    shared: Some(leaf),
                    ..Default::default()
                }),
            }
        }
    }
}

/// The tab a workspace of `kind` opens with: Zed over a terminal for a
/// project, else a terminal.
fn first_tab(kind: WorkspaceKind) -> SharedTab {
    let rows = match kind {
        WorkspaceKind::Project => vec![vec![ZED.to_owned()], vec![SHELL.to_owned()]],
        WorkspaceKind::Terminal | WorkspaceKind::Cursor => vec![vec![SHELL.to_owned()]],
    };
    SharedTab { label: None, rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_with_no_tab_opens_as_any_does() {
        assert_eq!(first_tab(WorkspaceKind::Project).rows, [["zed"], ["shell"]]);
        assert_eq!(first_tab(WorkspaceKind::Terminal).rows, [["shell"]]);
    }

    #[test]
    fn leaves_are_zed_pages_shells_or_commands() {
        assert_eq!(leaf("zed"), Leaf::Zed);
        assert_eq!(leaf("shell"), Leaf::Terminal(None));
        assert_eq!(leaf("https://x.io/a"), Leaf::Page("https://x.io/a"));
        assert_eq!(leaf(" make dev "), Leaf::Terminal(Some("make dev")));
    }

    #[test]
    fn a_grid_stacks_rows_then_fills_them() {
        // zed / run shell: Zed on top at TOP_RATIO, the two below side by side.
        assert_eq!(
            grid_splits(&[1, 2], true),
            [(0, 1, Dir::Down, TOP_RATIO), (1, 2, Dir::Right, 0.5)]
        );
        // Three even rows, the last of three leaves.
        assert_eq!(
            grid_splits(&[1, 1, 3], false),
            [
                (0, 1, Dir::Down, 1.0 / 3.0),
                (1, 2, Dir::Down, 0.5),
                (2, 3, Dir::Right, 1.0 / 3.0),
                (3, 4, Dir::Right, 0.5),
            ]
        );
        assert_eq!(grid_splits(&[1], false), []);
    }
}
