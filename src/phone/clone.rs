//! Cloning on the web: a new project from a repository's address, and a
//! team project's missing repositories (those its shared file lists that
//! aren't under its home), each cloned and set up by a script the web
//! server runs with no terminal. The scripts run only once the user saw
//! them asked: their setup commands come from the repository.
//!
//! What a project's scripts did is kept on disk, in `<data>/clone`: a list
//! of them (`<id>-web.json`), and each one's script, log and exit status,
//! so a page reads how they stand even after the web server restarted.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Reply, flow_link, manage, project_of, refused};
use crate::{
    flow::Request,
    git::runner::{self, Failure, Reach},
    home_dir,
    projects::{
        self, Kind, Project, clones,
        keeper::{Kept, Save},
        menu, shared,
    },
};

/// The lines of a script's log a page shows.
const LOG_LINES: usize = 40;

/// Clone the repository `typed` (an address, or GitHub's `owner/repo`) into
/// the folder `into`, and add it as a project called `name` (as its shared
/// file or its folder says, if empty). One cloned there already is added.
pub(super) fn project(typed: &str, into: &str, name: &str) -> Reply {
    let Some((url, repo)) = menu::repo_url(typed, home_dir().as_deref()) else {
        return refused("Write a repository's address, or owner/repo for GitHub".into());
    };
    let into = match manage::folder(into) {
        Ok(dir) => dir,
        Err(why) => return refused(why),
    };
    let to = into.join(&repo);
    if !to.join(".git").exists() {
        if to.exists() {
            return refused(format!("{} is there already", manage::shown(&to)));
        }
        tracing::info!("web: cloning {url} into {}", to.display());
        if let Err(failed) = runner::run(&into, &["clone", "-q", "--", &url, &repo], Reach::Clone) {
            return refused(match failed.failure {
                Failure::Auth => "git wants a login: clone it once from a terminal".into(),
                _ => format!("Couldn't clone {url}: {}", failed.why),
            });
        }
    }
    manage::add(&to.to_string_lossy(), name)
}

/// A script started for a missing repository.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Started {
    folder: PathBuf,
    url: String,
}

/// Where project `id`'s scripts keep what they did.
fn dir() -> PathBuf {
    projects::data_dir().join("clone")
}

fn list_path(id: &str) -> PathBuf {
    dir().join(format!("{id}-web.json"))
}

/// Script `n`'s file of project `id`, of extension `ext`.
fn file(id: &str, n: usize, ext: &str) -> PathBuf {
    dir().join(format!("{id}-web-{n}.{ext}"))
}

fn started(id: &str) -> Vec<Started> {
    let raw = std::fs::read(list_path(id)).unwrap_or_default();
    serde_json::from_slice(&raw).unwrap_or_default()
}

/// Script `n`'s exit code, once it ended.
fn code(id: &str, n: usize) -> Option<i32> {
    // shortcut: a script killed before its end reads as still running,
    // until the user starts over in a gerdr window.
    let text = std::fs::read_to_string(file(id, n, "status")).ok()?;
    Some(text.trim().parse().unwrap_or(-1))
}

