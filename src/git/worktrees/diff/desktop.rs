//! What a gerdr with a window adds to `diff`.

use super::*;
use crate::git::diff_read::{self, Arrived, Ticket};

impl crate::Gerdr {
    /// Which diff is on show (see `Shown`).
    pub(crate) fn diff_shown(&self) -> Shown {
        Shown::of(
            self.repos.worktree.is_some(),
            self.repos.panel.is_some(),
            self.review_tab().is_some(),
            self.inline_wd().is_some(),
        )
    }

    /// The diff on show, when it is a worktree's diff, a file's tab's
    /// review or a feature's code review.
    pub(crate) fn wd(&self) -> Option<&WorktreeDiff> {
        match self.diff_shown() {
            Shown::Worktree => self.repos.worktree.as_ref(),
            Shown::ReviewTab => Some(&self.review_tab()?.wd),
            Shown::Inline => self.inline_wd(),
            Shown::Panel | Shown::None => None,
        }
    }

    /// `wd`, to change.
    pub(crate) fn wd_mut(&mut self) -> Option<&mut WorktreeDiff> {
        match self.diff_shown() {
            Shown::Worktree => self.repos.worktree.as_mut(),
            Shown::ReviewTab => Some(&mut self.review_tab_mut()?.wd),
            Shown::Inline => self.inline_wd_mut(),
            Shown::Panel | Shown::None => None,
        }
    }

    /// What the worktree diff's views and keys need of the chrome.
    pub(crate) fn worktree_env(&self) -> Env {
        // Code review's page lays its diff out in its own room: clicks,
        // keys and scrolls must count rows as it is drawn.
        if self.diff_shown() == Shown::Inline {
            return self.inline_env();
        }
        if !self.repos.is_open()
            && let Some(tab) = self.review_tab()
        {
            return self.doc_env(tab.mode);
        }
        let list = self.wd().is_some_and(|wd| wd.tree.is_some());
        self.env_in(self.repos_rect(), list)
    }

    /// What a diff in `size`, with a file list or not, needs of the chrome.
    pub(crate) fn env_in(&self, size: crate::chrome::Rect, list: bool) -> Env {
        let tree_share = match list && size.size.w >= crate::chrome::REVIEW_TREE_MIN_PANEL {
            true => (self.repos.review_tree_share).unwrap_or(crate::chrome::REVIEW_TREE_SHARE),
            false => 0.0,
        };
        Env {
            page: crate::chrome::diff_only_page(size, self.settings.density),
            cols: crate::chrome::diff_tree_cols(size, tree_share),
            density: self.settings.density,
            sheet_rows: crate::chrome::repos_sheet_rows(size, true),
            tree_page: crate::chrome::diff_tree_page(size, self.settings.density),
            tree_share,
        }
    }

