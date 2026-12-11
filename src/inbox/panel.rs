//! The inbox panel in gerdr: opening and closing it, its keys, clicks,
//! hover and wheel, what it shows, and doing what it asks (see `inbox`).
//! Also what the inbox reads for itself: the issues assigned to the user
//! (`watch_issues`), and the last lines of agent panes
//! (`request_pane_text`), both off the event loop.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::inbox::{
    self, InboxItem, Listing,
    store::{self, InboxFile, Todo, TodoId, Triage},
};

/// How often the issues are read while the panel is closed.
const ISSUES_CLOSED: Duration = Duration::from_secs(300);
/// How often while it is open, and how old they may be when it opens.
const ISSUES_OPEN: Duration = Duration::from_secs(60);
/// How often the inbox looks whether to read again: the issues, the
/// selected agent's pane.
const TICK: Duration = Duration::from_secs(1);
/// How long a pane's text read is good for.
const PANE_FRESH: Duration = Duration::from_secs(2);
/// How many of a pane's last lines are read.
const PANE_LINES: usize = 40;
/// How long Ctrl+H snoozes an item for, in seconds.
const SNOOZE: u64 = 3600;
/// How long a triage entry's `seen` may lag before opening the panel
/// brings it up to date, in seconds: a write per open at most this often.
const SEEN_EVERY: u64 = 3600;

/// What a `Listing` borrows, gathered afresh.
struct Parts {
    items: Vec<InboxItem>,
    triage: BTreeMap<String, Triage>,
    names: Vec<String>,
    project: Option<String>,
    active: Option<usize>,
    page: usize,
    now: u64,
}

impl Parts {
    fn listing(&self) -> Listing<'_> {
        Listing {
            items: &self.items,
            triage: &self.triage,
            now: self.now,
            active: self.active,
            workspaces: &self.names,
            page: self.page,
            project: self.project.as_deref(),
        }
    }
}

impl crate::inbox::Inbox {
    /// The shown project's inbox file, loaded if it isn't yet (or another
    /// project's is); `None` without a project.
    fn file_mut(&mut self, project: Option<&str>) -> Option<&mut InboxFile> {
        let id = project?.to_owned();
        if self.store.as_ref().is_none_or(|(p, _)| *p != id) {
            let file = store::load(None, &id);
            self.store = Some((id, file));
        }
        self.store.as_mut().map(|(_, file)| file)
    }

    /// The shown project's inbox file, if loaded.
    fn file(&self, project: Option<&str>) -> Option<&InboxFile> {
        let (id, file) = self.store.as_ref()?;
        (Some(id.as_str()) == project).then_some(file)
    }

    /// Save the shown project's inbox file, its stale triage pruned.
    fn save_file(&mut self) {
        let Some((id, file)) = self.store.as_mut() else {
            return;
        };
        store::prune(file, crate::sys::clock::now_secs());
        if let Err(err) = store::save(None, id, file) {
            tracing::warn!("inbox of {id}: {err}");
        }
    }

    /// The toast's "Undo" after a dismiss or snooze: list items `ids` of
    /// project `project` (by id) again. After a todo was marked done, it
    /// isn't any more. The project needn't be the shown one any more: the
    /// file loaded is changed if it is that project's, else that project's
    /// is loaded, changed and saved on its own.
    pub fn restore_todos(&mut self, project: &str, ids: &[String]) {
        self.change_file_of(project, |file| {
            // Every one, not only up to the first changed.
            ids.iter().filter(|id| restore(file, id)).count() > 0
        });
    }

    /// The toast's "Undo" after a todo was deleted: put `todo` back in
    /// project `project`'s file at index `at` (or last, if there are fewer
    /// now), triaged as it was. Not if one of its id was written since.
    pub fn undelete_todo(&mut self, project: &str, todo: Todo, at: usize, triage: Option<Triage>) {
        self.change_file_of(project, |file| undelete(file, todo, at, triage));
    }

    /// Change project `project`'s inbox file (by id) with `change`, and
    /// save it if `change` says it changed. The project needn't be the
    /// shown one: the file loaded is changed if it is that project's, else
    /// that project's is loaded, changed and saved on its own.
    fn change_file_of(&mut self, project: &str, change: impl FnOnce(&mut InboxFile) -> bool) {
        match self.store.as_mut() {
            Some((p, file)) if p == project => {
                if change(file) {
                    self.save_file();
                }
            }
            _ => {
                let mut file = store::load(None, project);
                if change(&mut file)
                    && let Err(err) = store::save(None, project, &file)
                {
                    tracing::warn!("inbox of {project}: {err}");
                }
            }
        }
    }
}

