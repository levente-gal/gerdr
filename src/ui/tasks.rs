//! The background tasks gerdr follows, for the footer and its tasks panel
//! (see `chrome::footer`): the git operations running in the repositories, and the apps projects keep
//! running (see `keep`). Gathered anew for each frame from what gerdr
//! knows already; what reads files (the apps kept) is looked at every
//! `KEPT_EVERY`.
//!
//! The panel opens from the footer and the launcher. Up/Down move between
//! the tasks, Enter presses the selected one's first button, Esc closes.

#[cfg(feature = "desktop")]
mod desktop;

use std::{path::Path, time::Duration};

use xkeysym::Keysym;

use crate::{
    chrome::{self, Dot, TaskView, TasksHit, TasksView},
    keys::ModifiersState,
    panes::keep,
    ui::{
        key_table::{self, Binding, alias},
        menu::MenuAction,
    },
};

/// How often the apps projects keep running are looked at.
const KEPT_EVERY: Duration = Duration::from_secs(2);

/// A task running in the background.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub title: String,
    pub chip: String,
    pub detail: String,
    pub dot: Dot,
    /// Its buttons: label and what pressing it does.
    pub actions: Vec<(&'static str, MenuAction)>,
}

impl Task {
    /// Whether it runs: what is only offered isn't counted nor shown in
    /// the footer.
    pub fn runs(&self) -> bool {
        self.dot != Dot::Idle
    }

    pub fn view(&self) -> TaskView {
        TaskView {
            title: self.title.clone(),
            chip: self.chip.clone(),
            detail: self.detail.clone(),
            dot: self.dot,
            buttons: self.actions.iter().map(|(l, _)| (*l).to_owned()).collect(),
        }
    }
}

/// The apps a project keeps running, as last looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
}

/// The tasks panel's state, while it is open.
#[derive(Debug, Default)]
pub struct TasksPanel {
    pub selected: usize,
    /// The selected row's button Enter presses: Tab moves it.
    pub button: usize,
    /// The first row shown, when not all fit.
    pub first: usize,
    pub hover: Option<TasksHit>,
    /// It is the Phone connections dialog: the phone view's server and its
    /// phones in place of the tasks (see `phone_devices`).
    pub phones: bool,
}

/// What the tasks panel asks gerdr to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Close,
    Run(MenuAction),
}

