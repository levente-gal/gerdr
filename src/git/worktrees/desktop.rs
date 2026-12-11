//! What a gerdr with a window adds to `worktrees`.

use super::*;
use crate::{
    Gerdr,
    geometry::{Logical, Point},
    git::{Untracked, runner::Turn},
    overlay::Overlay,
    ui::{menu::MenuAction, toast::ToastHit, tooltip::Tooltip},
};

impl Gerdr {
    /// What the open popup lists, as filtered; with no popup, every
    /// worktree.
    fn popup_items(&self) -> (Vec<String>, Vec<Item>) {
        let Some(popup) = self.ui.overlays.worktrees.popup.as_ref() else {
            return self
                .git
                .worktree_items(&self.workspaces, self.active_workspace, None);
        };
        let focus = popup.focus.as_deref();
        let (names, items) =
            self.git
                .worktree_items(&self.workspaces, self.active_workspace, focus);
        let items = filter(items, &names, focus, popup.all, &popup.query);
        (names, items)
    }

    /// The popup's filter changed: list what it keeps.
    fn worktrees_refilter(&mut self) {
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        if let Some(popup) = self.ui.overlays.worktrees.popup.as_mut() {
            popup.refilter(&items, page);
        }
    }

    /// Show every repository's worktrees when `all`, else only the
    /// focused one's.
    pub fn worktrees_scope(&mut self, all: bool) {
        let popup = self.ui.overlays.worktrees.popup.as_mut();
        if popup.is_some_and(|popup| popup.scope(all)) {
            self.worktrees_refilter();
        }
    }

    /// How many entries the popup shows at once, for scrolling before a
    /// frame.
    fn worktrees_page(&self) -> usize {
        chrome::worktrees_page(self.output_size())
    }

    /// Open the worktrees popup, the repository of the workspace at `dir`
    /// (else the active one's) first, with worktree `dir` selected when it
    /// is one.
    pub fn open_worktrees(&mut self, dir: Option<PathBuf>) {
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.ui.overlays.project_menu = None;
        self.stop_key_repeat();
        self.close_menu();
        // The count's list would linger beside it, and go stale.
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let ws_dir = dir
            .clone()
            .or_else(|| self.workspace().map(|ws| ws.dir.clone()));
        let status = ws_dir.as_ref().and_then(|d| {
            self.git.status.get(d).or_else(|| {
                self.git
                    .status
                    .values()
                    .find(|g| g.worktrees.iter().any(|w| &w.path == d))
            })
        });
        let focus = status.and_then(|s| s.main_path()).map(Path::to_path_buf);
        let mut popup = Popup {
            focus: focus.clone(),
            all: focus.is_none(),
            ..Popup::default()
        };
        let (names, items) =
            self.git
                .worktree_items(&self.workspaces, self.active_workspace, focus.as_deref());
        let items = filter(items, &names, focus.as_deref(), popup.all, "");
        let page = self.worktrees_page();
        // The worktree asked for, else the first needing a look.
        let pick = items
            .iter()
            .position(|i| Some(&i.wt.path) == dir.as_ref() && !i.wt.main)
            .or_else(|| {
                items
                    .iter()
                    .position(|i| !i.wt.main && i.wt.needs_attention())
            })
            .or_else(|| items.iter().position(|i| !i.wt.main))
            .or((!items.is_empty()).then_some(0));
        if let Some(k) = pick {
            popup.select(&items, k, page);
        }
        self.ui.overlays.worktrees.show(popup);
        self.refresh_git();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// A key while the worktrees popup has the keyboard; what to do once
    /// the keyboard is free again, if anything.
    /// `sym` is the key's own symbol, `typed` the one with Shift and the
    /// layout applied. The filter takes the keys that edit it first; Tab
    /// shows every repository's worktrees, or the focused one's again.
    pub fn worktrees_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        match self
            .ui
            .overlays
            .worktrees
            .popup
            .as_mut()?
            .filter_key(mods, sym, typed)
        {
            Some(Edit::Changed) => {
                self.worktrees_refilter();
                return None;
            }
            Some(_) => return None,
            None => {}
        }
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        self.ui
            .overlays
            .worktrees
            .popup
            .as_mut()?
            .key(mods, sym, &items, page)
    }

