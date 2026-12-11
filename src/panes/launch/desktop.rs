//! What a gerdr with a window adds to `launch`.

use super::*;
use crate::Tab;
use crate::{Expected, Gerdr, Workspace, WorkspaceKind, agents::cli, panes::layout, sys::keyring};
use calloop::channel;

impl Gerdr {
    /// Run `command` and show its window in a split of the focused pane,
    /// or in a new tab.
    pub fn launch(&mut self, command: &str, place: Place) {
        if command.trim().is_empty() {
            return;
        }
        if let Some((w, t, leaf)) = self.running_vs_code(command) {
            return self.show_leaf(w, t, leaf);
        }
        // Cursor goes to the project's workspace of its own.
        if program_name(command).as_deref() == Some(CURSOR) {
            return self.open_cursor(Some(command));
        }
        if self.workspaces.is_empty() {
            let ws = self.new_workspace(home_dir().unwrap_or_default(), WorkspaceKind::Terminal);
            self.workspaces.push(ws);
            self.active_workspace = 0;
        }
        let w = self.active_workspace;
        let ws = &mut self.workspaces[w];
        let before = ws.active_tab;
        // The feature panel's tab has no panes to split: a tab of its own.
        let no_panes = ws.tabs.get(ws.active_tab).is_some_and(|t| !t.takes_panes());
        if ws.tabs.is_empty() || place == Place::Tab || no_panes {
            ws.tabs.push(Tab::default());
            ws.active_tab = ws.tabs.len() - 1;
        }
        let t = ws.active_tab;
        match self.launch_into(w, t, None, command) {
            Some(_) => self.show_active(),
            // The new tab is gone again: back to the one shown before.
            None if place == Place::Tab || no_panes => self.switch_tab(before),
            None => {}
        }
    }

    /// Run `command` in workspace `w`'s folder and show its window in tab
    /// `t`: in `leaf`, a leaf already in the tab's layout (as in a restored
    /// tab), or else in a split of the tab's focused pane. Returns the
    /// window's leaf, or `None` if the command didn't start.
    ///
    /// The pane remembers `command` as typed, so the app comes back with the
    /// project. A new split takes focus when its window shows up; a given
    /// leaf doesn't, and nothing is shown: that is up to the caller. When
    /// the command doesn't start, a given leaf is taken out of the layout
    /// and the caller prunes, so the workspace and tab indices it holds stay
    /// put; without one, empty tabs are pruned right away.
    ///
    /// An app whose window is told by app_id (see `Expected`) is queued,
    /// and started when the one before it showed up, or never will (see
    /// `launch_next_apps`).
    pub fn launch_into(
        &mut self,
        w: usize,
        t: usize,
        leaf: Option<u32>,
        command: &str,
    ) -> Option<u32> {
        let original = command.trim();
        let ws = self.workspaces.get(w)?;
        ws.tabs.get(t)?;
        // A restored leaf for a second VS Code of the project goes (see
        // `running_vs_code`).
        if let Some(id) = leaf
            && self.running_vs_code(original).is_some()
        {
            layout::remove(&mut self.workspaces[w].tabs[t].layout, id);
            return None;
        }
        let ws = &self.workspaces[w];
        // Told apart by app_id, it starts in its turn for its leaf (see
        // `launch_next_apps`): a web page then through gerdr's extension,
        // whose windows are named after it, not the site (see `steered`).
        // Only that there is a leaf counts here, not which.
        let app_id = self
            .prepare(original, &ws.dir, Some(leaf.unwrap_or_default()))
            .app_id;
        let queued = !app_id.is_empty();
        // A restored leaf shows the app its project kept running, if any
        // (see `keep`).
        let kept = leaf
            .filter(|_| !queued && self.keeps(original))
            .and_then(|_| self.keep.take_kept(original));
        // An app keeping its logins in the keyring waits for it to be
        // open (see `keyring`).
        let held = !queued && kept.is_none() && uses_keyring(original) && !keyring::state().ready();
        let pid = if queued || held {
            None
        } else if kept.is_some() {
            kept
        } else {
            match self.start_app(w, t, original, None) {
                Some(pid) => Some(pid),
                None => {
                    match leaf {
                        Some(id) => {
                            layout::remove(&mut self.workspaces[w].tabs[t].layout, id);
                        }
                        None => self.prune(),
                    }
                    return None;
                }
            }
        };
        let id = leaf.unwrap_or_else(|| self.new_split(w, t));
        let mut expected = Expected::new(pid, &app_id, id, leaf.is_none());
        expected.app_command = Some(original.to_owned());
        expected.kept = self.keep.is_kept(pid);
        expected.held = held;
        self.workspaces[w].tabs[t].expected.push(expected);
        if held {
            self.wait_for_keyring();
            return Some(id);
        }
        if !queued {
            return Some(id);
        }
        let dropped = self.launch_next_apps();
        // Gone again when it didn't start: `launch_next_apps` took its leaf
        // out of the layout.
        let waiting = self.workspaces[w].tabs[t]
            .expected
            .iter()
            .any(|e| e.pane == id);
        if dropped && leaf.is_none() {
            self.prune();
        }
        waiting.then_some(id)
    }

