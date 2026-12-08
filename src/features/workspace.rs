//! A feature's own workspace: the workspace of its home project open on the
//! feature folder. Its agents, squash tab, Zed and pull request pages open
//! there, not in whichever workspace is active. It is a normal Terminal
//! workspace in every other way (close, rename, restart, agent cards,
//! inbox), found again by its folder: no record says it is a feature's.
//!
//! Its first tab is pinned: it holds the feature panel, takes no panes,
//! and can't be closed or moved, nor another tab put before it. The
//! workspace stays open with only that tab; closing the workspace, Ship
//! and Abandon close it.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{
    Gerdr, Tab, TabKind, Workspace, WorkspaceKind,
    feature::{AfterStep, Feature, Stage, Status, layout, store},
    features::Done,
    panes::herdr::AgentStatus,
};

/// How often a removal waiting for a closed feature workspace's panes to
/// go looks again, and how long it waits at most.
const GONE_POLL: Duration = Duration::from_millis(100);
const GONE_WAIT: Duration = Duration::from_secs(5);

/// The panes of `feature`'s agents it still has work for, which closing
/// old agent tabs leaves: its current stage's, the Build agent of a fix
/// round that is open, its conflicts and summary agents, and a research
/// agent at work.
pub(crate) fn panes_in_use(feature: &Feature) -> Vec<&str> {
    let current = feature.current().and_then(|s| feature.runs.get(&s));
    let fixing = (feature.fix_round.as_ref()).and_then(|_| feature.runs.get(&Stage::Build));
    let runs = current.into_iter().chain(fixing).map(|r| &r.pane);
    let shipping = &feature.shipping;
    let resolving = shipping.resolving.iter().map(|r| &r.pane);
    let summary = shipping.summary.iter().map(|r| &r.pane);
    let research = (feature.research.iter())
        .filter(|r| r.running())
        .map(|r| &r.pane);
    (runs.chain(resolving).chain(summary).chain(research))
        .filter_map(|pane| pane.as_deref())
        .collect()
}

/// Whether folders `a` and `b` are the same, through symlinks too. Only
/// folders of the same name are resolved, so most pairs cost nothing.
pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if a.file_name() != b.file_name() {
        return false;
    }
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The first of `dirs` (workspace folders, in order) that is `dir`.
pub(crate) fn workspace_on<'a>(
    dirs: impl IntoIterator<Item = &'a Path>,
    dir: &Path,
) -> Option<usize> {
    dirs.into_iter().position(|d| same_dir(d, dir))
}

/// The feature of `all` (one project's) whose workspace is the one on
/// `dir`: any not abandoned, a shipped one whose workspace stayed open too.
pub(crate) fn feature_on<'a>(all: &'a [Feature], dir: &Path) -> Option<&'a Feature> {
    all.iter()
        .filter(|f| f.status != Status::Abandoned)
        .find(|f| same_dir(&f.dir, dir))
}

/// Those of `features` with no workspace among `dirs`: the sidebar's
/// Features section lists them, the others are their workspace's header.
pub(crate) fn without_workspace<'a>(
    features: Vec<&'a Feature>,
    dirs: &[&Path],
) -> Vec<&'a Feature> {
    features
        .into_iter()
        .filter(|f| workspace_on(dirs.iter().copied(), &f.dir).is_none())
        .collect()
}

/// What the sidebar calls a workspace on `dir` named `name`, feature
/// `title`'s: the title, unless it was renamed from its folder's name.
pub(crate) fn feature_label(name: &str, dir: &Path, title: &str) -> String {
    if name == Workspace::new(dir.to_path_buf(), WorkspaceKind::Terminal).name {
        title.to_owned()
    } else {
        name.to_owned()
    }
}

/// What the confirm to remove a feature says of its open workspace, with
/// `running` running in it.
pub(crate) fn closing_text(running: &[String]) -> String {
    capitalized(&ending_text(false, running))
}

/// What ending a feature does to its workspace, with `running` running in
/// it: it closes, or (`keep`) its tabs but the feature tab do.
pub(crate) fn ending_text(keep: bool, running: &[String]) -> String {
    let (what, them) = match keep {
        false => ("its workspace closes", "it"),
        true => ("its other tabs close", "them"),
    };
    match running {
        [] => what.to_owned(),
        [one] => format!("{what}, and \u{201c}{one}\u{201d} running in {them} stops"),
        more => format!(
            "{what}, and the {} commands running in {them} stop",
            more.len()
        ),
    }
}