    /// Show the diff of the worktree at `root` (of repository `label`, on
    /// `branch`) against `target`, in place of the worktrees popup, which
    /// it goes back to when closed; its files open in the Zed of workspace
    /// `home`, whose checkout it is, else in a Zed tab on it in workspace
    /// `workspace`.
    pub fn open_worktree_diff(
        &mut self,
        root: PathBuf,
        label: String,
        branch: Option<String>,
        target: Option<String>,
        (workspace, home): (usize, Option<usize>),
    ) {
        self.ui.overlays.switcher = None;
        self.ui.overlays.project_menu = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.worktrees.park();
        if let Some(panel) = self.repos.panel.take() {
            self.repos.kept = Some((self.project.clone(), panel));
        }
        self.repos.close_worktree();
        let review = (self.repos.worktree_reviews(&mut ui!(self))).get(&root, branch.as_deref());
        let mut wd = WorktreeDiff::new(root, label, branch, target, workspace, review);
        wd.home = home;
        self.repos.worktree = Some(wd);
        self.worktree_diff_read();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Show what commit `oid` (its log line `line`) of the repository at
    /// `root` changed, across the repositories panel, which it goes back
    /// to when closed.
    pub(crate) fn open_commit_diff(&mut self, root: PathBuf, oid: String, line: String) {
        let Some(item) = self.repos.items.iter().find(|i| i.root == root) else {
            return;
        };
        let (label, workspace) = (item.label.clone(), item.workspace);
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let commit = CommitOf { oid, line };
        let wd = WorktreeDiff::of_commit(root, label, commit, workspace);
        self.repos.worktree = Some(wd);
        self.worktree_diff_read();
        self.refresh_pointer_focus();
    }

    /// Show commit `oid` of a feature's repository at `root`, where a comment's
    /// fix was made, read-only over the feature's review: closing it goes
    /// back to the feature's page.
    fn open_fix_commit(&mut self, root: PathBuf, oid: String) {
        let label = (self.wd().and_then(|wd| wd.feature()))
            .and_then(|fe| fe.repos.iter().find(|r| r.root == root))
            .map_or_else(|| root.display().to_string(), |r| r.name.clone());
        if self.repos.worktree.is_some() {
            self.close_worktree_diff();
        }
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let line = format!("{oid} \u{b7} where the fix was made");
        let commit = CommitOf { oid, line };
        let wd = WorktreeDiff::of_commit(root, label, commit, self.active_workspace);
        self.repos.worktree = Some(wd);
        self.worktree_diff_read();
        self.refresh_pointer_focus();
    }

    /// Save the worktree diff's review, if it changed: with the others,
    /// pruned; a file under review's in its own file.
    pub(crate) fn worktree_save_review(&mut self) {
        if self.wd().is_some_and(|wd| wd.doc().is_some()) {
            return self.doc_save_review();
        }
        if self.wd().is_some_and(|wd| wd.feature().is_some()) {
            return self.feature_save_review();
        }
        // A commit's diff has no review.
        let Some(wd) = self
            .repos
            .worktree
            .as_mut()
            .filter(|wd| wd.diff.review_dirty && wd.commit().is_none())
        else {
            return;
        };
        wd.diff.review_dirty = false;
        let (root, branch, review) = (wd.root.clone(), wd.branch.clone(), wd.diff.review.clone());
        let now = crate::sys::clock::now_secs();
        let mut ui = ui!(self);
        let reviews = self.repos.worktree_reviews(&mut ui);
        reviews.put(&root, branch.as_deref(), &review, now);
        reviews.prune(now, Path::is_dir);
        save_worktree_reviews(&mut ui, reviews);
    }

    /// Close the worktree's diff, back to the worktrees popup; a
    /// commit's, back to the repositories panel.
    pub(crate) fn close_worktree_diff(&mut self) {
        if self.repos.worktree.is_none() {
            return;
        }
        self.worktree_save_review();
        // A commit's diff and a feature's code review weren't opened from
        // the worktrees popup.
        let other = self
            .wd()
            .is_some_and(|wd| wd.commit().is_some() || wd.feature().is_some());
        self.repos.close_worktree();
        if !other {
            self.ui.overlays.worktrees.unpark();
        }
        self.refresh_pointer_focus();
    }

    /// Read the diff on show again, off the event loop; once the read
    /// under way is in, if one is (`diff_read::Reads`).
    pub(crate) fn worktree_diff_read(&mut self) {
        let Some(wd) = self.wd() else {
            return;
        };
        if wd.doc().is_some() {
            return self.doc_review_read();
        }
        if wd.feature().is_some() {
            return self.feature_diff_read();
        }
        let Some(target) = wd.target() else {
            return;
        };
        // A commit doesn't change: read once.
        if wd.commit().is_some() && (wd.read || self.repos.wd_reads.busy(&target)) {
            return;
        }
        let last = wd.diff.seen(&wd.root).cloned();
        let Some(tx) = self.repos_sender() else {
            return;
        };
        let Some(ticket) = self.repos.wd_reads.want(&target) else {
            return;
        };
        diff_read::spawn(tx, move || {
            let got = match &target {
                Target::Commit(root, oid) => Got::Fresh(None, commit_read(root, oid)),
                Target::Worktree(root, against) => worktree_read(root, against, last),
                Target::Feature(..) => unreachable!("read by feature_diff_read"),
            };
            crate::git::repos::RepoEvent::WorktreeDiff {
                target,
                ticket,
                got,
            }
        });
    }

    /// A read of the diff on show came back: shown if it is still the one
    /// on show, the keys typed meanwhile after a cut done now.
    pub(crate) fn worktree_diff_event(
        &mut self,
        target: Target,
        ticket: Ticket,
        got: Got<Result<(Since, Vec<FileDiff>), String>>,
    ) {
        let env = self.worktree_env();
        let (seen, read, again) = match self.repos.wd_reads.arrived(&target, ticket, got) {
            Arrived::Show(seen, read, again) => (seen, read, again),
            // Read from before an edit: the read after it is the one to show.
            Arrived::ReadAgain => return self.worktree_diff_read(),
            Arrived::Unchanged(again) => {
                if let Some(wd) = self.wd_mut().filter(|wd| wd.target() == Some(target)) {
                    wd.error = None;
                }
                self.worktree_replay();
                if again {
                    self.worktree_diff_read();
                }
                return;
            }
            Arrived::Stale => return,
        };
        let Some(wd) = self.wd_mut().filter(|wd| wd.target() == Some(target)) else {
            return;
        };
        wd.set_read(read, seen, env);
        self.worktree_replay();
        // Git status was read again meanwhile.
        if again {
            self.worktree_diff_read();
        }
    }

    /// The keys typed in the diff on show while it was read again after
    /// a cut, now that it is.
    pub(crate) fn worktree_replay(&mut self) {
        let held = self.wd_mut().map(|wd| wd.diff.take_held());
        for (mods, sym, typed) in held.unwrap_or_default() {
            if let Some(outcome) = self.repos_key(&mods, sym, typed) {
                self.apply_repos(outcome);
            }
        }
    }

    /// What the worktree's diff shows, while open: the panel with the
    /// diff alone across it.
    pub(crate) fn worktree_diff_view(&self) -> Option<crate::chrome::ReposView> {
        match self.diff_shown() {
            Shown::Worktree => Some(
                self.repos
                    .worktree
                    .as_ref()?
                    .repos_view(self.worktree_env()),
            ),
            Shown::Panel => None,
            Shown::ReviewTab | Shown::Inline | Shown::None => self.doc_tab_view(),
        }
    }

    /// What a key or click on the worktree's diff asked for, as the
    /// panel asks it; why it did nothing said briefly.
    fn worktree_done(&mut self, done: Option<Done>) -> Option<crate::git::repos::Outcome> {
        self.worktree_save_review();
        let env = self.worktree_env();
        if let Some(wd) = self.wd_mut() {
            wd.follow_diff(env);
        }
        let Taken {
            error,
            decided,
            delete_own,
            edit_finding,
            noted,
        } = self
            .wd_mut()
            .map(WorktreeDiff::take_error)
            .unwrap_or_default();
        if let Some(why) = error {
            self.show_warning(why);
        }
        // A finding is the code review's; a suggestion, the plan's.
        match decided {
            Some((ItemOf::Finding, id, decision)) => self.feature_decide(id, decision),
            Some((ItemOf::Suggestion, id, decision)) => self.plan_doc_decide(&id, decision),
            None => {}
        }
        match delete_own {
            Some((ItemOf::Finding, id)) => self.feature_delete_own(&id),
            Some((ItemOf::Suggestion, id)) => self.plan_doc_delete_own(&id),
            None => {}
        }
        match edit_finding {
            Some((ItemOf::Finding, id)) => self.feature_edit_finding(&id),
            Some((ItemOf::Suggestion, id)) => self.plan_doc_edit(&id),
            None => {}
        }
        match noted {
            Some((ItemOf::Finding, id, text)) => self.feature_note_finding(&id, &text),
            Some((ItemOf::Suggestion, id, text)) => self.plan_doc_note(&id, &text),
            None => {}
        }
        let commit = self.wd().is_some_and(|wd| wd.commit().is_some());
        let doc = self.wd().is_some_and(|wd| wd.doc().is_some());
        let feature = self.wd().is_some_and(|wd| wd.feature().is_some());
        match done? {
            // On the Code review page there is nothing to close: the rail has
            // the keys, to go to another page.
            Done::Close if feature && self.on_inline_review() => {
                if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
                    panel.keys_to_rail();
                }
                None
            }
            Done::Close if feature => {
                self.close_feature_review();
                None
            }
            Done::Diff(Outcome::Toggle { root, path }) if feature => {
                self.feature_toggle(&root, &path);
                None
            }
            Done::Diff(Outcome::ShowCommit { root, oid }) if feature => {
                self.open_fix_commit(root, oid);
                None
            }
            Done::TickFiles { root, paths } => {
                self.feature_toggle_many(&root, &paths);
                None
            }
            Done::Grouping(grouping) => Some(crate::git::repos::Outcome::Grouping(grouping)),
            Done::Approve if feature => {
                self.feature_approve();
                None
            }
            Done::SendBack(comments) if feature => {
                self.feature_send_back(comments, false);
                None
            }
            Done::MakeCommentFixes(comments) => {
                self.feature_send_back(comments, true);
                None
            }
            Done::PlanFixes => {
                self.feature_plan_fixes();
                None
            }
            Done::MakeFixes => {
                self.feature_make_fixes();
                None
            }
            Done::FixAll => {
                self.feature_fix_all();
                None
            }
            Done::AddComment => {
                self.feature_ask_comment();
                None
            }
            Done::ReviewFixPlan => {
                self.feature_review_fix_plan();
                None
            }
            // Back to the panel it was opened from.
            Done::Close if commit => {
                self.close_worktree_diff();
                None
            }
            // This tab closes and gives way to its owner: its comments are
            // kept with the file, and the page opens it again. One with a
            // comment being written stays, not to lose it: only its owner
            // shows.
            Done::Close if doc => {
                let writing = self.wd().is_some_and(|wd| wd.diff.editing.is_some());
                if writing {
                    let to = self.wd().and_then(|wd| Some(wd.doc()?.owner().gives_way()));
                    if let Some(to) = to {
                        self.give_way(to);
                    }
                } else if let Some((w, t)) = self.tab().and_then(|tab| self.tab_place(tab.id)) {
                    self.close_tab_in(w, t);
                }
                None
            }
            // Comments are made in the review: it comes to show.
            Done::Diff(Outcome::Notice(NO_COMMENT))
                if self
                    .review_tab()
                    .is_some_and(|r| r.mode == DocMode::Preview) =>
            {
                self.set_doc_mode(DocMode::Review);
                self.show_warning(NO_COMMENT.into());
                None
            }
            Done::Close => Some(crate::git::repos::Outcome::Close),
            Done::Refresh => Some(crate::git::repos::Outcome::Refresh),
            Done::Diff(outcome) => Some(crate::git::repos::from_diff(outcome)),
            Done::Approve => {
                self.doc_approve();
                None
            }
            Done::SendBack(comments) => {
                self.doc_send_back(comments);
                None
            }
            Done::CycleMode => {
                self.cycle_doc_mode();
                None
            }
            Done::Reopen => {
                // A chat's plan is never closed: nothing to reopen.
                let of = self.wd().and_then(|wd| wd.doc().cloned());
                if let Some(of) = of.filter(|of| of.chat.is_none()) {
                    self.reopen_stage(&of.project, &of.slug, of.file.stage());
                } else if let Some(fe) = self.feature_of() {
                    let (project, slug) = (fe.project.clone(), fe.slug.clone());
                    self.reopen_stage(&project, &slug, Stage::CodeReview);
                }
                None
            }
            Done::GoOn => {
                let of = (self.wd().and_then(|wd| wd.doc().cloned()))
                    .map(|of| (of.project, of.slug))
                    .or_else(|| (self.feature_of()).map(|f| (f.project.clone(), f.slug.clone())));
                // A feature's popup makes way for the page it goes to.
                if self.feature_of().is_some_and(|f| !f.inline) {
                    self.close_feature_diff(false);
                }
                if let Some((project, slug)) = of {
                    self.show_feature_tab(&project, &slug);
                    self.feature_cursor_to_current_of(&project, &slug);
                }
                None
            }
        }
    }

