//! gerdr: a nested Wayland compositor that shows apps inside a single host
//! window. A sidebar lists workspaces (project folders); each workspace has
//! tabs. A workspace's first tab tiles Zed (top 70%) over a terminal (bottom
//! 30%); further tabs start with one terminal. Like herdr, any pane can be
//! split right or down; the new half gets a terminal in the workspace folder.
//! Terminals live in a herdr session of gerdr's own (see `herdr`), so they
//! keep running when gerdr quits and come back when it starts again. Any
//! other Wayland app can be launched into a split too (see `launch`); some,
//! Cursor by default, keep running when gerdr quits as well (see `keep`).

// Without the window much that only it uses is left unused (docs/adr/0023).
#![cfg_attr(not(feature = "desktop"), allow(dead_code, unused_imports))]

/// The toasts' part of `Gerdr` (`ui::toast::Ui`), borrowing only the fields it
/// needs: a group's method can take it beside `&mut gerdr.<group>`.
#[cfg(feature = "desktop")]
macro_rules! ui {
    ($gerdr:expr) => {
        $crate::ui::toast::Ui {
            toasts: &mut $gerdr.ui.toasts,
            loop_handle: &$gerdr.loop_handle,
            chrome: &$gerdr.chrome,
        }
    };
}
mod agents;
mod ai_work;
#[cfg(feature = "desktop")]
mod bench;
mod chat;
mod chrome;
mod config;
#[cfg(feature = "desktop")]
mod desktop;
mod feature;
mod features;
mod flow;
mod geometry;
mod git;
mod github;
#[cfg(feature = "desktop")]
mod handlers;
mod inbox;
#[cfg(feature = "desktop")]
mod input;
mod keys;
mod machines;
mod nav;
#[cfg(feature = "desktop")]
mod overlay;
mod panes;
mod phone;
mod problems;
mod projects;
#[cfg(feature = "desktop")]
mod state;
mod sys;
mod text;
mod ui;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[cfg(feature = "desktop")]
pub use desktop::*;
use panes::layout::{Dir, Side};

/// How long a key is held before it repeats (ms), and how often it then
/// repeats (per second), for the apps and for gerdr's own popups.
pub const REPEAT_DELAY: u32 = 300;
pub const REPEAT_RATE: u32 = 30;

/// A pane's screen rows with their colours, as `panes::scrollback::parse_ansi`
/// reads them.
pub type ChatRows = Vec<(String, panes::scrollback::Styled)>;

/// Whether `command` is a web page's link, which opens as a web app (see
/// `panes::launch::web_app`).
fn is_web_link(command: &str) -> bool {
    let command = command.trim();
    let web =
        |scheme: &str| scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    !command.contains(char::is_whitespace)
        && command
            .split_once("://")
            .is_some_and(|(scheme, _)| web(scheme))
}

/// The deepest folder holding all of `dirs`.
fn common_dir(dirs: &[&Path]) -> Option<PathBuf> {
    let (first, rest) = dirs.split_first()?;
    let mut common = first.to_path_buf();
    for dir in rest {
        while !dir.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    Some(common)
}

/// The help text.
fn usage() -> String {
    let (config, state) = (sys::dirs::CONFIG_VAR, sys::dirs::STATE_VAR);
    format!(
        "\
usage: gerdr [--project <name>] [--attach] [--] [folder…]
       gerdr --web [port]
       gerdr --flow
  --project <name>  show this project (created if new)
  --attach          join a project even if another gerdr has it open
  --web [port]      serve the web view on localhost (default 8390); --phone too
  --flow            run the flow daemon, which saves the features (gerdr starts it)
  -h, --help        show this help
  -V, --version     show the version

files:
  settings  ${config}/gerdr/config.toml (~/.config/gerdr/config.toml)
  projects  ~/.local/share/gerdr/projects/<id>.json
  state     ~/.local/share/gerdr/state.json
  log       ${state}/gerdr/gerdr.log (~/.local/state/gerdr/gerdr.log)
"
    )
}

/// What gerdr was started with.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    /// The project named with `--project <name>` or `--project=<name>`.
    project: Option<String>,
    /// The folders to open as workspaces in it.
    folders: Vec<PathBuf>,
    /// `--attach`: projects another gerdr has open may be shown too.
    attach: bool,
}

/// Why gerdr doesn't start from its arguments.
#[derive(Debug, PartialEq, Eq)]
enum ArgError {
    Help,
    Version,
    /// A mistake, said this way.
    Bad(String),
}

