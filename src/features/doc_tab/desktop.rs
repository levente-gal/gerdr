//! What a gerdr with a window adds to `doc_tab`.

use super::*;
use crate::{
    Drag, Gerdr,
    chat::plan_review,
    chrome::{DOCK_MIN_WIDTH, DetailView, DocPageHit, ReposView},
    features::{
        doc_steps::{DocEffect, PressFacts},
        stages::doc_review::{self, Failed},
    },
    geometry::{Logical, Point},
    git::worktrees::diff::{ChatPlanOf, Env, Shown},
    keys::ModifiersState,
    text::doc_page,
    ui::{scroll::Motion, tooltip::Tooltip},
};
use crate::{Tab, TabKind};
use std::path::Path;
use std::time::Instant;
use xkeysym::Keysym;

impl Gerdr {
    /// The file's tab showing, if the shown tab is one.
    pub(crate) fn review_tab(&self) -> Option<&ReviewTab> {
        self.tab()?.review()
    }

    /// `review_tab`, to change.
    pub(crate) fn review_tab_mut(&mut self) -> Option<&mut ReviewTab> {
        let ws = self.workspaces.get_mut(self.active_workspace)?;
        ws.tabs.get_mut(ws.active_tab)?.review_mut()
    }

    /// What the mode switch's click means at index `i` of what it shows.
    pub(crate) fn doc_mode_at(&self, i: usize) -> Option<DocMode> {
        let label = self.doc_tab_view()?.modes?.labels.get(i)?.clone();
        DocMode::ALL.into_iter().find(|m| m.label() == label)
    }

    /// Whether the output has room for the review beside its page.
    pub(crate) fn doc_wide(&self) -> bool {
        self.output_size().w >= DOCK_MIN_WIDTH
    }

    /// What the review's views and keys need of the chrome in `mode`. Its
    /// columns are those it shows in, so going to Preview and back doesn't
    /// wrap its comments anew.
    pub(crate) fn doc_env(&self, mode: DocMode) -> Env {
        let area = self.content_rect();
        let share = match mode {
            DocMode::Preview => 1.0,
            _ => detail_share(mode, self.doc_wide(), self.doc_share),
        };
        let (left, _, right) = chrome::split_rects(area, share);
        // Its comments show on the page too: they wrap to fit its column.
        let page = match mode {
            DocMode::Preview => area,
            _ => right,
        };
        let column = Rect::new(
            page.loc,
            (chrome::doc_column_w(page.size.w), page.size.h).into(),
        );
        let cols = match mode {
            DocMode::Review => chrome::diff_only_cols(left),
            DocMode::Preview => chrome::diff_only_cols(column),
            DocMode::Split => chrome::diff_only_cols(left).min(chrome::diff_only_cols(column)),
        };
        Env {
            page: chrome::diff_only_page(area, self.settings.density),
            cols,
            density: self.settings.density,
            sheet_rows: chrome::repos_sheet_rows(area, true),
            tree_page: chrome::diff_tree_page(area, self.settings.density),
            tree_share: 0.0,
        }
    }

    /// What the shown file's tab paints, whatever is over it.
    pub(crate) fn doc_tab_view(&self) -> Option<ReposView> {
        let Some(tab) = self.review_tab() else {
            return self.inline_review_view();
        };
        let file = tab.wd.doc()?.file;
        let mut view = tab.wd.repos_view(self.doc_env(tab.mode));
        let wide = self.doc_wide();
        view.flat = true;
        view.detail_share = detail_share(tab.mode, wide, self.doc_share);
        view.modes = mode_switch(file, tab.mode, wide);
        // Preview keeps the review's title row over the page, with its
        // buttons: Approve and Send back are had there as in Review.
        if tab.mode == DocMode::Preview {
            let detail = std::mem::take(&mut view.detail);
            view.detail = DetailView {
                title: detail.title,
                title_buttons: detail.title_buttons,
                // The page's search, where the review's goes.
                search: self.doc_search_bar(tab),
                ..DetailView::default()
            };
        }
        if tab.on_page() {
            view.detail.focused = false;
        }
        // In Split, the page with the keys shows its search there instead.
        if tab.mode == DocMode::Split && tab.on_page() && tab.search.is_some() {
            view.detail.search = self.doc_search_bar(tab);
        }
        Some(view)
    }