    /// Do `button` in the worktree's diff, as its footer or a menu asks.
    pub(crate) fn worktree_diff_press(&mut self, button: ReposButton) {
        let env = self.worktree_env();
        let Some(wd) = self.wd_mut() else {
            return;
        };
        let done = wd.press(button, env);
        if let Some(outcome) = self.worktree_done(done) {
            self.apply_repos(outcome);
        }
    }

    /// A key while the worktree's diff is open.
    pub(crate) fn worktree_diff_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::git::repos::Outcome> {
        // On the feature's page, Ctrl+PgUp and PgDn still go to another
        // feature.
        let only_ctrl = mods.ctrl && !(mods.alt || mods.shift || mods.logo);
        let pages = matches!(
            sym,
            Keysym::Page_Up | Keysym::KP_Page_Up | Keysym::Page_Down | Keysym::KP_Page_Down
        );
        if only_ctrl && pages && self.on_inline_review() {
            if let Some(outcome) = self.feature_panel_key(mods, sym, typed) {
                self.apply_feature_panel(outcome);
            }
            return None;
        }
        // On Code review's page, Alt+1 and Alt+2 go between its code and its
        // fixes; text being written takes them as any key.
        let only_alt = mods.alt && !(mods.ctrl || mods.shift || mods.logo);
        let views = matches!(sym, Keysym::_1 | Keysym::KP_1 | Keysym::_2 | Keysym::KP_2);
        // Ctrl+Shift+A and Alt+Shift+A pick the agent its fixes go to, and
        // its model, Ctrl+Shift+B whether it is a fresh one, as on the page
        // under it.
        let shifted = mods.shift && !mods.logo && (mods.ctrl != mods.alt);
        let ctrl_shift = mods.ctrl && mods.shift && !(mods.alt || mods.logo);
        let picks = shifted && matches!(sym, Keysym::a | Keysym::A)
            || ctrl_shift && matches!(sym, Keysym::b | Keysym::B);
        if (only_alt && views || picks)
            && self.on_inline_review()
            && self.wd().is_some_and(|wd| wd.diff.editing.is_none())
        {
            if let Some(outcome) = self.feature_panel_key(mods, sym, typed) {
                self.apply_feature_panel(outcome);
            }
            return None;
        }
        let env = self.worktree_env();
        let done = self.wd_mut()?.key(mods, sym, typed, env);
        self.worktree_done(done)
    }

