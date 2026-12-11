//! What a gerdr with a window adds to `keep`.

use super::*;
use crate::{Gerdr, agents::cursor, ui::toast::Level};
use std::path::Path;

impl Gerdr {
    /// Whether `command` keeps running when gerdr quits: its program is
    /// one `[keep] apps` names, and a project is shown.
    pub fn keeps(&self, command: &str) -> bool {
        self.project.is_some()
            && launch::program_name(command).is_some_and(|key| self.keep.apps.contains(&key))
    }

    /// Show the windows of the shown project's server, if it runs: start
    /// a client for it. The project was just shown.
    pub fn attach_keeper(&mut self) {
        let Some(id) = self.project.clone() else {
            return;
        };
        let display = display(&id);
        if !available() || !server_runs(&display) {
            return;
        }
        self.keep.keeper = Some(Keeper {
            project: id,
            display,
            client: None,
            client_started: None,
            pids: Vec::new(),
            hooks: None,
        });
        self.start_client();
        self.hear_kept_cursor();
    }

    /// Stop showing the server's windows: the project is left, or gerdr
    /// quits. Its client ends with gerdr's other children; the server
    /// and its apps run on.
    pub fn detach_keeper(&mut self) {
        let Some(keeper) = self.keep.keeper.take() else {
            return;
        };
        // Now, not with the other children: the next client may connect
        // to the server right away (see `reload_projects`).
        if let Some(client) = keeper.client {
            // The process group of a client gerdr started and hasn't reaped
            // yet (`client` is cleared when it ends), so its pid is still its.
            let _ = process::signal_group(process::Pid(client), process::Signal::End);
        }
        if let Some((path, token)) = keeper.hooks {
            self.loop_handle.remove(token);
            let _ = std::fs::remove_file(path);
        }
    }

    /// End project `id`'s server and the apps on it.
    pub fn stop_kept(&mut self, id: &str) {
        if self.keep.keeper.as_ref().is_some_and(|k| k.project == id) {
            self.detach_keeper();
        }
        stop(id);
    }

    /// The shown project's server, started if it doesn't run, with a client
    /// showing it: its display. `None` without wprs (said once).
    fn ensure_keeper(&mut self) -> Option<String> {
        let id = self.project.clone()?;
        if !available() {
            if !self.keep.warned {
                self.keep.warned = true;
                let text = "Install wprs (wprsd and wprsc) to keep apps running when gerdr quits";
                crate::problems::report("wprs", text);
                self.toast(text.into(), Level::Warning);
            }
            return None;
        }
        let display = display(&id);
        if self.keep.keeper.as_ref().is_none_or(|k| k.project != id) {
            self.detach_keeper();
            self.keep.keeper = Some(Keeper {
                project: id.clone(),
                display: display.clone(),
                client: None,
                client_started: None,
                pids: Vec::new(),
                hooks: None,
            });
        }
        if !server_runs(&display) {
            let server = self.procs.start_server(&id, &display)?;
            let mut record = read(&id);
            record.server = Some(Process::new(server));
            write(&id, &record);
            // The old client, if any, lost the old server.
            if let Some(keeper) = self.keep.keeper.as_mut() {
                keeper.client = None;
            }
        }
        if self
            .keep
            .keeper
            .as_ref()
            .is_some_and(|k| k.client.is_none())
        {
            self.start_client();
        }
        if self.keep.keeper.as_ref().is_some_and(|k| k.hooks.is_none()) {
            self.hear_kept_cursor();
        }
        Some(display)
    }

    /// Start a client showing the shown project's server in gerdr, once its
    /// socket is there. It is one of gerdr's children, ended with them.
    fn start_client(&mut self) {
        let Some(keeper) = self.keep.keeper.as_ref() else {
            return;
        };
        let (Some(socket), Some(control)) =
            (socket(&keeper.project), control_socket(&keeper.project))
        else {
            return;
        };
        let mut cmd = crate::sys::shell::line(&format!(
            r#"{WAIT_FOR_SOCKET}; exec {CLIENT} --socket="$1" --control-socket="$2""#
        ));
        cmd.arg(CLIENT).arg(&socket).arg(&control);
        let dir = home_dir().unwrap_or_else(|| "/".into());
        let pid = self.spawn(cmd, &dir, CLIENT);
        if let Some(keeper) = self.keep.keeper.as_mut() {
            keeper.client = pid;
            keeper.client_started = Some(Instant::now());
        }
    }

    /// The client of the shown project's server ended: start another if
    /// the server runs and the last didn't end right away.
    pub fn kept_client_exited(&mut self, exited: &[u32]) {
        let Some(keeper) = self.keep.keeper.as_mut() else {
            return;
        };
        if !keeper.client.is_some_and(|pid| exited.contains(&pid)) {
            return;
        }
        keeper.client = None;
        let soon = keeper
            .client_started
            .is_some_and(|t| t.elapsed() < CLIENT_RESTART);
        if !soon && server_runs(&keeper.display) {
            tracing::info!("{CLIENT} ended: starting it again");
            self.start_client();
        }
    }

