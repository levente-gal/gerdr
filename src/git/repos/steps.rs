//! The repositories panel's steps: an event on the panel's own data, and
//! the effects the shell runs for it (ADR 0009). `Gerdr` builds an `Env`
//! once per event and never names `Ctx`.

use std::{
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use smithay::input::keyboard::{Keysym, ModifiersState};

use crate::{
    chrome::{Density, ReposButton, ReposHit},
    git::diff_read::{Arrived, Got, Reads, Ticket},
    git::diff::FileDiff,
    git::repos::{Ctx, DetailKey, DiffWanted, Outcome, Panel, Repos, ReposView},
    git::worktrees::diff::DiffClick,
    ui::scroll::Motion,
};

/// What the panel's steps need of the shell, read once per event.
#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// How many tree lines and detail lines fit (`chrome::repos_page`).
    pub page: (usize, usize),
    pub density: Density,
    /// The tree's share of the panel's width.
    pub tree_share: f64,
    /// How many characters a review comment's row of the diff holds.
    pub cols: usize,
    /// How many lines a sheet shows at once.
    pub sheet_rows: usize,
    pub now: SystemTime,
    /// A fetch of the panel's own runs is under way.
    pub fetching: bool,
    /// The shell has its channel for reads: without it, none starts.
    pub reads: bool,
}

/// What a step of the panel asks the shell to do, in this order: reads and
/// saves first, then what the panel asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoEffect {
    /// Read these diffs off the event loop, each with its ticket.
    ReadDiffs(Vec<(DiffWanted, Ticket)>),
    /// Read this log or these stashes off the event loop.
    ReadDetail(DetailKey),
    /// Save the review comments with the project.
    SaveReview,
    /// Keep the unfolded features for the next start, if they changed.
    SaveFolds,
    /// Whether a held press drags the cursor's range on, or the selection
    /// of the comment being written.
    Drags {
        rows: bool,
        editor: bool,
    },
    Do(Outcome),
    /// The keys typed in the diff while it was read again after a cut, now
    /// that it is (or no longer will be): each as a key on the panel.
    Replay(Vec<(ModifiersState, Keysym, Keysym)>),
}

/// The panel's parts a step works on: the panel, the rest of the panel
/// data as `Ctx`, and its read state.
struct Parts<'a> {
    panel: Option<&'a mut Panel>,
    ctx: Ctx<'a>,
    diff_reads: &'a mut Reads<PathBuf>,
    reading: &'a mut Option<DetailKey>,
}