    /// Bring the shown file's tab up to date, every frame: read when it
    /// comes to show; its page laid out where the view leaves room for it,
    /// standing where its review does.
    pub(crate) fn sync_doc_tab(&mut self) -> Option<ReposView> {
        let shown = self.tab().filter(|t| t.review().is_some()).map(|t| t.id);
        if shown != self.doc_tab_shown {
            self.doc_tab_shown = shown;
            self.doc_review_read();
            // What it says it is locked by is the latest there is.
            if let Some((project, slug)) = (self.review_tab())
                .and_then(|r| r.wd.doc())
                .map(|d| (d.project.clone(), d.slug.clone()))
            {
                self.probe_feature(&project, &slug);
            }
        }
        // No file's tab: a feature's review on its page paints the same way.
        if shown.is_none() {
            return self.sync_inline_review();
        }
        self.doc_stand();
        let workspace = self.active_workspace;
        let env = self.doc_env(self.review_tab()?.mode);
        let row_h = chrome::repos_detail_line(self.settings.density);
        let review = self.review_tab_mut()?;
        review.wd.workspace = workspace;
        let shows = review.shows();
        let (made_in, hidden) = file_page::sides(shows);
        review.wd.diff.made_in = made_in;
        // Its lines wrap at the width it shows in, as the gap is dragged too.
        review.wd.with_diff(env, |diff, ctx| {
            diff.set_hidden(hidden, ctx);
            diff.rewrap(ctx);
        });
        let view = self.doc_tab_view()?;
        let page = chrome::repos_layout(&view, self.content_rect()).page;
        let review = self.review_tab_mut()?;
        review.page = page;
        let doc = review.wd.doc()?;
        let text = doc.text.as_deref().ok_or("The file can't be read");
        let dir = doc.path.parent().map(Path::to_path_buf);
        review.doc.set_text(text, dir.as_deref());
        let ReviewTab { wd, doc, .. } = review;
        review.shows = wd.with_diff(env, |diff, ctx| {
            file_page::project(diff, doc, shows, ctx, row_h)
        });
        self.sync_doc_scroll(env);
        Some(view)
    }

    /// Show `mode` in the shown file's tab (`ReviewTab::set_mode`).
    pub(crate) fn set_doc_mode(&mut self, mode: DocMode) {
        if let Some(effects) = self.review_tab_mut().map(|tab| tab.set_mode(mode)) {
            self.run_doc_effects(effects);
        }
    }

    /// Give pane `pane` of the shown file's tab the keys
    /// (`ReviewTab::focus_pane`).
    pub(crate) fn doc_focus(&mut self, pane: Pane) {
        let env = self.doc_env(DocMode::Split);
        if let Some(tab) = self.review_tab_mut() {
            tab.focus_pane(pane, env);
        }
    }

    /// Ctrl+Shift+V in a file's tab: the next mode round.
    pub(crate) fn cycle_doc_mode(&mut self) {
        let Some(tab) = self.review_tab() else {
            return;
        };
        if let Some(doc) = tab.wd.doc() {
            self.set_doc_mode(tab.mode.next(doc.file, self.doc_wide()));
        }
    }

    /// Whether this press goes to the next of the shown file's tab's modes
    /// (`ReviewTab::cycles`).
    pub(crate) fn doc_cycles(&self, mods: &ModifiersState, sym: Keysym) -> bool {
        self.review_tab().is_some_and(|tab| tab.cycles(mods, sym))
    }

    /// Whether the shown file's tab has the keys now: a feature's review on
    /// its page once pressed on, a file's tab always.
    pub(crate) fn doc_tab_takes_keys(&self) -> bool {
        if let Some(wd) = self.inline_wd() {
            let rail = self
                .ui
                .overlays
                .feature_tab
                .panel
                .as_ref()
                .is_some_and(|p| p.rail_keys);
            return !rail || wd.sheet(self.inline_env()).is_some();
        }
        self.review_tab().is_some()
    }