/// The last lines of script `n`'s log.
fn log_tail(id: &str, n: usize) -> String {
    let text = std::fs::read_to_string(file(id, n, "log")).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// Project `project`'s shared file's repositories missing under its home,
/// with the setup commands each would run, and how the scripts it ran
/// last stand: for its page.
pub(super) fn missing(project: &Project) -> Value {
    let cloning: Vec<Value> = (started(&project.id).iter().enumerate())
        .map(|(n, s)| {
            let code = code(&project.id, n);
            let state = match code {
                None => "running",
                Some(0) => "done",
                Some(_) => "failed",
            };
            json!({ "folder": s.folder, "url": s.url, "state": state, "code": code,
                    "log": log_tail(&project.id, n) })
        })
        .collect();
    // No shared file is no team project; one that can't be read says so.
    let (repos, error) = match to_clone(project) {
        Ok((_, repos)) => (repos, None),
        Err(_) => {
            let home = projects::home::of(project);
            (Vec::new(), home.and_then(|home| shared::read(&home).err()))
        }
    };
    let missing: Vec<Value> = (repos.iter())
        .map(|(repo, setup)| json!({ "folder": repo.folder, "url": repo.url, "setup": setup }))
        .collect();
    json!({ "repos": missing, "cloning": cloning, "error": error })
}

/// A repository to clone, with its setup commands.
type ToClone = (shared::Repo, Vec<String>);

/// Project `project`'s home, and its shared file's repositories missing
/// there, each with its setup commands.
fn to_clone(project: &Project) -> Result<(PathBuf, Vec<ToClone>), String> {
    let home = projects::home::of(project).ok_or("It has no home folder")?;
    let file = shared::read(&home)?.ok_or("It has no shared file")?;
    let repos = (clones::missing(&home, &file.repos).into_iter())
        .map(|repo| {
            let name = repo
                .folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let setup = project.workflow.setup.get(name.as_ref()).cloned();
            (repo.clone(), setup.unwrap_or_default())
        })
        .collect();
    Ok((home, repos))
}

/// The question asked before cloning `repos`: what each clones and runs.
fn asks(repos: &[ToClone]) -> Value {
    let lines: Vec<String> = (repos.iter())
        .map(|(repo, setup)| {
            let mut line = format!("{} from {}", repo.folder.display(), repo.url);
            for command in setup.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                line.push_str(&format!("\n  then: {command}"));
            }
            line
        })
        .collect();
    let n = repos.len();
    let title = match n {
        1 => "Clone 1 repository?".to_owned(),
        n => format!("Clone {n} repositories?"),
    };
    let body = format!(
        "{}\n\nThe commands come from the project's shared file: run them only if you trust it.",
        lines.join("\n")
    );
    json!({ "title": title, "body": body, "go": "Clone and set up" })
}

/// Clone project `id`'s missing repositories and set each up, once
/// `confirm`ed; or, as `what` says, `dismiss` how the last ones went.
pub(super) fn act(id: &str, what: &str, confirm: bool) -> Reply {
    let project = match project_of(id) {
        Ok(project) => project,
        Err(reply) => return reply,
    };
    let before = started(id);
    if busy(id) {
        return refused(BUSY.into());
    }
    match what {
        "dismiss" => {
            forget_scripts(id, before.len());
            Reply::json(&json!({ "said": [] }))
        }
        "clone" => {
            let (home, repos) = match to_clone(&project) {
                Ok(found) => found,
                Err(why) => return refused(why),
            };
            if repos.is_empty() {
                return refused("Every repository of its shared file is here".into());
            }
            if !confirm {
                return Reply::json(&json!({ "said": [], "asks": asks(&repos) }));
            }
            forget_scripts(id, before.len());
            match start(id, &home, &repos) {
                Ok(()) => {
                    let names: Vec<String> = repos
                        .iter()
                        .map(|(r, _)| r.folder.display().to_string())
                        .collect();
                    let text = format!("Cloning {}", names.join(", "));
                    Reply::json(&json!({ "said": [{ "text": text }] }))
                }
                Err(why) => refused(why),
            }
        }
        _ => Reply::error(400, "Bad request"),
    }
}

pub(super) const BUSY: &str = "Its repositories are still being cloned";

/// Whether a script of project `id`'s runs.
pub(super) fn busy(id: &str) -> bool {
    (0..started(id).len()).any(|n| code(id, n).is_none())
}

/// Remove project `id`'s scripts and their logs: it is forgotten.
pub(super) fn forget(id: &str) {
    forget_scripts(id, started(id).len());
}

fn forget_scripts(id: &str, n: usize) {
    for n in 0..n {
        for ext in ["sh", "status", "log"] {
            let _ = std::fs::remove_file(file(id, n, ext));
        }
    }
    let _ = std::fs::remove_file(list_path(id));
}