    /// A `click` on `hit` in the worktree's diff: the press, held, drags
    /// the cursor's range. With Shift it reaches the range there; with
    /// Ctrl it opens the code there in Zed.
    pub(crate) fn worktree_diff_hit(&mut self, hit: ReposHit, click: DiffClick) {
        let DiffClick {
            double,
            shift,
            ctrl,
        } = click;
        let env = self.worktree_env();
        let count = self.ui.mouse.press_count.max(1);
        let Some(wd) = self.wd_mut() else {
            return;
        };
        let (mut drags, mut editor_drag) = (false, false);
        let done = match (hit, shift, double) {
            (ReposHit::Button(button), ..) => wd.press(button, env),
            (ReposHit::DiffRow(i), _, _) if ctrl => wd.goto_row(i, env),
            // On the comment being written, the caret goes there.
            (ReposHit::DiffRow(i), _, _) if wd.press_editor(i, shift, count, env) => {
                editor_drag = count == 1;
                None
            }
            // Twice on a file of the list, it opens in Zed.
            (ReposHit::Line(i), _, true) => {
                wd.click(hit, env);
                wd.open_tree_line(i, env)
            }
            (ReposHit::DiffRow(i), true, false) => {
                wd.extend_row(i, env);
                drags = wd.drags_rows(env);
                None
            }
            (ReposHit::DiffRow(i), _, true) => {
                wd.click(hit, env);
                wd.open_row(i, env)
            }
            _ => {
                let done = wd.click(hit, env);
                drags = matches!(hit, ReposHit::DiffRow(_)) && wd.drags_rows(env);
                done
            }
        };
        self.ui.mouse.hold_diff(drags, editor_drag);
        if let Some(outcome) = self.worktree_done(done) {
            self.apply_repos(outcome);
        }
    }

