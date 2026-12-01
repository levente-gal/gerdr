//! The repositories panel's steps: an event on the panel's own data, and
//! the effects the shell runs for it (ADR 0009). `Gerdr` builds an `Env`
//! once per event and never names `Ctx`.

use std::{path::PathBuf, time::SystemTime};

use smithay::input::keyboard::{Keysym, ModifiersState};

use crate::{
    chrome::{Density, ReposButton, ReposHit},
    git::diff_read::{Reads, Ticket},
    git::repos::{Ctx, DetailKey, DiffWanted, Outcome, Panel, Repos},
    git::worktrees::diff::DiffClick,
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
}
