//! The flow daemon's side of the project files, `projects/<id>.json`: it
//! alone writes them (ADR 0024). A window sends a project whole, with the
//! fields it changed and the file it last saw (`Save`).

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::Path,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::flow::Request;

use super::{Project, digest, projects_in, settings, valid_id, write_atomic};

/// The fields a project's settings file holds: where they differ, that file
/// wins (ADR 0021).
pub(super) const SETTINGS: [&str; 5] = [
    "before_start",
    "after_stop",
    "tickets",
    "workflow",
    "shared_base",
];

/// Where the files are copied the first time the daemon runs (`backup`).
const BACKUP: &str = "projects-before-daemon";

/// A project to save.
#[derive(Debug, Serialize, Deserialize)]
pub struct Save {
    pub project: Box<Project>,
    /// Its fields changed since `seen`, as they are named in the file.
    pub changed: Vec<String>,
    /// The digest of the file the changes were made on; none for a new one.
    pub seen: Option<u64>,
}

/// What became of a save or a removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    Saved,
    /// Not done: the file was edited outside gerdr.
    Edited,
}

/// What the daemon last wrote of each file, to tell another client's save
/// from an edit made outside gerdr.
#[derive(Debug, Default)]
pub struct Keeper {
    wrote: BTreeMap<String, u64>,
}

impl Keeper {
    pub const fn new() -> Self {
        Self {
            wrote: BTreeMap::new(),
        }
    }

    /// Do `request`, one of those on a project's file.
    pub fn done(&mut self, root: &Path, request: &Request) -> Result<Kept, String> {
        match request {
            Request::SaveProject { save } => self.save(root, save),
            Request::ForgetProject { project, seen } => self.forget(root, project, *seen),
            other => Err(format!("not of a project's file: {other:?}")),
        }
    }

    /// Save `save`'s project under `root`. Over another client's save, only
    /// the fields it changed.
    pub fn save(&mut self, root: &Path, save: &Save) -> Result<Kept, String> {
        let project = &*save.project;
        let id = &project.id;
        if !valid_id(id) {
            return Err(format!("{id:?} isn't a valid project id"));
        }
        let path = projects_in(root).join(format!("{id}.json"));
        let at = |err: String| format!("{}: {err}", path.display());
        let merged = match std::fs::read(&path) {
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => return Err(at(err.to_string())),
            Ok(raw) => {
                let now = Some(digest(&raw));
                if now == save.seen {
                    None
                } else if save.seen.is_none() || now != self.wrote.get(id).copied() {
                    return Ok(Kept::Edited);
                } else {
                    let file: Project =
                        serde_json::from_slice(&raw).map_err(|err| at(err.to_string()))?;
                    let keys = save.changed.iter().map(String::as_str);
                    Some(with_fields(&file, project, keys)?)
                }
            }
        };
        let json = serde_json::to_vec_pretty(merged.as_ref().unwrap_or(project))
            .map_err(|err| at(err.to_string()))?;
        write_atomic(&path, &json).map_err(|err| at(err.to_string()))?;
        self.wrote.insert(id.clone(), digest(&json));
        Ok(Kept::Saved)
    }

    /// Remove project `id`'s files, last seen as of digest `seen`.
    pub fn forget(&mut self, root: &Path, id: &str, seen: Option<u64>) -> Result<Kept, String> {
        if !valid_id(id) {
            return Err(format!("{id:?} isn't a valid project id"));
        }
        let path = projects_in(root).join(format!("{id}.json"));
        match std::fs::read(&path) {
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", path.display())),
            Ok(raw) => {
                let now = Some(digest(&raw));
                if now != seen && now != self.wrote.get(id).copied() {
                    return Ok(Kept::Edited);
                }
            }
        }
        // Its settings go with it, lest a project of its id take them.
        for path in [path, settings::path(root, id)] {
            match std::fs::remove_file(&path) {
                Err(err) if err.kind() != ErrorKind::NotFound => {
                    return Err(format!("{}: {err}", path.display()));
                }
                _ => {}
            }
        }
        self.wrote.remove(id);
        Ok(Kept::Saved)
    }
}