    /// Where the shown project already runs the VS Code `command` starts
    /// (see `vs_code_of`), or waits for its window: its workspace, tab and
    /// leaf. A second one would only open an editor window of the same copy
    /// (for Cursor, not its Agents window), so a project keeps one. Another
    /// window of a kept one counts once shown (see `Pane::window_of`), after
    /// its own window.
    fn running_vs_code(&self, command: &str) -> Option<(usize, usize, u32)> {
        let key = vs_code_of(command)?;
        let same = |c: Option<&str>| c.and_then(vs_code_of).as_ref() == Some(&key);
        let find = |leaf: &dyn Fn(&Tab) -> Option<u32>| {
            self.workspaces.iter().enumerate().find_map(|(w, ws)| {
                ws.tabs
                    .iter()
                    .enumerate()
                    .find_map(|(t, tab)| Some((w, t, leaf(tab)?)))
            })
        };
        let pane = |tab: &Tab, of: &dyn Fn(&crate::Pane) -> Option<&str>| {
            tab.panes.iter().find(|p| same(of(p))).map(|p| p.id)
        };
        find(&|tab| {
            pane(tab, &|p| p.app_command.as_deref()).or_else(|| {
                tab.expected
                    .iter()
                    .find(|e| same(e.app_command.as_deref()))
                    .map(|e| e.pane)
            })
        })
        .or_else(|| find(&|tab| pane(tab, &|p| p.window_of.as_deref())))
    }

    /// Show the shown project's Cursor, else start `command` (the installed
    /// Cursor without one) in a new tab of its Cursor workspace, else in a
    /// new one called "Cursor", in the project's folder. The workspace
    /// takes splits and tabs like any other.
    pub fn open_cursor(&mut self, command: Option<&str>) {
        let command = command
            .map(str::to_owned)
            .or_else(|| {
                self.launcher
                    .installed_cursor()
                    .map(|app| app.command.clone())
            })
            .unwrap_or_else(|| CURSOR.to_owned());
        if let Some((w, t, leaf)) = self.running_vs_code(&command) {
            return self.show_leaf(w, t, leaf);
        }
        let (w, existing) = self.cursor_workspace();
        let record = self.workspaces[w].record.clone();
        let ws = &mut self.workspaces[w];
        ws.tabs.push(Tab::default());
        ws.active_tab = ws.tabs.len() - 1;
        self.active_workspace = w;
        let t = ws.active_tab;
        if self.launch_into(w, t, None, &command).is_none()
            && !existing
            && self.workspaces.iter().all(|ws| ws.record != record)
        {
            self.forget_workspace(&record);
        }
        self.show_active();
    }