/// Start a script for each of `repos` in `home`, and a thread that waits
/// for them, then adds the workspaces of those cloned to project `id`.
fn start(id: &str, home: &Path, repos: &[ToClone]) -> Result<(), String> {
    let at = dir();
    std::fs::create_dir_all(&at).map_err(|e| format!("Couldn't make {}: {e}", at.display()))?;
    let list: Vec<Started> = (repos.iter())
        .map(|(repo, _)| Started {
            folder: repo.folder.clone(),
            url: repo.url.clone(),
        })
        .collect();
    let json = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
    projects::write_atomic(&list_path(id), &json).map_err(|e| format!("Couldn't save: {e}"))?;
    let mut children = Vec::new();
    for (n, (repo, setup)) in repos.iter().enumerate() {
        let (script, status) = (file(id, n, "sh"), file(id, n, "status"));
        let text = clones::script(repo, setup, &status);
        let log = std::fs::File::create(file(id, n, "log"));
        let child = std::fs::write(&script, text).and_then(|()| {
            let log = log?;
            let mut cmd = crate::sys::shell::command();
            cmd.arg(&script).current_dir(home).stdin(Stdio::null());
            cmd.stdout(log.try_clone()?).stderr(log);
            // No terminal to ask in: git and ssh fail at once, not wait.
            cmd.env("GIT_TERMINAL_PROMPT", "0");
            if std::env::var_os("GIT_SSH_COMMAND").is_none() {
                cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
            }
            cmd.spawn()
        });
        match child {
            Ok(child) => children.push(child),
            Err(err) => {
                let _ = std::fs::write(&status, "-1\n");
                tracing::warn!("web: clone script {}: {err}", script.display());
            }
        }
    }
    tracing::info!("web: cloning {} repositories of project {id}", repos.len());
    let (id, home) = (id.to_owned(), home.to_owned());
    let folders: Vec<PathBuf> = list.into_iter().map(|s| s.folder).collect();
    std::thread::spawn(move || {
        for mut child in children {
            let _ = child.wait();
        }
        if let Err(why) = add_workspaces(&id, &home, &folders) {
            tracing::warn!("web: project {id}: {why}");
        }
    });
    Ok(())
}

/// Add to project `id` the workspaces its shared file lists in `folders`
/// under `home`, those that were cloned, as a window opens them.
fn add_workspaces(id: &str, home: &Path, folders: &[PathBuf]) -> Result<(), String> {
    let Some(file) = shared::read(home)? else {
        return Ok(());
    };
    for _ in 0..3 {
        let (mut project, seen) = projects::read_saved(id)?;
        let dirs = (file.workspaces.iter())
            .filter(|ws| ws.kind == Kind::Project && folders.iter().any(|f| ws.dir.starts_with(f)))
            .filter_map(|ws| home.join(&ws.dir).canonicalize().ok());
        let mut added = false;
        for dir in dirs {
            if dir.is_dir() && !project.workspaces.iter().any(|w| w.dir == dir) {
                let n = (1..).find(|n| !project.workspaces.iter().any(|w| w.id == format!("g{n}")));
                let n = n.unwrap_or_default();
                project
                    .workspaces
                    .push(manage::unopened(format!("g{n}"), &dir));
                added = true;
            }
        }
        if !added {
            return Ok(());
        }
        let save = Save {
            project: Box::new(project),
            changed: vec!["workspaces".into()],
            seen: Some(seen),
        };
        match flow_link::keep_project(Request::SaveProject { save })? {
            Kept::Saved => return Ok(()),
            Kept::Edited => {}
        }
    }
    Err("its workspaces couldn't be saved: it kept changing".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_each_repository_and_its_commands() {
        let repo = |f: &str| shared::Repo {
            folder: f.into(),
            url: format!("git@h:o/{f}.git"),
        };
        let a = asks(&[
            (repo("api"), vec!["uv sync".into(), " ".into()]),
            (repo("web"), vec![]),
        ]);
        assert_eq!(a["title"], "Clone 2 repositories?");
        let body = a["body"].as_str().unwrap();
        assert!(
            body.starts_with(
                "api from git@h:o/api.git\n  then: uv sync\nweb from git@h:o/web.git\n\n"
            ),
            "{body}"
        );
        assert_eq!(
            asks(&[(repo("api"), vec![])])["title"],
            "Clone 1 repository?"
        );
    }
}
