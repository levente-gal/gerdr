//! What a gerdr with a window adds to `tasks`.

use super::*;
use crate::{
    Gerdr,
    chrome::{FooterHit, FooterView},
    geometry::{Logical, Point, Rectangle},
    git::runner,
    ui::tooltip::Tooltip,
};

impl Gerdr {
    /// Look at the apps projects keep running every `KEPT_EVERY`.
    pub fn watch_tasks(&mut self) {
        use calloop::timer::{TimeoutAction, Timer};
        self.look_at_kept();
        let tick = |_, _: &mut (), state: &mut Gerdr| {
            state.look_at_kept();
            TimeoutAction::ToDuration(KEPT_EVERY)
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(KEPT_EVERY), tick)
        {
            tracing::warn!("background tasks: {err}");
        }
    }

    /// Look again at what reads files: the apps kept.
    pub fn look_at_kept(&mut self) {
        self.keep.look_at_kept(&self.projects.projects);
        self.keep.phone = crate::phone::devices::look();
    }

    /// Every task running in the background, in the footer's order.
    pub fn tasks(&self) -> Vec<Task> {
        // The flow daemon's (ADR 0026), and any of this process's own.
        let mut turns = self.repo_jobs.turns.clone();
        for turn in runner::turns() {
            if !turns.contains(&turn) {
                turns.push(turn);
            }
        }
        let mut tasks = git_tasks(&turns);
        tasks.extend(import_task(crate::panes::profile_import::importing()));
        tasks.extend(kept_tasks(&self.keep.kept));
        tasks.extend(self.view.feature_tasks(&self.projects));
        tasks.extend(self.machine_tasks());
        tasks.extend(self.sandbox_left_tasks());
        tasks.extend(self.take_tasks());
        tasks.extend(self.ai_work.tasks());
        tasks.extend(self.paused_task());
        tasks.extend(self.keep.phone.task(crate::sys::clock::now_secs()));
        tasks
    }

    /// What the tasks panel lists: the tasks, or in the Phone connections
    /// dialog the phone view and its phones.
    fn panel_tasks(&self) -> Vec<Task> {
        match &self.ui.overlays.tasks_panel {
            Some(panel) if panel.phones => self.keep.phone.rows(crate::sys::clock::now_secs()),
            _ => self.tasks(),
        }
    }

    /// How many tasks run: what the footer and the launcher count.
    pub fn running_tasks(tasks: &[Task]) -> usize {
        tasks.iter().filter(|t| t.runs()).count()
    }

    /// How high the footer is: nothing when the config file hides it.
    pub fn footer_height(&self) -> i32 {
        if self.settings.show_footer {
            chrome::status_bar_height(self.settings.density)
        } else {
            0
        }
    }

    /// Where the footer is, in window coordinates.
    pub fn footer_rect(&self) -> chrome::Rect {
        let size = self.output_size();
        let h = self.footer_height();
        Rectangle::new((0, size.h - h).into(), (size.w, h).into())
    }

    /// Whether `pos` is on the footer.
    pub fn on_footer(&self, pos: Point<f64, Logical>) -> bool {
        self.settings.show_footer && self.footer_rect().to_f64().contains(pos)
    }

    /// The footer: a chip per task that runs.
    pub fn footer_view(&self, tasks: &[Task]) -> Option<FooterView> {
        self.settings.show_footer.then(|| FooterView {
            tasks: tasks.iter().filter(|t| t.runs()).map(Task::view).collect(),
            hover: self.ui.hover.footer,
        })
    }