    /// The project's Cursor workspace, made in the project's folder if it
    /// has none, and whether it was there already. One kept in the records
    /// (Cursor quit, or its windows haven't come back since a start) comes
    /// back in its place in the sidebar.
    fn cursor_workspace(&mut self) -> (usize, bool) {
        if let Some(w) = self
            .workspaces
            .iter()
            .position(|ws| ws.kind == WorkspaceKind::Cursor)
        {
            return (w, true);
        }
        let kept = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .and_then(|p| p.workspaces.iter().find(|r| r.keeps_place()))
            .cloned();
        if let Some(record) = kept {
            let mut ws = Workspace::new(record.dir, WorkspaceKind::Cursor);
            ws.name = if record.label.is_empty() {
                CURSOR_WORKSPACE.to_owned()
            } else {
                record.label
            };
            ws.record = record.id;
            // Kept already: a launch that fails leaves the record be.
            return (self.insert_workspace(ws), true);
        }
        let dir = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .map(crate::projects::home::dir)
            .or_else(home_dir)
            .unwrap_or_default();
        let mut ws = Workspace::new(dir, WorkspaceKind::Cursor);
        ws.name = CURSOR_WORKSPACE.to_owned();
        ws.record = self.remember_workspace(&ws.name, ws.kind, &ws.dir, None);
        self.workspaces.push(ws);
        (self.workspaces.len() - 1, false)
    }

    /// The workspace and tab for another window of the kept app `command`
    /// that no leaf waits for (see `Pane::window_of`), such as the Agents
    /// window a chat link opens: beside a window of the app shown, else,
    /// for Cursor, a new tab of its workspace (see `open_cursor`). `None`
    /// for the shown tab.
    pub(crate) fn kept_window_place(&mut self, command: &str) -> Option<(usize, usize)> {
        let program = program_name(command)?;
        let of_app = |c: Option<&str>| c.and_then(program_name).as_ref() == Some(&program);
        let own = |p: &crate::Pane| of_app(p.app_command.as_deref());
        let other = |p: &crate::Pane| of_app(p.window_of.as_deref());
        let find = |pred: &dyn Fn(&crate::Pane) -> bool, cursor: bool| {
            self.workspaces.iter().enumerate().find_map(|(w, ws)| {
                if cursor && ws.kind != WorkspaceKind::Cursor {
                    return None;
                }
                let t = ws.tabs.iter().position(|tab| tab.panes.iter().any(pred))?;
                Some((w, t))
            })
        };
        if let Some(place) = find(&own, false) {
            return Some(place);
        }
        if program != CURSOR {
            return find(&other, false);
        }
        if let Some(place) = find(&other, true) {
            return Some(place);
        }
        let (w, _) = self.cursor_workspace();
        let ws = &mut self.workspaces[w];
        ws.tabs.push(Tab::default());
        ws.active_tab = ws.tabs.len() - 1;
        Some((w, ws.active_tab))
    }

    /// Start `agent` in workspace `w`, in a new tab.
    pub fn start_agent(&mut self, w: usize, agent: &cli::CliAgent) {
        self.new_agent(w, &agent.command);
    }

    /// Start an agent CLI by `command` in a new tab of workspace `w`, in
    /// its folder: herdr shows it as an agent like any other. In the
    /// workspace of a feature written here it is the feature's own agent
    /// (`start_own_agent`); in another's it may still go where the
    /// feature's stage agents go.
    pub fn new_agent(&mut self, w: usize, command: &str) {
        let Some(dir) = self.workspaces.get(w).map(|ws| ws.dir.clone()) else {
            return;
        };
        let own = (self.project.clone()).and_then(|project| {
            let all = self.view.features.all.get(&project)?;
            let slug = crate::features::workspace::feature_on(all, &dir)?
                .slug
                .clone();
            Some((project, slug))
        });
        if let Some((project, slug)) = own
            && self.flow_act::<bool>(
                &project,
                &slug,
                crate::flow::Act::OwnAgent {
                    command: command.to_owned(),
                    task: None,
                },
            )
        {
            return;
        }
        let dirs = match (self.project.as_deref(), self.workspace_feature(w)) {
            (Some(project), Some(feature)) => {
                let data = crate::feature::store::dir(None, project, &feature.slug);
                feature.agent_dirs_for(command, &data)
            }
            _ => Vec::new(),
        };
        let command = crate::feature::agents::allowed_into(command, &dirs);
        self.new_tab_running(w, &dir, command);
    }