    /// Whether the shown file's tab takes the pointer at `pos`.
    pub(crate) fn doc_tab_covers(&self, pos: Point<f64, Logical>) -> bool {
        match self.review_tab() {
            Some(_) => self.content_rect().to_f64().contains(pos),
            None => self.inline_wd().is_some() && self.review_area().to_f64().contains(pos),
        }
    }

    /// Show `file` of feature `slug` in its tab: one already open as it
    /// stands, a new one as `DocMode::default_for` it.
    pub fn open_doc_tab(&mut self, project: &str, slug: &str, file: DocFile) {
        self.open_doc_tab_at(project, slug, file, None);
    }

    /// `open_doc_tab`, shown from line `line` of the file, if one is asked.
    pub fn open_doc_tab_at(&mut self, project: &str, slug: &str, file: DocFile, line: Option<f64>) {
        let (doc, text) = match self.read_doc(project, slug, file) {
            Ok(read) => read,
            Err(failed) => return self.show_failed(failed),
        };
        self.close_panels_for_tab();
        self.in_feature_workspace(project, slug, |gerdr, w| {
            let t = gerdr.doc_tab_in(w, file).unwrap_or_else(|| {
                let shown = DocMode::default_for(file);
                gerdr.insert_doc_tab(w, doc, text, shown)
            });
            gerdr.switch_workspace(w);
            gerdr.switch_tab(t);
        });
        if let Some(tab) = self.review_tab_mut().filter(|_| line.is_some()) {
            tab.goto = line;
        }
        self.refresh_pointer_focus();
    }

    /// Show plan item `item_id` of pane `pane_id`'s chat in a file's tab of
    /// the pane's workspace, to comment on and send back
    /// (`chat::plan_review`): one already open as it stands.
    pub(crate) fn open_chat_plan(&mut self, pane_id: &str, item_id: &str) {
        let Some(text) = self.chat_plan_text(pane_id, item_id) else {
            return self.show_warning("That plan is gone from the chat".into());
        };
        let Some((w, _)) = self.herdr_pane_place(pane_id) else {
            return self.show_warning("That agent's pane is gone".into());
        };
        let key = plan_review::key(item_id);
        let file = DocFile::ChatPlan(key);
        let open = self.doc_tab_in(w, file);
        if open.is_none() {
            plan_review::tidy(key);
        }
        let dir =
            (self.chat_agent(pane_id).and_then(|a| a.cwd.clone())).unwrap_or_else(plan_review::dir);
        self.close_panels_for_tab();
        let t = open.unwrap_or_else(|| {
            let chat = ChatPlanOf {
                pane_id: pane_id.into(),
                item_id: item_id.into(),
                waits: self.plan_ask_waits(pane_id, item_id),
            };
            let project = self.project.clone().unwrap_or_default();
            let doc = doc_review::chat_plan_doc(&project, key, chat, &text, &dir);
            self.insert_doc_tab(w, doc, text, DocMode::default_for(file))
        });
        self.switch_workspace(w);
        self.switch_tab(t);
        self.refresh_pointer_focus();
    }

    /// The panels a tab coming to show would sit under close, the
    /// repositories panel kept as it was.
    pub(crate) fn close_panels_for_tab(&mut self) {
        self.ui.overlays.switcher = None;
        self.ui.overlays.project_menu = None;
        self.ui.overlays.tasks_panel = None;
        if self.ui.overlays.inbox.is_open() {
            self.close_inbox();
        }
        self.ui.overlays.scrollback = None;
        self.ui.overlays.worktrees.close();
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        if self.repos.worktree.is_some() {
            self.worktree_save_review();
            self.repos.close_worktree();
        }
        if let Some(panel) = self.repos.panel.take() {
            self.repos.kept = Some((self.project.clone(), panel));
        }
    }