impl Repos {
    fn parts(&mut self, env: &Env) -> Parts<'_> {
        let Repos {
            panel,
            batch,
            items,
            same_branches,
            top_branches,
            background,
            diff_reads,
            reading,
            ..
        } = self;
        Parts {
            panel: panel.as_mut(),
            ctx: Ctx {
                items,
                batch: batch.as_ref(),
                page: env.page,
                now: env.now,
                fetching: env.fetching,
                same: same_branches,
                top: top_branches,
                density: env.density,
                tree_share: env.tree_share,
                cols: env.cols,
                sheet_rows: env.sheet_rows,
                background,
            },
            diff_reads,
            reading,
        }
    }

    /// What the open panel shows; `title` names the project.
    pub(crate) fn view(&self, env: &Env, title: &str) -> Option<ReposView> {
        let ctx = Ctx {
            items: &self.items,
            batch: self.batch.as_ref(),
            page: env.page,
            now: env.now,
            fetching: env.fetching,
            same: &self.same_branches,
            top: &self.top_branches,
            density: env.density,
            tree_share: env.tree_share,
            cols: env.cols,
            sheet_rows: env.sheet_rows,
            background: &self.background,
        };
        Some(self.panel.as_ref()?.view(title, &ctx))
    }

    /// The diffs, log or stashes the open panel wants read and that aren't
    /// being read: each diff marked asked and given its ticket, the log or
    /// stashes marked reading.
    pub(crate) fn reads(&mut self, env: &Env) -> Vec<RepoEffect> {
        if !env.reads {
            return Vec::new();
        }
        let Parts {
            panel: Some(panel),
            ctx,
            diff_reads,
            reading,
        } = self.parts(env)
        else {
            return Vec::new();
        };
        let wanted = panel.diffs_wanted(&ctx);
        let key = panel
            .detail_wanted(&ctx)
            .filter(|key| reading.as_ref() != Some(key));
        let mut diffs = Vec::new();
        for want in wanted {
            panel.diff.asked(&want.0);
            // One read at a time per repository: the next once it is in.
            if let Some(ticket) = diff_reads.want(&want.0) {
                diffs.push((want, ticket));
            }
        }
        let mut effects = Vec::new();
        if !diffs.is_empty() {
            effects.push(RepoEffect::ReadDiffs(diffs));
        }
        if let Some(key) = key {
            *reading = Some(key.clone());
            effects.push(RepoEffect::ReadDetail(key));
        }
        effects
    }

    /// What follows every step on the open panel: the reads it now wants,
    /// its review and folds saved, then `then`.
    fn settled(&mut self, env: &Env, then: Vec<RepoEffect>) -> Vec<RepoEffect> {
        let mut effects = self.reads(env);
        if let Some(panel) = self.panel.as_mut() {
            if panel.diff.review_dirty {
                panel.diff.review_dirty = false;
                effects.push(RepoEffect::SaveReview);
            }
            effects.push(RepoEffect::SaveFolds);
        }
        effects.extend(then);
        effects
    }

    /// A key while the panel has the keyboard. Nothing without the panel.
    pub(crate) fn key(
        &mut self,
        env: &Env,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Vec<RepoEffect> {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return Vec::new();
        };
        let outcome = panel.key(mods, sym, typed, &ctx);
        self.settled(env, outcome.map(RepoEffect::Do).into_iter().collect())
    }

    /// Do `button`, as a menu asks.
    pub(crate) fn press(&mut self, env: &Env, button: ReposButton) -> Vec<RepoEffect> {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return Vec::new();
        };
        let outcome = panel.press(button, &ctx);
        self.settled(env, outcome.map(RepoEffect::Do).into_iter().collect())
    }

    /// A press on `hit`, the `count`th in a row: Shift+click on a diff row
    /// reaches the cursor's range there, Ctrl+click opens the code there in
    /// Zed, twice on a file opens it.
    pub(crate) fn hit(
        &mut self,
        env: &Env,
        hit: ReposHit,
        click: DiffClick,
        count: u32,
    ) -> Vec<RepoEffect> {
        let DiffClick {
            double,
            shift,
            ctrl,
        } = click;
        let (mut rows, mut editor) = (false, false);
        let Parts { panel, ctx, .. } = self.parts(env);
        let outcome = panel.and_then(|p| {
            if let (ReposHit::DiffRow(i), true) = (hit, ctrl) {
                return p.goto_detail_row(i, &ctx);
            }
            // On the comment being written, the caret goes there.
            if let ReposHit::DiffRow(i) = hit
                && p.press_editor(i, shift, count, &ctx)
            {
                editor = count == 1;
                return None;
            }
            if let (ReposHit::DiffRow(i), true, false) = (hit, shift, double) {
                p.extend_detail_row(i, &ctx);
                rows = p.drags_rows(&ctx);
                return None;
            }
            let outcome = p.click(hit, &ctx);
            rows = matches!(hit, ReposHit::DiffRow(_)) && !double && p.drags_rows(&ctx);
            match hit {
                ReposHit::Line(i) if double && p.is_file_line(i, &ctx) => {
                    p.press(ReposButton::OpenInZed, &ctx)
                }
                ReposHit::DiffRow(i) if double => p.open_detail_row(i, &ctx),
                _ => outcome,
            }
        });
        let mut then = vec![RepoEffect::Drags { rows, editor }];
        then.extend(outcome.map(RepoEffect::Do));
        self.settled(env, then)
    }

    /// The panel brought in line with the last Git status read, the review
    /// going to `agent`; then its reads, and the keys held meanwhile.
    pub(crate) fn refresh(&mut self, env: &Env, agent: Option<String>) -> Vec<RepoEffect> {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return Vec::new();
        };
        panel.agent = agent;
        panel.refresh(&ctx);
        self.read_then_replay(env)
    }

    /// The reads the panel now wants, then the keys held while its diff was
    /// read again.
    fn read_then_replay(&mut self, env: &Env) -> Vec<RepoEffect> {
        let mut effects = self.reads(env);
        if let Some(panel) = self.panel.as_mut() {
            let held = panel.diff.take_held();
            if !held.is_empty() {
                effects.push(RepoEffect::Replay(held));
            }
        }
        effects
    }

    /// Select the open panel's line of the repository at `root`.
    pub(crate) fn select_line(&mut self, env: &Env, root: &Path) -> Vec<RepoEffect> {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return Vec::new();
        };
        panel.select_repo(root, &ctx);
        let mut effects = self.reads(env);
        effects.push(RepoEffect::SaveFolds);
        effects
    }

    /// A held press dragged over the diff: on the comment being written
    /// (`editor`: its row, if over one, and column), else over `row`; with
    /// `step`, past the rows' edge, scrolling that many rows.
    pub(crate) fn drag(
        &mut self,
        env: &Env,
        editor: Option<(Option<usize>, usize)>,
        step: i64,
        row: Option<usize>,
    ) -> Vec<RepoEffect> {
        let Parts {
            panel: Some(p),
            ctx,
            ..
        } = self.parts(env)
        else {
            return Vec::new();
        };
        match (editor, step, row) {
            (Some((_, col)), step, _) if step != 0 => p.drag_editor_past(step, col, &ctx),
            (Some((Some(i), col)), ..) => p.drag_editor(i, col, &ctx),
            (Some((None, _)), ..) => {}
            (None, 0, Some(i)) => p.extend_detail_row(i, &ctx),
            (None, 0, None) => {}
            (None, step, _) => p.drag_past_rows(step, &ctx),
        }
        self.reads(env)
    }

    /// The wheel or the touchpad moved the branch menu (`over_menu`), the
    /// detail (`over_detail`) or the tree; nothing hovered while it moves.
    pub(crate) fn scroll(
        &mut self,
        env: &Env,
        motion: Motion,
        now: Instant,
        over_detail: bool,
        over_menu: bool,
    ) {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return;
        };
        if over_menu {
            panel.scroll_branches(motion, now, &ctx);
        } else {
            panel.scroll(motion, now, over_detail, &ctx);
        }
        if panel.scrolling(now) {
            panel.hover = None;
        }
    }

    /// Stand the detail, or else the tree, at line `pos`.
    pub(crate) fn stand_at(&mut self, env: &Env, pos: f64, detail: bool) {
        if let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        {
            panel.stand_at(pos, detail, &ctx);
        }
    }

    /// Move the lists on to `now` if they move on their own; whether one
    /// still moves. Nothing hovered while it does.
    pub(crate) fn scroll_tick(&mut self, env: &Env, now: Instant) -> bool {
        let Parts {
            panel: Some(panel),
            ctx,
            ..
        } = self.parts(env)
        else {
            return false;
        };
        if !panel.scrolling(now) {
            return false;
        }
        let moving = panel.scroll_tick(now, &ctx);
        if moving {
            panel.hover = None;
        }
        moving
    }

    /// The pointer is over `hit`; what the panel takes as hovered. Nothing
    /// while a list moves under the pointer: it is found again once they stop.
    pub(crate) fn hover(&mut self, now: Instant, hit: Option<ReposHit>) -> Option<ReposHit> {
        let panel = self.panel.as_mut()?;
        panel.hover = if panel.scrolling(now) { None } else { hit };
        panel.hover
    }

    /// The diff of the repository at `root` came back with `ticket`.
    pub(crate) fn diffs_read(
        &mut self,
        env: &Env,
        root: PathBuf,
        ticket: Ticket,
        got: Got<Vec<FileDiff>>,
    ) -> Vec<RepoEffect> {
        let Parts {
            panel,
            ctx,
            diff_reads,
            ..
        } = self.parts(env);
        match diff_reads.arrived(&root, ticket, got) {
            Arrived::Show(seen, files, again) => {
                if let Some(panel) = panel {
                    panel.set_diffs(root.clone(), seen, files, &ctx);
                    // Git status was read again meanwhile: read it again.
                    if again {
                        panel.diff.reread(&root);
                    }
                }
            }
            Arrived::ReadAgain | Arrived::Unchanged(true) => {
                if let Some(panel) = panel {
                    panel.diff.reread(&root);
                }
            }
            Arrived::Unchanged(false) => {}
            Arrived::Stale => return Vec::new(),
        }
        self.read_then_replay(env)
    }

    /// A file of the repository at `root` was edited from the diff: its
    /// diff read again straight away, what the read under way brings back
    /// being from before the edit.
    pub(crate) fn edited(&mut self, env: &Env, root: &Path) -> Vec<RepoEffect> {
        let Some(panel) = self.panel.as_mut() else {
            return Vec::new();
        };
        self.diff_reads.edited(&root.to_path_buf());
        panel.diff.reread(root);
        self.reads(env)
    }
}
