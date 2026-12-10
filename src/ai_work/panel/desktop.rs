//! What a gerdr with a window adds to `panel`.

use super::*;
use crate::ui::tooltip::Tooltip;
use crate::{
    Gerdr,
    ai_work::{self, thread::Job},
    features::Done,
    geometry::Rectangle,
    overlay::Overlay,
    panes::scrollback::{Scrollback, Source},
    ui::toast::ToastHit,
};
use calloop::channel;

impl Gerdr {
    /// Open the stats panel, or close it again.
    pub(crate) fn toggle_ai_stats(&mut self) {
        match self.ui.overlays.ai_stats.is_some() {
            true => self.close_ai_stats(),
            false => self.open_ai_stats(),
        }
    }

    /// Open the stats panel on the open project's features, and read them.
    pub(crate) fn open_ai_stats(&mut self) {
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.worktrees.close();
        self.ui.overlays.project_menu = None;
        self.ui.overlays.inbox.close();
        self.ui.overlays.scrollback = None;
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let project = self.project.clone().map(|id| {
            let name = self
                .projects
                .project(&id)
                .map_or_else(|| id.clone(), |p| p.name.clone());
            (id, name)
        });
        // Over a feature's tab, on that feature, by the title its record has.
        let feature = (self.ui.overlays.feature_tab.panel.as_ref())
            .map(|p| (p.project.clone(), p.slug.clone()));
        self.ui.overlays.ai_stats_behind = None;
        self.ui.overlays.ai_stats = Some(match feature {
            Some((p, slug)) => {
                let title = self.feature(&p, &slug).map(|f| f.title.clone());
                StatsPanel::on_feature(project, (p, slug), title)
            }
            None => StatsPanel::new(project),
        });
        self.ai_stats_request();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Close the stats panel.
    pub(crate) fn close_ai_stats(&mut self) {
        self.ui.overlays.ai_stats = None;
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
    }

    /// Read the index again for the panel, if it is open: the AI work's
    /// thread took new lines in.
    pub(crate) fn ai_stats_refresh(&mut self) {
        if self
            .ui
            .overlays
            .ai_stats
            .as_ref()
            .is_some_and(|p| !p.reading)
        {
            self.ai_stats_request();
        }
    }

    /// Ask for the panel's scope off the loop; `ai_stats_read` takes it.
    fn ai_stats_request(&mut self) {
        let Some(panel) = self.ui.overlays.ai_stats.as_mut() else {
            return;
        };
        panel.reading = true;
        let scope = panel.scope.clone();
        let root = self.ai_work.root().map(Path::to_path_buf);
        self.feature_work(None, move |_| {
            let result = read(root.as_deref(), &scope);
            Done::AiStats { scope, result }
        });
    }

    /// The index was read for `scope`.
    pub(crate) fn ai_stats_read(&mut self, scope: Scope, result: Result<View, String>) {
        if let Err(err) = &result {
            tracing::warn!("reading the AI work's stats: {err}");
        }
        // The index has a feature's title and age only once it closed (its
        // snapshot): one still here says them as everywhere else.
        let result = result.map(|mut view| {
            for f in &mut view.features {
                if let Some(live) = self.feature(&f.project, &f.slug) {
                    f.title.clone_from(&live.title);
                    if f.created == 0 {
                        f.created = live.created;
                    }
                }
            }
            view
        });
        let page = self.ai_stats_page();
        // The index is made but still being filled: what it lacks is on the
        // way, not missing.
        let filling = self.ai_work.busy.is_some();
        // Closed since, or moved on to another scope: what was read is of
        // no use, and a newer read is under way for the scope shown.
        let Some(panel) = self.ui.overlays.ai_stats.as_mut() else {
            return;
        };
        if panel.scope != scope {
            return;
        }
        panel.reading = false;
        panel.view = Some(result.map(|view| View {
            scope,
            building: view.building || filling,
            ..view
        }));
        panel.settle(panel.selected, true, page, crate::sys::clock::now_secs());
        // Enter pressed while they were to come acts on them now.
        if std::mem::take(&mut panel.enter_queued)
            && let Some(outcome) = panel.drill(crate::sys::clock::now_secs())
        {
            self.apply_ai_stats(outcome);
        }
    }

    /// How many rows the panel's list shows.
    fn ai_stats_page(&self) -> usize {
        chrome::stats_page(self.output_size())
    }

    /// The panel as the last frame drew it, while it is open.
    pub(crate) fn ai_stats_drawn(&self) -> Option<&chrome::StatsLayout> {
        let drawn = self.chrome.drawn().stats.as_ref();
        drawn.filter(|_| self.ui.overlays.ai_stats.is_some())
    }

    /// What the panel shows, while it is open.
    pub(crate) fn ai_stats_view(&self) -> Option<StatsView> {
        Some(
            self.ui
                .overlays
                .ai_stats
                .as_ref()?
                .view(crate::sys::clock::now_secs()),
        )
    }

    /// A key while the panel has the keyboard. `sym` is the key's own
    /// symbol, `typed` the one with Shift and the layout applied.
    pub(crate) fn ai_stats_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<Outcome> {
        let page = self.ai_stats_page();
        let panel = self.ui.overlays.ai_stats.as_mut()?;
        panel.key(mods, sym, typed, page, crate::sys::clock::now_secs())
    }

    /// Do what the panel asked.
    pub(crate) fn apply_ai_stats(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Close => self.close_ai_stats(),
            Outcome::Read => self.ai_stats_request(),
            Outcome::NothingToOpen => {
                self.show_warning("This row has no transcript or log kept".into());
            }
            Outcome::Copy(text) => {
                self.copy_text(text);
                self.show_success("Copied the row".into());
            }
            Outcome::Rebuild => {
                if !self.ai_work.is_on() {
                    return self.show_warning("AI work isn't kept on this gerdr".into());
                }
                if matches!(self.ai_work.busy, Some(ai_work::Busy::Rescan { .. })) {
                    return self
                        .show_warning("The AI work's stats are being drawn again already".into());
                }
                // Read again once it is drawn (`Report::Rescanned`).
                self.ai_work.send(Job::Rescan);
                self.show_notice("Drawing the AI work's stats again from its files".into());
            }
            Outcome::Open { path, what, title } => self.ai_stats_open(path, what, title),
            Outcome::Delete(kept) => self.ask_delete_ai_work(kept),
        }
    }