    /// A left click while the worktrees popup is open: outside it closes it,
    /// but on a toast presses that.
    pub fn worktrees_click(&mut self, pos: Point<f64, Logical>) {
        let Some(view) = self.worktrees_view() else {
            return;
        };
        let Some(layout) = self.worktrees_drawn().cloned() else {
            return;
        };
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        let outcome = match chrome::worktrees_hit(&view, &layout, pos) {
            Some(WorktreesHit::Scope(all)) => {
                self.worktrees_scope(all);
                None
            }
            // A key hint: its key, pressed.
            Some(WorktreesHit::Hint(i)) => {
                return self.press_hint(Overlay::Worktrees, &view.hints[i].0, pos);
            }
            Some(hit) => match self.ui.overlays.worktrees.popup.as_mut() {
                Some(popup) => popup.click(hit, &items, page),
                None => None,
            },
            None => match self.toast_press(pos) {
                Some(hit) => {
                    if let ToastHit::Action(action) = hit {
                        self.menu_action(action);
                    }
                    None
                }
                None => Some(Outcome::Close),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_worktrees(outcome);
        }
    }

    /// The pointer moved while the worktrees popup is open.
    pub fn worktrees_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let view = self.worktrees_view()?;
        let layout = self.worktrees_drawn()?.clone();
        let hit = chrome::worktrees_hit(&view, &layout, pos);
        let hit = match self.ui.overlays.worktrees.popup.as_mut() {
            Some(popup) => popup.hovered(hit, Instant::now()),
            None => hit,
        };
        // A row's buttons say what they do and their key, its marks what
        // they mean.
        let i = match hit? {
            WorktreesHit::Button(i, button) => {
                let (_, rect) = layout
                    .entries
                    .get(i)?
                    .1
                    .iter()
                    .find(|(b, _)| *b == button)?;
                let (text, key) = button.tip();
                return Some(Tooltip::new(text, *rect).key(key));
            }
            WorktreesHit::Entry(i) => i,
            _ => return None,
        };
        let WorktreeEntry::Worktree(line) = view.entries.get(i)? else {
            return None;
        };
        let (rect, buttons) = layout.entries.get(i)?;
        let (r, text) = chrome::worktree_marks(line, *rect, buttons)
            .into_iter()
            .find(|(r, _)| r.to_f64().contains(pos))?;
        let tip = Tooltip::new(text, r);
        // Its diff shows the changes.
        Some(if line.dirty && text == chrome::UNCOMMITTED {
            tip.key("Enter")
        } else {
            tip
        })
    }

    /// The wheel or the touchpad moved over the popup.
    pub fn worktrees_scroll(&mut self, motion: Motion) {
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        if let Some(popup) = self.ui.overlays.worktrees.popup.as_mut() {
            popup.scroll_by(motion, Instant::now(), &items, page);
        }
    }

    /// Stand the popup's list `px` pixels down, as its scrollbar's thumb
    /// held there puts it.
    pub fn worktrees_scroll_to(&mut self, px: f64) {
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        if let Some(popup) = self.ui.overlays.worktrees.popup.as_mut() {
            popup.stand_at(px, &items, page);
        }
    }

    /// Move the worktrees popup's list on to `now` if it moves on its own;
    /// whether it still moves (see `Scroll::moving`).
    pub fn worktrees_scroll_tick(&mut self, now: Instant) -> bool {
        // At rest, it is left to stand where it is.
        match &self.ui.overlays.worktrees.popup {
            Some(popup) if popup.scroll.moving(now) || popup.scroll.overscroll() != 0.0 => {}
            _ => return false,
        }
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        self.ui
            .overlays
            .worktrees
            .popup
            .as_mut()
            .is_some_and(|popup| popup.tick(now, &items, page))
    }

    /// The popup as the last frame drew it, while it is open.
    pub(crate) fn worktrees_drawn(&self) -> Option<&chrome::WorktreesLayout> {
        let drawn = self.chrome.drawn().worktrees.as_ref();
        drawn.filter(|_| self.ui.overlays.worktrees.is_open())
    }

    /// What the worktrees popup shows, while it is open.
    pub fn worktrees_view(&self) -> Option<WorktreesView> {
        let popup = self.ui.overlays.worktrees.popup.as_ref()?;
        let (names, items) = self.popup_items();
        Some(popup.view(
            &items,
            &names,
            &self.worktree_jobs.busy,
            self.worktrees_page(),
        ))
    }