    /// Which of `tasks` the footer's chip `chip` is.
    fn footer_task(tasks: &[Task], chip: usize) -> Option<usize> {
        tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.runs())
            .nth(chip)
            .map(|(i, _)| i)
    }

    /// What of the footer is at `pos`, if any.
    pub fn footer_hit(&self, pos: Point<f64, Logical>) -> Option<FooterHit> {
        if !self.on_footer(pos) {
            return None;
        }
        let rect = self.footer_rect();
        let local = Point::from((pos.x, pos.y - rect.loc.y as f64));
        self.footer_drawn()?.hit(local)
    }

    /// The footer as the last frame drew it, in footer coordinates.
    fn footer_drawn(&self) -> Option<&chrome::FooterLayout> {
        let drawn = self.chrome.drawn().footer.as_ref();
        drawn.filter(|_| self.settings.show_footer)
    }

    /// A press on the footer: a task or the count opens the tasks panel; a
    /// machine's chip opens the machines panel on it, the phone view's the
    /// Phone connections dialog.
    pub fn footer_press(&mut self, pos: Point<f64, Logical>) {
        match self.footer_hit(pos) {
            Some(FooterHit::Task(chip)) => {
                let tasks = self.tasks();
                let i = Self::footer_task(&tasks, chip).unwrap_or(0);
                let opens = tasks.get(i).and_then(|t| match t.actions.first() {
                    Some((_, action @ (MenuAction::OpenMachines(_) | MenuAction::OpenPhones))) => {
                        Some(action.clone())
                    }
                    _ => None,
                });
                match opens {
                    Some(action) => self.menu_action(action),
                    None => self.open_tasks(i),
                }
            }
            Some(FooterHit::Count) => self.open_tasks(0),
            None => {}
        }
    }

    /// The pointer moved: light what of the footer it is on, and offer
    /// what a chip is for.
    pub fn footer_motion(&mut self, pos: Option<Point<f64, Logical>>) -> Option<Tooltip> {
        let hit = pos.and_then(|pos| self.footer_hit(pos));
        self.ui.hover.footer = hit;
        let hit = hit?;
        let rect = self.footer_rect();
        let tasks = self.tasks();
        let layout = self.footer_drawn()?;
        let shift = |r: chrome::Rect| Rectangle::new(r.loc + Point::from((0, rect.loc.y)), r.size);
        match hit {
            FooterHit::Task(chip) => {
                let task = tasks.get(Self::footer_task(&tasks, chip)?)?;
                let text = format!("{}: {}", task.title, task.detail);
                Some(Tooltip::new(&text, shift(*layout.chips.get(chip)?)))
            }
            FooterHit::Count => Some(Tooltip::new("Background tasks", shift(layout.count))),
        }
    }

    /// Open the tasks panel at task `selected`.
    pub fn open_tasks(&mut self, selected: usize) {
        self.open_tasks_of(selected, false);
    }

    /// Open the tasks panel, or with `phones` the Phone connections dialog,
    /// at row `selected`. The other panels close: it would cover them.
    pub fn open_tasks_of(&mut self, selected: usize, phones: bool) {
        self.ui.overlays.switcher = None;
        self.repos.close();
        self.ui.overlays.worktrees.close();
        self.ui.overlays.project_menu = None;
        self.ui.overlays.scrollback = None;
        if self.ui.overlays.inbox.is_open() {
            self.close_inbox();
        }
        self.stop_key_repeat();
        self.close_menu();
        self.ui.hover.tooltip.hide();
        self.chrome.drop_tooltip();
        self.ui.overlays.tasks_panel = Some(TasksPanel {
            selected,
            phones,
            ..TasksPanel::default()
        });
        self.reveal_task();
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Close the tasks panel.
    pub fn close_tasks(&mut self) {
        self.ui.overlays.tasks_panel = None;
        self.refresh_pointer_focus();
    }

    pub fn tasks_view(&self) -> Option<TasksView> {
        Some(
            self.ui
                .overlays
                .tasks_panel
                .as_ref()?
                .view(&self.panel_tasks()),
        )
    }

    /// Scroll the tasks panel so the selected task shows.
    fn reveal_task(&mut self) {
        let count = self.panel_tasks().len();
        let page = self.tasks_page(count);
        if let Some(panel) = self.ui.overlays.tasks_panel.as_mut() {
            panel.reveal(count, page);
        }
    }

    /// A key while the tasks panel has the keyboard (see `TasksPanel::key`).
    pub fn tasks_key(&mut self, mods: &ModifiersState, sym: Keysym) -> Option<Outcome> {
        let tasks = self.panel_tasks();
        let page = self.tasks_page(tasks.len());
        let panel = self.ui.overlays.tasks_panel.as_mut()?;
        panel.key(mods, sym, &tasks, page)
    }

    /// The wheel or touchpad over the tasks panel: `rows` rows on.
    pub fn tasks_scroll(&mut self, rows: i32) {
        let count = self.panel_tasks().len();
        let page = self.tasks_page(count);
        if let Some(panel) = self.ui.overlays.tasks_panel.as_mut() {
            panel.scroll(rows, count, page);
        }
    }

    /// The tasks panel as the last frame drew it, while it is open.
    fn tasks_drawn(&self) -> Option<&chrome::TasksLayout> {
        let drawn = self.chrome.drawn().tasks.as_ref();
        drawn.filter(|_| self.ui.overlays.tasks_panel.is_some())
    }

    /// How many tasks the panel shows at once.
    fn tasks_page(&self, count: usize) -> usize {
        chrome::tasks_shown(count, self.output_size(), self.footer_height()).max(1)
    }

    /// Do what the tasks panel asked: an action leaves it open, to see
    /// what it did.
    pub fn apply_tasks(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Close => self.close_tasks(),
            Outcome::Run(action) => {
                // What opens elsewhere closes the panel.
                if matches!(
                    action,
                    MenuAction::SetupLog(..) | MenuAction::Repos | MenuAction::OpenMachines(_)
                ) {
                    self.close_tasks();
                }
                self.menu_action(action);
            }
        }
    }

    /// A left click while the tasks panel is open: off it closes it, on a
    /// row selects it, on a button presses it, on a key hint presses its
    /// key.
    pub fn tasks_click(&mut self, pos: Point<f64, Logical>) {
        let Some(hit) = self.tasks_drawn().map(|layout| layout.hit(pos)) else {
            return;
        };
        let tasks = self.panel_tasks();
        let Some(view) = self
            .ui
            .overlays
            .tasks_panel
            .as_ref()
            .map(|p| p.view(&tasks))
        else {
            return;
        };
        let outcome = match hit {
            None => Some(Outcome::Close),
            Some(TasksHit::Panel) => None,
            Some(TasksHit::Hint(i)) => {
                let keys = view.hints.get(i).map(|(k, _)| k.clone());
                if let Some(keys) = keys {
                    self.press_hint(crate::overlay::Overlay::Tasks, &keys, pos);
                }
                None
            }
            Some(TasksHit::Row(i)) => {
                if let Some(panel) = self.ui.overlays.tasks_panel.as_mut()
                    && panel.selected != i
                {
                    panel.selected = i;
                    panel.button = 0;
                }
                None
            }
            Some(TasksHit::Button(i, b)) => {
                if let Some(panel) = self.ui.overlays.tasks_panel.as_mut() {
                    panel.selected = i;
                    panel.button = b;
                }
                tasks
                    .get(i)
                    .and_then(|t| t.actions.get(b))
                    .map(|(_, action)| Outcome::Run(action.clone()))
            }
        };
        if let Some(outcome) = outcome {
            self.apply_tasks(outcome);
        }
    }

    /// The pointer moved while the tasks panel is open.
    pub fn tasks_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.tasks_drawn().and_then(|layout| layout.hit(pos));
        if let Some(panel) = self.ui.overlays.tasks_panel.as_mut() {
            panel.hover = hit;
        }
    }
}