    /// Look for the installed agent CLIs again (see `cli_agents`).
    pub fn refresh_cli_agents(&mut self) {
        self.launcher.cli_agents = cli::installed(&self.settings.agent_config);
        self.view.cli_agents = self.launcher.cli_agents.clone();
    }

    /// Show Cursor chat `id`: the project's Cursor, started if it isn't
    /// running, and in a running one the chat, by a link Cursor opens (see
    /// `CHAT_LINK`).
    pub fn focus_cursor_chat(&mut self, id: &str) {
        let command = self
            .launcher
            .installed_cursor()
            .map(|app| app.command.clone())
            .unwrap_or_else(|| CURSOR.to_owned());
        let running = self
            .running_vs_code(&command)
            .and_then(|(w, t, leaf)| self.leaf_pid(w, t, leaf));
        self.open_cursor(Some(&command));
        self.cursor.opened = Some(id.to_owned());
        // One just started would take the link as its own start. To the
        // one running, by its own profile: by another, the link would
        // start a second Cursor, which gerdr doesn't keep.
        let Some(own) = running.and_then(|pid| with_profile_of(&command, pid)) else {
            return;
        };
        let link = format!("{CHAT_LINK}{id}");
        let mut cmd = crate::sys::shell::line(&format!(
            "{own} --open-url {}",
            desktop_files::shell_quote(&link)
        ));
        cmd.env("ELECTRON_OZONE_PLATFORM_HINT", "auto");
        let dir = home_dir().unwrap_or_default();
        self.spawn(cmd, &dir, CURSOR);
    }

    /// The pid of the app shown in leaf `leaf` of tab `t` of workspace `w`,
    /// or started for it: for a window of an app kept running, the app's
    /// (its own client's is the server's client).
    fn leaf_pid(&self, w: usize, t: usize, leaf: u32) -> Option<u32> {
        let tab = self.workspaces.get(w)?.tabs.get(t)?;
        match tab.panes.iter().find(|p| p.id == leaf) {
            Some(pane) if self.is_kept_window(&pane.window) => self
                .keep
                .kept_pid(pane.app_command.as_deref().or(pane.window_of.as_deref())?),
            Some(pane) => self.window_pid(&pane.window),
            None => tab.expected.iter().find(|e| e.pane == leaf)?.pid,
        }
    }

    /// The installed Cursor's icon, for its workspace's row.
    pub fn cursor_icon(&self) -> Option<AppIcon> {
        self.launcher.installed_cursor()?.icon.clone()
    }

    /// Show tab `t` of workspace `w` with the pane in `leaf` focused, or
    /// its placeholder while the window is on its way.
    pub(crate) fn show_leaf(&mut self, w: usize, t: usize, leaf: u32) {
        self.active_workspace = w;
        let ws = &mut self.workspaces[w];
        ws.active_tab = t;
        let tab = &mut ws.tabs[t];
        if let Some(window) = tab.window(leaf).cloned() {
            tab.focused = Some(window);
        }
        self.show_active();
    }