    /// Do what the worktrees popup asked.
    pub fn apply_worktrees(&mut self, outcome: Outcome) {
        let (_, items) = self.popup_items();
        let find = |path: &Path| items.iter().find(|i| i.wt.path == path).cloned();
        match outcome {
            Outcome::Close => self.close_worktrees(),
            Outcome::Diff(path) => {
                let Some(item) = find(&path) else { return };
                let w = self.worktree_workspace(&item);
                let (names, _) = self.popup_items();
                let label = names.get(item.repo).cloned().unwrap_or_default();
                let target = (!item.wt.main).then(|| item.target.clone());
                let home = self.worktree_home(&item);
                let at = (w, home);
                self.open_worktree_diff(item.wt.path, label, item.wt.branch, target, at);
            }
            Outcome::Checkout(path) => {
                let Some(item) = find(&path) else { return };
                let (_, all) =
                    (self.git).worktree_items(&self.workspaces, self.active_workspace, None);
                let main = all.into_iter().find(|i| i.wt.path == item.main);
                let Some(main) = main else { return };
                if let Err(why) = git::checkout_check(&main.wt, &item.wt) {
                    return self.toast(why, Level::Warning);
                }
                let files = git::untracked(&item.wt.path);
                if files.is_empty() {
                    self.checkout_worktree(item, main.wt.name(), Vec::new());
                } else {
                    self.ask_checkout(item.wt, &item.main, main.wt.name(), files);
                }
            }
            Outcome::Merge(path) => {
                let Some(item) = find(&path) else { return };
                if let Err(why) = git::squash_check(&item.main, &item.wt) {
                    return self.toast(why, Level::Warning);
                }
                let Some(branch) = item.wt.branch.clone() else {
                    return;
                };
                self.close_worktrees();
                let heading = format!("Squash {branch} into {}?", item.target);
                let about = format!("Its commits go into {} as one commit", item.target);
                let id = item.wt.path.to_string_lossy().into_owned();
                let squash = crate::features::stages::finding_dialog::Squash::Worktree {
                    path: item.wt.path,
                };
                self.ask_squash_message("", "", &id, heading, about, branch, squash);
            }
            Outcome::Delete { path, force } => {
                if let Some(item) = find(&path) {
                    self.delete_worktrees(vec![item], force);
                }
            }
            Outcome::CleanUp(main) => {
                let merged = merged_ones(&items, &main).into_iter().cloned().collect();
                self.delete_worktrees(merged, false);
            }
            Outcome::Open(path) => {
                let Some(item) = find(&path) else { return };
                self.close_worktrees();
                let w = self.worktree_workspace(&item);
                self.new_project_tab(w, &item.wt.path);
            }
            Outcome::Copy(path) => {
                self.copy_text(path.display().to_string());
                self.toast("Copied the path".into(), Level::Info);
            }
            Outcome::Refresh => self.refresh_git(),
        }
    }

    fn close_worktrees(&mut self) {
        self.ui.overlays.worktrees.shut();
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
    }

    /// The toast's "Delete worktree", after a squash: delete the worktree
    /// at `path` if that still loses nothing.
    pub fn delete_merged_worktree(&mut self, path: &Path) {
        let (_, items) = self
            .git
            .worktree_items(&self.workspaces, self.active_workspace, None);
        if let Some(item) = items.into_iter().find(|i| i.wt.path == path) {
            if safe_to_delete(&item.wt) {
                self.delete_worktrees(vec![item], false);
            } else {
                self.toast(
                    format!("{} has changes now", item.wt.name()),
                    Level::Warning,
                );
            }
        }
    }

    /// The workspace a tab in worktree `item` opens in: one in the worktree
    /// itself, else the repository's (see `worktree_items`).
    fn worktree_workspace(&self, item: &Item) -> usize {
        let own = |ws: &crate::Workspace| !item.wt.main && ws.dir.starts_with(&item.wt.path);
        if self.workspace().is_some_and(own) {
            return self.active_workspace;
        }
        self.workspaces
            .iter()
            .position(own)
            .unwrap_or(item.workspace)
    }