/// `text` with its first letter a capital.
pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Give `tabs` a pinned first tab if `want`, else take every pinned one
/// out, keeping `active` on the tab it was on. Whether they changed.
pub(crate) fn pin_tab(tabs: &mut Vec<Tab>, active: &mut usize, want: bool) -> bool {
    let has = tabs.first().is_some_and(Tab::is_feature);
    if want && !has {
        let had = !tabs.is_empty();
        tabs.insert(
            0,
            Tab {
                kind: TabKind::Feature,
                ..Tab::default()
            },
        );
        if had {
            *active += 1;
        }
        return true;
    }
    if !want && tabs.iter().any(|t| !t.takes_panes()) {
        let before = tabs.len();
        let mut i = 0;
        tabs.retain(|t| {
            let keep = t.takes_panes();
            if !keep && i < *active {
                *active -= 1;
            }
            i += 1;
            keep
        });
        *active = (*active).min(tabs.len().saturating_sub(1));
        return tabs.len() != before;
    }
    false
}

impl Gerdr {
    /// The index of feature `slug` of `project`'s workspace, if one is open:
    /// a workspace of the shown project on the feature's folder.
    pub fn feature_workspace(&self, project: &str, slug: &str) -> Option<usize> {
        if self.project.as_deref() != Some(project) {
            return None;
        }
        let dir = &self.feature(project, slug)?.dir;
        workspace_on(self.workspaces.iter().map(|ws| ws.dir.as_path()), dir)
    }

    /// The feature whose workspace workspace `w` is, if any.
    pub(crate) fn workspace_feature(&self, w: usize) -> Option<&Feature> {
        self.feature_of_workspace(self.workspaces.get(w)?)
    }

    /// The feature whose workspace `ws` is, if any.
    pub(crate) fn feature_of_workspace(&self, ws: &Workspace) -> Option<&Feature> {
        let project = self.project.as_ref()?;
        let own = self
            .engine
            .view
            .features
            .all
            .get(project)
            .map(|all| feature_on(all, &ws.dir));
        own.flatten()
            .or_else(|| feature_on(self.viewed_of(project), &ws.dir))
    }

    /// What runs in workspace `w`'s panes, as their bars say it.
    pub(crate) fn workspace_running(&self, w: usize) -> Vec<String> {
        self.workspace_running_but(w, None)
    }

    /// What runs in workspace `w`'s panes but herdr pane `but`.
    fn workspace_running_but(&self, w: usize, but: Option<&str>) -> Vec<String> {
        let Some(ws) = self.workspaces.get(w) else {
            return Vec::new();
        };
        let panes = (ws.tabs.iter()).flat_map(|tab| tab.panes.iter().map(move |p| (tab, p)));
        let left = panes
            .filter(|(_, p)| but.is_none() || p.herdr.as_ref().map(|h| h.pane_id.as_str()) != but);
        // By its tab's name where it has one: an agent's launch command is
        // long and says nothing ("claude · Build" does).
        let named = |(tab, p): (&crate::Tab, _)| {
            let runs = self.running_in(p)?;
            let name = (tab.label.clone()).filter(|l| !l.trim().is_empty());
            Some(name.unwrap_or(runs))
        };
        left.filter_map(named).collect()
    }

    /// Feature `slug` of `project`'s workspace, opened on the feature's
    /// folder and called after the feature when none is open, with
    /// whether it was just opened. Only the shown project's features have
    /// workspaces: another's says which project to switch to. `None` (with
    /// a toast) when it couldn't.
    pub(crate) fn ensure_feature_workspace(
        &mut self,
        project: &str,
        slug: &str,
    ) -> Option<(usize, bool)> {
        let Some(feature) = self.feature(project, slug) else {
            self.show_warning("That feature is gone".into());
            return None;
        };
        let (title, dir) = (feature.title.clone(), feature.dir.clone());
        if self.project.as_deref() != Some(project) {
            let name = self
                .engine
                .projects
                .project(project)
                .map_or_else(|| project.to_owned(), |p| p.name.clone());
            self.show_error(format!(
                "\u{201c}{title}\u{201d} is a feature of {name}: switch to that project to open its tabs"
            ));
            return None;
        }
        if let Some(w) = self.feature_workspace(project, slug) {
            return Some((w, false));
        }
        // Written elsewhere, its folder here comes with its code, once asked for.
        let seen = self.feature_writer(project, slug).is_some();
        if seen && let Err(err) = std::fs::create_dir_all(&dir) {
            tracing::warn!("making {}: {err}", dir.display());
        }
        if !dir.is_dir() {
            self.show_error(format!(
                "Couldn't open the workspace of \u{201c}{title}\u{201d}: {} is gone",
                dir.display()
            ));
            return None;
        }
        self.open_feature_workspace(dir, &title);
        Some((self.workspaces.len() - 1, true))
    }