    /// The pointer dragged from a press on the worktree's diff: over row
    /// `row` (by index into those shown); or the press held past them,
    /// `by` rows on.
    pub(crate) fn worktree_diff_drag(&mut self, by: i64, row: Option<usize>) {
        let env = self.worktree_env();
        let Some(wd) = self.wd_mut() else {
            return;
        };
        match (by, row) {
            (0, Some(i)) => wd.extend_row(i, env),
            (0, None) => {}
            (by, _) => wd.drag_past_rows(by, env),
        }
    }

    /// The wheel or the touchpad moved the worktree's diff.
    pub(crate) fn worktree_diff_scroll(&mut self, motion: Motion) {
        let now = Instant::now();
        let env = self.worktree_env();
        let over_tree = (self.repos_drawn())
            .is_some_and(|layout| layout.tree.to_f64().contains(self.ui.mouse.pos));
        if let Some(wd) = self.wd_mut() {
            match over_tree {
                true => wd.scroll_tree(motion, now, env),
                false => wd.scroll(motion, now, env),
            }
            if wd.scrolling(now) {
                wd.hover = None;
            }
        }
    }

    /// Stand the worktree's diff at row `pos`, as its scrollbar's thumb
    /// held there puts it.
    pub(crate) fn worktree_diff_scroll_to(&mut self, pos: f64, detail: bool) {
        let env = self.worktree_env();
        if let Some(wd) = self.wd_mut() {
            match detail {
                true => wd.stand_at(pos, env),
                false => wd.stand_tree_at(pos, env),
            }
        }
    }