    /// The workspace whose checkout worktree `item` is (the worktree its
    /// folder is in), the active one first.
    fn worktree_home(&self, item: &Item) -> Option<usize> {
        let own = |ws: &crate::Workspace| {
            let here = self.git.status.get(&ws.dir).and_then(|s| s.here.as_ref());
            here.is_some_and(|here| here.path == item.wt.path)
        };
        if self.workspace().is_some_and(own) {
            return Some(self.active_workspace);
        }
        self.workspaces.iter().position(own)
    }

    /// Check worktree `path`'s branch out in its repository's main
    /// worktree, called `main_name`, bringing untracked `files` of it
    /// along, as the checkout dialog asked.
    pub fn checkout_worktree_at(&mut self, path: &Path, main_name: String, files: Vec<Untracked>) {
        let (_, items) = self
            .git
            .worktree_items(&self.workspaces, self.active_workspace, None);
        if let Some(item) = items.into_iter().find(|i| i.wt.path == path) {
            self.checkout_worktree(item, main_name, files);
        }
    }

    /// Check worktree `item`'s branch out in its repository's main worktree,
    /// called `main_name`, off the event loop, then move its untracked
    /// `files` there.
    fn checkout_worktree(&mut self, item: Item, main_name: String, files: Vec<Untracked>) {
        if self.worktree_jobs.busy.contains_key(&item.wt.path) {
            return;
        }
        let Some(tx) = self.done_sender() else {
            return;
        };
        let Some(branch) = item.wt.branch.clone() else {
            return;
        };
        // Whoever is in the worktree stays on its commit; their next
        // commits miss the branch.
        let said = match self.in_use(&item.wt) {
            Some(user) => format!(
                "Checked out {branch} in {main_name}; {user} in its worktree is detached now"
            ),
            None => format!("Checked out {branch} in {main_name}"),
        };
        self.worktree_jobs
            .busy
            .insert(item.wt.path.clone(), "checking out…");
        std::thread::spawn(move || {
            let (result, brought) = {
                let _turn = Turn::take(&item.common, "a worktree checkout");
                let result = git::checkout_in_main(&item.main, &item.wt);
                let brought = match result {
                    Ok(()) => git::bring_untracked(&item.wt.path, &item.main, &files),
                    Err(_) => Ok(0),
                };
                (result, brought)
            };
            let _ = tx.send(Done::CheckedOut {
                path: item.wt.path,
                said,
                result,
                brought,
            });
        });
    }

    /// The pane or workspace still in worktree `wt`, by its name, if any:
    /// an agent may be working there.
    fn in_use(&self, wt: &Worktree) -> Option<String> {
        self.folder_in_use(&wt.path)
    }

    /// What is in folder `path`, if anything: a workspace (by name) or a
    /// terminal. A folder in use isn't deleted under it.
    pub fn folder_in_use(&self, path: &Path) -> Option<String> {
        self.folder_in_use_except(path, None)
    }

    /// What is in folder `path`, as `folder_in_use` says, other than
    /// workspace `own` and its terminals.
    pub fn folder_in_use_except(&self, path: &Path, own: Option<usize>) -> Option<String> {
        let mut others = (self.workspaces.iter().enumerate()).filter(|(w, _)| Some(*w) != own);
        if let Some((_, ws)) = others.find(|(_, ws)| ws.dir.starts_with(path)) {
            return Some(format!("workspace {}", ws.name));
        }
        let own_tabs: Vec<&str> = own
            .and_then(|w| self.workspaces.get(w))
            .map(|ws| ws.tabs.iter().filter_map(|t| t.herdr_tab_id()).collect())
            .unwrap_or_default();
        let tabs = self
            .session
            .tabs
            .iter()
            .filter(|(id, _)| !own_tabs.contains(&id.as_str()));
        let mut panes = tabs.flat_map(|(_, t)| &t.panes);
        panes
            .find(|pane| {
                let dir = pane.foreground_cwd.as_ref().or(pane.cwd.as_ref());
                dir.is_some_and(|d| d.starts_with(path))
            })
            .map(|_| "a terminal".to_owned())
    }