/// How long ago `secs` seconds is, shortly: "5m", "2h 5m", "3d 4h".
pub fn uptime(secs: u64) -> String {
    let (m, h, d) = (secs / 60 % 60, secs / 3600 % 24, secs / 86400);
    match (d, h, m) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// The repository whose shared git folder (or folder) is `key`, named.
fn repo_name(key: &Path) -> String {
    let dir = if key.file_name().is_some_and(|n| n == ".git") {
        key.parent().unwrap_or(key)
    } else {
        key
    };
    dir.file_name().map_or_else(
        || dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The git operations running now as tasks: one per repository.
fn git_tasks(turns: &[(std::path::PathBuf, String)]) -> Vec<Task> {
    turns
        .iter()
        .map(|(key, what)| {
            let repo = repo_name(key);
            let what = what.strip_prefix("a ").unwrap_or(what);
            Task {
                title: format!("Git: {what} in {repo}"),
                chip: format!("{repo}: {what}"),
                detail: key.display().to_string(),
                dot: Dot::Working,
                actions: vec![("Repositories", MenuAction::Repos)],
            }
        })
        .collect()
}

/// A profile being imported as a task (see `profile_import`).
fn import_task(app: Option<(&'static str, bool)>) -> Option<Task> {
    let (name, closing) = app?;
    let detail = if closing {
        format!("{name} closes for it, and starts again after")
    } else {
        "Copying what gerdr keeps of it".to_owned()
    };
    Some(Task {
        title: format!("Importing {name}'s profile"),
        chip: format!("Importing {name}"),
        detail,
        dot: Dot::Working,
        actions: Vec::new(),
    })
}

/// The apps kept running as tasks: one per project.
fn kept_tasks(kept: &[Kept]) -> Vec<Task> {
    kept.iter()
        .map(|k| Task {
            title: format!("{} kept running for {}", k.apps.join(", "), k.name),
            chip: format!("{} · {}", k.apps.join(", "), k.name),
            detail: "Its windows come back when the project opens again".to_owned(),
            dot: Dot::Done,
            actions: vec![("Stop", MenuAction::StopKept(k.id.clone()))],
        })
        .collect()
}

/// What a key of the tasks panel does (see `KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Up,
    Down,
    /// The selected task's next button, or with `back` the one before.
    Button {
        back: bool,
    },
    Run,
    Close,
}

/// The selected task's next button of `buttons`, or with `back` the one
/// before, in `panel`.
fn step_button(panel: &mut TasksPanel, buttons: usize, back: bool) {
    let at = panel.button.min(buttons.saturating_sub(1));
    panel.button = if back {
        at.saturating_sub(1)
    } else {
        (at + 1).min(buttons.saturating_sub(1))
    };
}

/// The tasks panel's keys, in the footer's order, for how many buttons the
/// selected task has: the handler and the footer read them. k/j, the
/// pages, Home/End and Left/Right (h/l) stay `tasks_key`'s.
const KEYS: &[Binding<usize, Key>] = &[
    Binding {
        chord: "Up",
        does: |_| Some(Key::Up),
        footer: true,
        f1: "Move between the tasks",
    },
    Binding {
        chord: "Down",
        does: |_| Some(Key::Down),
        footer: true,
        f1: "Move between the tasks",
    },
    // Hinted while there is another button to go to.
    Binding {
        chord: "Tab",
        does: |buttons| (*buttons > 1).then_some(Key::Button { back: false }),
        footer: true,
        f1: "The selected task's next button, or the one before",
    },
    Binding {
        chord: "Tab",
        does: |_| Some(Key::Button { back: false }),
        footer: false,
        f1: "",
    },
    Binding {
        chord: "Shift+Tab",
        does: |_| Some(Key::Button { back: true }),
        footer: false,
        f1: "The selected task's next button, or the one before",
    },
    Binding {
        chord: "Enter",
        does: |buttons| (*buttons > 0).then_some(Key::Run),
        footer: true,
        f1: "Press the focused button",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Close),
        footer: true,
        f1: "Close",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |_| Some(Key::Close)),
    alias("Ctrl+Esc", |_| Some(Key::Close)),
    alias("Alt+Esc", |_| Some(Key::Close)),
    alias("Shift+Up", |_| Some(Key::Up)),
    alias("Ctrl+Up", |_| Some(Key::Up)),
    alias("Alt+Up", |_| Some(Key::Up)),
    alias("Shift+Down", |_| Some(Key::Down)),
    alias("Ctrl+Down", |_| Some(Key::Down)),
    alias("Alt+Down", |_| Some(Key::Down)),
    alias("Ctrl+Tab", |_| Some(Key::Button { back: false })),
    alias("Alt+Tab", |_| Some(Key::Button { back: false })),
    alias("Ctrl+Shift+Tab", |_| Some(Key::Button { back: true })),
    alias("Alt+Shift+Tab", |_| Some(Key::Button { back: true })),
    alias("Shift+Enter", |buttons| (*buttons > 0).then_some(Key::Run)),
    alias("Ctrl+Enter", |buttons| (*buttons > 0).then_some(Key::Run)),
    alias("Alt+Enter", |buttons| (*buttons > 0).then_some(Key::Run)),
];

impl TasksPanel {
    /// The key hints under the tasks, for task `task` selected with its
    /// button `button` focused.
    fn hints(task: Option<&Task>, button: usize) -> Vec<(String, String)> {
        let actions = task.map_or(&[][..], |t| t.actions.as_slice());
        let label = |key: &Key| match key {
            Key::Up | Key::Down => "move".to_owned(),
            Key::Button { .. } => "next button".to_owned(),
            Key::Run => (actions.get(button.min(actions.len().saturating_sub(1))))
                .map_or_else(String::new, |(label, _)| label.to_lowercase()),
            Key::Close => "close".to_owned(),
        };
        key_table::joined(key_table::hints(KEYS, &actions.len(), label))
    }

    /// What the panel shows of `tasks`.
    pub fn view(&self, tasks: &[Task]) -> TasksView {
        let selected = (!tasks.is_empty()).then(|| self.selected.min(tasks.len() - 1));
        TasksView {
            title: if self.phones {
                "Phone connections"
            } else {
                "Background tasks"
            },
            rows: tasks.iter().map(Task::view).collect(),
            first: self.first,
            selected,
            button: self.button,
            hover: self.hover,
            hints: Self::hints(selected.and_then(|i| tasks.get(i)), self.button),
        }
    }

    /// Scroll so the selected one of `count` tasks shows, `page` at once.
    fn reveal(&mut self, count: usize, page: usize) {
        self.selected = self.selected.min(count.saturating_sub(1));
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + page {
            self.first = self.selected + 1 - page;
        }
        self.first = self.first.min(count.saturating_sub(page));
    }

    /// A key while the tasks panel has the keyboard: Up/Down (Ctrl+K/J,
    /// k/j), PgUp/PgDn, Home/End move between the tasks; Tab/Shift+Tab
    /// (Right/Left) between the selected one's buttons; Enter presses the
    /// focused button; Esc closes. `tasks` are those listed, `page` how
    /// many show at once.
    pub fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        tasks: &[Task],
        page: usize,
    ) -> Option<Outcome> {
        let count = tasks.len();
        let panel = self;
        let last = count.saturating_sub(1);
        panel.selected = panel.selected.min(last);
        let row = panel.selected;
        let buttons = tasks.get(row).map_or(0, |t| t.actions.len());
        let plain = !mods.ctrl && !mods.alt && !mods.logo;
        let mut to = None;
        let key = key_table::press(KEYS, &buttons, mods, sym);
        let back = match key {
            Some(Key::Close) => return Some(Outcome::Close),
            Some(Key::Run) => {
                let actions = &tasks.get(row)?.actions;
                let at = panel.button.min(actions.len().checked_sub(1)?);
                return Some(Outcome::Run(actions[at].1.clone()));
            }
            Some(Key::Up) => {
                to = Some(row.saturating_sub(1));
                None
            }
            Some(Key::Down) => {
                to = Some((row + 1).min(last));
                None
            }
            Some(Key::Button { back }) => Some(back),
            None => None,
        };
        match sym {
            _ if key.is_some() => {}
            Keysym::k if plain || (mods.ctrl && !mods.alt) => to = Some(row.saturating_sub(1)),
            Keysym::j if plain || (mods.ctrl && !mods.alt) => to = Some((row + 1).min(last)),
            Keysym::Page_Up | Keysym::KP_Page_Up => to = Some(row.saturating_sub(page)),
            Keysym::Page_Down | Keysym::KP_Page_Down => to = Some((row + page).min(last)),
            Keysym::Home | Keysym::KP_Home => to = Some(0),
            Keysym::End | Keysym::KP_End => to = Some(last),
            Keysym::Left | Keysym::h if plain => step_button(panel, buttons, true),
            Keysym::Right | Keysym::l if plain => step_button(panel, buttons, false),
            _ => {}
        }
        if let Some(back) = back {
            step_button(panel, buttons, back);
        }
        if let Some(to) = to.filter(|to| *to != row) {
            panel.selected = to;
            panel.button = 0;
            panel.reveal(count, page);
        }
        None
    }

    /// The wheel or touchpad over the tasks panel: `rows` rows on, of
    /// `count` tasks `page` at once.
    pub fn scroll(&mut self, rows: i32, count: usize, page: usize) {
        let first = self.first as i64 + rows as i64;
        self.first = first.clamp(0, count.saturating_sub(page) as i64) as usize;
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct TasksPopup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_table_agrees_with_itself() {
        key_table::check(KEYS, &[0, 1, 2]);
    }

    #[test]
    fn uptime_reads_shortly() {
        assert_eq!(uptime(42), "42s");
        assert_eq!(uptime(5 * 60 + 3), "5m");
        assert_eq!(uptime(2 * 3600 + 5 * 60), "2h 5m");
        assert_eq!(uptime(3 * 86400 + 4 * 3600 + 59), "3d 4h");
    }

    #[test]
    fn git_operations_are_named_by_repository() {
        let turns = vec![
            ("/home/me/gerdr/.git".into(), "a fetch".to_owned()),
            ("/home/me/plain".into(), "a push".to_owned()),
        ];
        let tasks = git_tasks(&turns);
        assert_eq!(tasks[0].chip, "gerdr: fetch");
        assert_eq!(tasks[1].title, "Git: push in plain");
        assert!(tasks.iter().all(|t| t.dot == Dot::Working));
    }

    #[test]
    fn kept_apps_stop_by_project() {
        let kept = vec![Kept {
            id: "gerdr".into(),
            name: "gerdr".into(),
            apps: vec!["Cursor".into()],
        }];
        let tasks = kept_tasks(&kept);
        assert_eq!(tasks[0].chip, "Cursor · gerdr");
        assert_eq!(
            tasks[0].actions,
            vec![("Stop", MenuAction::StopKept("gerdr".into()))]
        );
    }

    fn task(buttons: usize) -> Task {
        Task {
            title: "t".into(),
            chip: "c".into(),
            detail: String::new(),
            dot: chrome::Dot::Working,
            actions: (0..buttons).map(|_| ("Stop", MenuAction::Repos)).collect(),
        }
    }

    #[test]
    fn keys_move_the_selection_and_scroll_it_into_sight() {
        let tasks: Vec<Task> = (0..5).map(|_| task(2)).collect();
        let mut panel = TasksPanel::default();
        let mods = ModifiersState::default();
        for _ in 0..3 {
            assert_eq!(panel.key(&mods, Keysym::Down, &tasks, 2), None);
        }
        assert_eq!((panel.selected, panel.first), (3, 2));
        panel.key(&mods, Keysym::End, &tasks, 2);
        assert_eq!((panel.selected, panel.first), (4, 3));
        panel.key(&mods, Keysym::Home, &tasks, 2);
        assert_eq!((panel.selected, panel.first), (0, 0));
        panel.key(&mods, Keysym::Right, &tasks, 2);
        assert_eq!(panel.button, 1);
        assert_eq!(
            panel.key(&mods, Keysym::Return, &tasks, 2),
            Some(Outcome::Run(MenuAction::Repos))
        );
        assert_eq!(
            panel.key(&mods, Keysym::Escape, &tasks, 2),
            Some(Outcome::Close)
        );
    }

    #[test]
    fn scrolling_stays_within_the_tasks() {
        let mut panel = TasksPanel::default();
        panel.scroll(10, 5, 2);
        assert_eq!(panel.first, 3);
        panel.scroll(-10, 5, 2);
        assert_eq!(panel.first, 0);
    }

    #[test]
    fn the_view_keeps_the_selection_among_the_tasks() {
        let panel = TasksPanel {
            selected: 9,
            ..Default::default()
        };
        let view = panel.view(&[task(0), task(1)]);
        assert_eq!(view.selected, Some(1));
        assert_eq!(view.rows.len(), 2);
        assert_eq!(panel.view(&[]).selected, None);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn no_projects_keep_no_apps() {
        let mut keep = crate::state::Keep {
            kept: vec![Kept {
                id: "p".into(),
                name: "P".into(),
                apps: vec!["Zed".into()],
            }],
            apps: Vec::new(),
            keeper: None,
            warned: false,
            phone: Default::default(),
        };
        keep.look_at_kept(&[]);
        assert!(keep.kept.is_empty());
    }
}