    /// Move the worktree's diff on to `now` if it moves on its own;
    /// whether it still does.
    pub(crate) fn worktree_diff_tick(&mut self, now: Instant) -> bool {
        let env = self.worktree_env();
        let Some(wd) = self.wd_mut().filter(|wd| wd.scrolling(now)) else {
            return false;
        };
        let moving = wd.scroll_tick(now, env);
        if moving {
            wd.hover = None;
        }
        moving
    }
}

impl crate::git::repos::Repos {
    /// The reviews of worktrees' diffs: read when first wanted, those of
    /// worktrees gone, on another branch or too old dropped.
    fn worktree_reviews(
        &mut self,
        ui: &mut crate::ui::toast::Ui,
    ) -> &mut crate::git::repos::review::Worktrees {
        if self.worktree_reviews.is_none() {
            let mut reviews = crate::git::repos::review::load_worktrees(None);
            if reviews.prune(crate::sys::clock::now_secs(), Path::is_dir) {
                save_worktree_reviews(ui, &reviews);
            }
            self.worktree_reviews = Some(reviews);
        }
        self.worktree_reviews.get_or_insert_default()
    }

    /// Drop the reviews of the worktrees at `paths`, deleted.
    pub(crate) fn forget_worktree_reviews(
        &mut self,
        ui: &mut crate::ui::toast::Ui,
        paths: &[PathBuf],
    ) {
        let reviews = self.worktree_reviews(ui);
        let mut gone = false;
        for path in paths {
            gone |= reviews.forget(path);
        }
        if gone {
            save_worktree_reviews(ui, reviews);
        }
    }
}

/// Write the worktrees' reviews, saying so when that fails.
fn save_worktree_reviews(
    ui: &mut crate::ui::toast::Ui,
    reviews: &crate::git::repos::review::Worktrees,
) {
    if let Err(err) = crate::git::repos::review::save_worktrees(None, reviews) {
        tracing::warn!("saving the worktrees' reviews: {err}");
        ui.toast(
            format!("Couldn't save the review: {err}"),
            crate::ui::toast::Level::Error,
        );
    }
}