    /// Run `open` on feature `slug` of `project`'s workspace, which adds a
    /// tab to it. With none open, one opens first with only
    /// its panel tab (see `ensure_feature_workspace`); it goes again if
    /// `open` added none. `None` (with a toast) when it couldn't.
    pub(crate) fn in_feature_workspace<R>(
        &mut self,
        project: &str,
        slug: &str,
        open: impl FnOnce(&mut Self, usize) -> R,
    ) -> Option<R> {
        let before = self.active_workspace;
        let (w, new) = self.ensure_feature_workspace(project, slug)?;
        let record = self.workspaces[w].record.clone();
        let out = open(self, w);
        // Nothing opened in it: it goes, its record too, and what was
        // shown shows again.
        let kept = self
            .workspaces
            .iter()
            .any(|ws| ws.record == record && ws.tabs.iter().any(|t| !t.is_feature()));
        if new && !kept {
            self.session.records.closing(record.clone());
            self.prune();
            self.forget_workspace(&record);
            self.switch_workspace(before);
        }
        Some(out)
    }

    /// Show feature `slug` of `project`'s panel tab, opening its workspace
    /// if none is. Whether it shows.
    pub(crate) fn show_feature_tab(&mut self, project: &str, slug: &str) -> bool {
        // A file of no feature (a project run's proposals) has none to show.
        if slug.is_empty() {
            return false;
        }
        let Some((w, _)) = self.ensure_feature_workspace(project, slug) else {
            return false;
        };
        self.switch_workspace(w);
        self.switch_tab(0);
        true
    }

    /// Give every feature workspace its panel tab, first, and take it from
    /// every other workspace and from one closing. Whether a tab came or
    /// went.
    pub(crate) fn pin_feature_tabs(&mut self) -> bool {
        let mut changed = false;
        for w in 0..self.workspaces.len() {
            let closing = self.session.records.is_closing(&self.workspaces[w].record);
            let starting = self.workspaces[w].starting.is_some();
            let want = !closing && (starting || self.workspace_feature(w).is_some());
            // A file's tab goes with its feature: its page's window too.
            if !want {
                let pages: Vec<_> = (self.workspaces[w].tabs.iter())
                    .filter(|tab| tab.review().is_some())
                    .flat_map(Self::closing)
                    .collect();
                self.close_panes(pages);
            }
            let ws = &mut self.workspaces[w];
            changed |= pin_tab(&mut ws.tabs, &mut ws.active_tab, want);
        }
        changed
    }

    /// Link each feature workspace's folder to its stage files, once a run
    /// and off the thread: any agent started there can name them, in a
    /// feature made before there was a link too (see `layout::link_docs`).
    pub(crate) fn link_feature_docs(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        for w in 0..self.workspaces.len() {
            let Some(feature) = self.workspace_feature(w).filter(|f| f.writer.is_none()) else {
                continue;
            };
            let (slug, title) = (feature.slug.clone(), feature.title.clone());
            let (dir, multi) = (feature.dir.clone(), feature.multi);
            let roots: Vec<PathBuf> = std::iter::once(feature.root.clone())
                .chain(feature.links.iter().map(|l| l.root.clone()))
                .collect();
            for root in roots {
                if self.desktop.cursor_freed.insert(root.clone()) {
                    self.engine.feature_work(None, move |_| Done::CursorFreed {
                        result: layout::free_for_cursor(&root),
                        root,
                    });
                }
            }
            if !self.engine.view.features.docs_linked.insert(dir.clone()) {
                continue;
            }
            let data = store::dir(None, &project, &slug);
            self.engine.feature_work(None, move |_| Done::DocsLinked {
                title,
                result: layout::link_docs(&dir, multi, &data),
            });
            // A feature made before there were graphs, or before its
            // project had one.
            self.flow_act::<()>(
                &project,
                &slug,
                crate::flow::Act::RefreshGraphs { only_missing: true },
            );
        }
    }

