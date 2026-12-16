//! Projects and folders made up for tests, with a window or without.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{Kind, Project, RunState, WorkspaceRecord};

/// A folder of its own under the system's temporary one, removed when
/// dropped.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gerdr-hooks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn project(dirs: &[&Path]) -> Project {
    let workspaces = dirs
        .iter()
        .map(|dir| WorkspaceRecord {
            id: "w1".into(),
            herdr_id: Some("w1".into()),
            label: "ws".into(),
            kind: Kind::Project,
            dir: dir.to_path_buf(),
            venv: Default::default(),
            tabs: Vec::new(),
            panes: Vec::new(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
            unopened: false,
            checks_open: false,
        })
        .collect();
    Project {
        id: "a".into(),
        name: "A".into(),
        session: "gerdr-a".into(),
        created: 0,
        last_used: 0,
        state: RunState::Kept,
        workspaces,
        before_start: " docker compose up -d ".into(),
        after_stop: String::new(),
        tickets: Vec::new(),
        workflow: Default::default(),
        shared_base: None,
    }
}