/// The arguments; anything starting with `-` that isn't an option is a
/// mistake, not a folder, unless it comes after `--`.
fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Args, ArgError> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == "--project" {
            let name = args
                .next()
                .ok_or_else(|| ArgError::Bad("--project needs a name".into()))?;
            parsed.project = Some(name.to_string_lossy().into_owned());
        } else if let Some(name) = text.strip_prefix("--project=") {
            parsed.project = Some(name.to_owned());
        } else if text == "--attach" {
            parsed.attach = true;
        } else if text == "-h" || text == "--help" {
            return Err(ArgError::Help);
        } else if text == "-V" || text == "--version" {
            return Err(ArgError::Version);
        } else if text == "--" {
            parsed.folders.extend(args.by_ref().map(PathBuf::from));
        } else if text.starts_with('-') {
            return Err(ArgError::Bad(format!("unknown option '{text}'")));
        } else {
            parsed.folders.push(PathBuf::from(arg));
        }
    }
    Ok(parsed)
}

/// What the folder picker is open for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickFor {
    /// A workspace of this kind, opened in the project shown.
    Workspace(WorkspaceKind),
    /// The folder of the project menu's form.
    MenuFolder,
    /// The venv of a project's herdr workspace.
    Venv { project: String, workspace: String },
    /// Files to attach to the reply in the chat of this agent pane.
    ChatFiles(String),
}

/// What a workspace opens with: Zed over a terminal, just a terminal, or
/// the project's Cursor (see `Gerdr::open_cursor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceKind {
    Project,
    Terminal,
    Cursor,
}

impl WorkspaceKind {
    fn from_record(kind: projects::Kind) -> Self {
        match kind {
            projects::Kind::Project => Self::Project,
            projects::Kind::Terminal => Self::Terminal,
            projects::Kind::Cursor => Self::Cursor,
        }
    }

    fn to_record(self) -> projects::Kind {
        match self {
            Self::Project => projects::Kind::Project,
            Self::Terminal => projects::Kind::Terminal,
            Self::Cursor => projects::Kind::Cursor,
        }
    }
}

/// A step of the `[ui] zoom` or `[ui] text_size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    /// The agent picker: an agent CLI in a new tab of the active
    /// workspace.
    NewAgent,
    /// Every agent paused, or let go on (see `agent_pause`).
    PauseAgents,
    CloseTab,
    /// Name the active tab: a field on it takes the name.
    RenameTab,
    /// Move the active tab a place right (1) or left (-1).
    MoveTab(isize),
    NextTab,
    PrevTab,
    GotoTab(usize),
    NewProject,
    /// A terminal workspace in the home folder.
    NewTerminal,
    CloseWorkspace,
    NextWorkspace,
    PrevWorkspace,
    /// Open the active workspace's menu, as a right click on its sidebar
    /// row does, to go through with the arrow keys.
    WorkspaceMenu,
    /// Split the focused pane and open a terminal in the new half.
    Split(Dir),
    /// Close the focused pane.
    ClosePane,
    /// Send the prompt of the stage agent waiting in the focused pane.
    SendPrompt,
    /// Focus the pane next to the focused one.
    FocusSide(Side),
    /// Move focus to the next (1) or previous (-1) pane of the tab.
    CyclePane(isize),
    /// Switch the chrome between light and dark.
    ToggleTheme,
    /// Draw everything bigger or smaller, or as the monitor would (see
    /// `Gerdr::step_zoom`).
    Zoom(ZoomStep),
    /// Set gerdr's own text bigger or smaller, or back (see
    /// `Gerdr::step_text_size`).
    TextSize(ZoomStep),
    /// Keep the key help open, or close it again.
    Shortcuts,
    /// Open the switcher, to search for what to switch to.
    Switcher,
    /// Open the run prompt, for an app to launch into a split.
    Run,
    /// Open the run prompt, for an app to launch into a new tab.
    RunTab,
    /// Open the project menu (the welcome screen without a project), to
    /// switch, start or manage projects.
    Projects,
    /// Show the project shown before this one.
    LastProject,
    /// Show the tab shown before this one, in any workspace (see
    /// `nav_history`).
    GoBack,
    /// Undo a step back.
    GoForward,
    /// Whether the focused terminal's command runs again after a restart.
    ToggleRestart,
    /// Whether new shells of the active workspace activate a venv.
    ToggleVenv,
    /// Pick the venv new shells of the active workspace activate.
    PickVenv,
    /// Run the shown project's start commands again.
    RunStartCommands,
    /// Stop what runs in the focused terminal and run its last command again.
    RestartPane,
    /// Stop what runs in the focused terminal.
    StopPane,
    /// Move the focused pane to `side`: beside its neighbour there, or to
    /// the tab's edge (see `pane_moves`).
    MovePane(Side),
    /// Swap the focused pane with its neighbour on `side`.
    SwapPane(Side),
    /// Turn the split the focused pane is in: side by side becomes
    /// stacked and back.
    FlipPane,
    /// Move the focused pane to a new tab of the workspace.
    PaneToNewTab,
    /// Zoom the focused pane to fill its tab, or unzoom it.
    ZoomPane,
    /// Open the focused pane's menu, as a right click on its bar does, to
    /// go through with the arrow keys.
    PaneMenu,
    /// Open the worktrees popup, to review, check out, merge and delete the
    /// repositories' worktrees.
    Worktrees,
    /// Open the repositories panel, to branch, commit, push and sync the
    /// project's repositories as one.
    Repos,
    /// Open the inbox, to go through what wants the user across the
    /// project, or close it again.
    Inbox,
    /// Open the background tasks (git operations, kept apps), or close
    /// them again.
    Tasks,
    /// Open the machines panel, to see and manage the machines gerdr
    /// reaches, or close it again.
    Machines,
    /// Open the feature panel on the project's features, or the new
    /// feature dialog when it has none; close the panel again.
    Features,
    /// The new feature dialog, to start one in the project.
    NewFeature,
    /// Open the scrollback viewer over the focused terminal, to select
    /// and copy more of its output than a screen.
    Scrollback,
    /// The focused agent pane shown as a chat, or its screen again (see
    /// `chat`).
    ToggleChat,
    /// Open the menu of the active workspace's Checks group (see
    /// `Gerdr::checks_menu_key`).
    ChecksMenu,
    /// Open the stats panel on the features' AI work, or close it again.
    AiStats,
    /// Open the shown project's settings panel, or close it again (see
    /// `settings_panel`).
    ProjectSettings,
    /// Give the keys to the criteria strip over the sandbox's app shown,
    /// unfolded, or back to the app (see `criteria_strip`).
    Criteria,
    /// Read the project files again, after one was edited by hand.
    ReloadProjects,
    /// Ask whether to keep the project running, and quit.
    Quit,
}