    /// Each workspace's group in the sidebar, in the order they show: 0
    /// the project's own, 1 a side, 2 a feature's. Each workspace's `side`
    /// is set to match.
    fn groups(&mut self) -> Vec<u8> {
        let home = self.sides_home();
        let project = self.project.clone();
        (0..self.workspaces.len())
            .map(|w| {
                let record = (project.as_deref())
                    .and_then(|p| self.engine.projects.record(p, &self.workspaces[w].record));
                let group = if self.workspace_feature(w).is_some() {
                    2
                } else if record
                    .is_some_and(|r| crate::projects::shared::is_side(r, home.as_deref()))
                {
                    1
                } else {
                    0
                };
                self.workspaces[w].side = group == 1;
                group
            })
            .collect()
    }

    /// The shown project's home when it holds a shared file: workspaces
    /// outside it are sides unless moved (see `shared::is_side`). Without
    /// one, none is.
    pub(crate) fn sides_home(&mut self) -> Option<PathBuf> {
        let (home, file) = self.shown_home()?;
        file.then_some(home)
    }

    /// The shown project's home and whether it holds a shared file, asked
    /// again only once its workspaces' folders change, the file comes or
    /// goes (`watch_shared_file`), or `forget_sides_home` was called.
    pub(crate) fn shown_home(&mut self) -> Option<(PathBuf, bool)> {
        let project = self.engine.projects.project(self.project.as_deref()?)?;
        self.life.shared.home.get(project)
    }

    /// Ask again whether the shown project's home holds a shared file.
    pub(crate) fn forget_sides_home(&mut self) {
        self.life.shared.home.forget();
    }