    /// Delete `items`' worktrees, and their branches, off the event loop:
    /// losing their changes and commits when `force`. Those a pane is in
    /// are kept.
    fn delete_worktrees(&mut self, items: Vec<Item>, force: bool) {
        let mut doomed = Vec::new();
        for item in items {
            if self.worktree_jobs.busy.contains_key(&item.wt.path) {
                continue;
            }
            if let Some(user) = self.in_use(&item.wt).filter(|_| !item.wt.gone) {
                let name = item.wt.name();
                self.toast(format!("Kept {name}: {user} is in it"), Level::Warning);
                continue;
            }
            doomed.push(item);
        }
        if doomed.is_empty() {
            return;
        }
        let Some(tx) = self.done_sender() else {
            return;
        };
        for item in &doomed {
            self.worktree_jobs
                .busy
                .insert(item.wt.path.clone(), "deleting…");
        }
        std::thread::spawn(move || {
            let deleted = doomed
                .into_iter()
                .map(|item| {
                    let result = {
                        let _turn = Turn::take(&item.common, "a worktree delete");
                        git::remove_worktree(&item.main, &item.wt, force)
                    };
                    (item.wt.name(), item.wt.path, result)
                })
                .collect();
            let _ = tx.send(Done::Deleted(deleted));
        });
    }

    /// Where the deletes' and checkouts' threads send what they came to;
    /// set up the first time.
    fn done_sender(&mut self) -> Option<channel::Sender<Done>> {
        if self.worktree_jobs.done.is_none() {
            let (tx, rx) = channel::channel::<Done>();
            let inserted = self
                .loop_handle
                .insert_source(rx, |event, _, state| match event {
                    channel::Event::Msg(Done::Deleted(deleted)) => state.worktrees_deleted(deleted),
                    channel::Event::Msg(Done::CheckedOut {
                        path,
                        said,
                        result,
                        brought,
                    }) => state.worktree_checked_out(&path, said, result, brought),
                    channel::Event::Msg(Done::Squashed {
                        path,
                        name,
                        target,
                        msg,
                        result,
                    }) => state.worktree_squashed(path, (&name, &target), msg, result),
                    channel::Event::Closed => {}
                });
            match inserted {
                Ok(_) => self.worktree_jobs.done = Some(tx),
                Err(err) => {
                    tracing::warn!("working on worktrees: {err}");
                    return None;
                }
            }
        }
        self.worktree_jobs.done.clone()
    }

    /// A worktree's branch was checked out in the main worktree, or failed
    /// to be.
    fn worktree_checked_out(
        &mut self,
        path: &Path,
        said: String,
        result: Result<(), String>,
        brought: Result<usize, String>,
    ) {
        (self.worktree_jobs).checked_out(&mut ui!(self), path, said, result, brought);
        self.refresh_git();
    }

    /// Squash worktree `path`'s branch into its main worktree off the event
    /// loop, committed with `msg`; once it reads as merged, it is offered
    /// for deleting.
    pub(crate) fn squash_worktree(&mut self, path: &Path, msg: &str) {
        let (_, items) = self
            .git
            .worktree_items(&self.workspaces, self.active_workspace, None);
        let Some(item) = items.into_iter().find(|i| i.wt.path == path) else {
            return self.toast("That worktree is gone".into(), Level::Warning);
        };
        let Some(branch) = item.wt.branch.clone() else {
            return;
        };
        if self.worktree_jobs.busy.contains_key(path) {
            return;
        }
        let Some(tx) = self.done_sender() else {
            return;
        };
        self.worktree_jobs
            .busy
            .insert(path.to_owned(), "squashing…");
        let msg = msg.to_owned();
        std::thread::spawn(move || {
            let result = {
                let _turn = Turn::take(&item.common, "a worktree squash");
                crate::git::runner::squash_commit(&item.main, &branch, &msg, &[], &[])
            };
            let result = result.map(|_| ()).map_err(|failed| match failed.failure {
                crate::git::runner::Failure::Conflict(files) if !files.is_empty() => {
                    format!("it conflicts in {}", files.join(", "))
                }
                _ => failed.why,
            });
            let _ = tx.send(Done::Squashed {
                path: item.wt.path,
                name: branch,
                target: item.target,
                msg,
                result,
            });
        });
    }