/// The user's home folder: `$HOME`, or on Windows `%USERPROFILE%`.
pub fn home_dir() -> Option<PathBuf> {
    sys::dirs::home()
}

/// Log to stderr (warnings, or as `RUST_LOG` says) and to `log_path`
/// (gerdr's own news from info up, everything's warnings): started from a
/// desktop entry, stderr goes nowhere.
fn init_logging() {
    use tracing_subscriber::{EnvFilter, fmt, prelude::*};
    let stderr = fmt::layer()
        .with_writer(std::io::stderr)
        .with_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")));
    let file = panes::launch::append_log(&log_path()).map(|file| {
        fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .with_filter(EnvFilter::new("warn,gerdr=info"))
    });
    tracing_subscriber::registry()
        .with(stderr)
        .with(file)
        .init();
}

/// gerdr's own log: `gerdr.log` in its state folder.
pub fn log_path() -> PathBuf {
    state_dir().join("gerdr.log")
}

/// gerdr's state folder, for logs: `$XDG_STATE_HOME/gerdr`, by default
/// `~/.local/state/gerdr`.
pub fn state_dir() -> PathBuf {
    sys::dirs::state().join("gerdr")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(args) = command_line() else {
        return Ok(());
    };
    init_logging();
    show_window(args)
}

/// Run gerdr in its window, until it quits.
#[cfg(feature = "desktop")]
fn show_window(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    desktop::run(args)
}

/// Built without the window, gerdr has nothing to show.
#[cfg(not(feature = "desktop"))]
fn show_window(_: Args) -> Result<(), Box<dyn std::error::Error>> {
    eprintln!("gerdr: this gerdr has no window");
    std::process::exit(1)
}