impl crate::overlay::Popup for TasksPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::panel("the background tasks", crate::Action::Tasks, false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.tasks_panel.is_some())
    }

    fn panel(&self, g: &crate::Gerdr) -> Option<chrome::Rect> {
        Some(g.tasks_drawn()?.panel)
    }

    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.tasks_click(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.tasks_drawn()
            .is_some_and(|layout| layout.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.tasks_hover(pos);
        None
    }

    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g.tasks_drawn().map_or(&[][..], |layout| &layout.rows);
        let rows = g.motion_rows(motion, crate::overlay::row_pitch(rows));
        if rows != 0 {
            g.tasks_scroll(rows as i32);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.tasks_key(mods, sym)?;
        Some(crate::overlay::later(move |g| g.apply_tasks(outcome)))
    }

    fn close(&self, g: &mut crate::Gerdr) {
        g.apply_tasks(Outcome::Close);
    }

    // Over the others, it makes way for the panel asked for.
    fn makes_way(&self, g: &mut crate::Gerdr, action: &crate::Action) {
        if crate::overlay::opens_panel(action) {
            g.close_tasks();
        }
    }
}

impl crate::state::Keep {
    /// Look again at the apps `projects` keep running.
    pub fn look_at_kept(&mut self, projects: &[crate::projects::Project]) {
        self.kept = projects
            .iter()
            .filter_map(|p| {
                let apps = keep::app_names(&p.id);
                (!apps.is_empty()).then(|| Kept {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    apps,
                })
            })
            .collect();
    }
}
