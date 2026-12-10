//! A project's settings: how its features are made (`workflow`), its start
//! and stop commands and its ticket repositories. They are in a file of
//! their own, `projects/<id>.settings.json` beside `<id>.json`, that only
//! the flow daemon writes (ADR 0021): a desktop and a web client change
//! them by asking it (`flow::Request::SetSettings`), and hear each change.
//!
//! `<id>.json` still holds the same keys, as the desktop last had them: a
//! gerdr older than the file reads them there, and the daemon makes the
//! file from them the first time (`held`). Where the file is, it wins.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Project, Workflow};

/// The end of a settings file's name; a project file's is `.json`.
pub const SUFFIX: &str = ".settings.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectSettings {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before_start: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after_stop: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tickets: Vec<crate::inbox::issues::TicketRepo>,
    #[serde(default, skip_serializing_if = "Workflow::is_empty")]
    pub workflow: Workflow,
    /// The shared file as the user last took or ported it: no setting, but
    /// with them as a web client ports and takes too (see `shared_sync`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_base: Option<Box<super::shared::Shared>>,
}

impl ProjectSettings {
    /// Project `project`'s, as it holds them.
    pub fn of(project: &Project) -> Self {
        Self {
            before_start: project.before_start.clone(),
            after_stop: project.after_stop.clone(),
            tickets: project.tickets.clone(),
            workflow: project.workflow.clone(),
            shared_base: project.shared_base.clone(),
        }
    }

    /// Make them project `project`'s.
    pub fn apply(self, project: &mut Project) {
        project.before_start = self.before_start;
        project.after_stop = self.after_stop;
        project.tickets = self.tickets;
        project.workflow = self.workflow;
        // A file from before it was kept here says none: that isn't a change.
        if self.shared_base.is_some() {
            project.shared_base = self.shared_base;
        }
    }

    /// What tells these apart from others, as a client sends it back with a
    /// change: the change is refused if the file holds others by then. A
    /// string, as a browser can't hold every 64-bit number.
    pub fn stamp(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{:016x}", super::digest(&json))
    }
}

/// Project `id`'s settings file, under data folder `root`.
pub fn path(root: &Path, id: &str) -> PathBuf {
    super::projects_in(root).join(format!("{id}{SUFFIX}"))
}

/// Project `id`'s settings file as it is: `None` while there is none.
pub fn read(root: &Path, id: &str) -> Result<Option<ProjectSettings>, String> {
    let path = path(root, id);
    match std::fs::read(&path) {
        Ok(raw) => serde_json::from_slice(&raw)
            .map(Some)
            .map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// The flow daemon's: project `id`'s settings now. The first time, with no
/// file yet, they are taken from its project file and written to one.
pub fn held(root: &Path, id: &str) -> Result<ProjectSettings, String> {
    if let Some(settings) = read(root, id)? {
        return Ok(settings);
    }
    let file = super::projects_in(root).join(format!("{id}.json"));
    let (project, _) = super::read_project(id, &file)?;
    let settings = ProjectSettings::of(&project);
    write(root, id, &settings)?;
    tracing::info!(
        "flow: project {id}'s settings moved to {}",
        path(root, id).display()
    );
    Ok(settings)
}

/// The flow daemon's, and only its: write project `id`'s settings file.
pub fn write(root: &Path, id: &str, settings: &ProjectSettings) -> Result<(), String> {
    if !super::valid_id(id) {
        return Err(format!("{id:?} isn't a valid project id"));
    }
    let path = path(root, id);
    let json = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    super::write_atomic(&path, &json).map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str) -> Project {
        let mut project: Project = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "session": id, "created": 0, "last_used": 0,
        }))
        .unwrap();
        project.before_start = "docker compose up -d".into();
        project.workflow.allow_same_reviewer = true;
        project
    }

    #[test]
    fn the_first_hold_moves_them_out_of_the_project_file_and_then_the_file_wins() {
        let dir = std::env::temp_dir().join(format!("gerdr-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.as_path();
        std::fs::create_dir_all(super::super::projects_in(root)).unwrap();
        let file = super::super::projects_in(root).join("app.json");
        std::fs::write(&file, serde_json::to_vec(&project("app")).unwrap()).unwrap();
        assert_eq!(read(root, "app").unwrap(), None);

        let moved = held(root, "app").unwrap();
        assert_eq!(moved, ProjectSettings::of(&project("app")));
        assert_eq!(read(root, "app").unwrap().as_ref(), Some(&moved));

        // The project file changing no longer changes them.
        let mut other = project("app");
        other.before_start = "make up".into();
        std::fs::write(&file, serde_json::to_vec(&other).unwrap()).unwrap();
        assert_eq!(
            held(root, "app").unwrap().before_start,
            "docker compose up -d"
        );
        assert_ne!(moved.stamp(), ProjectSettings::of(&other).stamp());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