    /// Start the first queued window of each app whose windows are told by
    /// app_id (gerdr's Ghostty, Alacritty and Firefox, a web app's site),
    /// unless one is already on its way (see `launch_next`). A Zed's waits
    /// for an old Zed too (see `Gerdr::launch_next_zed`). One that doesn't
    /// start leaves its leaf, and the next is tried: whether any did, for
    /// the caller to prune.
    pub fn launch_next_apps(&mut self) -> bool {
        let mut app_ids: Vec<String> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(|tab| &tab.expected)
            .filter(|e| e.pid.is_none() && e.app_command.is_some() && !e.app_id.is_empty())
            .map(|e| e.app_id.clone())
            .collect();
        app_ids.sort();
        app_ids.dedup();
        let mut dropped = false;
        for app_id in app_ids {
            if app_id == ZED_APP_ID {
                dropped |= self.launch_next_zed();
                continue;
            }
            dropped |= self.launch_next(&app_id, |gerdr, w, t, i| {
                let e = &gerdr.workspaces[w].tabs[t].expected[i];
                let (command, pane) = (e.app_command.clone().unwrap_or_default(), e.pane);
                gerdr.start_app(w, t, &command, Some(pane))
            });
        }
        dropped
    }

    /// What names the Ghostty and Alacritty gerdr keeps: apart from other
    /// gerdrs', and from those of the project switched away from, still on
    /// their way out (see `retire_shared`).
    fn shared_name(&self) -> String {
        let mut socket: String = self
            .socket_name
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        // No part of a class may start with a digit.
        if socket.starts_with(|c: char| c.is_ascii_digit()) {
            socket.insert(0, '_');
        }
        format!("{socket}_{}", self.shared_generation)
    }

    /// The socket of the Alacritty gerdr keeps, to hand windows to it by.
    fn alacritty_socket(&self) -> PathBuf {
        crate::sys::dirs::runtime_or_temp()
            .join(format!("gerdr-alacritty-{}.sock", self.shared_name()))
    }