    /// A worktree's squash ran: once merged, `worktrees_read` says so.
    /// Failed, its message waits as a draft for the next try.
    fn worktree_squashed(
        &mut self,
        path: PathBuf,
        (name, target): (&str, &str),
        msg: String,
        result: Result<(), String>,
    ) {
        self.worktree_jobs.busy.remove(&path);
        match result {
            Ok(()) => {
                self.worktree_jobs.merging.insert(path);
            }
            Err(why) => {
                let id = path.to_string_lossy().into_owned();
                self.keep_squash_draft("", "", &id, msg);
                tracing::warn!("squashing {name} into {target}: {why}");
                let text = format!("Couldn't squash {name} into {target}: {why}");
                self.toast(text, Level::Error);
            }
        }
        self.refresh_git();
    }

    /// Worktrees were deleted, or failed to be.
    fn worktrees_deleted(&mut self, deleted: Deleted) {
        let mut ui = ui!(self);
        let paths = self.worktree_jobs.deleted(&mut ui, deleted);
        // Their review comments go with them.
        self.repos.forget_worktree_reviews(&mut ui, &paths);
        self.refresh_git();
    }

    /// A Git status read came in: a worktree squashed that reads
    /// as merged now is offered for deleting.
    pub fn worktrees_read(&mut self) {
        let (_, items) = self.popup_items();
        let page = self.worktrees_page();
        if let Some(popup) = self.ui.overlays.worktrees.popup.as_mut() {
            popup.keep_selection(&items, page);
        }
        // All of them: the filter can't hide a squash coming through.
        let (_, items) = self
            .git
            .worktree_items(&self.workspaces, self.active_workspace, None);
        for (name, path) in self.worktree_jobs.squashed(&items) {
            let delete = MenuAction::DeleteWorktree(path);
            self.toast_with(
                format!("Squashed {name} in"),
                Level::Success,
                Some(("Delete worktree".into(), delete)),
            );
        }
    }
}

impl crate::overlay::Popup for WorktreesPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the worktrees popup", crate::Action::Worktrees, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.worktrees.is_open())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.worktrees_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.worktrees_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        let Some(layout) = g.worktrees_drawn() else {
            return false;
        };
        g.worktrees_view().is_some_and(|view| {
            !matches!(
                chrome::worktrees_hit(&view, layout, pos),
                None | Some(WorktreesHit::Panel | WorktreesHit::Query)
            )
        })
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.worktrees_hover(pos)
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<Motion>) {
        if let Some(motion) = motion {
            g.worktrees_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.worktrees_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_worktrees(outcome)))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_worktrees(Outcome::Close);
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        Some(chrome::worktrees_field(
            &g.worktrees_view()?,
            g.worktrees_drawn()?,
            g.scale(),
        ))
    }

    fn field_mut<'g>(&self, g: &'g mut crate::Gerdr) -> Option<&'g mut TextField> {
        g.ui.overlays.worktrees.field_mut()
    }
}

impl crate::state::GitWatch {
    /// The worktrees of the repositories `workspaces` are in, the main
    /// worktree first, then those needing a look; the repository of
    /// `focus` (a main worktree) first. With the repositories' names. Their
    /// tabs open in workspace `active`, else the repository's first.
    fn worktree_items(
        &self,
        workspaces: &[crate::Workspace],
        active: usize,
        focus: Option<&Path>,
    ) -> (Vec<String>, Vec<Item>) {
        let mut repos: Vec<(PathBuf, PathBuf, usize, Vec<Worktree>)> = Vec::new();
        for (w, ws) in workspaces.iter().enumerate() {
            let Some(status) = self.status.get(&ws.dir) else {
                continue;
            };
            let Some(main) = status.main_path() else {
                continue;
            };
            if let Some(repo) = repos.iter_mut().find(|(m, ..)| m == main) {
                // The active workspace is where its tabs open, when it is in
                // the repository.
                if w == active {
                    repo.2 = w;
                }
                continue;
            }
            let mut all: Vec<Worktree> = status.all_worktrees().into_iter().cloned().collect();
            all.sort_by_key(|wt| (!wt.main, !wt.needs_attention()));
            let common = status.common_dir.clone().unwrap_or_else(|| main.to_owned());
            repos.push((main.to_path_buf(), common, w, all));
        }
        repos.sort_by_key(|(main, ..)| Some(main.as_path()) != focus);
        let mut names = Vec::new();
        let mut items = Vec::new();
        for (repo, (main, common, workspace, all)) in repos.into_iter().enumerate() {
            names.push(main.file_name().map_or_else(
                || main.display().to_string(),
                |n| n.to_string_lossy().into(),
            ));
            let target = all
                .iter()
                .find(|wt| wt.main)
                .and_then(|wt| wt.branch.clone().or_else(|| wt.head.clone()))
                .unwrap_or_else(|| "HEAD".into());
            for wt in all {
                items.push(Item {
                    repo,
                    main: main.clone(),
                    common: common.clone(),
                    target: target.clone(),
                    workspace,
                    wt,
                });
            }
        }
        (names, items)
    }
}