impl crate::inbox::InboxPanel {
    /// Move the inbox panel's list on to `now` if it moves on its own;
    /// whether it still moves (see `Scroll::moving`).
    pub fn scroll_tick(&mut self, now: Instant) -> bool {
        match self.panel.as_mut() {
            Some(panel) => panel.tick(now),
            None => false,
        }
    }
}

/// List item `id` of `file` again: its triage forgotten, and a todo
/// marked done not done any more; whether anything changed.
fn restore(file: &mut InboxFile, id: &str) -> bool {
    let mut changed = file.triage.remove(id).is_some();
    if let Some(todo) = id.strip_prefix("todo:")
        && let Some(todo) = file.todos.iter_mut().find(|t| t.id.0 == todo)
        && todo.done.take().is_some()
    {
        changed = true;
    }
    changed
}

/// Put deleted `todo` back in `file` at index `at` (or last), with its
/// `triage`; whether it was. Not if a todo of its id is there already.
fn undelete(file: &mut InboxFile, todo: Todo, at: usize, triage: Option<Triage>) -> bool {
    if file.todos.iter().any(|t| t.id == todo.id) {
        return false;
    }
    if let Some(triage) = triage {
        file.triage.insert(format!("todo:{}", todo.id.0), triage);
    }
    let at = at.min(file.todos.len());
    file.todos.insert(at, todo);
    true
}

/// The id of a new todo of `file`: `t<next_todo>`, moved past any taken,
/// and `next_todo` moved on.
fn next_todo_id(file: &mut InboxFile) -> TodoId {
    loop {
        let id = TodoId(format!("t{}", file.next_todo));
        file.next_todo += 1;
        if !file.todos.iter().any(|t| t.id == id) {
            return id;
        }
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct InboxPopup;

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(id: &str) -> Todo {
        Todo {
            id: TodoId(id.into()),
            text: id.into(),
            ..Todo::default()
        }
    }

    #[test]
    fn a_deleted_todo_comes_back_where_it_was() {
        let mut file = InboxFile {
            todos: vec![todo("t1"), todo("t3")],
            ..InboxFile::default()
        };
        let triage = Triage {
            fingerprint: String::new(),
            until: Some(9),
            seen: 1,
        };
        assert!(undelete(&mut file, todo("t2"), 1, Some(triage.clone())));
        let ids: Vec<_> = file.todos.iter().map(|t| t.id.0.as_str()).collect();
        assert_eq!(ids, ["t1", "t2", "t3"]);
        assert_eq!(file.triage.get("todo:t2"), Some(&triage));
        // Once is enough; past the end goes last.
        assert!(!undelete(&mut file, todo("t2"), 0, None));
        assert!(undelete(&mut file, todo("t4"), 9, None));
        assert_eq!(file.todos.last().map(|t| t.id.0.as_str()), Some("t4"));
    }

    #[test]
    fn the_loaded_file_is_the_shown_projects_only() {
        let mut inbox = crate::inbox::Inbox::default();
        assert!(inbox.file(Some("p1")).is_none());
        assert!(inbox.file_mut(None).is_none());
        inbox.store = Some(("p1".into(), InboxFile::default()));
        assert!(inbox.file(Some("p1")).is_some());
        assert!(inbox.file(Some("p2")).is_none());
        assert!(inbox.file(None).is_none());
        assert!(inbox.file_mut(Some("p1")).is_some());
        // Closed, the list doesn't move.
        assert!(!crate::inbox::InboxPanel::default().scroll_tick(Instant::now()));
    }

    /// The inbox is open as `Ui` says.
    #[test]
    #[cfg(feature = "desktop")]
    fn the_inbox_is_open_as_the_ui_says() {
        use crate::overlay::Popup as _;
        let mut ui = crate::ui::Ui::default();
        assert_eq!(InboxPopup.open_in(&ui), Some(false));
        ui.overlays.inbox.open(None, None);
        assert_eq!(InboxPopup.open_in(&ui), Some(true));
        assert!(ui.overlays.inbox.field_mut().is_some());
        ui.overlays.inbox.close();
        assert_eq!(InboxPopup.open_in(&ui), Some(false));
        assert!(ui.overlays.inbox.field_mut().is_none());
    }

    #[test]
    fn a_change_to_the_loaded_file_left_unchanged_is_not_saved() {
        let mut inbox = crate::inbox::Inbox {
            store: Some(("p1".into(), InboxFile::default())),
            ..Default::default()
        };
        let mut seen = false;
        inbox.change_file_of("p1", |file| {
            seen = true;
            assert_eq!(*file, InboxFile::default());
            false
        });
        assert!(seen);
    }
}