    /// Ask before deleting the AI work kept of a feature: it can't be
    /// undone.
    fn ask_delete_ai_work(&mut self, kept: Kept) {
        let feature = (self.view.features.all.get(&kept.project))
            .and_then(|fs| fs.iter().find(|f| f.slug == kept.slug));
        // Its record isn't this: say where the feature itself stays.
        let then = match feature.map(|f| f.status) {
            Some(crate::feature::Status::Open) => " What its agents do from now on is still kept.",
            Some(_) => " The feature itself stays, with its stage files.",
            None => "",
        };
        let body = format!(
            "\u{201c}{}\u{201d}: its chats, prompts, check logs and stats on this machine, {}. This can't be undone.{then}",
            kept.title,
            size(kept.bytes),
        );
        self.ask(
            "Delete this feature's AI work?".into(),
            body,
            "Delete",
            crate::ui::confirm::Then::DeleteAiWork {
                project: kept.project,
                slug: kept.slug,
                title: kept.title,
            },
        );
    }

    /// Delete the AI work kept of feature `slug` of `project`, called
    /// `title`, on the AI work's thread; it says how it went
    /// (`Report::Deleted`). A feature still written here keeps what it
    /// does from now on.
    pub(crate) fn delete_ai_work(&mut self, project: &str, slug: &str, title: String) {
        let Some(jobs) = self.ai_work.sender() else {
            let why = match self.ai_work.is_on() {
                true => "the AI work's thread isn't running",
                false => "AI work isn't kept on this gerdr",
            };
            return self.show_error(format!(
                "Couldn't delete the AI work of \u{201c}{title}\u{201d}: {why}"
            ));
        };
        let going_on = (self.view.features.all.get(project))
            .and_then(|fs| fs.iter().find(|f| f.slug == slug))
            .map(|f| f.history.len());
        // What is on its way from another machine would land in it again.
        self.ai_work.stop_pull(project, slug);
        let job = Job::Delete {
            project: project.to_owned(),
            slug: slug.to_owned(),
            title: title.clone(),
            going_on,
        };
        if jobs.send(job).is_err() {
            tracing::warn!("ai work: deleting {project}/{slug}: its thread is gone");
            self.show_error(format!(
                "Couldn't delete the AI work of \u{201c}{title}\u{201d}: the AI work's thread isn't running"
            ));
        }
    }