/// Read the command line. Cursor's hooks and the browser's host for
/// gerdr's extension run here and end, as do `--help` and `--version`:
/// `None` then. A mistyped option exits before anything starts.
fn command_line() -> Option<Args> {
    // Run by an agent's hooks (Cursor's many times a chat): in and out at
    // once, but a Claude Code ask, which waits for the chat's answer (see
    // `chat::live`).
    // Run by an ACP agent's command name (`cursor-acp`, a link to gerdr):
    // gerdr's host of it in its pane, until it ends.
    let called = (std::env::args_os().next()).and_then(|a| {
        Path::new(&a)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    });
    if let Some(agent) = (agents::integrations::ALL.iter()).find(|agent| {
        agent.acp_server().is_some()
            && agent
                .command()
                .is_some_and(|c| called.as_deref() == Some(c))
    }) {
        agents::integrations::common::acp::host::run(*agent);
    }
    let first = std::env::args().nth(1);
    let hooked = (agents::integrations::ALL.iter()).find(|agent| {
        agent
            .hook_command()
            .is_some_and(|c| first.as_deref() == Some(c))
    });
    if let Some(agent) = hooked {
        agent.run_hook();
        return None;
    }
    // Run by the browser, for gerdr's extension in it: nothing may go to
    // stdout but its messages.
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(panes::web_control::HOST_COMMAND.as_ref()) {
        if let Some(socket) = args.next() {
            panes::web_control::run_host(Path::new(&socket));
        }
        return None;
    }
    // The web view, served on its own: no window, no compositor.
    let mut args = std::env::args().skip(1);
    if matches!(args.next().as_deref(), Some(phone::COMMAND | phone::ALIAS)) {
        extend_path();
        leave_service_manager();
        phone::run(args.next().as_deref());
        return None;
    }
    // A stage agent's `sandbox-run start` or `restart`: asked of the flow
    // daemon, never a gerdr of its own.
    if std::env::args().nth(1).as_deref() == Some(flow::sandbox_ask::COMMAND) {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(flow::sandbox_ask::run(&rest));
    }
    // The flow daemon, on its own: the one writer of feature records.
    if std::env::args().nth(1).as_deref() == Some(flow::COMMAND) {
        extend_path();
        leave_service_manager();
        flow::run();
        return None;
    }
    // Before anything starts: a mistyped option must not open a gerdr.
    match parse_args(std::env::args_os().skip(1)) {
        Ok(args) => Some(args),
        Err(ArgError::Help) => {
            print!("{}", usage());
            None
        }
        Err(ArgError::Version) => {
            println!("gerdr {}", env!("CARGO_PKG_VERSION"));
            None
        }
        Err(ArgError::Bad(why)) => {
            eprint!("gerdr: {why}\n{}", usage());
            std::process::exit(2);
        }
    }
}

/// Puts the user's bin folders (`~/.local/bin`, `~/.cargo/bin`, mise's
/// shims) on `PATH` when they are missing: started from an app launcher,
/// gerdr gets the session's bare `PATH`, where herdr, Zed and agent CLIs
/// installed by mise are not found, and so would every app it starts.
fn extend_path() {
    let Some(home) = home_dir() else { return };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let mise = (std::env::var_os("MISE_DATA_DIR").map(PathBuf::from))
        .unwrap_or_else(|| sys::dirs::data().join("mise"));
    let missing: Vec<PathBuf> = [home.join(".local/bin"), home.join(".cargo/bin")]
        .into_iter()
        .chain(Some(mise.join("shims")).filter(|d| d.is_dir()))
        .filter(|d| !dirs.contains(d))
        .collect();
    if missing.is_empty() {
        return;
    }
    dirs.splice(0..0, missing);
    if let Ok(path) = std::env::join_paths(dirs) {
        // SAFETY: called at the start of `main`, before any other thread.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// Drops what lets a process speak to systemd for the unit gerdr runs in.
/// Under a session unit like `sway.service`, which takes word from any of its
/// processes, `podman run` sends its conmon as the unit's main process: when
/// that container ends, systemd stops the unit and the user is logged out.
fn leave_service_manager() {
    for var in ["NOTIFY_SOCKET", "WATCHDOG_PID", "WATCHDOG_USEC"] {
        // SAFETY: called at the start of `main`, before any other thread.
        unsafe { std::env::remove_var(var) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_name_a_project_and_folders() {
        let args = |list: &[&str]| parse_args(list.iter().map(OsString::from));
        let folders = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(args(&[]), Ok(Args::default()));
        assert_eq!(
            args(&["--project", "aft", "/a", "b"]),
            Ok(Args {
                project: Some("aft".into()),
                folders: folders(&["/a", "b"]),
                attach: false,
            })
        );
        assert_eq!(
            args(&["/a", "--project=My work", "--attach"]),
            Ok(Args {
                project: Some("My work".into()),
                folders: folders(&["/a"]),
                attach: true,
            })
        );
        assert_eq!(
            args(&["--", "--help", "-x"]),
            Ok(Args {
                folders: folders(&["--help", "-x"]),
                ..Args::default()
            })
        );
    }

    #[test]
    fn options_gerdr_lacks_stop_it_from_starting() {
        let args = |list: &[&str]| parse_args(list.iter().map(OsString::from));
        assert_eq!(args(&["--help"]), Err(ArgError::Help));
        assert_eq!(args(&["/a", "-h"]), Err(ArgError::Help));
        assert_eq!(args(&["-V"]), Err(ArgError::Version));
        assert_eq!(
            args(&["--bogus"]),
            Err(ArgError::Bad("unknown option '--bogus'".into()))
        );
        assert_eq!(
            args(&["--project"]),
            Err(ArgError::Bad("--project needs a name".into()))
        );
    }
}