    /// The tab of workspace `w` showing `file`, if any.
    pub(crate) fn doc_tab_in(&self, w: usize, file: DocFile) -> Option<usize> {
        let tabs = &self.workspaces.get(w)?.tabs;
        tabs.iter().position(|tab| {
            let doc = tab.review().and_then(|r| r.wd.doc());
            doc.is_some_and(|doc| doc.file == file)
        })
    }

    /// Make `doc`, read as `text`, a tab of workspace `w` in `mode`, after
    /// the others, so none is numbered again; what is shown kept shown.
    /// Where it went.
    pub(crate) fn insert_doc_tab(
        &mut self,
        w: usize,
        doc: DocOf,
        text: String,
        mode: DocMode,
    ) -> usize {
        let review = match doc.file {
            DocFile::Stage(_)
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_)
            | DocFile::ChatPlan(_) => review::load_file(&doc.comments),
            DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings
            | DocFile::PlanChanges
            | DocFile::DraftChanges(..)
            | DocFile::Suggestions => Review::default(),
        };
        let mut wd = WorktreeDiff::of_doc(doc, w, review);
        wd.set_doc(Ok(text), self.doc_env(mode));
        let ws = &mut self.workspaces[w];
        let t = ws.tabs.len();
        ws.tabs.insert(
            t,
            Tab {
                kind: TabKind::Review(Box::new(ReviewTab::new(wd, mode))),
                ..Tab::default()
            },
        );
        t
    }

    /// Bring back the file's tab `saved` as tab `t` of workspace `w`, if
    /// its feature and file are still there. Whether it came.
    pub(crate) fn restore_doc_tab(&mut self, w: usize, saved: DocRecord, t: usize) -> bool {
        // A chat's plan isn't brought back: its card opens it again, its
        // comments kept.
        if let DocFile::ChatPlan(_) | DocFile::Proposal(_) = saved.file {
            return false;
        }
        let (Some(project), Some(slug)) = (
            self.project.clone(),
            self.workspace_feature(w).map(|f| f.slug.clone()),
        ) else {
            return false;
        };
        let (doc, text) = match self.read_doc(&project, &slug, saved.file) {
            Ok(read) => read,
            // Its file gone or unreadable, the tab goes: nothing to show.
            Err(failed) => {
                let why = match failed {
                    Failed::Warning(why) | Failed::Error(why) => why,
                };
                let file = saved.file;
                tracing::info!("not bringing back the {file:?} tab of {project}/{slug}: {why}");
                return false;
            }
        };
        let at = self.insert_doc_tab(w, doc, text, saved.mode.of(saved.file));
        // In the place it was saved at, among the others.
        let ws = &mut self.workspaces[w];
        let t = t.min(ws.tabs.len() - 1);
        if at != t {
            let tab = ws.tabs.remove(at);
            ws.tabs.insert(t, tab);
        }
        true
    }

    /// The tabs of feature `slug`'s files that `done` says are done with
    /// close, but one with a comment being written: once its stage is
    /// approved its files are only read, and the stage's page opens them
    /// again. One shown leaves the feature's tab showing.
    pub(crate) fn close_done_doc_tabs(
        &mut self,
        project: &str,
        slug: &str,
        done: impl Fn(DocFile) -> bool,
    ) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let ws = &self.workspaces[w];
        let ids: Vec<u64> = (ws.tabs.iter())
            .filter(|tab| {
                tab.review().is_some_and(|r| {
                    r.wd.diff.editing.is_none() && r.wd.doc().is_some_and(|d| done(d.file))
                })
            })
            .map(|tab| tab.id)
            .collect();
        let shown = ws
            .tabs
            .get(ws.active_tab)
            .is_some_and(|t| ids.contains(&t.id));
        if shown {
            self.workspaces[w].active_tab = 0;
        }
        for id in ids {
            if let Some((w, t)) = self.tab_place(id) {
                self.close_tab_in(w, t);
            }
        }
        if shown && w == self.active_workspace {
            self.switch_tab(0);
        }
    }

    /// The file's tab `idx` of workspace `w` is closed for good: it goes
    /// once its page's window does, and what its vim edits could undo goes
    /// with it, since its agent may write the file meanwhile.
    pub(crate) fn doc_tab_closing(&mut self, w: usize, idx: usize) {
        let Some(review) = (self.workspaces.get_mut(w))
            .and_then(|ws| ws.tabs.get_mut(idx))
            .and_then(Tab::review_mut)
        else {
            return;
        };
        review.closing = true;
        let root = review.wd.root.clone();
        self.repos.cuts.retain(|d| d.root != root);
        self.repos.undone.retain(|d| d.root != root);
    }

    /// The gap between the review and its page, if it is at `pos`.
    pub(crate) fn doc_gap_at(&self, pos: Point<f64, Logical>) -> Option<Drag> {
        if self.ui.overlays.context_menu.is_some() || self.grabbing_overlay().is_some() {
            return None;
        }
        let layout = self.chrome.drawn().doc.as_ref()?;
        if layout.sheet.is_some() {
            return None;
        }
        // Beside a feature's review, its file list.
        if layout.splitter.to_f64().contains(pos) {
            return Some(Drag::ReposSplit);
        }
        let gap = layout.page_gap?.to_f64();
        let near = pos.x >= gap.loc.x - 2.0
            && pos.x <= gap.loc.x + gap.size.w + 2.0
            && pos.y >= gap.loc.y
            && pos.y <= gap.loc.y + gap.size.h;
        near.then_some(Drag::DocSplit)
    }

    /// The gap between the review and its page dragged to `pos`.
    pub(crate) fn doc_drag_to(&mut self, pos: Point<f64, Logical>) {
        let area = self.content_rect();
        let share = (pos.x - area.loc.x as f64) / area.size.w.max(1) as f64;
        self.doc_share = share.clamp(DOCK_SHARE_MIN, DOCK_SHARE_MAX);
    }

    /// Where the repositories panel goes: centred in the output; the
    /// review of a file's tab across the tab, with no panel over it.
    pub fn repos_rect(&self) -> Rect {
        match self.diff_shown() {
            Shown::ReviewTab | Shown::Inline => self.review_area(),
            Shown::Worktree | Shown::Panel | Shown::None => {
                chrome::repos_panel_rect(self.output_size())
            }
        }
    }

    /// Where a review laid flat into its tab goes: across the tab, but for
    /// a feature's on its page, under the rail.
    pub(crate) fn review_area(&self) -> Rect {
        let on_page = self
            .inline_wd()
            .and(self.ui.overlays.feature_tab.panel.as_ref());
        (on_page.and_then(|panel| panel.review_rect)).unwrap_or_else(|| self.content_rect())
    }

    /// The shown file's page as the last frame drew it: what presses, the
    /// pointer and drags on it answer from (ADR 0007).
    pub(crate) fn file_page_drawn(&self) -> Option<&chrome::DrawnPage> {
        self.review_tab()?;
        self.chrome.drawn().file_page.as_ref()
    }

    /// The shown file's tab's page, as the chrome paints it: none in
    /// Review, where it hides.
    pub(crate) fn doc_page_view(&self) -> Option<DocPageView> {
        self.review_tab()?.page_view()
    }

    /// Stand the shown file's page and its review together: the one moved
    /// since they last stood so takes the other along, the review when
    /// both did (as a new text has the page stand where its review does).
    /// Then a caret moved to a block out of view moves the page as little
    /// as shows it, and the review stays where it is.
    fn sync_doc_scroll(&mut self, env: Env) {
        let Some(tab) = self.review_tab_mut() else {
            return;
        };
        let Some(rect) = tab.page else {
            tab.doc.stood = None;
            tab.followed = None;
            return;
        };
        // Not laid out yet, they stand together once it is.
        let Some((h, spans)) = tab.spans(rect) else {
            return;
        };
        let b = doc_page::bounds(h, f64::from(rect.size.h));
        let lines = tab.doc.lines.clone();
        let page_line = |doc: &DocPage| doc_page::y_line(&lines, &spans, doc.top());
        if let Some(line) = tab.goto.take() {
            let review = tab.wd.with_diff(env, |diff, ctx| {
                diff.stand_at_line(line, ctx);
                diff.top_line()
            });
            let y = doc_page::line_y(&lines, &spans, line);
            tab.doc.scroll.jump(y.clamp(0.0, b.max));
            tab.doc.stood = Some((page_line(&tab.doc), review.unwrap_or(line)));
            return;
        }
        let review = tab.wd.diff.top_line();
        let moved = |was: f64, now: f64| (was - now).abs() >= SCROLL_STILL;
        let (page, review) = match (tab.doc.stood, review) {
            (Some((p, r)), Some(now)) if !moved(r, now) && moved(p, page_line(&tab.doc)) => {
                let line = page_line(&tab.doc);
                let top = tab.wd.with_diff(env, |diff, ctx| {
                    diff.stand_at_line(line, ctx);
                    diff.top_line()
                });
                (line, top.unwrap_or(line))
            }
            (Some((p, r)), Some(now)) if !moved(r, now) => (p, r),
            (_, Some(now)) => {
                let y = doc_page::line_y(&lines, &spans, now);
                tab.doc.scroll.jump(y.clamp(0.0, b.max));
                (page_line(&tab.doc), now)
            }
            (_, None) => (page_line(&tab.doc), 1.0),
        };
        tab.doc.stood = Some((page, review));
        let follow = tab.shows.follow;
        if std::mem::replace(&mut tab.followed, follow) == follow {
            return;
        }
        let shows = &tab.shows;
        let span = match follow {
            Some(Spot::Card(k)) => {
                chrome::doc_card_spans(&tab.doc.blocks, rect, &shows.cards, shows.row_h)
                    .and_then(|cards| cards.get(k).copied())
            }
            Some(Spot::Block(b)) => spans.get(b).copied(),
            None => None,
        };
        let Some((top, bottom)) = span else {
            return;
        };
        // The page's content starts this far down it.
        let (top, bottom) = (f64::from(top), f64::from(bottom) + chrome::DOC_PAGE_ROOM);
        let (shown, view) = (
            tab.doc.top(),
            f64::from(rect.size.h) - chrome::DOC_PAGE_ROOM,
        );
        let to = match () {
            _ if top < shown => top,
            _ if bottom > shown + view => (bottom - view).min(top),
            _ => return,
        };
        tab.doc.scroll.jump(to.clamp(0.0, b.max));
        tab.doc.stood = Some((page_line(&tab.doc), review));
    }

    /// Move the shown file's page on to `now`. Whether it still moves.
    pub(crate) fn doc_page_scroll_tick(&mut self, now: Instant) -> bool {
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        let Some(rect) = tab.page else {
            return false;
        };
        // Not laid out yet, it moves on once it is.
        let Some((h, _)) = tab.spans(rect) else {
            return true;
        };
        tab.doc
            .scroll
            .tick(now, doc_page::bounds(h, f64::from(rect.size.h)))
    }

    /// The wheel or the touchpad moved the shown file's page, if `pos` is
    /// on it. Whether it was.
    pub(crate) fn doc_page_scroll(&mut self, pos: Point<f64, Logical>, motion: Motion) -> bool {
        let Some(tab) = self.review_tab_mut() else {
            return false;
        };
        let Some(rect) = tab.page.filter(|r| r.to_f64().contains(pos)) else {
            return false;
        };
        let Some((h, _)) = tab.spans(rect) else {
            return true;
        };
        doc_page::scroll(
            &mut tab.doc,
            motion,
            doc_page::bounds(h, f64::from(rect.size.h)),
        );
        true
    }

    /// The shown file's tab, and its page as the last frame drew it.
    fn doc_parts(&mut self) -> Option<(&mut ReviewTab, Option<&chrome::DrawnPage>)> {
        let ws = self.workspaces.get_mut(self.active_workspace)?;
        let tab = ws.tabs.get_mut(ws.active_tab)?.review_mut()?;
        Some((tab, self.chrome.drawn().file_page.as_ref()))
    }

    /// A key while the shown file's tab has the keys (`ReviewTab::key`):
    /// whether it took it; else it is the review's.
    pub(crate) fn doc_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> bool {
        let env = self.doc_env(self.review_tab().map_or(DocMode::Review, |t| t.mode));
        let Some((tab, page)) = self.doc_parts() else {
            return false;
        };
        let Some(effects) = tab.key(mods, sym, typed, page, env) else {
            return false;
        };
        self.run_doc_effects(effects);
        true
    }

    /// Do what a step of the shown file's tab asked, in order.
    pub(crate) fn run_doc_effects(&mut self, effects: Vec<DocEffect>) {
        for effect in effects {
            match effect {
                DocEffect::StopRepeat => self.stop_key_repeat(),
                DocEffect::OpenLink(url) => self.doc_page_link(url),
                DocEffect::Copy(text) => {
                    let note = crate::features::page_text::copied_note(&text);
                    self.copy_text(text);
                    self.show_success(note);
                }
                DocEffect::Warn(why) => self.show_warning(why.into()),
                DocEffect::Button(button) => {
                    let click = crate::git::worktrees::diff::DiffClick::default();
                    self.worktree_diff_hit(chrome::ReposHit::Button(button), click);
                }
                DocEffect::HoldDiff { editor } => self.ui.mouse.hold_diff(false, editor),
            }
        }
    }

    /// A press on the search in the title row while the page has the keys
    /// (Preview, or Split's page pressed on last): whether it was the
    /// page's; else the bar is the review's.
    pub(crate) fn doc_search_click(&mut self, part: chrome::SearchPart) -> bool {
        let Some(tab) = self.review_tab_mut().filter(|t| t.on_page()) else {
            return false;
        };
        match page_search::click(&mut tab.search, part) {
            // The page's closed, Split's title row shows the review's.
            None => return false,
            Some(page_search::Did::GoTo(back)) => {
                if let Some((tab, page)) = self.doc_parts() {
                    tab.go_to_match(back, page);
                }
            }
            Some(_) => {}
        }
        true
    }

    /// What the page's search says in the title row, as the review's says
    /// there: none while it is closed.
    fn doc_search_bar(&self, tab: &ReviewTab) -> Option<chrome::SearchBar> {
        let search = tab.search.as_ref()?;
        let view = self.doc_page_view()?;
        let keys: Vec<chrome::MatchKey> = (chrome::doc_page_found(&view).into_iter())
            .map(|(k, _)| k)
            .collect();
        // A comment being written has the keys (`ReviewTab::search_key`).
        Some(search.bar(&keys, tab.wd.diff.editing.is_some()))
    }

    /// A press at `pos` on the shown file's page (`ReviewTab::press`).
    /// Whether it was the page's.
    pub(crate) fn doc_page_click(&mut self, pos: Point<f64, Logical>) -> bool {
        let env = self.doc_env(self.review_tab().map_or(DocMode::Review, |t| t.mode));
        let count = self.ui.mouse.press_count;
        let shift = (self.seat.get_keyboard()).is_some_and(|k| k.modifier_state().shift);
        let Some((tab, Some(page))) = self.doc_parts() else {
            return false;
        };
        if !page.view.rect.to_f64().contains(pos) {
            return false;
        }
        let hit = chrome::doc_page_hit(page, pos);
        let Some(effects) = tab.press(hit, PressFacts { count, shift }, page, env) else {
            return false;
        };
        self.run_doc_effects(effects);
        true
    }

    /// A press on the comment being written on the shown file's page held
    /// to `pos` (`ReviewTab::drag`): false with it drawn on no card of it.
    pub(crate) fn doc_page_drag(&mut self, pos: Point<f64, Logical>) -> bool {
        let env = self.doc_env(self.review_tab().map_or(DocMode::Review, |t| t.mode));
        match self.doc_parts() {
            Some((tab, Some(page))) => tab.drag(page, pos, env),
            _ => false,
        }
    }

    /// Link `url` pressed on the shown file's page: a web page opens in a
    /// tab of the workspace, a file in Zed.
    fn doc_page_link(&mut self, url: String) {
        if crate::is_web_link(&url) {
            return self.open_page(self.active_workspace, url);
        }
        if let Some(file) = crate::text::markdown::file_target(&url, None) {
            self.open_linked_file(file);
        }
    }

    /// What the pointer at `pos` over the shown file's page offers: a dot's
    /// comments. `None` when it isn't on the page.
    pub(crate) fn doc_page_hover(&mut self, pos: Point<f64, Logical>) -> Option<Option<Tooltip>> {
        let drawn = self.file_page_drawn()?;
        if !drawn.view.rect.to_f64().contains(pos) {
            return None;
        }
        let hit = chrome::doc_page_hit(drawn, pos);
        if let Some(tab) = self.review_tab_mut() {
            tab.wd.hover = None;
        }
        let Some(DocPageHit::Said(b)) = hit else {
            return Some(None);
        };
        let said = &self.review_tab()?.shows.said;
        let text = said.iter().find(|(at, _)| *at == b)?.1.clone();
        let at = Rect::new(pos.to_i32_round(), (1, 1).into());
        Some(Some(Tooltip::new(&text, at)))
    }

    /// Whether what is at `pos` on the file's page does something when
    /// pressed: a link, a code block's Copy, a card or its button, the
    /// review's comment's dot. Not under a sheet, which takes the clicks.
    pub(crate) fn doc_page_control_at(&self, pos: Point<f64, Logical>) -> bool {
        let env = self.doc_env(DocMode::Preview);
        if self.review_tab().is_none_or(|t| t.wd.sheet(env).is_some()) {
            return false;
        }
        let hit = (self.file_page_drawn()).and_then(|drawn| chrome::doc_page_hit(drawn, pos));
        !matches!(hit, None | Some(DocPageHit::Block(..)))
    }
}