    /// Start a new generation of the Ghostty and Alacritty gerdr keeps (see
    /// `shared_name`): the ones running are the old project's, on their way
    /// out. The old Alacritty's socket goes, so nothing more is handed to it
    /// and it doesn't stay behind (ended by a signal, it leaves it).
    pub fn retire_shared(&mut self) {
        let socket = self.alacritty_socket();
        if let Err(err) = std::fs::remove_file(&socket)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!("removing {}: {err}", socket.display());
        }
        self.shared_generation += 1;
    }

    /// `command` (trimmed) as `start_app` runs it in `dir`: in gerdr's
    /// Ghostty or Alacritty, in the app for a URL, as a web app (through
    /// gerdr's extension for `pane`, see `steered`), or with a profile of
    /// gerdr's (see the module), which for Zed is the data dir of gerdr's
    /// Zed (see `Gerdr::launch_next_zed`).
    fn prepare(&self, command: &str, dir: &Path, pane: Option<u32>) -> Prepared {
        if let Some(shared) = Shared::of(command) {
            let changed = match shared {
                Shared::Ghostty => {
                    let class = format!("{GHOSTTY_APP_ID}.{}", self.shared_name());
                    ghostty_command(command, &class, dir)
                }
                Shared::Alacritty => alacritty_command(
                    command,
                    &self.alacritty_socket(),
                    dir,
                    &self.terminal_options(),
                ),
            };
            if let Some(command) = changed {
                return Prepared {
                    command,
                    app_id: shared.app_id().to_owned(),
                    profile: None,
                };
            }
        }
        // A URL opens in the app for it, like a browser; a web page in a
        // window of its own.
        let original = command;
        let url = desktop_files::url_command(command);
        let web = url.as_deref().and_then(|opener| web_app(command, opener));
        let mut app_id = String::new();
        let command = match web {
            Some((web, site)) => match self.steered(&web, command, pane, dir) {
                Some(steered) => {
                    app_id = format!("-{}_", web_control::EXTENSION_ID);
                    steered
                }
                // The extension's own pages show nothing without it: no
                // command, which doesn't start.
                None if site == format!("-{}_", web_control::EXTENSION_ID) => {
                    app_id = site;
                    String::new()
                }
                None => {
                    app_id = site;
                    web
                }
            },
            None => url.unwrap_or_else(|| command.to_owned()),
        };
        let bare_zed = opens_nothing_in_zed(&command);
        let root = self.profile_root(original, dir);
        match own_instance(&command, Some(root.as_path())) {
            Some((mut command, profile)) => {
                if let Some(profile) = &profile {
                    self.ready_profile(&command, profile);
                }
                if command.contains(BROWSER_APP_ID) {
                    app_id = BROWSER_APP_ID.to_owned();
                } else if program_name(&command).is_some_and(|key| ZEDS.contains(&key.as_str())) {
                    // The CLI hands the window to gerdr's editor and quits.
                    app_id = ZED_APP_ID.to_owned();
                    // With nothing to open, Zed brings back the windows of
                    // its last session, which gerdr takes for the ones it
                    // waits for: open the workspace's folder instead.
                    if bare_zed {
                        command.push_str(" -n ");
                        command.push_str(&desktop_files::shell_quote(&dir.to_string_lossy()));
                    }
                }
                Prepared {
                    command,
                    app_id,
                    profile,
                }
            }
            None => Prepared {
                command,
                app_id,
                profile: None,
            },
        }
    }

    /// The web app command `web` (see `web_app`) changed to open `url`
    /// through gerdr's extension for `pane`, written into the browser's
    /// profile of gerdr's first (see `web_control`). The app_id of its
    /// windows names the extension then, not the site. `None` for a
    /// browser not known to take the extension, or a Flatpak one, which
    /// can't run its host.
    fn steered(&self, web: &str, url: &str, pane: Option<u32>, dir: &Path) -> Option<String> {
        let pane = pane?;
        let socket = self.web.control.socket()?;
        let (key, _, flatpak) = program(web)?;
        if flatpak || !STEERED.contains(&key.as_str()) {
            return None;
        }
        let root = self.profile_root(url, dir);
        let profile = own_instance(web, Some(root.as_path()))?.1?;
        // Before the extension goes in, which would count as its start.
        self.ready_profile(web, &profile);
        let extension = web_control::install(&profile, socket)
            .inspect_err(|err| tracing::warn!("gerdr's extension in {}: {err}", profile.display()))
            .ok()?;
        let app = format!("--app={}", desktop_files::shell_quote(url.trim()));
        let boot = format!(
            "--load-extension={} --app={}",
            desktop_files::shell_quote(&extension.to_string_lossy()),
            desktop_files::shell_quote(&web_control::boot_url(pane, url.trim()))
        );
        web.contains(&app).then(|| web.replacen(&app, &boot, 1))
    }

    /// Make `profile`, the one `command` runs with (see `own_instance`),
    /// ready when it is the project's: not a Flatpak app's, which sees
    /// only its own folder (see `ready_vs_code_profile` and
    /// `seed_browser_profile`).
    fn ready_profile(&self, command: &str, profile: &Path) {
        let (Some(key), Some(home)) = (program_name(command), home_dir()) else {
            return;
        };
        if !profile.starts_with(home.join(INSTANCES)) {
            return;
        }
        if VS_CODES.contains(&key.as_str()) {
            ready_vs_code_profile(&home, &key, profile);
        } else if CHROMIUMS.contains(&key.as_str()) || FIREFOXES.contains(&key.as_str()) {
            seed_browser_profile(&home, &key, profile);
            if CHROMIUMS.contains(&key.as_str()) {
                leave_out_web_apps(profile);
            }
        }
    }

    /// Where a browser opening `command` from folder `dir` keeps its profile: a
    /// sandbox's page apart, as its logins are on the sandbox's app.
    fn profile_root(&self, command: &str, dir: &Path) -> PathBuf {
        self.sandbox_for(command, dir)
            .map_or_else(|| self.instance_dir.clone(), |(_, profile)| profile)
    }

    /// Start `command` (trimmed) for tab `t` of workspace `w`, in the
    /// workspace's folder (see `prepare`), showing in `pane` when known.
    /// Its pid, or `None` if it is empty, the tab is gone, or it didn't
    /// start.
    pub(crate) fn start_app(
        &mut self,
        w: usize,
        t: usize,
        command: &str,
        pane: Option<u32>,
    ) -> Option<u32> {
        if command.is_empty() {
            return None;
        }
        let ws = self.workspaces.get(w)?;
        ws.tabs.get(t)?;
        let dir = ws.dir.clone();
        let prepared = self.prepare(command, &dir, pane);
        if prepared.command.is_empty() {
            tracing::warn!("{command}: nothing to run it with");
            return None;
        }
        if let Some(profile) = &prepared.profile
            && let Err(err) = std::fs::create_dir_all(profile)
        {
            tracing::warn!("creating {}: {err}", profile.display());
        }
        // A page of a running sandbox opens inside it, where its address leads
        // to the feature's app.
        let sandbox = self.sandbox_for(command, &dir);
        let line = match &sandbox {
            Some((holder, _)) => format!(
                "exec {} {} -c {}",
                crate::sys::isolate::enter_line(*holder as u32),
                crate::sys::shell::NAME,
                desktop_files::shell_quote(&prepared.command)
            ),
            None => prepared.command.clone(),
        };
        let mut cmd = crate::sys::shell::line(&line);
        // Electron apps would go for the X server, where gerdr can't tell
        // their window from others': nor for what runs in a terminal started
        // here.
        cmd.env("ELECTRON_OZONE_PLATFORM_HINT", "auto");
        let log = program_name(command).unwrap_or_else(|| "app".into());
        if log == CURSOR
            && let Some(home) = home_dir()
            && let Err(err) = crate::agents::integrations::cursor::live::install_hooks(&home)
        {
            tracing::warn!("adding gerdr to Cursor's hooks: {err}");
            self.toast(
                format!("Cursor's agents won't show at once: {err}"),
                crate::ui::toast::Level::Warning,
            );
        }
        // Not one that hands its window to another process: that one's
        // would come and go with gerdr.
        if prepared.app_id.is_empty() && sandbox.is_none() && self.keeps(command) {
            return self.start_kept(cmd, &dir, &log, command.trim());
        }
        self.spawn(cmd, &dir, &log)
    }

    /// Take in the installed apps, which `scan_installed_apps` reads off the
    /// event loop, and read them once now.
    pub fn watch_installed_apps(&mut self) {
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(apps) = event {
                state.launcher.installed = apps;
                state.refresh_run_prompt();
            }
        });
        match inserted {
            Ok(_) => {
                self.launcher.installed_tx = Some(tx);
                self.launcher.scan_installed_apps();
            }
            Err(err) => tracing::warn!("installed apps: {err}"),
        }
    }
}

impl crate::state::Launcher {
    /// The installed Cursor, if any.
    fn installed_cursor(&self) -> Option<&App> {
        self.installed
            .iter()
            .find(|app| program_name(&app.command).as_deref() == Some(CURSOR))
    }
    /// Read the installed apps again, off the event loop.
    pub fn scan_installed_apps(&self) {
        let Some(tx) = self.installed_tx.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let _ = tx.send(desktop_files::installed_apps());
        });
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_launcher_finds_the_installed_cursor() {
        let mut launcher = crate::state::Launcher::default();
        assert!(launcher.installed_cursor().is_none());
        // Without a sender, nothing is read.
        launcher.scan_installed_apps();
        let app = |name: &str, command: &str| super::App {
            name: name.into(),
            command: command.into(),
            detail: String::new(),
            icon: None,
        };
        launcher.installed = vec![app("Zed", "zed"), app("Cursor", "cursor %F")];
        assert_eq!(
            launcher.installed_cursor().map(|a| a.name.as_str()),
            Some("Cursor")
        );
    }
}