impl WorktreeJobs {
    /// A worktree's branch was checked out in the main worktree, or failed
    /// to be: told in a toast.
    fn checked_out(
        &mut self,
        ui: &mut crate::ui::toast::Ui,
        path: &Path,
        said: String,
        result: Result<(), String>,
        brought: Result<usize, String>,
    ) {
        self.busy.remove(path);
        match (result, brought) {
            (Err(why), _) => ui.toast(format!("Couldn't check it out: {why}"), Level::Error),
            (Ok(()), Ok(0)) => ui.toast(said, Level::Success),
            (Ok(()), Ok(n)) => {
                let files = if n == 1 { "file" } else { "files" };
                ui.toast(
                    format!("{said}; brought {n} untracked {files} along"),
                    Level::Success,
                );
            }
            (Ok(()), Err(why)) => ui.toast(
                format!("{said}, but not all its untracked files: {why}"),
                Level::Warning,
            ),
        }
    }

    /// Worktrees were deleted, or failed to be: told in toasts. Gives the
    /// paths of those gone.
    fn deleted(&mut self, ui: &mut crate::ui::toast::Ui, deleted: Deleted) -> Vec<PathBuf> {
        let (mut gone, mut paths) = (Vec::new(), Vec::new());
        for (name, path, result) in deleted {
            self.busy.remove(&path);
            match result {
                Ok(()) => {
                    gone.push(name);
                    paths.push(path);
                }
                Err(why) => ui.toast(format!("Couldn't delete {name}: {why}"), Level::Error),
            }
        }
        match gone.as_slice() {
            [] => {}
            [name] => ui.toast(format!("Deleted {name}"), Level::Success),
            names => ui.toast(format!("Deleted {} worktrees", names.len()), Level::Success),
        }
        paths
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn the_worktrees_list_each_repository_once_the_focused_first() {
        let wt = |path: &str, main: bool, dirty: bool| Worktree {
            path: path.into(),
            branch: Some(path.rsplit('/').next().unwrap().into()),
            main,
            dirty,
            ..Worktree::default()
        };
        let status = |here: Worktree, others: Vec<Worktree>| crate::git::GitStatus {
            here: Some(here),
            worktrees: others,
            ..Default::default()
        };
        let mut git = crate::state::GitWatch::default();
        let merged = || Worktree {
            merged: true,
            ..wt("/a/.wt/clean", false, false)
        };
        let a_trees = || vec![merged(), wt("/a/.wt/dirty", false, true)];
        git.status
            .insert("/a".into(), status(wt("/a", true, false), a_trees()).into());
        let b = status(wt("/b", true, false), Vec::new());
        git.status.insert("/b".into(), b.into());
        let ws = |dir: &str| crate::Workspace::new(dir.into(), crate::WorkspaceKind::Terminal);
        let workspaces = [ws("/a"), ws("/b"), ws("/a")];
        let (names, items) = git.worktree_items(&workspaces, 2, Some(Path::new("/b")));
        assert_eq!(names, ["b", "a"]);
        let got: Vec<_> = (items.iter())
            .map(|i| (i.repo, i.wt.path.to_str().unwrap(), i.workspace))
            .collect();
        // The main worktree first, then those needing a look; tabs open in
        // the active workspace when it is in the repository.
        assert_eq!(
            got,
            [
                (0, "/b", 1),
                (1, "/a", 2),
                (1, "/a/.wt/dirty", 2),
                (1, "/a/.wt/clean", 2)
            ]
        );
    }
}