impl crate::overlay::Popup for DocPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            all_buttons: true,
            ..crate::overlay::Facts::tab("the file's tab", true)
        }
    }

    fn is_open(&self, g: &crate::Gerdr) -> bool {
        g.review_tab().is_some() || g.inline_wd().is_some()
    }

    fn has_keys(&self, g: &crate::Gerdr) -> bool {
        g.doc_tab_takes_keys()
    }

    /// It takes what lands in the tab, but over its page.
    fn covers(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.doc_tab_covers(pos)
    }

    /// The repositories panel laid flat: the right press opens a menu.
    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, button: u32) {
        g.repos_pointer_press(pos, button);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.repos_control_at(pos) || g.doc_page_control_at(pos)
    }

    fn hover(
        &self,
        g: &mut crate::Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.repos_hover(pos)
    }

    fn unhover(&self, g: &mut crate::Gerdr) {
        if let Some(review) = g.review_tab_mut() {
            review.wd.hover = None;
        }
    }

    /// Over the tab, its review moves.
    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.repos_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &crate::keys::ModifiersState,
        sym: xkeysym::Keysym,
        typed: xkeysym::Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.repos_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_repos(outcome)))
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<crate::chrome::FieldSpot> {
        Some(crate::chrome::repos_field(
            &g.repos_view()?,
            g.repos_drawn()?,
            g.scale(),
        ))
    }

    /// The tab holds its own search.
    fn field_mut<'g>(
        &self,
        g: &'g mut crate::Gerdr,
    ) -> Option<&'g mut crate::ui::text_field::TextField> {
        g.wd_mut()?.diff.search_field_mut()
    }
}

impl ReviewTab {
    /// How high its page is, and where each block is down it, with the
    /// cards' room: none till it is laid out.
    pub(in crate::features) fn spans(&self, rect: Rect) -> Option<(f64, Spans)> {
        let shows = &self.shows;
        chrome::doc_page_spans(&self.doc.blocks, rect, &shows.cards, shows.row_h)
    }
}