    /// Start `cmd`, the prepared `command` of an app kept running, on the
    /// shown project's server: in a process group of its own, which gerdr
    /// doesn't end, written down for the next gerdr. Without wprs, it runs
    /// on gerdr like any other app.
    pub fn start_kept(
        &mut self,
        mut cmd: Command,
        dir: &Path,
        log: &str,
        command: &str,
    ) -> Option<u32> {
        let Some(display) = self.ensure_keeper() else {
            return self.spawn(cmd, dir, log);
        };
        let id = self.keep.keeper.as_ref()?.project.clone();
        let socket = runtime_dir()?.join(&display);
        // `sh -c <command>`: wait for the server's socket first.
        let args: Vec<OsString> = cmd.get_args().map(OsString::from).collect();
        let [flag, line] = args.as_slice() else {
            return self.spawn(cmd, dir, log);
        };
        let mut waiting = crate::sys::shell::command();
        waiting
            .arg(flag)
            .arg(format!(
                "{WAIT_FOR_SOCKET}; shift; {}",
                line.to_string_lossy()
            ))
            .arg(crate::sys::shell::NAME)
            .arg(&socket);
        for (key, value) in cmd.get_envs() {
            match value {
                Some(value) => waiting.env(key, value),
                None => waiting.env_remove(key),
            };
        }
        cmd = waiting;
        let pid = self.spawn_kept(cmd, dir, log, &display)?;
        let mut record = read(&id);
        record.apps.push(KeptApp {
            command: command.to_owned(),
            process: Process::new(pid),
        });
        write(&id, &record);
        if let Some(keeper) = self.keep.keeper.as_mut() {
            keeper.pids.push(pid);
        }
        Some(pid)
    }

    /// Whether `window` comes from the shown project's server, through its
    /// client: an app kept running.
    pub fn is_kept_window(&self, window: &smithay::desktop::Window) -> bool {
        let lineage = self
            .window_pid(window)
            .map(launch::lineage)
            .unwrap_or_default();
        self.keep.is_from_keeper(&lineage)
    }

    /// Hear the hooks of a Cursor on the shown project's server, which
    /// sends them by its display (see `integrations::cursor::live::run_hook`).
    fn hear_kept_cursor(&mut self) {
        let Some(display) = self.keep.keeper.as_ref().map(|k| k.display.clone()) else {
            return;
        };
        let Some(path) = cursor::hook_socket(std::ffi::OsStr::new(&display)) else {
            return;
        };
        if let Some(token) = self.listen_cursor_hooks(&path)
            && let Some(keeper) = self.keep.keeper.as_mut()
        {
            keeper.hooks = Some((path, token));
        }
    }
}

impl crate::state::Keep {
    /// The pid of an app the shown project's server runs for `command` and
    /// no pane has yet: a restored pane takes it instead of starting one.
    pub fn take_kept(&mut self, command: &str) -> Option<u32> {
        let keeper = self.keeper.as_ref()?;
        let record = read(&keeper.project);
        let pid = record
            .apps
            .iter()
            .find(|app| app.command == command.trim() && !keeper.pids.contains(&app.process.pid))?
            .process
            .pid;
        self.keeper.as_mut()?.pids.push(pid);
        Some(pid)
    }
    /// The pid of an app the shown project's server runs for `command`,
    /// whose other windows come back to their panes too.
    pub fn kept_pid(&self, command: &str) -> Option<u32> {
        let keeper = self.keeper.as_ref()?;
        read(&keeper.project)
            .apps
            .iter()
            .find(|app| app.command == command.trim())
            .map(|app| app.process.pid)
    }
    /// The command that started the app on the shown project's server a
    /// window of app_id `app_id` belongs to: the one whose program the
    /// app_id names, else the first.
    pub fn kept_command(&self, app_id: &str) -> Option<String> {
        let keeper = self.keeper.as_ref()?;
        let apps = read(&keeper.project).apps;
        let named = apps.iter().find(|app| {
            launch::program_name(&app.command)
                .is_some_and(|program| app_id.contains(&program.to_ascii_lowercase()))
        });
        named.or(apps.first()).map(|app| app.command.clone())
    }
    /// Whether `pid` is an app on the shown project's server.
    pub fn is_kept(&self, pid: Option<u32>) -> bool {
        self.keeper
            .as_ref()
            .is_some_and(|k| pid.is_some_and(|pid| k.pids.contains(&pid)))
    }
    /// Whether a window whose client descends from `lineage` comes from
    /// the shown project's server, through its client.
    pub fn is_from_keeper(&self, lineage: &[u32]) -> bool {
        self.keeper
            .as_ref()
            .and_then(|k| k.client)
            .is_some_and(|client| lineage.contains(&client))
    }
}

impl crate::state::Procs {
    /// Start project `id`'s server on Wayland display `wayland`, in a
    /// process group of its own, which gerdr doesn't end (see
    /// `retire_children`); still reaped while gerdr runs.
    fn start_server(&mut self, id: &str, wayland: &str) -> Option<u32> {
        let socket = socket(id)?;
        if let Some(dir) = socket.parent()
            && let Err(err) = std::fs::create_dir_all(dir)
        {
            tracing::warn!("making {}: {err}", dir.display());
            return None;
        }
        let mut cmd = Command::new(SERVER);
        let mut arg = |name: &str, value: &dyn AsRef<std::ffi::OsStr>| {
            let mut text = OsString::from(format!("--{name}="));
            text.push(value);
            cmd.arg(text);
        };
        arg("wayland-display", &wayland);
        arg("socket", &socket);
        arg("enable-xwayland", &"false");
        arg("stderr-log-level", &"warn");
        cmd.env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .current_dir(home_dir().unwrap_or_else(|| "/".into()))
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        process::new_group(&mut cmd);
        if let Some(log) = launch::log_file(SERVER) {
            cmd.stderr(Stdio::from(log));
        }
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.children.push(child);
                tracing::info!("started {SERVER} on {wayland}");
                Some(pid)
            }
            Err(err) => {
                tracing::error!("spawn {SERVER} failed: {err}");
                None
            }
        }
    }
}
