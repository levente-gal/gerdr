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
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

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
    sys::process::{self, Pid, Process, Signal},
};

/// The lines of a script's log a page shows.
const LOG_LINES: usize = 40;

/// How long a script may run before it is stopped.
const LIMIT: Duration = Duration::from_secs(30 * 60);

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
    /// The script's process, the leader of its own group; none when it
    /// couldn't start.
    #[serde(default)]
    process: Option<Process>,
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

/// How script `n` of project `id` stands: `running`, `done`, `failed`
/// (with its exit code, none when it ended before saying it), `stopped`
/// or `timed_out`.
fn state(id: &str, n: usize, s: &Started) -> (&'static str, Option<i32>) {
    let Ok(text) = std::fs::read_to_string(file(id, n, "status")) else {
        return match s.process.is_some_and(|p| p.runs()) {
            true => ("running", None),
            false => ("failed", None),
        };
    };
    match text.trim() {
        "0" => ("done", Some(0)),
        STOPPED => ("stopped", None),
        TIMED_OUT => ("timed_out", None),
        code => ("failed", code.parse().ok()),
    }
}

/// What a status file says of a script gerdr stopped.
const STOPPED: &str = "stopped";
const TIMED_OUT: &str = "timed out";

/// Stop the script of `process` and its group, saying `why` in its status
/// file `status` unless it ended first.
fn stop(process: Process, status: &Path, why: &str) {
    if !process.runs() {
        return;
    }
    if let Err(err) = process::signal_group(Pid(process.pid), Signal::End) {
        tracing::warn!("web: stopping clone script {}: {err}", process.pid);
    }
    if !status.exists() {
        let _ = std::fs::write(status, format!("{why}\n"));
    }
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
            let (state, code) = state(&project.id, n, s);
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
    if what == "stop" {
        if !busy(id) {
            return refused("Nothing is being cloned".into());
        }
        if !confirm {
            let asks = json!({ "title": "Stop cloning?",
                "body": "A repository cloned already stays, maybe half set up.", "go": "Stop" });
            return Reply::json(&json!({ "said": [], "asks": asks }));
        }
        for (n, s) in before.iter().enumerate() {
            if let Some(process) = s.process {
                stop(process, &file(id, n, "status"), STOPPED);
            }
        }
        return Reply::json(&json!({ "said": [{ "text": "Stopped cloning" }] }));
    }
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
    (started(id).iter().enumerate()).any(|(n, s)| state(id, n, s).0 == "running")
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
    let mut list = Vec::new();
    let mut children = Vec::new();
    for (n, (repo, setup)) in repos.iter().enumerate() {
        let (script, status) = (file(id, n, "sh"), file(id, n, "status"));
        let text = clones::script(repo, setup, &status);
        let log = std::fs::File::create(file(id, n, "log"));
        let child = std::fs::write(&script, text).and_then(|()| {
            let log = log?;
            let mut cmd = crate::sys::shell::command();
            cmd.arg(&script).current_dir(home).stdin(Stdio::null());
            // A group of its own, so Stop ends git and the setup commands too.
            process::new_group(&mut cmd);
            cmd.stdout(log.try_clone()?).stderr(log);
            // No terminal to ask in: git and ssh fail at once, not wait.
            cmd.env("GIT_TERMINAL_PROMPT", "0");
            if std::env::var_os("GIT_SSH_COMMAND").is_none() {
                cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
            }
            cmd.spawn()
        });
        let process = match child {
            Ok(child) => {
                let process = Process::new(child.id());
                children.push((child, process, status));
                Some(process)
            }
            Err(err) => {
                let _ = std::fs::write(&status, "-1\n");
                tracing::warn!("web: clone script {}: {err}", script.display());
                None
            }
        };
        list.push(Started {
            folder: repo.folder.clone(),
            url: repo.url.clone(),
            process,
        });
    }
    let json = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
    projects::write_atomic(&list_path(id), &json).map_err(|e| format!("Couldn't save: {e}"))?;
    tracing::info!("web: cloning {} repositories of project {id}", repos.len());
    let (id, home) = (id.to_owned(), home.to_owned());
    let folders: Vec<PathBuf> = list.into_iter().map(|s| s.folder).collect();
    std::thread::spawn(move || {
        wait_for(children, LIMIT);
        if let Err(why) = add_workspaces(&id, &home, &folders) {
            tracing::warn!("web: project {id}: {why}");
        }
    });
    Ok(())
}

/// Wait for `children` to end, stopping those still running after `limit`.
/// Of one stopped, what it left in its group is killed once it ended.
// shortcut: the limit is kept by this thread only, so a web server that
// restarts meanwhile lets the scripts run on; Stop still ends them.
fn wait_for(mut children: Vec<(Child, Process, PathBuf)>, limit: Duration) {
    let start = Instant::now();
    while !children.is_empty() {
        children.retain_mut(|(child, process, status)| {
            if start.elapsed() >= limit {
                stop(*process, status, TIMED_OUT);
            }
            match child.try_wait() {
                Ok(None) => true,
                _ => {
                    let said = std::fs::read_to_string(&*status).unwrap_or_default();
                    if [STOPPED, TIMED_OUT].contains(&said.trim()) {
                        let _ = process::signal_group(Pid(process.pid), Signal::Kill);
                    }
                    false
                }
            }
        });
        std::thread::sleep(Duration::from_millis(500));
    }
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
    fn a_script_past_its_limit_is_stopped_with_its_group() {
        let dir = std::env::temp_dir().join(format!("gerdr-clone-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let status = dir.join("0.status");
        let mut cmd = std::process::Command::new("sh");
        // The sleep stands for git: a child of the script, in its group.
        cmd.args(["-c", "sleep 30; echo 0 > never"]).current_dir(&dir);
        process::new_group(&mut cmd);
        let child = cmd.spawn().unwrap();
        let script = Process::new(child.id());
        let start = Instant::now();
        wait_for(vec![(child, script, status.clone())], Duration::from_millis(300));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(std::fs::read_to_string(&status).unwrap(), "timed out\n");
        assert!(!process::group_exists(Pid(script.pid)));
        assert!(!dir.join("never").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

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