    /// Put the workspaces in their groups' order (see `groups`), each in
    /// the order it had, the active one kept shown: the sidebar shows each
    /// group under its heading. herdr is told, so the order holds when
    /// gerdr starts again. Whether any moved.
    pub(crate) fn groups_in_order(&mut self) -> bool {
        let groups = self.groups();
        if groups.is_sorted() {
            return false;
        }
        let n = groups.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&w| groups[w]);
        let mut old: Vec<Option<Workspace>> = std::mem::take(&mut self.workspaces)
            .into_iter()
            .map(Some)
            .collect();
        self.workspaces = order.iter().filter_map(|&w| old[w].take()).collect();
        if let Some(active) = order.iter().position(|&w| w == self.active_workspace) {
            self.active_workspace = active;
        }
        // Each side's and feature's moved to the end in turn keeps them in
        // order.
        let first = groups.iter().filter(|g| **g == 0).count();
        if let Some(herdr) = self.session.herdr.as_mut() {
            for id in self.workspaces[first..]
                .iter()
                .filter_map(Workspace::herdr_id)
            {
                if let Err(err) = herdr.workspace_move(id, None) {
                    tracing::warn!("herdr: {err}");
                }
            }
        }
        true
    }

    /// Slot `to` held to the slots of workspace `w`'s group, for a drag of
    /// it (see `groups_in_order`).
    pub(crate) fn kept_slot(&mut self, w: usize, to: usize) -> usize {
        let groups = self.groups();
        let Some(&group) = groups.get(w) else {
            return to;
        };
        let first = groups.iter().position(|g| *g == group).unwrap_or(0);
        let last = groups.iter().rposition(|g| *g == group).unwrap_or(0);
        to.clamp(first, last)
    }

    /// Say why a feature's panel tab doesn't close.
    pub(crate) fn refuse_pinned_close(&mut self) {
        self.show_warning("The feature's tab stays open: close its workspace to close it".into());
    }

    /// Add a Terminal workspace on feature folder `dir` called `title`,
    /// last, with only its panel tab and a record of it: the record's id.
    fn open_feature_workspace(&mut self, dir: PathBuf, title: &str) -> String {
        let dir = dir.canonicalize().unwrap_or(dir);
        let kind = WorkspaceKind::Terminal;
        let mut ws = Workspace::new(dir, kind);
        ws.name = title.to_owned();
        ws.record = self.remember_workspace(&ws.name, kind, &ws.dir, None);
        let record = ws.record.clone();
        self.workspaces.push(ws);
        self.pin_feature_tabs();
        self.link_feature_docs();
        record
    }

    /// Open a tab in feature `slug` of `project`'s workspace, whose shell
    /// starts in `cd` running `command` if any, and show it; the workspace
    /// opens with that tab first when none is open. The herdr pane of the
    /// tab's terminal, when herdr says; `None` (with a toast) when it
    /// couldn't open.
    pub fn open_feature_tab(
        &mut self,
        project: &str,
        slug: &str,
        cd: &Path,
        command: Option<String>,
    ) -> Option<String> {
        self.in_feature_workspace(project, slug, |gerdr, w| gerdr.new_tab_pane(w, cd, command))
            .flatten()
    }

    /// Open a tab running `command` in feature `slug` of `project`'s
    /// workspace, as `open_feature_tab` does, and leave what shows as it is.
    pub(crate) fn open_feature_tab_behind(
        &mut self,
        project: &str,
        slug: &str,
        cd: &Path,
        command: String,
    ) -> Option<String> {
        self.in_feature_workspace(project, slug, |gerdr, w| {
            gerdr.new_tab_pane_behind(w, cd, command)
        })
        .flatten()
    }

    /// Bring feature `slug` of `project`'s stage page to the front of its
    /// workspace, on the stage it is at. Only there does it take the screen:
    /// in another workspace it shows once the user comes back.
    pub(crate) fn show_stage_page(&mut self, project: &str, slug: &str) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        if w != self.active_workspace {
            self.workspaces[w].active_tab = 0;
            return;
        }
        self.switch_tab(0);
        self.feature_cursor_to_current_of(project, slug);
        self.sync_feature_page();
    }

    /// Open a tab laid out like a project's first (Zed over a terminal,
    /// both on `dir`) in feature `slug` of `project`'s workspace, as
    /// `open_feature_tab` opens one.
    pub(crate) fn open_feature_project_tab(&mut self, project: &str, slug: &str, dir: &Path) {
        self.in_feature_workspace(project, slug, |gerdr, w| gerdr.new_project_tab(w, dir));
    }

    /// Open page `url` in feature `slug` of `project`'s workspace (a tab
    /// showing it already, else a new one), as `open_feature_tab` opens a
    /// tab.
    pub(crate) fn open_feature_page(&mut self, project: &str, slug: &str, url: String) {
        self.in_feature_workspace(project, slug, |gerdr, w| gerdr.open_page(w, url));
    }

    /// What is in feature `slug`'s folder other than the feature's own
    /// workspace, if anything (see `folder_in_use`).
    pub(crate) fn feature_folder_in_use(&self, project: &str, slug: &str) -> Option<String> {
        let dir = &self.feature(project, slug)?.dir;
        self.folder_in_use_except(dir, self.feature_workspace(project, slug))
    }

    /// Close feature `slug` of `project`'s workspace if open, without
    /// asking, then run `then` once nothing is in its folder any more: its
    /// panes closed, their shells gone. Removing its worktrees under a
    /// shell would work, but an agent still writing there could leave
    /// files behind and fail it. After `GONE_WAIT`, what is still there
    /// (another terminal cd'd there meanwhile) stops it, and says so.
    pub(crate) fn close_feature_workspace_then(
        &mut self,
        project: &str,
        slug: &str,
        then: impl FnOnce(&mut Gerdr) + 'static,
    ) {
        let Some((title, dir)) = self
            .feature(project, slug)
            .map(|f| (f.title.clone(), f.dir.clone()))
        else {
            return;
        };
        let Some(w) = self.feature_workspace(project, slug) else {
            return then(self);
        };
        self.close_workspace_now(w);
        if self.folder_in_use(&dir).is_none() {
            return then(self);
        }
        let until = Instant::now() + GONE_WAIT;
        let mut then = Some(then);
        let key = (project.to_owned(), slug.to_owned());
        let wait = move |_, _: &mut (), gerdr: &mut Gerdr| {
            let user = gerdr.folder_in_use(&dir);
            if user.is_some() && Instant::now() < until {
                return TimeoutAction::ToDuration(GONE_POLL);
            }
            // Its own workspace may linger on a window that never came or
            // won't go (an app still starting): that was closing anyway.
            let user = user.and_then(|_| gerdr.feature_folder_in_use(&key.0, &key.1));
            match user {
                Some(user) => {
                    tracing::warn!("{} still in use after closing its workspace", dir.display());
                    gerdr.show_warning(format!(
                        "\u{201c}{title}\u{201d} has {user} in it; close it first"
                    ));
                }
                None => {
                    if let Some(then) = then.take() {
                        then(gerdr);
                    }
                }
            }
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(GONE_POLL), wait)
        {
            tracing::warn!("waiting for a feature workspace to close: {err}");
            self.show_error(format!(
                "Couldn't wait for the workspace of \u{201c}{}\u{201d} to close: {err}",
                self.feature(project, slug).map_or("", |f| f.title.as_str())
            ));
        }
    }

    /// Close the first `open` tabs of feature `slug`'s workspace, those it
    /// had as it shipped, what runs in them ending: it is over, its
    /// workspace kept open. A retro's tab opened since stays. Kept to
    /// reopen, as a closed workspace is.
    pub(crate) fn close_feature_tabs(&mut self, project: &str, slug: &str, open: usize) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let tabs = self.kept_app_tabs(w);
        // From the last: a tab closing at once doesn't move those before it.
        for t in (0..open.min(self.workspaces[w].tabs.len())).rev() {
            self.close_tab_in(w, t);
        }
        if tabs.is_empty() {
            return;
        }
        self.note_after_ship(project, slug, AfterStep::CloseTabs, tabs, Vec::new());
        self.ui.overlays.feature_tab.just_closed =
            Some((project.to_owned(), slug.to_owned(), AfterStep::CloseTabs));
    }

    /// The tabs of feature workspace `w` holding old agents only, by place:
    /// each pane a terminal, one at least an agent, no agent working,
    /// waiting on the user or one the feature still has work for
    /// (`panes_in_use`), and nothing else running.
    pub(crate) fn old_agent_tabs(&self, w: usize) -> Vec<usize> {
        let (Some(ws), Some(feature)) = (self.workspaces.get(w), self.workspace_feature(w)) else {
            return Vec::new();
        };
        let in_use = panes_in_use(feature);
        let agent = |h: &crate::panes::herdr::PaneInfo| {
            self.session.agents.iter().find(|a| a.pane_id == h.pane_id)
        };
        let old = |h: &crate::panes::herdr::PaneInfo| match agent(h) {
            Some(a) => {
                let busy = matches!(a.agent_status, AgentStatus::Working | AgentStatus::Blocked);
                !busy && !in_use.contains(&a.pane_id.as_str())
            }
            None => {
                self.is_machine_view(&h.pane_id) || !self.pane_bar_content(&h.pane_id).status.runs()
            }
        };
        // A tab hidden a while has its terminals parked (see
        // `Gerdr::park_hidden`): their herdr panes count as its panes.
        let only_old = |tab: &Tab| {
            tab.closes()
                && tab.expected.iter().all(|e| e.parked)
                // An app or a page isn't an agent's to close with it.
                && tab.panes.iter().all(|p| p.herdr.is_some())
                && tab.herdr_panes().any(|h| agent(h).is_some())
                && tab.herdr_panes().all(old)
        };
        (ws.tabs.iter().enumerate())
            .filter(|(_, tab)| only_old(tab))
            .map(|(t, _)| t)
            .collect()
    }

    /// Close those of tabs `ids` that are still old agent tabs of their
    /// workspace (see `old_agent_tabs`), saying how many closed.
    pub(crate) fn close_old_agent_tabs_now(&mut self, ids: &[u64]) {
        let Some((w, _)) = ids.iter().find_map(|&id| self.tab_place(id)) else {
            return;
        };
        let tabs: Vec<u64> = (self.workspaces[w].tabs.iter()).map(|tab| tab.id).collect();
        let closing: Vec<usize> = (self.old_agent_tabs(w).into_iter())
            .filter(|&t| ids.contains(&tabs[t]))
            .collect();
        // From the last: a tab closing at once doesn't move those before it.
        for &t in closing.iter().rev() {
            self.close_tab_in(w, t);
        }
        match closing.len() {
            0 => self.show_notice("No old agent tabs left to close".into()),
            1 => self.show_success("Closed 1 old agent tab".into()),
            n => self.show_success(format!("Closed {n} old agent tabs")),
        }
    }

    /// What ending feature `slug` does to its workspace, as a confirm says
    /// it: its other tabs close for the retro that starts, and what running
    /// there stops. None when it stays as it is: its page closes it.
    pub(crate) fn ending_said(&self, project: &str, slug: &str) -> Option<String> {
        let running = self.ending_running(project, slug);
        (self
            .engine
            .view
            .retro_due(&self.engine.projects, project, slug))
        .then(|| capitalized(&ending_text(true, &running)))
    }

    /// What ending feature `slug` stops in its workspace, if open: what its
    /// confirm names.
    pub(crate) fn ending_running(&self, project: &str, slug: &str) -> Vec<String> {
        (self.feature_workspace(project, slug))
            .map_or_else(Vec::new, |w| self.shipped_running(project, slug, w))
    }

    /// What runs in feature `slug`'s workspace `w` but the agent writing
    /// its summary.
    fn shipped_running(&self, project: &str, slug: &str, w: usize) -> Vec<String> {
        let summary = (self.feature(project, slug))
            .and_then(|f| f.shipping.summary.as_ref())
            .and_then(|run| run.pane.clone());
        self.workspace_running_but(w, summary.as_deref())
    }

    /// Close shipped feature `slug`'s workspace now, kept to reopen with
    /// its tabs (see `ship_after`).
    pub(crate) fn close_shipped_now(&mut self, project: &str, slug: &str) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let tabs = self.kept_tabs(w);
        self.close_workspace_now(w);
        self.note_after_ship(project, slug, AfterStep::Close, tabs, Vec::new());
        self.ui.overlays.feature_tab.just_closed =
            Some((project.to_owned(), slug.to_owned(), AfterStep::Close));
    }

    /// Close shipped feature `slug`'s workspace as its Afterwards tick
    /// asked, which shipping left open as something ran in it: asking
    /// first while something still does. The toast can reopen it.
    pub(crate) fn ask_close_shipped(&mut self, project: &str, slug: &str) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return self.show_warning("Its workspace is closed already".into());
        };
        let running = self.shipped_running(project, slug, w);
        if running.is_empty() {
            return self.close_shipped_said(project, slug);
        }
        self.ask_close_shipped_workspace(project, slug, w, &running);
    }

    /// Close workspace `w` as the user asked, without asking: a done
    /// feature's is kept to reopen with its tabs, from its toast or History
    /// (see `close_shipped_said`).
    pub(crate) fn close_workspace_asked(&mut self, w: usize) {
        let done = (self.workspace_feature(w))
            .filter(|f| f.status == Status::Done)
            .map(|f| (f.project.clone(), f.slug.clone()));
        match done {
            Some((project, slug)) => self.close_shipped_said(&project, &slug),
            None => self.close_workspace_now(w),
        }
    }

    /// `close_shipped_now`, saying so with a Reopen button.
    pub(crate) fn close_shipped_said(&mut self, project: &str, slug: &str) {
        let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) else {
            return;
        };
        self.close_shipped_now(project, slug);
        let text = format!("Closed the workspace of \u{201c}{title}\u{201d}");
        self.show_shipped(project, slug, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::tests::{feature, repo};

    fn tabs(n: usize) -> Vec<Tab> {
        (0..n).map(|_| Tab::default()).collect()
    }

    #[test]
    fn a_feature_workspace_gets_its_panel_tab_first_and_keeps_the_shown_tab() {
        let mut t = tabs(2);
        let mut active = 1;
        assert!(pin_tab(&mut t, &mut active, true));
        assert!(t[0].is_feature() && !t[1].is_feature() && !t[2].is_feature());
        assert_eq!(active, 2);
        // Once is enough.
        assert!(!pin_tab(&mut t, &mut active, true));
        assert_eq!(t.len(), 3);
        // An empty workspace gets it shown.
        let (mut empty, mut active) = (Vec::new(), 0);
        assert!(pin_tab(&mut empty, &mut active, true));
        assert_eq!((empty.len(), active), (1, 0));
    }

    #[test]
    fn a_workspace_no_more_a_features_loses_its_panel_tab() {
        let mut t = tabs(2);
        let mut active = 1;
        pin_tab(&mut t, &mut active, true);
        assert!(pin_tab(&mut t, &mut active, false));
        assert!(t.iter().all(|t| !t.is_feature()));
        assert_eq!((t.len(), active), (2, 1));
        // Shown, it gives way to the next.
        let mut t = tabs(1);
        let mut active = 0;
        pin_tab(&mut t, &mut active, true);
        active = 0;
        pin_tab(&mut t, &mut active, false);
        assert_eq!((t.len(), active), (1, 0));
        assert!(!pin_tab(&mut t, &mut active, false));
    }

    #[test]
    fn the_panel_tab_neither_moves_nor_has_tabs_put_before_it() {
        let mut t = tabs(3);
        let mut active = 0;
        pin_tab(&mut t, &mut active, true);
        // The panel tab stays.
        assert_eq!(crate::tab_move_target(&t, 0, 2), None);
        // Another goes no further left than second.
        assert_eq!(crate::tab_move_target(&t, 2, 0), Some(1));
        assert_eq!(crate::tab_move_target(&t, 1, 0), None);
        assert_eq!(crate::tab_move_target(&t, 1, 3), Some(3));
        assert_eq!(crate::tab_move_target(&t, 1, 4), None);
        // Without one, any tab goes anywhere.
        let t = tabs(3);
        assert_eq!(crate::tab_move_target(&t, 2, 0), Some(0));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-fws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_feature_workspace_is_found_by_its_folder_through_symlinks() {
        let root = scratch("find");
        let dir = root.join(".features").join("bulk");
        std::fs::create_dir_all(&dir).unwrap();
        let link = root.join("bulk");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let dirs = [other.as_path(), link.as_path()];
        assert_eq!(workspace_on(dirs, &dir), Some(1));
        assert_eq!(workspace_on([other.as_path()], &dir), None);
        // Gone folders still match by their path.
        let gone = root.join("gone");
        assert_eq!(workspace_on([gone.as_path()], &gone), Some(0));
        assert!(!same_dir(&gone, &root.join("x").join("gone")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn features_with_a_workspace_leave_the_features_section() {
        let mut a = feature("a", vec![repo("api", true)], 1);
        a.dir = "/work/.features/a".into();
        let mut b = feature("b", vec![repo("api", true)], 1);
        b.dir = "/work/.features/b".into();
        let all = [a, b];
        let dirs = [Path::new("/home"), Path::new("/work/.features/b")];
        let left: Vec<&str> = without_workspace(all.iter().collect(), &dirs)
            .iter()
            .map(|f| f.slug.as_str())
            .collect();
        assert_eq!(left, ["a"]);
        assert_eq!(
            feature_on(&all, Path::new("/work/.features/b")).map(|f| f.slug.as_str()),
            Some("b")
        );
        let mut abandoned = all.clone();
        abandoned[1].status = Status::Abandoned;
        assert!(feature_on(&abandoned, Path::new("/work/.features/b")).is_none());
    }

    #[test]
    fn only_agents_the_feature_still_has_work_for_are_in_use() {
        use crate::feature::agents::{ResearchRun, StageRun};
        // Discover, Plan, Plan review and Build done: Verify is on.
        let mut f = feature("bulk", vec![repo("api", true)], 4);
        assert_eq!(f.current(), Some(Stage::Verify));
        let run = |pane: &str| StageRun {
            pane: Some(pane.into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Plan, run("plan"));
        f.runs.insert(Stage::Build, run("build"));
        f.runs.insert(Stage::Verify, run("verify"));
        let research = |pane: &str, done: Option<u64>| ResearchRun {
            pane: Some(pane.into()),
            started: Some(1),
            done,
            ..Default::default()
        };
        f.research = vec![research("asking", None), research("answered", Some(2))];
        assert_eq!(panes_in_use(&f), ["verify", "asking"]);
        // Done, the feature has work for none of its stage agents.
        f.marks = feature("bulk", Vec::new(), Stage::ALL.len()).marks;
        assert_eq!(panes_in_use(&f), ["asking"]);
    }

    #[test]
    fn a_feature_workspace_is_called_after_the_feature_unless_renamed() {
        let dir = Path::new("/work/.features/bulk");
        assert_eq!(feature_label("bulk", dir, "Bulk export"), "Bulk export");
        assert_eq!(feature_label("mine", dir, "Bulk export"), "mine");
        assert_eq!(closing_text(&[]), "Its workspace closes");
        assert_eq!(
            ending_text(true, &["claude".into()]),
            "its other tabs close, and \u{201c}claude\u{201d} running in them stops"
        );
        assert_eq!(ending_text(true, &[]), "its other tabs close");
        assert_eq!(capitalized(""), "");
        assert_eq!(
            closing_text(&["claude".into()]),
            "Its workspace closes, and \u{201c}claude\u{201d} running in it stops"
        );
    }
}