    /// Unpack the file at `path` off the loop, and show it in the
    /// scrollback viewer in the panel's place.
    fn ai_stats_open(&mut self, path: PathBuf, what: String, title: String) {
        let (tx, rx) = channel::channel::<Result<String, String>>();
        let shown = what.clone();
        let inserted = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let channel::Event::Msg(result) = event {
                state.ai_stats_opened(&shown, &title, result);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("opening {}: {err}", path.display());
            let what = what.to_lowercase();
            return self.show_error(format!("Couldn't open the {what}: {err}"));
        }
        std::thread::spawn(move || {
            let result = readable(&path)
                .inspect_err(|err| tracing::warn!("reading {}: {err}", path.display()));
            // It fails only once the loop is gone: gerdr is quitting.
            let _ = tx.send(result);
        });
    }

    /// The text of `what` came, to show in the viewer in the panel's place.
    /// With the panel closed meanwhile it isn't shown: the user moved on.
    fn ai_stats_opened(&mut self, what: &str, title: &str, result: Result<String, String>) {
        if self.ui.overlays.ai_stats.is_none() {
            return;
        }
        let text = match result {
            Ok(text) => text,
            Err(err) => {
                let what = what.to_lowercase();
                return self.show_error(format!("Couldn't open the {what}: {err}"));
            }
        };
        // Esc from the viewer comes back to the panel as it was.
        self.ui.overlays.ai_stats_behind = self.ui.overlays.ai_stats.take().map(|mut panel| {
            panel.hover = None;
            panel
        });
        self.stop_key_repeat();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        let source = Source::File {
            what: what.to_owned(),
        };
        let mut viewer = Scrollback::of(source, title.to_owned(), &text, 0);
        // Over the app area, as the viewer goes with no pane under it.
        let area = self.content_rect();
        let inset = 4;
        let panel = Rectangle::new(
            (area.loc.x + inset, area.loc.y + inset).into(),
            (
                (area.size.w - 2 * inset).max(1),
                (area.size.h - 2 * inset).max(1),
            )
                .into(),
        );
        viewer.fit(chrome::scrollback_fit(panel));
        self.ui.overlays.scrollback = Some(viewer);
        self.refresh_pointer_focus();
    }

    /// A left click while the panel is open: outside it closes it, but on a
    /// toast presses that.
    pub(crate) fn ai_stats_click(&mut self, pos: Point<f64, Logical>) {
        let Some(view) = self.ai_stats_view() else {
            return;
        };
        let Some(layout) = self.ai_stats_drawn().cloned() else {
            return;
        };
        let outcome = match chrome::stats_hit(&view, &layout, pos) {
            Some(StatsHit::Hint(i)) => {
                if let Some((keys, _)) = view.hints.get(i) {
                    self.press_hint(Overlay::AiStats, keys, pos);
                }
                return;
            }
            Some(hit) => {
                let page = self.ai_stats_page();
                let panel = self.ui.overlays.ai_stats.as_mut();
                panel.and_then(|panel| panel.click(hit, page, crate::sys::clock::now_secs()))
            }
            None => match self.toast_press(pos) {
                Some(ToastHit::Action(action)) => {
                    self.menu_action(action);
                    None
                }
                Some(_) => None,
                None => Some(Outcome::Close),
            },
        };
        if let Some(outcome) = outcome {
            self.apply_ai_stats(outcome);
        }
    }