/// Project `project`'s fields, as its file names them.
fn fields(project: &Project) -> Map<String, Value> {
    match serde_json::to_value(project) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

/// The names of the fields that differ between `a` and `b`.
pub(super) fn differing(a: &Project, b: &Project) -> BTreeSet<String> {
    let (a, b) = (fields(a), fields(b));
    (a.keys().chain(b.keys()))
        .filter(|key| a.get(*key) != b.get(*key))
        .cloned()
        .collect()
}

/// `project`, with fields `keys` as they are in `from`.
pub(super) fn with_fields<'a>(
    project: &Project,
    from: &Project,
    keys: impl Iterator<Item = &'a str>,
) -> Result<Project, String> {
    let (mut into, mut from) = (fields(project), fields(from));
    for key in keys {
        match from.remove(key) {
            Some(value) => into.insert(key.to_owned(), value),
            None => into.remove(key),
        };
    }
    serde_json::from_value(Value::Object(into)).map_err(|err| err.to_string())
}

/// Copy the projects' files under `root` aside, the first time the daemon
/// is to write them: they can be put back if it does it wrong.
pub fn backup(root: &Path) -> std::io::Result<()> {
    let to = root.join(BACKUP);
    if to.exists() || !projects_in(root).exists() {
        return Ok(());
    }
    // Whole or not at all: an unfinished one is made again.
    let part = root.join(format!("{BACKUP}.part"));
    match std::fs::remove_dir_all(&part) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    std::fs::create_dir_all(&part)?;
    for entry in std::fs::read_dir(projects_in(root))? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), part.join(entry.file_name()))?;
        }
    }
    std::fs::rename(&part, &to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str) -> Project {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "session": id, "created": 0, "last_used": 0,
        }))
        .unwrap()
    }

    fn save(project: &Project, changed: &[&str], seen: Option<u64>) -> Save {
        Save {
            project: Box::new(project.clone()),
            changed: changed.iter().map(|s| s.to_string()).collect(),
            seen,
        }
    }

    #[test]
    fn two_clients_saves_both_stay_and_an_edit_is_never_saved_over() {
        let tmp = std::env::temp_dir().join(format!("gerdr-keeper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(projects_in(&tmp)).unwrap();
        let path = projects_in(&tmp).join("app.json");
        let read =
            || -> Project { serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap() };
        let seen = || Some(digest(&std::fs::read(&path).unwrap()));
        let mut keeper = Keeper::default();
        let was = project("app");
        assert_eq!(keeper.save(&tmp, &save(&was, &[], None)), Ok(Kept::Saved));
        let first = seen();

        // A browser renames it; a window that saw it before saves its own change.
        let mut renamed = was.clone();
        renamed.name = "App".into();
        assert_eq!(
            keeper.save(&tmp, &save(&renamed, &["name"], first)),
            Ok(Kept::Saved)
        );
        let mut used = was.clone();
        used.last_used = 7;
        assert_eq!(
            keeper.save(&tmp, &save(&used, &["last_used"], first)),
            Ok(Kept::Saved)
        );
        assert_eq!((read().name.as_str(), read().last_used), ("App", 7));

        // A new project of an id taken doesn't go over it.
        assert_eq!(keeper.save(&tmp, &save(&was, &[], None)), Ok(Kept::Edited));

        // Edited by hand: neither saved over nor removed, until seen.
        std::fs::write(&path, std::fs::read_to_string(&path).unwrap() + "\n").unwrap();
        assert_eq!(
            keeper.save(&tmp, &save(&used, &["last_used"], first)),
            Ok(Kept::Edited)
        );
        assert_eq!(keeper.forget(&tmp, "app", first), Ok(Kept::Edited));
        assert_eq!(keeper.forget(&tmp, "app", seen()), Ok(Kept::Saved));
        assert!(!path.exists());
        assert!(
            keeper
                .save(&tmp, &save(&project("../x"), &[], None))
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_files_are_copied_aside_once() {
        let tmp = std::env::temp_dir().join(format!("gerdr-keeper-bak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(projects_in(&tmp)).unwrap();
        let file = projects_in(&tmp).join("app.json");
        std::fs::write(&file, "old").unwrap();
        backup(&tmp).unwrap();
        std::fs::write(&file, "new").unwrap();
        backup(&tmp).unwrap();
        let copy = std::fs::read_to_string(tmp.join(BACKUP).join("app.json")).unwrap();
        assert_eq!(copy, "old");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
