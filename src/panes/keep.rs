//! Apps that keep running when gerdr quits, as its terminals do in herdr:
//! those whose program the config file's `[keep] apps` names (Cursor by
//! default). A project's run on a Wayland server of their own that outlives
//! gerdr, wprs's `wprsd`; while the project is shown, a `wprsc` gerdr
//! starts shows their windows in it. Quitting gerdr ends only the `wprsc`:
//! the next gerdr starts another, and the windows come back to the panes
//! the project restores (see `Keep::take_kept`). Stopping the project ends
//! the server and its apps. Without `wprsd` and `wprsc` on PATH the apps
//! run on gerdr, as any other does.
//!
//! What a project keeps running is written down in
//! `$XDG_RUNTIME_DIR/gerdr/keep/<project>.json`, for the next gerdr.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{
    home_dir,
    panes::{herdr::runtime_dir, launch},
    sys::process::{self, Process},
};

/// The wprs server, which outlives gerdr.
const SERVER: &str = "wprsd";
/// The wprs client, which shows the server's windows in gerdr.
const CLIENT: &str = "wprsc";

/// How soon a `wprsc` that ended is started again, at the most.
const CLIENT_RESTART: Duration = Duration::from_secs(10);

/// What `sh` runs first for an app or client of a server just started: wait
/// for its socket, `$1`, up to 5 s.
const WAIT_FOR_SOCKET: &str =
    r#"i=0; while [ ! -S "$1" ] && [ $i -lt 100 ]; do sleep 0.05; i=$((i+1)); done"#;

/// The shown project's server, and what gerdr has of it.
pub struct Keeper {
    /// The project's id.
    pub project: String,
    /// The server's Wayland display: its apps' WAYLAND_DISPLAY.
    pub display: String,
    /// The `wprsc` showing the server's windows in gerdr, while it runs.
    pub client: Option<u32>,
    /// When `client` was last started.
    client_started: Option<Instant>,
    /// The apps gerdr started on the server or gave a pane since the
    /// project was shown.
    pids: Vec<u32>,
    /// Where gerdr hears the hooks of a Cursor on the server (named by its
    /// display, see `cursor::hook_socket`), while it does.
    hooks: Option<(PathBuf, calloop::RegistrationToken)>,
}

/// What a project keeps running, as written down.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    server: Option<Process>,
    apps: Vec<KeptApp>,
}

/// An app running on a project's server.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct KeptApp {
    /// The command it was launched with, as its pane remembers it.
    command: String,
    #[serde(flatten)]
    process: Process,
}

/// The server's Wayland display for project `id`.
pub fn display(id: &str) -> String {
    format!("gerdr-keep-{}", slug(id))
}

/// Project `id` as a file name.
fn slug(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Where the servers' sockets and records go.
fn dir() -> Option<PathBuf> {
    Some(runtime_dir()?.join("gerdr/keep"))
}

/// The socket project `id`'s server and client talk over.
fn socket(id: &str) -> Option<PathBuf> {
    Some(dir()?.join(format!("{}.sock", slug(id))))
}

/// The control socket of project `id`'s client, which wprsc insists on.
fn control_socket(id: &str) -> Option<PathBuf> {
    Some(dir()?.join(format!("{}-ctrl.sock", slug(id))))
}

fn record_file(id: &str) -> Option<PathBuf> {
    Some(dir()?.join(format!("{}.json", slug(id))))
}

/// `name` in a folder of PATH.
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Whether wprs is installed.
pub fn available() -> bool {
    on_path(SERVER).is_some() && on_path(CLIENT).is_some()
}

/// Whether a Wayland server holds `display`: its lock file is locked.
fn server_runs(display: &str) -> bool {
    let Some(lock) = runtime_dir().map(|dir| dir.join(format!("{display}.lock"))) else {
        return false;
    };
    crate::sys::lock::is_held(&lock)
}

/// What project `id` keeps running: the apps that still do.
fn read(id: &str) -> Record {
    let Some(path) = record_file(id) else {
        return Record::default();
    };
    let mut record: Record = std::fs::read(&path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    record.apps.retain(|app| app.process.runs());
    record.server = record.server.filter(Process::runs);
    record
}

fn write(id: &str, record: &Record) {
    let Some(path) = record_file(id) else {
        return;
    };
    let written = serde_json::to_vec(record)
        .map_err(std::io::Error::other)
        .and_then(|text| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, text)
        });
    if let Err(err) = written {
        tracing::warn!("writing {}: {err}", path.display());
    }
}

/// End project `id`'s server and its apps, and forget them. Each leads a
/// process group of its own (see `Gerdr::start_kept`).
pub fn stop(id: &str) {
    let record = read(id);
    let wayland = display(id);
    let groups = record
        .apps
        .iter()
        .map(|app| app.process.pid)
        .chain(record.server.map(|server| server.pid));
    for pid in groups {
        // A process group gerdr started on `wayland`: `read` keeps only
        // those whose pid and start time still match.
        let _ = process::signal_group(process::Pid(pid), process::Signal::End);
    }
    for path in [record_file(id), socket(id), control_socket(id)]
        .into_iter()
        .flatten()
    {
        let _ = std::fs::remove_file(path);
    }
    if !record.apps.is_empty() || record.server.is_some() {
        tracing::info!("stopped {wayland}");
    }
}

/// The programs of the apps project `id` keeps running, each once and
/// named for people: "Cursor".
pub fn app_names(id: &str) -> Vec<String> {
    let mut names = Vec::new();
    for app in read(id).apps {
        let Some(program) = launch::program_name(&app.command) else {
            continue;
        };
        let mut chars = program.chars();
        let name: String = chars
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(chars)
            .collect();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "desktop")]
    fn kept_apps_are_known_by_the_keepers_pids_and_client() {
        let mut keep = crate::state::Keep::default();
        assert!(!keep.is_kept(Some(5)));
        assert!(!keep.is_from_keeper(&[1, 2]));
        keep.keeper = Some(Keeper {
            project: "p".into(),
            display: "wprs-p".into(),
            client: Some(2),
            client_started: None,
            pids: vec![5],
            hooks: None,
        });
        assert!(keep.is_kept(Some(5)));
        assert!(!keep.is_kept(Some(6)));
        assert!(!keep.is_kept(None));
        assert!(keep.is_from_keeper(&[9, 2, 1]));
        assert!(!keep.is_from_keeper(&[9]));
    }

    #[test]
    fn a_process_is_known_right_after_it_starts_until_it_ends() {
        let mut child = process::new_group(Command::new("sh").args(["-c", "sleep 5; true"]))
            .spawn()
            .unwrap();
        let process = Process::new(child.id());
        assert!(process.runs());
        let _ = child.kill();
        let _ = child.wait();
        assert!(!process.runs());
        let reused = Process {
            start: process.start + 1,
            ..process
        };
        assert!(!reused.runs());
    }

    #[test]
    fn project_ids_make_safe_names() {
        assert_eq!(display("ao-app"), "gerdr-keep-ao-app");
        assert_eq!(slug("a b/c"), "a_b_c");
    }
}