    /// The pointer moved while the panel is open: what it is over lights
    /// up, and the Back button says its key.
    pub(crate) fn ai_stats_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let layout = self.ai_stats_drawn()?.clone();
        let panel = self.ui.overlays.ai_stats.as_mut()?;
        panel.hover_at(pos, &layout, crate::sys::clock::now_secs())
    }

    /// Whether a control of the panel is at `pos`: the pointer is a hand
    /// over it.
    pub(crate) fn ai_stats_control_at(&self, pos: Point<f64, Logical>) -> bool {
        let Some(layout) = self.ai_stats_drawn() else {
            return false;
        };
        (self.ui.overlays.ai_stats.as_ref())
            .is_some_and(|panel| panel.control_at(pos, layout, crate::sys::clock::now_secs()))
    }

    /// The wheel or the touchpad moved the panel's list.
    pub(crate) fn ai_stats_scroll(&mut self, motion: crate::ui::scroll::Motion) {
        if self.ui.overlays.ai_stats.is_none() {
            return;
        }
        let rows = self.motion_rows(motion, chrome::stats_row() as f64);
        let page = self.ai_stats_page();
        if let Some(panel) = self.ui.overlays.ai_stats.as_mut() {
            panel.scroll_by(rows, page, crate::sys::clock::now_secs());
        }
    }

    /// Put the list where its scrollbar's thumb was dragged: `pos` rows
    /// (in pixels) down.
    pub(crate) fn ai_stats_scroll_to(&mut self, pos: f64) {
        let page = self.ai_stats_page();
        if let Some(panel) = self.ui.overlays.ai_stats.as_mut() {
            panel.scroll_to(pos, page, crate::sys::clock::now_secs());
        }
    }

    /// The query's field, for a press or a drag in it.
    pub(crate) fn ai_stats_field_mut(&mut self) -> Option<&mut TextField> {
        Some(&mut self.ui.overlays.ai_stats.as_mut()?.query)
    }
}

impl crate::overlay::Popup for AiStatsPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the AI work stats", crate::Action::AiStats, true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.ai_stats.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.ai_stats_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.ai_stats_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.ai_stats_control_at(pos)
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.ai_stats_hover(pos)
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.ai_stats_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.ai_stats_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_ai_stats(outcome)))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_ai_stats(Outcome::Close);
    }

    fn field_spot(&self, g: &crate::Gerdr) -> Option<chrome::FieldSpot> {
        chrome::stats_field(&g.ai_stats_view()?, g.ai_stats_drawn()?, g.scale())
    }

    fn field_mut<'g>(&self, g: &'g mut crate::Gerdr) -> Option<&'g mut TextField> {
        g.ai_stats_field_mut()
    }
}

impl StatsPanel {
    /// The pointer moved to `pos`, over the panel laid out as `layout`:
    /// what it is over lights up, and the Back and delete buttons say
    /// their keys.
    pub fn hover_at(
        &mut self,
        pos: Point<f64, Logical>,
        layout: &chrome::StatsLayout,
        now: u64,
    ) -> Option<Tooltip> {
        let view = self.view(now);
        let hit = chrome::stats_hit(&view, layout, pos);
        self.hover = hit;
        match hit? {
            StatsHit::Back => Some(Tooltip::new("Back to the list", layout.back?).key("Esc")),
            StatsHit::Delete(i) => {
                let rect = layout.deletes.iter().find(|(k, _)| *k == i)?.1;
                Some(Tooltip::new("Delete its AI work", rect).key("Shift+Del"))
            }
            _ => None,
        }
    }

    /// Whether a control of the panel laid out as `layout` is at `pos`.
    pub fn control_at(
        &self,
        pos: Point<f64, Logical>,
        layout: &chrome::StatsLayout,
        now: u64,
    ) -> bool {
        let view = self.view(now);
        !matches!(
            chrome::stats_hit(&view, layout, pos),
            None | Some(StatsHit::Panel | StatsHit::Query)
        )
    }
}
